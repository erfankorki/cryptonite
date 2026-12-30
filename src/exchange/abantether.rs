//! AbanTether spot OTC. The two prices are from the customer's perspective.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::time::Instant;

use reqwest::{Client, RequestBuilder};
use rust_decimal::Decimal;
use serde_json::{Value, json};

use super::clients::{ExchangeClient, parse_json_decimal};
use super::helper::{is_irt, join_url, market_param, orderbook_path, stats_path, wallet_path};
use super::orders::side_word;
use super::request_log::{self, Call};
use super::stats::finish_quotes;
use super::{ExchangeError, QuotePrices};
use crate::engine::domain::models::{
    ExchangeName, Market, Order, OrderBook, OrderBookItem, OrderSide, OrderStatus, Wallet,
};
use crate::engine::execute::Step;

const VENUE: ExchangeName = ExchangeName::AbanTether;
const ORDERS: &str = "api/v1/order_handler/orders/otc";
const RULE_TTL: Duration = Duration::from_secs(30);

#[derive(Clone, Copy)]
struct Limits {
    min: Decimal,
    max: Decimal,
}

#[derive(Clone, Copy)]
struct CoinRules {
    fetched: Instant,
    step: Step,
    tether_price: Option<Decimal>,
    buy_active: bool,
    sell_active: bool,
    buy: Option<Limits>,
    sell: Option<Limits>,
}

#[derive(Clone, Default)]
pub(super) struct Rules(Arc<Mutex<HashMap<String, CoinRules>>>);

fn supports(market: &Market) -> bool {
    is_irt(&market.quote.symbol)
        && !market.base.symbol.eq_ignore_ascii_case("USDT")
        && !is_irt(&market.base.symbol)
}

impl Rules {
    fn get(&self, market: &Market) -> Option<CoinRules> {
        if !supports(market) {
            return None;
        }
        self.0
            .lock()
            .expect("OTC rules")
            .get(&market.base.symbol)
            .copied()
    }

    pub(super) fn step(&self, market: &Market) -> Option<Step> {
        self.get(market).map(|coin| coin.step)
    }
}

fn invalid(message: &str) -> ExchangeError {
    ExchangeError::Api(format!("AbanTether: {message}"))
}

fn positive(value: &Value) -> Option<Decimal> {
    parse_json_decimal(value).filter(|n| *n > Decimal::ZERO)
}

fn catalog(payload: &Value) -> Result<&[Value], ExchangeError> {
    payload["data"]
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| invalid("missing coin catalog"))
}

pub(super) fn prices(payload: &Value) -> Result<QuotePrices, ExchangeError> {
    let mut irt = HashMap::new();
    let mut usdt = HashMap::new();
    for row in catalog(payload)? {
        let Some(symbol) = row["symbol"].as_str() else {
            continue;
        };
        if row["is_active"] != true {
            continue;
        }
        if let Some(price) = positive(&row["price_sell"]) {
            irt.insert(symbol.to_owned(), price);
        }
        if let Some(price) = positive(&row["tether_price"]) {
            usdt.insert(symbol.to_owned(), price);
        }
    }
    Ok(finish_quotes(usdt, irt))
}

async fn fetch(call: Call, request: RequestBuilder) -> Result<Value, ExchangeError> {
    let fetched = request_log::send(VENUE, call, request).await?;
    let payload: Value = request_log::decode_json(VENUE, call, &fetched)?;
    if payload["data"].is_null() {
        let detail =
            request_log::detail_from_value(&payload).unwrap_or_else(|| "missing data".into());
        request_log::http_error(VENUE, call, fetched.status, &detail);
        return Err(ExchangeError::Api(detail));
    }
    Ok(payload)
}

impl ExchangeClient {
    fn aban_auth(&self, request: RequestBuilder) -> Result<RequestBuilder, ExchangeError> {
        let key = self.auth.abantether_api_key.trim();
        if key.is_empty() {
            return Err(invalid("missing ABANTETHER_API_KEY"));
        }
        Ok(request.header("Authorization", key))
    }

    pub(super) async fn aban_wallet(&self, client: &Client) -> Result<Wallet, ExchangeError> {
        let req = client.get(join_url(&self.base_url, wallet_path(VENUE)));
        let payload = fetch(Call::Wallet, self.aban_auth(req)?).await?;
        let rows = payload["data"]
            .as_array()
            .ok_or_else(|| invalid("missing balances"))?;
        let mut balances = Vec::new();
        for row in rows {
            let symbol = row["symbol"]
                .as_str()
                .or_else(|| row["asset"]["symbol"].as_str())
                .ok_or_else(|| invalid("missing wallet symbol"))?;
            let free = parse_json_decimal(&row["available"])
                .ok_or_else(|| invalid("missing available balance"))?;
            balances.push((symbol.to_owned(), free));
        }
        Ok(self.wallet(balances))
    }

    async fn aban_limits(&self, client: &Client, symbol: &str, side: OrderSide) -> Option<Limits> {
        let mut url =
            reqwest::Url::parse(&join_url(&self.base_url, "api/v1/feecalculator/coin-info"))
                .ok()?;
        url.query_pairs_mut()
            .append_pair("side", side_word(side))
            .append_pair("symbol", symbol);
        let req = client.get(url);
        let payload = fetch(Call::Markets, self.aban_auth(req).ok()?).await.ok()?;
        let data = &payload["data"];
        if data["symbol"] != symbol {
            return None;
        }
        let min = parse_json_decimal(&data["irt_min_trade"])?;
        let max = positive(&data["irt_max_trade"])?;
        (min >= Decimal::ZERO && min <= max).then_some(Limits { min, max })
    }

    async fn aban_rules(
        &self,
        client: &Client,
        market: &Market,
    ) -> Result<CoinRules, ExchangeError> {
        if let Some(rules) = self
            .aban
            .get(market)
            .filter(|r| r.fetched.elapsed() < RULE_TTL)
        {
            return Ok(rules);
        }
        let symbol = market.base.symbol.as_str();
        let req = client.get(join_url(&self.base_url, stats_path(VENUE)));
        let (coins, buy, sell) = tokio::join!(
            fetch(Call::Markets, req),
            self.aban_limits(client, symbol, OrderSide::Buy),
            self.aban_limits(client, symbol, OrderSide::Sell)
        );
        let coins = coins?;
        let rules = Self::coin_rules(&coins, symbol, buy, sell)?;
        self.aban
            .0
            .lock()
            .expect("OTC rules")
            .insert(symbol.to_owned(), rules);
        Ok(rules)
    }

    fn coin_rules(
        coins: &Value,
        symbol: &str,
        buy: Option<Limits>,
        sell: Option<Limits>,
    ) -> Result<CoinRules, ExchangeError> {
        let row = catalog(coins)?
            .iter()
            .find(|r| r["symbol"] == symbol)
            .ok_or_else(|| invalid("unknown OTC asset"))?;
        let precision = |field: &str| {
            row[field]
                .as_u64()
                .filter(|v| *v <= 18)
                .map(|v| v as u32)
                .ok_or_else(|| invalid("invalid OTC precision"))
        };
        let rules = CoinRules {
            fetched: Instant::now(),
            step: Step {
                decimals: precision("amount_decimal_point")?,
                tick: Some(precision("irt_decimal_point")?),
                quote_dp: None,
                min_qty: Decimal::ZERO,
                min_notional: Decimal::ZERO,
            },
            tether_price: positive(&row["tether_price"]),
            buy_active: row["is_active"] == true && row["is_buy_active"] == true,
            sell_active: row["is_active"] == true && row["is_sell_active"] == true,
            buy,
            sell,
        };
        Ok(rules)
    }

    pub(super) async fn aban_batch(
        &self,
        client: &Client,
        markets: &[Market],
        active: Option<usize>,
        cache: &mut Option<(Instant, Value)>,
    ) -> Vec<Result<OrderBook, ExchangeError>> {
        let failed = |e: ExchangeError| {
            markets
                .iter()
                .map(|_| {
                    Err(match &e {
                        ExchangeError::RateLimited {
                            retry_after,
                            detail,
                        } => ExchangeError::RateLimited {
                            retry_after: *retry_after,
                            detail: detail.clone(),
                        },
                        _ => invalid(&e.to_string()),
                    })
                })
                .collect()
        };
        if cache.as_ref().is_none_or(|(t, _)| t.elapsed() >= RULE_TTL) {
            let req = client.get(join_url(&self.base_url, stats_path(VENUE)));
            match fetch(Call::Markets, req).await {
                Ok(coins) => *cache = Some((Instant::now(), coins)),
                Err(e) => return failed(e),
            }
        }
        let coins = &cache.as_ref().unwrap().1;
        if let Some(m) = active.and_then(|i| markets.get(i)).filter(|m| supports(m))
            && self
                .aban
                .get(m)
                .is_none_or(|r| r.fetched.elapsed() >= RULE_TTL)
        {
            let symbol = &m.base.symbol;
            let (buy, sell) = tokio::join!(
                self.aban_limits(client, symbol, OrderSide::Buy),
                self.aban_limits(client, symbol, OrderSide::Sell)
            );
            if let Ok(rules) = Self::coin_rules(coins, symbol, buy, sell) {
                self.aban
                    .0
                    .lock()
                    .expect("OTC rules")
                    .insert(symbol.clone(), rules);
            }
        }
        let req = client.get(join_url(&self.base_url, "api/v1/manager/otc/ticker"));
        let payload = match fetch(Call::OrderBook, req).await {
            Ok(v) => v,
            Err(e) => return failed(e),
        };
        markets
            .iter()
            .map(|m| {
                let book = OrderBook {
                    market: m.clone(),
                    bids: vec![],
                    asks: vec![],
                };
                if !supports(m) {
                    return Ok(book);
                }
                let rules = match self.aban.get(m).filter(|r| r.fetched.elapsed() < RULE_TTL) {
                    Some(r) => r,
                    None => Self::coin_rules(coins, &m.base.symbol, None, None)?,
                };
                Self::ticker_book(book, rules, &payload)
            })
            .collect()
    }

    pub(super) async fn aban_book(
        &self,
        client: &Client,
        market: &Market,
    ) -> Result<OrderBook, ExchangeError> {
        let book = OrderBook {
            market: market.clone(),
            bids: vec![],
            asks: vec![],
        };
        if !supports(market) {
            return Ok(book);
        }
        let rules = self.aban_rules(client, market).await?;
        let url = join_url(&self.base_url, &orderbook_path(VENUE, market));
        let payload = fetch(Call::OrderBook, client.get(url)).await?;
        Self::ticker_book(book, rules, &payload)
    }

    fn ticker_book(
        mut book: OrderBook,
        rules: CoinRules,
        payload: &Value,
    ) -> Result<OrderBook, ExchangeError> {
        let market = &book.market;
        let ticker = &payload["data"]["markets"][market_param(VENUE, market)];
        if ticker["active"] != true || ticker["symbol"] != market.base.symbol {
            return Ok(book);
        }
        let ask = positive(&ticker["buy_price"]);
        let bid = positive(&ticker["sell_price"]);
        if matches!((ask,bid), (Some(a),Some(b)) if a < b) {
            return Err(invalid("crossed OTC prices"));
        }
        if rules.buy_active {
            book.asks
                .extend(rules.level(ask, rules.buy, &ticker["buy_max"]));
        }
        if rules.sell_active {
            book.bids
                .extend(rules.level(bid, rules.sell, &ticker["sell_max"]));
        }
        Ok(book)
    }
}

impl CoinRules {
    fn level(
        &self,
        price: Option<Decimal>,
        limits: Option<Limits>,
        public_max: &Value,
    ) -> Option<OrderBookItem> {
        let price = price?;
        // Public caps appear to be in USDT. They estimate depth only.
        let quantity = match limits {
            Some(limits) => limits.max.checked_div(price)?,
            None => positive(public_max)?.checked_div(self.tether_price?)?,
        }
        .trunc_with_scale(self.step.decimals);
        (quantity > Decimal::ZERO).then_some(OrderBookItem { price, quantity })
    }
}

impl ExchangeClient {
    // Check the known venue constraints before launching either leg of a pair.
    pub fn validate_limit(
        &self,
        market: &Market,
        side: OrderSide,
        quantity: Decimal,
        price: Decimal,
    ) -> Result<(), ExchangeError> {
        if self.name != VENUE {
            return Ok(());
        }
        if !supports(market) {
            return Err(invalid("only IRT spot markets are supported"));
        }
        let rules = self
            .aban
            .get(market)
            .ok_or_else(|| invalid("OTC rules not loaded"))?;
        let (active, limits) = match side {
            OrderSide::Buy => (rules.buy_active, rules.buy),
            OrderSide::Sell => (rules.sell_active, rules.sell),
        };
        if !active || quantity <= Decimal::ZERO || price <= Decimal::ZERO {
            return Err(invalid("inactive side or nonpositive order"));
        }
        if quantity.normalize().scale() > rules.step.decimals
            || rules
                .step
                .tick
                .is_some_and(|dp| price.normalize().scale() > dp)
        {
            return Err(invalid("order exceeds published precision"));
        }
        let total = quantity
            .checked_mul(price)
            .ok_or_else(|| invalid("order total overflow"))?;
        if limits.is_some_and(|range| total < range.min || total > range.max) {
            return Err(invalid("order outside IRT trade limits"));
        }
        Ok(())
    }

    pub(super) async fn aban_place(
        &self,
        client: &Client,
        mut order: Order,
    ) -> Result<Order, ExchangeError> {
        if !supports(&order.market) {
            return Err(invalid("only IRT spot markets are supported"));
        }
        self.aban_rules(client, &order.market).await?;
        self.validate_limit(&order.market, order.side, order.quantity, order.price)?;
        let volume = match order.side {
            OrderSide::Buy => order.quantity * order.price,
            OrderSide::Sell => order.quantity,
        };
        let request = client
            .post(join_url(&self.base_url, &format!("{ORDERS}/limit")))
            .json(&json!({
                "account_type": "spot",
                "base_symbol": order.market.base.symbol,
                "quote_symbol": "IRT",
                "side": side_word(order.side),
                "volume": volume.normalize().to_string(),
                "price": order.price.normalize().to_string(),
                "track_id": order.client_id,
            }));
        let response = fetch(Call::Order, self.aban_auth(request)?).await?;
        let data = &response["data"];
        order.exchange_order_id = data["id"]
            .as_str()
            .filter(|s| {
                !s.is_empty()
                    && s.bytes()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
            })
            .ok_or_else(|| invalid("missing order id"))?
            .to_owned();
        // Keep the accepted id for polling even if the first fill snapshot is incomplete.
        if let Err(err) = update(&mut order, data) {
            request_log::reason(VENUE, err.to_string());
        }
        if order.status == OrderStatus::Cancelled {
            return Err(invalid("limit order closed without a fill on submission"));
        }
        Ok(order)
    }

    pub(super) async fn aban_status(
        &self,
        client: &Client,
        mut order: Order,
    ) -> Result<Order, ExchangeError> {
        let url = join_url(
            &self.base_url,
            &format!("{ORDERS}/{}", order.exchange_order_id),
        );
        let payload = fetch(Call::Status, self.aban_auth(client.get(url))?).await?;
        update(&mut order, &payload["data"])?;
        Ok(order)
    }

    pub(super) async fn aban_cancel(
        &self,
        client: &Client,
        order: Order,
    ) -> Result<Order, ExchangeError> {
        let url = join_url(
            &self.base_url,
            &format!("{ORDERS}/{}/cancel", order.exchange_order_id),
        );
        let req = self.aban_auth(client.post(url))?;
        fetch(Call::Cancel, req).await?;
        // A cancellation acknowledgement contains only an id. A final fill can race it.
        self.aban_status(client, order).await
    }
}

fn update(order: &mut Order, data: &Value) -> Result<(), ExchangeError> {
    if data["id"] != order.exchange_order_id {
        return Err(invalid("mismatched order id"));
    }
    let filled = parse_json_decimal(&data["filled_volume"]["base"])
        .filter(|n| *n >= order.filled)
        .ok_or_else(|| invalid("invalid filled base volume"))?;
    let status = match data["status"].as_str() {
        Some("filled" | "filled_and_unblock_requested" | "filled_and_unblock_failed") => {
            if filled.is_zero() {
                return Err(invalid("missing completed fill"));
            }
            OrderStatus::Filled
        }
        Some(
            "canceled"
            | "canceled_and_unblock_requested"
            | "rejected"
            | "failed"
            | "failed_and_unblock_requested"
            | "failed_and_unblock_failed",
        ) => {
            if filled >= order.quantity {
                OrderStatus::Filled
            } else if filled.is_zero() {
                OrderStatus::Cancelled
            } else {
                OrderStatus::Partial
            }
        }
        Some("new" | "processing" | "fee_calculated" | "accounting_blocked" | "open") => {
            OrderStatus::Open
        }
        _ => return Err(invalid("unknown order status")),
    };
    order.filled = filled;
    order.status = status;
    Ok(())
}

#[cfg(test)]
mod tests;
