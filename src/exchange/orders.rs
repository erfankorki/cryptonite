//! Spot limit orders. A leg rests at most twenty seconds, then it is cancelled
//! until the venue reports it finished.

use std::collections::HashMap;
use std::str::FromStr;
use std::time::{Duration, Instant};

use rust_decimal::Decimal;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::engine::domain::models::{
    ExchangeName, Market, Order, OrderSide, OrderStatus,
};
use crate::engine::execute::Step;
use crate::engine::Leg;

use super::clients::{nobitex_signature, unix_secs, ExchangeClient};
use super::error::ExchangeError;
use super::helper::{join_url, market_param};

const FILL_WINDOW: Duration = Duration::from_secs(20);
const POLL_EVERY: Duration = Duration::from_millis(400);

pub trait Trade {
    async fn create_spot_order(
        &self,
        client: &reqwest::Client,
        attempt_id: Uuid,
        market: &Market,
        side: OrderSide,
        quantity: Decimal,
        price: Decimal,
    ) -> Result<Order, ExchangeError>;

    async fn order_status(
        &self,
        client: &reqwest::Client,
        order: &Order,
    ) -> Result<Order, ExchangeError>;

    async fn cancel_order(
        &self,
        client: &reqwest::Client,
        order: &Order,
    ) -> Result<Order, ExchangeError>;
}

/// Published steps. Nobitex is absent; a rejected create closes the sibling.
pub struct Steps {
    wallex: HashMap<String, Step>,
    bitpin: HashMap<String, Step>,
}

impl Steps {
    pub fn empty() -> Self {
        Self {
            wallex: HashMap::new(),
            bitpin: HashMap::new(),
        }
    }

    pub async fn load(client: &reqwest::Client, wallex: &str, bitpin: &str) -> Self {
        let wallex = wallex_steps(client, wallex).await.unwrap_or_default();
        let bitpin = bitpin_steps(client, bitpin).await.unwrap_or_default();
        Self { wallex, bitpin }
    }

    pub fn get(&self, name: ExchangeName, market: &Market) -> Option<Step> {
        let symbol = market_param(name, market);
        match name {
            ExchangeName::Nobitex => None,
            ExchangeName::Wallex => self.wallex.get(&symbol).copied(),
            ExchangeName::Bitpin => self.bitpin.get(&symbol).copied(),
        }
    }
}

/// Place both limits, then cancel whatever is still open twenty seconds after
/// the first accept. `updates` receives the two legs whenever either changes.
pub async fn run_attempt(
    http: &reqwest::Client,
    buy_at: &ExchangeClient,
    sell_at: &ExchangeClient,
    market: &Market,
    leg: &Leg,
    amount: Decimal,
    attempt_id: Uuid,
    updates: &mpsc::Sender<[Order; 2]>,
) {
    let mut buy = open_order(attempt_id, buy_at.name, market, OrderSide::Buy, amount, leg.ask);
    let mut sell = open_order(attempt_id, sell_at.name, market, OrderSide::Sell, amount, leg.bid);
    let _ = updates.send([buy.clone(), sell.clone()]).await;

    let buy_place = placed(buy_at, http, attempt_id, market, OrderSide::Buy, amount, leg.ask);
    let sell_place = placed(sell_at, http, attempt_id, market, OrderSide::Sell, amount, leg.bid);
    tokio::pin!(buy_place, sell_place);
    let mut buy_placed = None;
    let mut sell_placed = None;
    let mut deadline = None;
    let mut expired = false;
    loop {
        if buy_placed.is_some() && sell_placed.is_some() {
            break;
        }
        tokio::select! {
            result = &mut buy_place, if buy_placed.is_none() => {
                if result.1.is_ok() {
                    deadline.get_or_insert(result.0 + FILL_WINDOW);
                }
                buy_placed = Some(if expired {
                    close_now(http, buy_at, result).await
                } else {
                    result
                });
            }
            result = &mut sell_place, if sell_placed.is_none() => {
                if result.1.is_ok() {
                    deadline.get_or_insert(result.0 + FILL_WINDOW);
                }
                sell_placed = Some(if expired {
                    close_now(http, sell_at, result).await
                } else {
                    result
                });
            }
            _ = sleep_until(deadline), if !expired && deadline.is_some() => {
                expired = true;
                if let Some((_, Ok(order))) = buy_placed.as_mut()
                    && !done(order.status)
                {
                    *order = until_closed(http, buy_at, order.clone()).await;
                }
                if let Some((_, Ok(order))) = sell_placed.as_mut()
                    && !done(order.status)
                {
                    *order = until_closed(http, sell_at, order.clone()).await;
                }
            }
        }
    }
    let (buy_placed, sell_placed) = (buy_placed.unwrap(), sell_placed.unwrap());

    match (buy_placed, sell_placed) {
        ((bought_at, Ok(bought)), (sold_at, Ok(sold))) => {
            buy = bought;
            sell = sold;
            let _ = updates.send([buy.clone(), sell.clone()]).await;
            let deadline = bought_at.min(sold_at) + FILL_WINDOW;
            watch(http, buy_at, sell_at, &mut buy, &mut sell, deadline, updates).await;
        }
        ((_, Ok(bought)), (_, Err(_))) => {
            buy = until_closed(http, buy_at, bought).await;
            sell.status = OrderStatus::Cancelled;
            let _ = updates.send([buy, sell]).await;
        }
        ((_, Err(_)), (_, Ok(sold))) => {
            buy.status = OrderStatus::Cancelled;
            sell = until_closed(http, sell_at, sold).await;
            let _ = updates.send([buy, sell]).await;
        }
        ((_, Err(_)), (_, Err(_))) => {
            buy.status = OrderStatus::Cancelled;
            sell.status = OrderStatus::Cancelled;
            let _ = updates.send([buy, sell]).await;
        }
    }
}

async fn close_now(
    http: &reqwest::Client,
    venue: &ExchangeClient,
    placed: (Instant, Result<Order, ExchangeError>),
) -> (Instant, Result<Order, ExchangeError>) {
    match placed {
        (at, Ok(order)) if !done(order.status) => (at, Ok(until_closed(http, venue, order).await)),
        other => other,
    }
}

async fn sleep_until(deadline: Option<Instant>) {
    match deadline {
        Some(at) => {
            let now = Instant::now();
            if at > now {
                tokio::time::sleep(at - now).await;
            }
        }
        None => std::future::pending().await,
    }
}

async fn placed(
    venue: &ExchangeClient,
    http: &reqwest::Client,
    attempt_id: Uuid,
    market: &Market,
    side: OrderSide,
    quantity: Decimal,
    price: Decimal,
) -> (Instant, Result<Order, ExchangeError>) {
    let result = venue
        .create_spot_order(http, attempt_id, market, side, quantity, price)
        .await;
    (Instant::now(), result)
}

async fn watch(
    http: &reqwest::Client,
    buy_at: &ExchangeClient,
    sell_at: &ExchangeClient,
    buy: &mut Order,
    sell: &mut Order,
    deadline: Instant,
    updates: &mpsc::Sender<[Order; 2]>,
) {
    loop {
        if done(buy.status) && done(sell.status) {
            break;
        }
        if Instant::now() >= deadline {
            if !done(buy.status) {
                *buy = until_closed(http, buy_at, buy.clone()).await;
            }
            if !done(sell.status) {
                *sell = until_closed(http, sell_at, sell.clone()).await;
            }
            let _ = updates.send([buy.clone(), sell.clone()]).await;
            break;
        }
        if !done(buy.status)
            && let Ok(next) = buy_at.order_status(http, buy).await
        {
            *buy = next;
        }
        if !done(sell.status)
            && let Ok(next) = sell_at.order_status(http, sell).await
        {
            *sell = next;
        }
        let _ = updates.send([buy.clone(), sell.clone()]).await;
        if done(buy.status) && done(sell.status) {
            break;
        }
        tokio::time::sleep(POLL_EVERY).await;
    }
}

/// Cancel until the venue says the order is finished. A fill that lands
/// after the cancel request is kept.
async fn until_closed(http: &reqwest::Client, venue: &ExchangeClient, mut order: Order) -> Order {
    while !done(order.status) {
        match venue.cancel_order(http, &order).await {
            Ok(next) => order = next,
            Err(_) => {
                if let Ok(next) = venue.order_status(http, &order).await {
                    order = next;
                }
            }
        }
        if done(order.status) {
            break;
        }
        tokio::time::sleep(POLL_EVERY).await;
    }
    order
}

fn done(status: OrderStatus) -> bool {
    !matches!(status, OrderStatus::Open)
}

impl Trade for ExchangeClient {
    async fn create_spot_order(
        &self,
        client: &reqwest::Client,
        attempt_id: Uuid,
        market: &Market,
        side: OrderSide,
        quantity: Decimal,
        price: Decimal,
    ) -> Result<Order, ExchangeError> {
        let mut order = open_order(attempt_id, self.name, market, side, quantity, price);
        match self.name {
            ExchangeName::Nobitex => {
                let body = json!({
                    "type": side_word(side),
                    "execution": "limit",
                    "srcCurrency": market.base.symbol.to_lowercase(),
                    "dstCurrency": market.quote.symbol.to_lowercase(),
                    "amount": quantity.normalize().to_string(),
                    "price": price.normalize().to_string(),
                    "clientOrderId": order.client_id,
                });
                let payload = self.nobitex_post(client, "market/orders/add", &body).await?;
                if payload.get("status").and_then(Value::as_str) != Some("ok") {
                    return Err(ExchangeError::Api(api_message(&payload)));
                }
                let row = payload.get("order").cloned().unwrap_or(payload);
                apply_fill(&mut order, &row, "matchedAmount", nobitex_closed(&row));
                order.exchange_order_id = text_field(&row, "id");
            }
            ExchangeName::Wallex => {
                let body = json!({
                    "symbol": market_param(self.name, market),
                    "type": "LIMIT",
                    "side": side_word(side).to_uppercase(),
                    "price": price.normalize().to_string(),
                    "quantity": quantity.normalize().to_string(),
                    "client_id": order.client_id,
                });
                let payload = self.wallex_send(client, reqwest::Method::POST, "v1/account/orders", Some(body)).await?;
                let row = payload.get("result").cloned().unwrap_or(payload);
                apply_fill(&mut order, &row, "executedQty", wallex_closed(&row));
                let id = text_field(&row, "clientOrderId");
                if !id.is_empty() {
                    order.exchange_order_id = id;
                }
            }
            ExchangeName::Bitpin => {
                let body = json!({
                    "symbol": market_param(self.name, market),
                    "type": "limit",
                    "side": side_word(side),
                    "price": price.normalize().to_string(),
                    "base_amount": quantity.normalize().to_string(),
                    "identifier": order.client_id,
                });
                let access = self.bitpin_access(client).await?;
                let payload = bitpin_send(client, &self.base_url, &access, reqwest::Method::POST, "api/v1/odr/orders/", Some(body)).await?;
                apply_fill(&mut order, &payload, "dealed_base_amount", bitpin_closed(&payload));
                order.exchange_order_id = text_field(&payload, "id");
            }
        }
        if order.exchange_order_id.is_empty() {
            order.exchange_order_id = order.client_id.clone();
        }
        Ok(order)
    }

    async fn order_status(
        &self,
        client: &reqwest::Client,
        order: &Order,
    ) -> Result<Order, ExchangeError> {
        let mut order = order.clone();
        match self.name {
            ExchangeName::Nobitex => {
                let body = nobitex_lookup(&order);
                let payload = self.nobitex_post(client, "market/orders/status", &body).await?;
                if payload.get("status").and_then(Value::as_str) != Some("ok") {
                    return Err(ExchangeError::Api(api_message(&payload)));
                }
                let row = payload.get("order").cloned().unwrap_or(payload);
                apply_fill(&mut order, &row, "matchedAmount", nobitex_closed(&row));
            }
            ExchangeName::Wallex => {
                let path = format!("v1/account/orders/{}", order.exchange_order_id);
                let payload = self.wallex_send(client, reqwest::Method::GET, &path, None).await?;
                let row = payload.get("result").cloned().unwrap_or(payload);
                apply_fill(&mut order, &row, "executedQty", wallex_closed(&row));
            }
            ExchangeName::Bitpin => {
                let access = self.bitpin_access(client).await?;
                let path = format!("api/v1/odr/orders/{}/", order.exchange_order_id);
                let payload = bitpin_send(client, &self.base_url, &access, reqwest::Method::GET, &path, None).await?;
                apply_fill(&mut order, &payload, "dealed_base_amount", bitpin_closed(&payload));
            }
        }
        Ok(order)
    }

    async fn cancel_order(
        &self,
        client: &reqwest::Client,
        order: &Order,
    ) -> Result<Order, ExchangeError> {
        let mut order = order.clone();
        match self.name {
            ExchangeName::Nobitex => {
                let body = nobitex_cancel_body(&order);
                let payload = self.nobitex_post(client, "market/orders/update-status", &body).await?;
                if payload.get("status").and_then(Value::as_str) == Some("failed") {
                    return self.order_status(client, &order).await;
                }
                let row = payload.get("order").cloned().unwrap_or(payload);
                apply_fill(&mut order, &row, "matchedAmount", true);
            }
            ExchangeName::Wallex => {
                let path = format!("v1/account/orders/{}", order.exchange_order_id);
                match self.wallex_send(client, reqwest::Method::DELETE, &path, None).await {
                    Ok(payload) => {
                        let row = payload.get("result").cloned().unwrap_or(payload);
                        apply_fill(&mut order, &row, "executedQty", true);
                    }
                    Err(_) => return self.order_status(client, &order).await,
                }
            }
            ExchangeName::Bitpin => {
                let access = self.bitpin_access(client).await?;
                let path = format!("api/v1/odr/orders/{}/", order.exchange_order_id);
                let sent = bitpin_send(client, &self.base_url, &access, reqwest::Method::DELETE, &path, None).await;
                if sent.is_err() {
                    return self.order_status(client, &order).await;
                }
                return self.order_status(client, &order).await;
            }
        }
        Ok(order)
    }
}

impl ExchangeClient {
    async fn nobitex_post(
        &self,
        client: &reqwest::Client,
        path: &str,
        body: &Value,
    ) -> Result<Value, ExchangeError> {
        if self.auth.nobitex_api_key.is_empty() || self.auth.nobitex_private_key.is_empty() {
            return Err(ExchangeError::Api(
                "missing NOBITEX_API_KEY or NOBITEX_PRIVATE_KEY".into(),
            ));
        }
        let text = serde_json::to_string(body)
            .map_err(|err| ExchangeError::Api(err.to_string()))?;
        let full_path = format!("/{path}");
        let timestamp = unix_secs().to_string();
        let signature = nobitex_signature(
            &self.auth.nobitex_private_key,
            &timestamp,
            "POST",
            &full_path,
            &text,
        )?;
        let response = client
            .post(join_url(&self.base_url, path))
            .header("Content-Type", "application/json")
            .header("Nobitex-Key", &self.auth.nobitex_api_key)
            .header("Nobitex-Signature", signature)
            .header("Nobitex-Timestamp", &timestamp)
            .body(text)
            .send()
            .await?
            .error_for_status()?;
        Ok(response.json().await?)
    }

    async fn wallex_send(
        &self,
        client: &reqwest::Client,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value, ExchangeError> {
        if self.auth.wallex_api_key.is_empty() {
            return Err(ExchangeError::Api("missing WALLEX_API_KEY".into()));
        }
        let mut request = client
            .request(method, join_url(&self.base_url, path))
            .header("X-API-Key", &self.auth.wallex_api_key);
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await?.error_for_status()?;
        if response.status() == reqwest::StatusCode::NO_CONTENT {
            return Ok(Value::Null);
        }
        let payload: Value = response.json().await?;
        if payload.get("success") == Some(&Value::Bool(false)) {
            return Err(ExchangeError::Api(api_message(&payload)));
        }
        Ok(payload)
    }
}

async fn bitpin_send(
    client: &reqwest::Client,
    base: &str,
    access: &str,
    method: reqwest::Method,
    path: &str,
    body: Option<Value>,
) -> Result<Value, ExchangeError> {
    let mut request = client
        .request(method, join_url(base, path))
        .header("Authorization", format!("Bearer {access}"));
    if let Some(body) = body {
        request = request.json(&body);
    }
    let response = request.send().await?.error_for_status()?;
    if response.status() == reqwest::StatusCode::NO_CONTENT {
        return Ok(Value::Null);
    }
    Ok(response.json().await?)
}

fn open_order(
    attempt_id: Uuid,
    exchange: ExchangeName,
    market: &Market,
    side: OrderSide,
    quantity: Decimal,
    price: Decimal,
) -> Order {
    Order {
        attempt_id,
        exchange_order_id: String::new(),
        client_id: format!("{:032X}", attempt_id.as_u128()),
        exchange,
        market: market.clone(),
        side,
        quantity,
        filled: Decimal::ZERO,
        price,
        status: OrderStatus::Open,
    }
}

fn apply_fill(order: &mut Order, row: &Value, filled_key: &str, closed: bool) {
    order.filled = decimal_field(row, filled_key);
    order.status = settle(order.filled, order.quantity, closed);
}

fn settle(filled: Decimal, quantity: Decimal, closed: bool) -> OrderStatus {
    if quantity > Decimal::ZERO && filled >= quantity {
        OrderStatus::Filled
    } else if closed && filled > Decimal::ZERO {
        OrderStatus::Partial
    } else if closed {
        OrderStatus::Cancelled
    } else {
        OrderStatus::Open
    }
}

fn nobitex_closed(row: &Value) -> bool {
    matches!(
        row.get("status").and_then(Value::as_str).map(str::to_ascii_lowercase).as_deref(),
        Some("done" | "canceled" | "cancelled")
    )
}

fn wallex_closed(row: &Value) -> bool {
    if row.get("active") == Some(&Value::Bool(false)) {
        return true;
    }
    matches!(
        row.get("status").and_then(Value::as_str).map(str::to_ascii_lowercase).as_deref(),
        Some("filled" | "finished" | "canceled" | "cancelled")
    )
}

fn bitpin_closed(row: &Value) -> bool {
    matches!(
        row.get("state").and_then(Value::as_str).map(str::to_ascii_lowercase).as_deref(),
        Some("closed" | "canceled" | "cancelled" | "done")
    )
}

fn nobitex_lookup(order: &Order) -> Value {
    match order.exchange_order_id.parse::<u64>() {
        Ok(id) if id > 0 => json!({ "id": id }),
        _ => json!({ "clientOrderId": order.client_id }),
    }
}

fn nobitex_cancel_body(order: &Order) -> Value {
    match order.exchange_order_id.parse::<u64>() {
        Ok(id) if id > 0 => json!({ "order": id, "status": "canceled" }),
        _ => json!({ "clientOrderId": order.client_id, "status": "canceled" }),
    }
}

fn side_word(side: OrderSide) -> &'static str {
    match side {
        OrderSide::Buy => "buy",
        OrderSide::Sell => "sell",
    }
}

fn api_message(payload: &Value) -> String {
    payload
        .get("message")
        .and_then(Value::as_str)
        .or_else(|| payload.get("code").and_then(Value::as_str))
        .unwrap_or("order rejected")
        .to_string()
}

fn text_field(row: &Value, key: &str) -> String {
    match row.get(key) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        _ => String::new(),
    }
}

fn decimal_field(row: &Value, key: &str) -> Decimal {
    row.get(key).and_then(parse_decimal).unwrap_or(Decimal::ZERO)
}

fn u32_field(row: &Value, key: &str) -> Option<u32> {
    let number = row.get(key)?;
    let value = number
        .as_u64()
        .or_else(|| number.as_f64().map(|value| value as u64))?;
    Some(value.min(18) as u32)
}

fn parse_decimal(value: &Value) -> Option<Decimal> {
    match value {
        Value::String(text) => Decimal::from_str(text).ok(),
        Value::Number(number) => Decimal::from_str(&number.to_string())
            .ok()
            .or_else(|| number.as_f64().and_then(Decimal::from_f64_retain)),
        _ => None,
    }
}

async fn wallex_steps(client: &reqwest::Client, base: &str) -> Result<HashMap<String, Step>, ExchangeError> {
    let payload: Value = client
        .get(join_url(base, "v1/markets"))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let Some(symbols) = payload.pointer("/result/symbols").and_then(Value::as_object) else {
        return Ok(HashMap::new());
    };
    let mut steps = HashMap::new();
    for (symbol, row) in symbols {
        let Some(decimals) = row.get("stepSize").and_then(Value::as_u64) else {
            continue;
        };
        steps.insert(
            symbol.clone(),
            Step {
                decimals: decimals.min(12) as u32,
                tick: u32_field(row, "tickSize"),
                quote_dp: u32_field(row, "quotePrecision"),
                min_qty: row.get("minQty").and_then(parse_decimal).unwrap_or(Decimal::ZERO),
                min_notional: row
                    .get("minNotional")
                    .and_then(parse_decimal)
                    .unwrap_or(Decimal::ZERO),
            },
        );
    }
    Ok(steps)
}

async fn bitpin_steps(client: &reqwest::Client, base: &str) -> Result<HashMap<String, Step>, ExchangeError> {
    let payload: Value = client
        .get(join_url(base, "api/v1/mkt/markets/"))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let Some(rows) = payload.as_array() else {
        return Ok(HashMap::new());
    };
    let mut steps = HashMap::new();
    for row in rows {
        let Some(symbol) = row.get("symbol").and_then(Value::as_str) else {
            continue;
        };
        let Some(decimals) = row.get("base_amount_precision").and_then(Value::as_u64) else {
            continue;
        };
        steps.insert(
            symbol.to_string(),
            Step {
                decimals: decimals.min(12) as u32,
                tick: None,
                quote_dp: None,
                min_qty: Decimal::ZERO,
                min_notional: Decimal::ZERO,
            },
        );
    }
    Ok(steps)
}
