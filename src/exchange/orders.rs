//! Spot limit orders. A leg rests at most twenty seconds, then it is cancelled
//! until the venue reports it finished.

use std::collections::HashMap;
use std::str::FromStr;
use std::time::Duration;

use rust_decimal::Decimal;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::time::Instant;
use uuid::Uuid;

use crate::engine::domain::models::{
    ExchangeName, Market, Order, OrderSide, OrderStatus,
};
use crate::engine::execute::Step;
use crate::engine::Leg;

use super::clients::{nobitex_signature, unix_secs, ExchangeClient};
use super::error::ExchangeError;
use super::helper::{join_url, market_param, nobitex_dst, ramzinex_pair_key, to_wire_price};
use super::ramzinex;
use super::request_log::{self, Call};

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
    ramzinex: HashMap<String, Step>,
    tabdeal: HashMap<String, Step>,
    aban: super::abantether::Rules,
}

impl Steps {
    pub fn empty() -> Self {
        Self {
            wallex: HashMap::new(),
            bitpin: HashMap::new(),
            ramzinex: HashMap::new(),
            tabdeal: HashMap::new(),
            aban: Default::default(),
        }
    }

    pub async fn load(
        client: &reqwest::Client,
        wallex: &str,
        bitpin: &str,
        ramzinex: &str,
        tabdeal: &str,
    ) -> Self {
        let (wallex, bitpin, ramzinex, tabdeal) = tokio::join!(
            wallex_steps(client, wallex),
            bitpin_steps(client, bitpin),
            ramzinex::steps(client, ramzinex),
            tabdeal_steps(client, tabdeal),
        );
        let wallex = wallex.unwrap_or_default();
        let bitpin = bitpin.unwrap_or_default();
        let ramzinex = ramzinex.unwrap_or_default();
        let tabdeal = tabdeal.unwrap_or_default();
        Self {
            wallex,
            bitpin,
            ramzinex,
            tabdeal,
            aban: Default::default(),
        }
    }

    /// AbanTether publishes rules per coin. Share the book feed's current rules.
    pub fn with_abantether(mut self, venue: &ExchangeClient) -> Self {
        self.aban = venue.aban.clone();
        self
    }

    pub fn get(&self, name: ExchangeName, market: &Market) -> Option<Step> {
        let symbol = market_param(name, market);
        match name {
            ExchangeName::Nobitex => None,
            ExchangeName::Wallex => self.wallex.get(&symbol).copied(),
            ExchangeName::Bitpin => self.bitpin.get(&symbol).copied(),
            ExchangeName::Ramzinex => self
                .ramzinex
                .get(&ramzinex_pair_key(&market.base.symbol, &market.quote.symbol))
                .copied(),
            ExchangeName::Tabdeal => self.tabdeal.get(&symbol).copied(),
            ExchangeName::AbanTether => self.aban.step(market),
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
                    request_log::reason(buy_at.name, "fill window expired");
                    *order = until_closed(http, buy_at, order.clone()).await;
                }
                if let Some((_, Ok(order))) = sell_placed.as_mut()
                    && !done(order.status)
                {
                    request_log::reason(sell_at.name, "fill window expired");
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
        ((_, Ok(bought)), (_, Err(err))) => {
            request_log::reason(buy_at.name, "sibling place failed");
            buy = until_closed(http, buy_at, bought).await;
            sell.status = failed_create_status(&err, false);
            let _ = updates.send([buy, sell]).await;
        }
        ((_, Err(err)), (_, Ok(sold))) => {
            request_log::reason(sell_at.name, "sibling place failed");
            buy.status = failed_create_status(&err, false);
            sell = until_closed(http, sell_at, sold).await;
            let _ = updates.send([buy, sell]).await;
        }
        ((_, Err(buy_err)), (_, Err(sell_err))) => {
            request_log::reason(buy_at.name, "both places failed");
            request_log::reason(sell_at.name, "both places failed");
            buy.status = failed_create_status(&buy_err, false);
            sell.status = failed_create_status(&sell_err, false);
            let _ = updates.send([buy, sell]).await;
        }
    }
}

/// Place one limit at the same price, then cancel whatever is still open
/// twenty seconds after accept. `updates` receives the leg whenever it changes.
pub async fn run_leg(
    http: &reqwest::Client,
    venue: &ExchangeClient,
    market: &Market,
    side: OrderSide,
    amount: Decimal,
    price: Decimal,
    attempt_id: Uuid,
    updates: &mpsc::Sender<Order>,
) {
    run_single(http, venue, market, side, amount, price, attempt_id, updates, FILL_WINDOW, false).await;
}

/// Marketable limit with a short cancellation window; not native IOC.
pub async fn run_charge_leg(
    http: &reqwest::Client, venue: &ExchangeClient, market: &Market, side: OrderSide,
    amount: Decimal, price: Decimal, attempt_id: Uuid, updates: &mpsc::Sender<Order>,
) {
    run_single(http, venue, market, side, amount, price, attempt_id, updates, Duration::from_secs(2), true).await;
}

async fn run_single(
    http: &reqwest::Client, venue: &ExchangeClient, market: &Market, side: OrderSide,
    amount: Decimal, price: Decimal, attempt_id: Uuid, updates: &mpsc::Sender<Order>,
    fill_window: Duration, charge: bool,
) {
    let mut order = open_order(attempt_id, venue.name, market, side, amount, price);
    let _ = updates.send(order.clone()).await;
    match venue
        .create_spot_order(http, attempt_id, market, side, amount, price)
        .await
    {
        Ok(placed) => {
            order = placed;
            let _ = updates.send(order.clone()).await;
            let deadline = Instant::now() + fill_window;
            while !done(order.status) && Instant::now() < deadline {
                match tokio::time::timeout_at(deadline, venue.order_status(http, &order)).await {
                    Ok(Ok(next)) => {
                        order = next;
                        let _ = updates.send(order.clone()).await;
                    }
                    Ok(Err(_)) => {}
                    Err(_) => break,
                }
                if done(order.status) {
                    break;
                }
                tokio::time::sleep_until((Instant::now() + POLL_EVERY).min(deadline)).await;
            }
            if !done(order.status) {
                request_log::reason(venue.name, "fill window expired");
                order = until_closed(http, venue, order).await;
                let _ = updates.send(order).await;
            }
        }
        Err(err) => {
            request_log::reason(venue.name, format!("venue reject: {err}"));
            order.status = failed_create_status(&err, charge);
            let _ = updates.send(order).await;
        }
    }
}

fn failed_create_status(err: &ExchangeError, charge: bool) -> OrderStatus {
    if charge || matches!(err, ExchangeError::Http(_) | ExchangeError::Decimal(_)) {
        OrderStatus::Uncertain
    } else {
        OrderStatus::Cancelled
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
    if let Err(err) = &result {
        request_log::reason(venue.name, format!("venue reject: {err}"));
    }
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
                request_log::reason(buy_at.name, "fill window expired");
                *buy = until_closed(http, buy_at, buy.clone()).await;
            }
            if !done(sell.status) {
                request_log::reason(sell_at.name, "fill window expired");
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
        if let Ok(next) = venue.cancel_order(http, &order).await { order = next; }
        if !done(order.status) {
            if let Ok(next) = venue.order_status(http, &order).await { order = next; }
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
        let wire_price = to_wire_price(self.name, market, price);
        match self.name {
            ExchangeName::Nobitex => {
                let body = json!({
                    "type": side_word(side),
                    "execution": "limit",
                    "srcCurrency": market.base.symbol.to_lowercase(),
                    "dstCurrency": nobitex_dst(&market.quote.symbol),
                    "amount": quantity.normalize().to_string(),
                    "price": wire_price.normalize().to_string(),
                    "clientOrderId": order.client_id,
                });
                let payload = self.nobitex_post(client, Call::Order, "market/orders/add", &body).await?.payload;
                if payload.get("status").and_then(Value::as_str) != Some("ok") {
                    let detail = api_message(&payload);
                    request_log::http_error(self.name, Call::Order, 200, &detail);
                    return Err(ExchangeError::Api(detail));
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
                    "price": wire_price.normalize().to_string(),
                    "quantity": quantity.normalize().to_string(),
                    "client_id": order.client_id,
                });
                let payload = self.wallex_send(client, Call::Order, reqwest::Method::POST, "v1/account/orders", Some(body)).await?.payload;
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
                    "price": wire_price.normalize().to_string(),
                    "base_amount": quantity.normalize().to_string(),
                    "identifier": order.client_id,
                });
                let access = self.bitpin_access(client).await?;
                let payload = bitpin_send(client, Call::Order, &self.base_url, &access, reqwest::Method::POST, "api/v1/odr/orders/", Some(body)).await?.payload;
                apply_fill(&mut order, &payload, "dealed_base_amount", bitpin_closed(&payload));
                order.exchange_order_id = text_field(&payload, "id");
            }
            ExchangeName::Ramzinex => {
                let pair_id = ramzinex::pair_id(client, &self.public_url, market).await?;
                let body = json!({
                    "pair_id": pair_id,
                    "amount": json_number(quantity)?,
                    "price": json_number(wire_price)?,
                    "type": side_word(side),
                });
                let token = self.ramzinex_access(client).await?;
                let payload = ramzinex_send(
                    client,
                    Call::Order,
                    &self.base_url,
                    &self.auth.ramzinex_api_key,
                    &token,
                    reqwest::Method::POST,
                    "users/me/orders/limit",
                    Some(body),
                )
                .await?
                .payload;
                ramzinex_ok(self.name, Call::Order, &payload)?;
                order.exchange_order_id = payload
                    .pointer("/data/order_id")
                    .map(text_value)
                    .unwrap_or_default();
            }
            ExchangeName::AbanTether => return self.aban_place(client, order).await,
            ExchangeName::Tabdeal => {
                let payload = self
                    .tabdeal_send(
                        client,
                        Call::Order,
                        reqwest::Method::POST,
                        "api/v1/order",
                        vec![
                            ("symbol".into(), market_param(self.name, market)),
                            ("side".into(), side_word(side).to_uppercase()),
                            ("type".into(), "LIMIT".into()),
                            ("quantity".into(), quantity.normalize().to_string()),
                            ("price".into(), wire_price.normalize().to_string()),
                            ("newClientOrderId".into(), order.client_id.clone()),
                        ],
                    )
                    .await?;
                apply_fill(&mut order, &payload, "executedQty", tabdeal_closed(&payload));
                order.exchange_order_id = text_field(&payload, "orderId");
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
                let reply = self.nobitex_post(client, Call::Status, "market/orders/status", &body).await?;
                if reply.payload.get("status").and_then(Value::as_str) != Some("ok") {
                    let detail = api_message(&reply.payload);
                    request_log::http_error(self.name, Call::Status, reply.status, &detail);
                    return Err(ExchangeError::Api(detail));
                }
                let row = reply.payload.get("order").cloned().unwrap_or(reply.payload.clone());
                apply_fill(&mut order, &row, "matchedAmount", nobitex_closed(&row));
            }
            ExchangeName::Wallex => {
                let path = format!("v1/account/orders/{}", order.exchange_order_id);
                let reply = self.wallex_send(client, Call::Status, reqwest::Method::GET, &path, None).await?;
                let row = reply.payload.get("result").cloned().unwrap_or(reply.payload.clone());
                apply_fill(&mut order, &row, "executedQty", wallex_closed(&row));
            }
            ExchangeName::Bitpin => {
                let access = self.bitpin_access(client).await?;
                let path = format!("api/v1/odr/orders/{}/", order.exchange_order_id);
                let reply = bitpin_send(client, Call::Status, &self.base_url, &access, reqwest::Method::GET, &path, None).await?;
                apply_fill(&mut order, &reply.payload, "dealed_base_amount", bitpin_closed(&reply.payload));
            }
            ExchangeName::Ramzinex => {
                let token = self.ramzinex_access(client).await?;
                let path = format!("users/me/orders2/{}", order.exchange_order_id);
                let reply = ramzinex_send(
                    client,
                    Call::Status,
                    &self.base_url,
                    &self.auth.ramzinex_api_key,
                    &token,
                    reqwest::Method::GET,
                    &path,
                    None,
                )
                .await?;
                ramzinex_ok(self.name, Call::Status, &reply.payload)?;
                let row = reply.payload.get("data").cloned().unwrap_or(reply.payload);
                apply_fill(&mut order, &row, "filled_nr", ramzinex_closed(&row));
            }
            ExchangeName::AbanTether => return self.aban_status(client, order).await,
            ExchangeName::Tabdeal => {
                let payload = self
                    .tabdeal_send(
                        client,
                        Call::Status,
                        reqwest::Method::GET,
                        "r/api/v1/order",
                        tabdeal_order_params(&order),
                    )
                    .await?;
                apply_fill(&mut order, &payload, "executedQty", tabdeal_closed(&payload));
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
                let payload = self.nobitex_post(client, Call::Cancel, "market/orders/update-status", &body).await?.payload;
                if payload.get("status").and_then(Value::as_str) == Some("failed") {
                    return self.order_status(client, &order).await;
                }
                let row = payload.get("order").cloned().unwrap_or(payload);
                apply_fill(&mut order, &row, "matchedAmount", true);
            }
            ExchangeName::Wallex => {
                let path = format!("v1/account/orders/{}", order.exchange_order_id);
                match self.wallex_send(client, Call::Cancel, reqwest::Method::DELETE, &path, None).await {
                    Ok(reply) => {
                        let row = reply.payload.get("result").cloned().unwrap_or(reply.payload);
                        apply_fill(&mut order, &row, "executedQty", true);
                    }
                    Err(_) => return self.order_status(client, &order).await,
                }
            }
            ExchangeName::Bitpin => {
                let access = self.bitpin_access(client).await?;
                let path = format!("api/v1/odr/orders/{}/", order.exchange_order_id);
                let sent = bitpin_send(client, Call::Cancel, &self.base_url, &access, reqwest::Method::DELETE, &path, None).await;
                if sent.is_err() {
                    return self.order_status(client, &order).await;
                }
                return self.order_status(client, &order).await;
            }
            ExchangeName::Ramzinex => {
                let token = self.ramzinex_access(client).await?;
                let path = format!("users/me/orders/{}/cancel", order.exchange_order_id);
                let sent = ramzinex_send(
                    client,
                    Call::Cancel,
                    &self.base_url,
                    &self.auth.ramzinex_api_key,
                    &token,
                    reqwest::Method::POST,
                    &path,
                    None,
                )
                .await;
                if sent.is_err() {
                    return self.order_status(client, &order).await;
                }
                return self.order_status(client, &order).await;
            }
            ExchangeName::AbanTether => return self.aban_cancel(client, order).await,
            ExchangeName::Tabdeal => {
                let sent = self
                    .tabdeal_send(
                        client,
                        Call::Cancel,
                        reqwest::Method::DELETE,
                        "api/v1/order",
                        tabdeal_order_params(&order),
                    )
                    .await;
                if sent.is_err() {
                    return self.order_status(client, &order).await;
                }
                return self.order_status(client, &order).await;
            }
        }
        Ok(order)
    }
}

struct Reply {
    payload: Value,
    status: u16,
    started: std::time::Instant,
}

impl ExchangeClient {
    async fn nobitex_post(
        &self,
        client: &reqwest::Client,
        call: Call,
        path: &str,
        body: &Value,
    ) -> Result<Reply, ExchangeError> {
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
        let request = client
            .post(join_url(&self.base_url, path))
            .header("Content-Type", "application/json")
            .header("Nobitex-Key", &self.auth.nobitex_api_key)
            .header("Nobitex-Signature", signature)
            .header("Nobitex-Timestamp", &timestamp)
            .body(text);
        read_reply(self.name, call, request).await
    }

    async fn wallex_send(
        &self,
        client: &reqwest::Client,
        call: Call,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<Reply, ExchangeError> {
        if self.auth.wallex_api_key.is_empty() {
            return Err(ExchangeError::Api("missing WALLEX_API_KEY".into()));
        }
        let mut request = client
            .request(method, join_url(&self.base_url, path))
            .header("X-API-Key", &self.auth.wallex_api_key);
        if let Some(body) = body {
            request = request.json(&body);
        }
        let reply = read_reply(self.name, call, request).await?;
        if reply.payload.get("success") == Some(&Value::Bool(false)) {
            let detail = api_message(&reply.payload);
            request_log::http_error(self.name, call, reply.status, &detail);
            return Err(ExchangeError::Api(detail));
        }
        Ok(reply)
    }
}

async fn ramzinex_send(
    client: &reqwest::Client,
    call: Call,
    base: &str,
    api_key: &str,
    token: &str,
    method: reqwest::Method,
    path: &str,
    body: Option<Value>,
) -> Result<Reply, ExchangeError> {
    let mut request = client
        .request(method, join_url(base, path))
        .header("Authorization2", format!("Bearer {token}"))
        .header("x-api-key", api_key);
    if let Some(body) = body {
        request = request.json(&body);
    }
    read_reply(ExchangeName::Ramzinex, call, request).await
}

fn ramzinex_ok(venue: ExchangeName, call: Call, payload: &Value) -> Result<(), ExchangeError> {
    if payload.get("status").and_then(Value::as_i64) == Some(0) {
        return Ok(());
    }
    let detail = api_message(payload);
    request_log::http_error(venue, call, 200, &detail);
    Err(ExchangeError::Api(detail))
}

fn json_number(value: Decimal) -> Result<Value, ExchangeError> {
    let text = value.normalize().to_string();
    let number = serde_json::Number::from_str(&text)
        .map_err(|err| ExchangeError::Api(format!("ramzinex number: {err}")))?;
    Ok(Value::Number(number))
}

fn text_value(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        _ => String::new(),
    }
}

async fn bitpin_send(
    client: &reqwest::Client,
    call: Call,
    base: &str,
    access: &str,
    method: reqwest::Method,
    path: &str,
    body: Option<Value>,
) -> Result<Reply, ExchangeError> {
    let mut request = client
        .request(method, join_url(base, path))
        .header("Authorization", format!("Bearer {access}"));
    if let Some(body) = body {
        request = request.json(&body);
    }
    read_reply(ExchangeName::Bitpin, call, request).await
}

async fn read_reply(
    venue: ExchangeName,
    call: Call,
    request: reqwest::RequestBuilder,
) -> Result<Reply, ExchangeError> {
    let fetched = if matches!(call, Call::Status) {
        request_log::send_status(venue, request).await?
    } else {
        request_log::send(venue, call, request).await?
    };
    if fetched.status == 204 || fetched.body.trim().is_empty() {
        return Ok(Reply {
            payload: Value::Null,
            status: fetched.status,
            started: fetched.started,
        });
    }
    Ok(Reply {
        payload: request_log::decode_json(venue, call, &fetched)?,
        status: fetched.status,
        started: fetched.started,
    })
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
    let Some(filled) = row.get(filled_key).and_then(parse_decimal)
        .filter(|&filled| filled >= order.filled && filled >= Decimal::ZERO) else {
        return;
    };
    order.filled = filled;
    order.status = settle(filled, order.quantity, closed);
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

fn ramzinex_closed(row: &Value) -> bool {
    matches!(
        row.get("status_id").and_then(Value::as_i64),
        Some(2 | 3 | 4)
    )
}

fn tabdeal_closed(row: &Value) -> bool {
    matches!(
        row.get("status").and_then(Value::as_str),
        Some("FILLED" | "CANCELED" | "REJECTED")
    )
}

fn tabdeal_order_params(order: &Order) -> Vec<(String, String)> {
    let mut params = vec![("symbol".into(), market_param(order.exchange, &order.market))];
    if order.exchange_order_id.parse::<u64>().ok().filter(|id| *id > 0).is_some() {
        params.push(("orderId".into(), order.exchange_order_id.clone()));
    } else {
        params.push(("origClientOrderId".into(), order.client_id.clone()));
    }
    params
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

pub(super) fn side_word(side: OrderSide) -> &'static str {
    match side {
        OrderSide::Buy => "buy",
        OrderSide::Sell => "sell",
    }
}

fn api_message(payload: &Value) -> String {
    request_log::detail_from_value(payload).unwrap_or_else(|| payload.to_string())
}

fn text_field(row: &Value, key: &str) -> String {
    match row.get(key) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        _ => String::new(),
    }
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
    let fetched = request_log::send(
        ExchangeName::Wallex,
        Call::Markets,
        client.get(join_url(base, "v1/markets")),
    )
    .await?;
    let payload: Value = request_log::decode_json(ExchangeName::Wallex, Call::Markets, &fetched)?;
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
    let fetched = request_log::send(
        ExchangeName::Bitpin,
        Call::Markets,
        client.get(join_url(base, "api/v1/mkt/markets/")),
    )
    .await?;
    let payload: Value = request_log::decode_json(ExchangeName::Bitpin, Call::Markets, &fetched)?;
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

async fn tabdeal_steps(client: &reqwest::Client, base: &str) -> Result<HashMap<String, Step>, ExchangeError> {
    let fetched = request_log::send(
        ExchangeName::Tabdeal,
        Call::Markets,
        client.get(join_url(base, "r/api/v1/exchangeInfo")),
    )
    .await?;
    let payload: Value = request_log::decode_json(ExchangeName::Tabdeal, Call::Markets, &fetched)?;
    let Some(rows) = payload.as_array() else {
        return Ok(HashMap::new());
    };
    let mut steps = HashMap::new();
    for row in rows {
        let quote = row.get("quoteAsset").and_then(Value::as_str).unwrap_or("");
        if !quote.eq_ignore_ascii_case("USDT") && !quote.eq_ignore_ascii_case("IRT") {
            continue;
        }
        let Some(symbol) = row.get("symbol").and_then(Value::as_str) else {
            continue;
        };
        let lot = filter(row, "LOT_SIZE");
        let price = filter(row, "PRICE_FILTER");
        let notional = filter(row, "MIN_NOTIONAL");
        let step_size = lot.and_then(|item| item.get("stepSize")).and_then(parse_decimal);
        steps.insert(
            symbol.to_string(),
            Step {
                decimals: step_size.map(decimal_places).unwrap_or(8).min(12),
                tick: price
                    .and_then(|item| item.get("tickSize"))
                    .and_then(parse_decimal)
                    .map(decimal_places),
                quote_dp: None,
                min_qty: lot
                    .and_then(|item| item.get("minQty"))
                    .and_then(parse_decimal)
                    .unwrap_or(Decimal::ZERO),
                min_notional: notional
                    .and_then(|item| item.get("minNotional"))
                    .and_then(parse_decimal)
                    .unwrap_or(Decimal::ZERO),
            },
        );
    }
    Ok(steps)
}

fn filter<'a>(row: &'a Value, kind: &str) -> Option<&'a Value> {
    row.get("filters")?
        .as_array()?
        .iter()
        .find(|item| item.get("filterType").and_then(Value::as_str) == Some(kind))
}

fn decimal_places(value: Decimal) -> u32 {
    value.normalize().scale()
}

#[cfg(test)]
mod fill_tests {
    use super::*;
    use crate::engine::domain::models::Coin;
    #[test]
    fn missing_or_regressing_cancel_fill_cannot_erase_confirmed_partial() {
        let market = Market { base: Coin { symbol: "BTC".into() }, quote: Coin { symbol: "USDT".into() } };
        let mut order = open_order(Uuid::nil(), ExchangeName::Wallex, &market, OrderSide::Sell, 10.into(), 100.into());
        apply_fill(&mut order, &json!({"filled":"3"}), "filled", false);
        apply_fill(&mut order, &json!({}), "filled", true);
        assert_eq!(order.filled, Decimal::from(3));
        assert_eq!(order.status, OrderStatus::Open);
        apply_fill(&mut order, &json!({"filled":"2"}), "filled", true);
        assert_eq!(order.filled, Decimal::from(3));
        assert_eq!(order.status, OrderStatus::Open);
        apply_fill(&mut order, &json!({"filled":"4"}), "filled", true);
        assert_eq!(order.filled, Decimal::from(4));
        assert_eq!(order.status, OrderStatus::Partial);
    }
}
