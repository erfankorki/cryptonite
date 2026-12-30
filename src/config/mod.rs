//! Application configuration loaded via the `config` crate.

use config::{Config, ConfigError, File};
use rust_decimal::Decimal;
use serde::Deserialize;

use crate::engine::domain::models::{Coin, ExchangeName, Market};

pub const DEFAULT_BASE: &str = "BTC";
// Watched base assets, including tokenized oil, silver, and copper.
pub const BASE_CURRENCIES: &[&str] = &[
    DEFAULT_BASE, "ETH", "DOGE", "TRX", "ADA", "LTC", "XRP", "USOON", "SLVON", "COPXON",
    "ZEC", "CHZ",
];
pub const QUOTE: &str = "USDT";
pub const QUOTES: &[&str] = &[QUOTE, "IRT"];

pub fn monitored_markets() -> Vec<Market> {
    BASE_CURRENCIES.iter().flat_map(|&base| {
        QUOTES.iter().map(move |&quote| Market {
            base: Coin { symbol: base.into() },
            quote: Coin { symbol: quote.into() },
        })
    }).collect()
}

#[derive(Debug, Clone, Deserialize)]
pub struct Settings {
    pub exchanges: ExchangeUrls,
    #[serde(default)]
    pub market_data: MarketDataConfig,
    pub trade_fees: TradeFees,
    pub arbitrage: Arbitrage,
    /// When true, books and opportunities still update and no orders are sent.
    #[serde(default)]
    pub dryrun: bool,
    #[serde(default)]
    pub auth: ExchangeAuth,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct MarketDataConfig {
    #[serde(default)]
    sources: std::collections::HashMap<String, Source>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Source {
    Websocket,
    Polling,
}

impl MarketDataConfig {
    pub fn websocket(&self, name: ExchangeName) -> bool {
        name != ExchangeName::AbanTether
            && !matches!(self.sources.get(&format!("{name:?}").to_lowercase()), Some(Source::Polling))
    }
}

/// Secrets from `.env.local`. Empty when that variable is unset.
#[derive(Clone, Default, Deserialize)]
pub struct ExchangeAuth {
    pub nobitex_api_key: String,
    pub nobitex_private_key: String,
    pub wallex_api_key: String,
    pub bitpin_api_key: String,
    pub bitpin_secret_key: String,
    pub ramzinex_api_key: String,
    pub ramzinex_secret_key: String,
    pub tabdeal_api_key: String,
    pub abantether_api_key: String,
    pub tabdeal_secret_key: String,
}

impl std::fmt::Debug for ExchangeAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExchangeAuth")
            .field("nobitex_api_key", &presence(&self.nobitex_api_key))
            .field("nobitex_private_key", &presence(&self.nobitex_private_key))
            .field("wallex_api_key", &presence(&self.wallex_api_key))
            .field("bitpin_api_key", &presence(&self.bitpin_api_key))
            .field("bitpin_secret_key", &presence(&self.bitpin_secret_key))
            .field("ramzinex_api_key", &presence(&self.ramzinex_api_key))
            .field("ramzinex_secret_key", &presence(&self.ramzinex_secret_key))
            .field("tabdeal_api_key", &presence(&self.tabdeal_api_key))
            .field("abantether_api_key", &presence(&self.abantether_api_key))
            .field("tabdeal_secret_key", &presence(&self.tabdeal_secret_key))
            .finish()
    }
}

fn presence(value: &str) -> &'static str {
    if value.is_empty() { "empty" } else { "set" }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ExchangeUrls {
    pub nobitex: String,
    pub wallex: String,
    pub bitpin: String,
    pub ramzinex: String,
    pub ramzinex_public: String,
    pub tabdeal: String,
    pub abantether: String,
}

impl ExchangeUrls {
    pub fn url(&self, name: ExchangeName) -> &str {
        match name {
            ExchangeName::Nobitex => &self.nobitex,
            ExchangeName::Wallex => &self.wallex,
            ExchangeName::Bitpin => &self.bitpin,
            ExchangeName::Ramzinex => &self.ramzinex,
            ExchangeName::Tabdeal => &self.tabdeal,
            ExchangeName::AbanTether => &self.abantether,
        }
    }

    pub fn public_url(&self, name: ExchangeName) -> &str {
        match name {
            ExchangeName::Ramzinex => &self.ramzinex_public,
            other => self.url(other),
        }
    }
}

/// Percent points (`0.35` is 0.35%). Ceiling assumed when judging an arbitrage leg.
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct TradeFees {
    pub nobitex: Decimal,
    pub wallex: Decimal,
    pub bitpin: Decimal,
    pub ramzinex: Decimal,
    pub tabdeal: Decimal,
    pub abantether: Decimal,
}

impl TradeFees {
    pub fn fee(&self, name: ExchangeName) -> Decimal {
        match name {
            ExchangeName::Nobitex => self.nobitex,
            ExchangeName::Wallex => self.wallex,
            ExchangeName::Bitpin => self.bitpin,
            ExchangeName::Ramzinex => self.ramzinex,
            ExchangeName::Tabdeal => self.tabdeal,
            ExchangeName::AbanTether => self.abantether,
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct Arbitrage {
    pub min_net_percent: Decimal,
}

impl Settings {
    pub fn load() -> Result<Self, ConfigError> {
        let _ = dotenvy::from_filename(".env.local");

        let mut settings: Settings = Config::builder()
            .add_source(File::with_name("config").required(true))
            .build()?
            .try_deserialize()?;
        settings.auth = ExchangeAuth::from_env();
        Ok(settings)
    }
}

impl ExchangeAuth {
    fn from_env() -> Self {
        Self {
            nobitex_api_key: env("NOBITEX_API_KEY"),
            nobitex_private_key: env("NOBITEX_PRIVATE_KEY"),
            wallex_api_key: env("WALLEX_API_KEY"),
            bitpin_api_key: env("BITPIN_API_KEY"),
            bitpin_secret_key: env("BITPIN_SECRET_KEY"),
            ramzinex_api_key: env("RAMZINEX_API_KEY"),
            ramzinex_secret_key: env("RAMZINEX_SECRET_KEY"),
            tabdeal_api_key: env("TABDEAL_API_KEY"),
            abantether_api_key: env("ABANTETHER_API_KEY"),
            tabdeal_secret_key: env("TABDEAL_SECRET_KEY"),
        }
    }
}

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_assets_are_monitored_in_both_quote_markets() {
        let markets = monitored_markets();
        for base in ["ZEC", "CHZ"] {
            for quote in ["USDT", "IRT"] {
                assert_eq!(markets.iter().filter(|market| {
                    market.base.symbol == base && market.quote.symbol == quote
                }).count(), 1, "{base}/{quote}");
            }
        }
    }
}
