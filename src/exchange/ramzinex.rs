//! Ramzinex public catalog: USDT pair ids, steps, last prices, and currency symbols.

use std::collections::HashMap;
use std::str::FromStr;
use std::sync::Mutex;

use rust_decimal::Decimal;
use serde_json::Value;

use crate::engine::domain::models::{ExchangeName, Market, OrderBook, OrderBookItem};
use crate::engine::execute::Step;

use super::error::ExchangeError;
use super::helper::{join_url, ramzinex_currencies_path, ramzinex_orderbook_path};
use super::request_log::{self, Call};

static CATALOG: Mutex<Option<Catalog>> = Mutex::new(None);

#[derive(Clone)]
struct Catalog {
    pairs: HashMap<String, PairMeta>,
    currencies: HashMap<u64, String>,
}

#[derive(Clone, Copy)]
struct PairMeta {
    pair_id: u64,
    last: Option<Decimal>,
    step: Step,
}

pub async fn pair_id(
    client: &reqwest::Client,
    public_url: &str,
    market: &Market,
) -> Result<u64, ExchangeError> {
    if !market.quote.symbol.eq_ignore_ascii_case("USDT") {
        return Err(ExchangeError::Api(format!(
            "ramzinex has no USDT pair for {}",
            market.base.symbol
        )));
    }
    let catalog = catalog(client, public_url).await?;
    catalog
        .pairs
        .get(&market.base.symbol.to_uppercase())
        .map(|pair| pair.pair_id)
        .ok_or_else(|| {
            ExchangeError::Api(format!(
                "ramzinex has no USDT pair for {}",
                market.base.symbol
            ))
        })
}

pub async fn steps(
    client: &reqwest::Client,
    public_url: &str,
) -> Result<HashMap<String, Step>, ExchangeError> {
    let catalog = catalog(client, public_url).await?;
    Ok(catalog
        .pairs
        .into_iter()
        .map(|(base, pair)| (base, pair.step))
        .collect())
}

pub async fn usdt_prices(
    client: &reqwest::Client,
    public_url: &str,
) -> Result<HashMap<String, Decimal>, ExchangeError> {
    let catalog = catalog(client, public_url).await?;
    Ok(catalog
        .pairs
        .into_iter()
        .filter_map(|(base, pair)| pair.last.map(|price| (base, price)))
        .collect())
}

pub async fn currency_symbol(
    client: &reqwest::Client,
    public_url: &str,
    currency_id: u64,
) -> Result<Option<String>, ExchangeError> {
    let catalog = catalog(client, public_url).await?;
    Ok(catalog.currencies.get(&currency_id).cloned())
}

pub async fn order_book(
    client: &reqwest::Client,
    public_url: &str,
    market: &Market,
) -> Result<OrderBook, ExchangeError> {
    let pair_id = pair_id(client, public_url, market).await?;
    let fetched = request_log::send(
        ExchangeName::Ramzinex,
        Call::OrderBook,
        client.get(join_url(public_url, &ramzinex_orderbook_path(pair_id))),
    )
    .await?;
    let payload: Value = request_log::decode_json(ExchangeName::Ramzinex, Call::OrderBook, &fetched)?;
    if payload.get("status").and_then(Value::as_i64) != Some(0) {
        let detail = request_log::detail_from_value(&payload)
            .unwrap_or_else(|| request_log::detail_from_body(fetched.status, &fetched.body));
        request_log::http_error(ExchangeName::Ramzinex, Call::OrderBook, fetched.status, &detail);
        return Err(ExchangeError::Api(detail));
    }
    let data = payload.get("data").cloned().unwrap_or(Value::Null);
    Ok(OrderBook {
        market: market.clone(),
        bids: parse_levels(data.get("buys"))?,
        asks: parse_levels(data.get("sells"))?,
    })
}

async fn catalog(client: &reqwest::Client, public_url: &str) -> Result<Catalog, ExchangeError> {
    if let Some(cached) = CATALOG.lock().expect("ramzinex catalog").clone() {
        return Ok(cached);
    }
    let loaded = load_catalog(client, public_url).await?;
    *CATALOG.lock().expect("ramzinex catalog") = Some(loaded.clone());
    Ok(loaded)
}

async fn load_catalog(client: &reqwest::Client, public_url: &str) -> Result<Catalog, ExchangeError> {
    let pairs_fetched = request_log::send(
        ExchangeName::Ramzinex,
        Call::Markets,
        client.get(join_url(public_url, "pairs")),
    )
    .await?;
    let pairs_payload: Value =
        request_log::decode_json(ExchangeName::Ramzinex, Call::Markets, &pairs_fetched)?;
    if pairs_payload.get("status").and_then(Value::as_i64) != Some(0) {
        let detail = request_log::detail_from_value(&pairs_payload)
            .unwrap_or_else(|| "ramzinex pairs request failed".into());
        request_log::http_error(
            ExchangeName::Ramzinex,
            Call::Markets,
            pairs_fetched.status,
            &detail,
        );
        return Err(ExchangeError::Api(detail));
    }
    let Some(rows) = pairs_payload.get("data").and_then(Value::as_array) else {
        return Err(ExchangeError::Api("ramzinex pairs payload is empty".into()));
    };

    let mut pairs = HashMap::new();
    for row in rows {
        if row.get("is_delist").and_then(Value::as_i64).unwrap_or(0) != 0 {
            continue;
        }
        if row
            .get("is_temporarily_suspended")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            != 0
        {
            continue;
        }
        let quote = symbol_en(row.get("quote_currency_symbol"));
        if !quote.eq_ignore_ascii_case("usdt") {
            continue;
        }
        let base = symbol_en(row.get("base_currency_symbol")).to_uppercase();
        let Some(pair_id) = row.get("pair_id").and_then(Value::as_u64) else {
            continue;
        };
        if base.is_empty() {
            continue;
        }
        pairs.insert(
            base,
            PairMeta {
                pair_id,
                last: row
                    .pointer("/financial/last24h/close")
                    .and_then(parse_decimal)
                    .or_else(|| row.get("sell").and_then(parse_decimal)),
                step: Step {
                    decimals: u32_field(row, "base_precision").unwrap_or(8).min(12),
                    tick: u32_field(row, "price_precision"),
                    quote_dp: u32_field(row, "quote_precision"),
                    min_qty: Decimal::ZERO,
                    min_notional: Decimal::ZERO,
                },
            },
        );
    }

    let currencies_fetched = request_log::send(
        ExchangeName::Ramzinex,
        Call::Markets,
        client.get(join_url(public_url, ramzinex_currencies_path())),
    )
    .await?;
    let currencies_payload: Value =
        request_log::decode_json(ExchangeName::Ramzinex, Call::Markets, &currencies_fetched)?;
    let mut currencies = HashMap::new();
    if let Some(rows) = currencies_payload.get("data").and_then(Value::as_array) {
        for row in rows {
            let Some(id) = row.get("id").and_then(Value::as_u64) else {
                continue;
            };
            let symbol = row
                .get("symbol")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_uppercase();
            if !symbol.is_empty() {
                currencies.insert(id, symbol);
            }
        }
    }

    Ok(Catalog { pairs, currencies })
}

fn parse_levels(rows: Option<&Value>) -> Result<Vec<OrderBookItem>, ExchangeError> {
    let Some(rows) = rows.and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    let mut levels = Vec::new();
    for row in rows {
        let Some(cols) = row.as_array() else {
            continue;
        };
        let (Some(price), Some(quantity)) = (cols.first().and_then(parse_decimal), cols.get(1).and_then(parse_decimal))
        else {
            continue;
        };
        levels.push(OrderBookItem { price, quantity });
    }
    Ok(levels)
}

fn symbol_en(value: Option<&Value>) -> String {
    value
        .and_then(|value| value.get("en"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn u32_field(row: &Value, key: &str) -> Option<u32> {
    row.get(key)
        .and_then(Value::as_u64)
        .map(|value| value.min(18) as u32)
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
