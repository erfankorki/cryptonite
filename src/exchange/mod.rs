//! Fetch and normalize market data from crypto exchanges.

mod clients;
mod error;
mod helper;
mod market_data;

pub use clients::ExchangeClient;
pub use error::ExchangeError;
pub use market_data::MarketData;
