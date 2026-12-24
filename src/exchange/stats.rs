use std::collections::HashMap;
use std::str::FromStr;

use rust_decimal::Decimal;
use serde_json::Value;

use crate::engine::domain::models::ExchangeName;

use super::clients::ExchangeClient;
use super::error::ExchangeError;
use super::helper::{join_url, stats_path};
use super::request_log::{self, Call};

impl ExchangeClient {
    pub async fn get_usdt_prices(
        &self,
        client: &reqwest::Client,
    ) -> Result<HashMap<String, Decimal>, ExchangeError> {
        if self.name == ExchangeName::Ramzinex {
            return super::ramzinex::usdt_prices(client, &self.public_url).await;
        }
        if self.name == ExchangeName::Tabdeal {
            return tabdeal_prices(client, &self.base_url).await;
        }
        let fetched = request_log::send(
            self.name,
            Call::Stats,
            client.get(join_url(&self.base_url, stats_path(self.name))),
        )
        .await?;
        let payload: Value = request_log::decode_json(self.name, Call::Stats, &fetched)?;
        match self.name {
            ExchangeName::Nobitex => nobitex_prices(&payload, self.name, fetched.status),
            ExchangeName::Wallex => wallex_prices(&payload, self.name, fetched.status),
            ExchangeName::Bitpin => Ok(bitpin_prices(&payload)),
            ExchangeName::Ramzinex => unreachable!("ramzinex stats use the public catalog"),
            ExchangeName::Tabdeal => unreachable!("tabdeal stats use last trades"),
        }
    }
}

/// Cryptonite's watched bases. Tabdeal has no ticker; last trade prices these.
const TABDEAL_PRICE_BASES: &[&str] = &[
    "BTC", "ETH", "DOGE", "TRX", "ADA", "LTC", "XRP", "USOON", "SLVON", "COPXON",
];

async fn tabdeal_prices(
    client: &reqwest::Client,
    base: &str,
) -> Result<HashMap<String, Decimal>, ExchangeError> {
    let fetched = request_log::send(
        ExchangeName::Tabdeal,
        Call::Stats,
        client.get(join_url(base, super::helper::stats_path(ExchangeName::Tabdeal))),
    )
    .await?;
    let payload: Value = request_log::decode_json(ExchangeName::Tabdeal, Call::Stats, &fetched)?;
    let Some(rows) = payload.as_array() else {
        return Ok(HashMap::new());
    };
    let mut listed = HashMap::new();
    for row in rows {
        let quote = row.get("quoteAsset").and_then(Value::as_str).unwrap_or("");
        if !quote.eq_ignore_ascii_case("USDT") {
            continue;
        }
        let Some(asset) = row.get("baseAsset").and_then(Value::as_str) else {
            continue;
        };
        let Some(symbol) = row.get("symbol").and_then(Value::as_str) else {
            continue;
        };
        listed.insert(asset.to_uppercase(), symbol.to_string());
    }
    let mut prices = HashMap::new();
    prices.insert("USDT".into(), Decimal::ONE);
    for asset in TABDEAL_PRICE_BASES {
        let Some(symbol) = listed.get(*asset) else {
            continue;
        };
        let path = format!("r/api/v1/trades?symbol={symbol}&limit=1");
        let fetched = request_log::send(
            ExchangeName::Tabdeal,
            Call::Stats,
            client.get(join_url(base, &path)),
        )
        .await?;
        let trades: Value = request_log::decode_json(ExchangeName::Tabdeal, Call::Stats, &fetched)?;
        if let Some(price) = trades
            .as_array()
            .and_then(|rows| rows.first())
            .and_then(|row| row.get("price"))
            .and_then(parse_decimal)
        {
            prices.insert((*asset).to_string(), price);
        }
    }
    Ok(prices)
}

fn nobitex_prices(
    payload: &Value,
    venue: ExchangeName,
    status: u16,
) -> Result<HashMap<String, Decimal>, ExchangeError> {
    if payload.get("status").and_then(Value::as_str) != Some("ok") {
        let detail = request_log::detail_from_value(payload).unwrap_or_else(|| "stats status is not ok".into());
        request_log::http_error(venue, Call::Stats, status, &detail);
        return Err(ExchangeError::Api(detail));
    }
    let Some(stats) = payload.get("stats").and_then(Value::as_object) else {
        return Ok(HashMap::new());
    };
    let mut prices = HashMap::new();
    for (pair, row) in stats {
        let Some((base, quote)) = pair.split_once('-') else {
            continue;
        };
        if !quote.eq_ignore_ascii_case("usdt") {
            continue;
        }
        if let Some(price) = row.get("latest").and_then(parse_decimal) {
            prices.insert(base.to_uppercase(), price);
        }
    }
    Ok(prices)
}

fn wallex_prices(
    payload: &Value,
    venue: ExchangeName,
    status: u16,
) -> Result<HashMap<String, Decimal>, ExchangeError> {
    if payload.get("success").and_then(Value::as_bool) != Some(true) {
        let detail = request_log::detail_from_value(payload).unwrap_or_else(|| "markets request failed".into());
        request_log::http_error(venue, Call::Stats, status, &detail);
        return Err(ExchangeError::Api(detail));
    }
    let Some(symbols) = payload.pointer("/result/symbols").and_then(Value::as_object) else {
        return Ok(HashMap::new());
    };
    let mut prices = HashMap::new();
    for row in symbols.values() {
        let quote = row.get("quoteAsset").and_then(Value::as_str).unwrap_or("");
        if !quote.eq_ignore_ascii_case("USDT") {
            continue;
        }
        let Some(base) = row.get("baseAsset").and_then(Value::as_str) else {
            continue;
        };
        if let Some(price) = row.pointer("/stats/lastPrice").and_then(parse_decimal) {
            prices.insert(base.to_uppercase(), price);
        }
    }
    Ok(prices)
}

fn bitpin_prices(payload: &Value) -> HashMap<String, Decimal> {
    let Some(rows) = payload.as_array() else {
        return HashMap::new();
    };
    let mut prices = HashMap::new();
    for row in rows {
        let Some(symbol) = row.get("symbol").and_then(Value::as_str) else {
            continue;
        };
        let Some((base, quote)) = symbol.split_once('_') else {
            continue;
        };
        if !quote.eq_ignore_ascii_case("USDT") {
            continue;
        }
        if let Some(price) = row.get("price").and_then(parse_decimal) {
            prices.insert(base.to_uppercase(), price);
        }
    }
    prices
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
