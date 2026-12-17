//! Fetch and normalize market data from crypto exchanges.

mod clients;
mod error;
mod helper;
mod market_data;
mod orders;
mod wallet_data;

pub use clients::ExchangeClient;
pub use error::ExchangeError;
pub use market_data::MarketData;
pub use orders::{Steps, Trade, run_attempt};
pub use wallet_data::WalletData;
