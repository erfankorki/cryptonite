use std::collections::HashMap;
use std::str::FromStr;

use rust_decimal::Decimal;
use serde_json::Value;

use crate::engine::domain::models::ExchangeName;

use super::clients::ExchangeClient;
use super::error::ExchangeError;
use super::helper::{irt_quoted, irt_usdt, join_url, stats_path};
use super::request_log::{self, Call};

/// Last prices for one venue, keyed by base asset, in USDT and in toman.
#[derive(Clone, Debug, Default)]
pub struct QuotePrices {
    pub usdt: HashMap<String, Decimal>,
    pub irt: HashMap<String, Decimal>,
}

impl ExchangeClient {
    pub async fn get_quote_prices(
        &self,
        client: &reqwest::Client,
    ) -> Result<QuotePrices, ExchangeError> {
        if self.name == ExchangeName::Ramzinex {
            let (usdt, irt) = super::ramzinex::quote_prices(client, &self.public_url).await?;
            return Ok(finish_quotes(usdt, irt));
        }
        if self.name == ExchangeName::Tabdeal {
            return tabdeal_prices(client, &self.base_url).await;
        }
        if self.name == ExchangeName::Nobitex {
            return nobitex_quote_prices(client, &self.base_url).await;
        }
        let fetched = request_log::send(
            self.name,
            Call::Stats,
            client.get(join_url(&self.base_url, stats_path(self.name))),
        )
        .await?;
        let payload: Value = request_log::decode_json(self.name, Call::Stats, &fetched)?;
        match self.name {
            ExchangeName::Wallex => wallex_prices(&payload, self.name, fetched.status),
            ExchangeName::Bitpin => Ok(bitpin_prices(&payload)),
            ExchangeName::AbanTether => super::abantether::prices(&payload),
            ExchangeName::Nobitex | ExchangeName::Ramzinex | ExchangeName::Tabdeal => {
                unreachable!("nobitex, ramzinex, and tabdeal stats use their own fetch")
            }
        }
    }
}

pub(super) fn finish_quotes(
    mut usdt: HashMap<String, Decimal>,
    mut irt: HashMap<String, Decimal>,
) -> QuotePrices {
    if let Some(&usdt_toman) = irt.get("USDT") {
        if let Some(price) = irt_usdt(usdt_toman) {
            usdt.insert("IRT".into(), price);
        }
        if usdt_toman > Decimal::ZERO {
            for (base, toman) in &irt {
                if base != "USDT" && !usdt.contains_key(base) {
                    usdt.insert(base.clone(), toman / usdt_toman);
                }
            }
            for (base, price) in &usdt {
                if base != "IRT" && base != "USDT" && !irt.contains_key(base) {
                    irt.insert(base.clone(), price * usdt_toman);
                }
            }
        }
    }
    irt.remove("IRT");
    usdt.remove("USDT");
    QuotePrices { usdt, irt }
}

async fn nobitex_quote_prices(
    client: &reqwest::Client,
    base: &str,
) -> Result<QuotePrices, ExchangeError> {
    let fetched = request_log::send(
        ExchangeName::Nobitex,
        Call::Stats,
        client.get(join_url(base, "market/stats")),
    )
    .await?;
    let payload: Value = request_log::decode_json(ExchangeName::Nobitex, Call::Stats, &fetched)?;
    if payload.get("status").and_then(Value::as_str) != Some("ok") {
        let detail =
            request_log::detail_from_value(&payload).unwrap_or_else(|| "stats status is not ok".into());
        request_log::http_error(ExchangeName::Nobitex, Call::Stats, fetched.status, &detail);
        return Err(ExchangeError::Api(detail));
    }
    let Some(stats) = payload.get("stats").and_then(Value::as_object) else {
        return Ok(QuotePrices::default());
    };
    let mut usdt = HashMap::new();
    let mut irt = HashMap::new();
    for (pair, row) in stats {
        let Some((base, quote)) = pair.split_once('-') else {
            continue;
        };
        let Some(price) = row.get("latest").and_then(parse_decimal) else {
            continue;
        };
        if quote.eq_ignore_ascii_case("usdt") {
            usdt.insert(base.to_uppercase(), price);
        } else if irt_quoted(quote) {
            irt.insert(base.to_uppercase(), price / Decimal::from(10));
        }
    }
    Ok(finish_quotes(usdt, irt))
}

/// Cryptonite's watched bases. Tabdeal has no ticker; last trade prices these.
const TABDEAL_PRICE_BASES: &[&str] = &[
    "BTC", "ETH", "DOGE", "TRX", "ADA", "LTC", "XRP", "USOON", "SLVON", "COPXON",
];

async fn tabdeal_prices(
    client: &reqwest::Client,
    base: &str,
) -> Result<QuotePrices, ExchangeError> {
    let fetched = request_log::send(
        ExchangeName::Tabdeal,
        Call::Stats,
        client.get(join_url(base, stats_path(ExchangeName::Tabdeal))),
    )
    .await?;
    let payload: Value = request_log::decode_json(ExchangeName::Tabdeal, Call::Stats, &fetched)?;
    let Some(rows) = payload.as_array() else {
        return Ok(QuotePrices::default());
    };
    let mut usdt_listed = HashMap::new();
    let mut irt_listed = HashMap::new();
    for row in rows {
        let quote = row.get("quoteAsset").and_then(Value::as_str).unwrap_or("");
        let Some(asset) = row.get("baseAsset").and_then(Value::as_str) else {
            continue;
        };
        let Some(symbol) = row.get("symbol").and_then(Value::as_str) else {
            continue;
        };
        if quote.eq_ignore_ascii_case("USDT") {
            usdt_listed.insert(asset.to_uppercase(), symbol.to_string());
        } else if irt_quoted(quote) {
            irt_listed.insert(asset.to_uppercase(), symbol.to_string());
        }
    }
    let mut usdt = HashMap::new();
    let mut irt = HashMap::new();
    for asset in TABDEAL_PRICE_BASES.iter().copied().chain(["USDT"]) {
        if let Some(symbol) = usdt_listed.get(asset) {
            if let Some(price) = tabdeal_last(client, base, symbol).await? {
                usdt.insert(asset.to_string(), price);
            }
        }
        if let Some(symbol) = irt_listed.get(asset) {
            if let Some(price) = tabdeal_last(client, base, symbol).await? {
                irt.insert(asset.to_string(), price);
            }
        }
    }
    Ok(finish_quotes(usdt, irt))
}

async fn tabdeal_last(
    client: &reqwest::Client,
    base: &str,
    symbol: &str,
) -> Result<Option<Decimal>, ExchangeError> {
    let path = format!("r/api/v1/trades?symbol={symbol}&limit=1");
    let fetched = request_log::send(
        ExchangeName::Tabdeal,
        Call::Stats,
        client.get(join_url(base, &path)),
    )
    .await?;
    let trades: Value = request_log::decode_json(ExchangeName::Tabdeal, Call::Stats, &fetched)?;
    Ok(trades
        .as_array()
        .and_then(|rows| rows.first())
        .and_then(|row| row.get("price"))
        .and_then(parse_decimal))
}

fn wallex_prices(
    payload: &Value,
    venue: ExchangeName,
    status: u16,
) -> Result<QuotePrices, ExchangeError> {
    if payload.get("success").and_then(Value::as_bool) != Some(true) {
        let detail =
            request_log::detail_from_value(payload).unwrap_or_else(|| "markets request failed".into());
        request_log::http_error(venue, Call::Stats, status, &detail);
        return Err(ExchangeError::Api(detail));
    }
    let Some(symbols) = payload.pointer("/result/symbols").and_then(Value::as_object) else {
        return Ok(QuotePrices::default());
    };
    let mut usdt = HashMap::new();
    let mut irt = HashMap::new();
    for row in symbols.values() {
        let quote = row.get("quoteAsset").and_then(Value::as_str).unwrap_or("");
        let Some(base) = row.get("baseAsset").and_then(Value::as_str) else {
            continue;
        };
        let Some(price) = row.pointer("/stats/lastPrice").and_then(parse_decimal) else {
            continue;
        };
        if quote.eq_ignore_ascii_case("USDT") {
            usdt.insert(base.to_uppercase(), price);
        } else if irt_quoted(quote) {
            irt.insert(base.to_uppercase(), price);
        }
    }
    Ok(finish_quotes(usdt, irt))
}

fn bitpin_prices(payload: &Value) -> QuotePrices {
    let Some(rows) = payload.as_array() else {
        return QuotePrices::default();
    };
    let mut usdt = HashMap::new();
    let mut irt = HashMap::new();
    for row in rows {
        let Some(symbol) = row.get("symbol").and_then(Value::as_str) else {
            continue;
        };
        let Some((base, quote)) = symbol.split_once('_') else {
            continue;
        };
        let Some(price) = row.get("price").and_then(parse_decimal) else {
            continue;
        };
        if quote.eq_ignore_ascii_case("USDT") {
            usdt.insert(base.to_uppercase(), price);
        } else if irt_quoted(quote) {
            irt.insert(base.to_uppercase(), price);
        }
    }
    finish_quotes(usdt, irt)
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
