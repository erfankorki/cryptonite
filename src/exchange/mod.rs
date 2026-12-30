//! Fetch and normalize market data from crypto exchanges.

mod abantether;
mod clients;
mod error;
mod helper;
mod market_data;
mod orders;
mod ramzinex;
pub mod request_log;
mod stats;
mod wallet_data;

pub use clients::ExchangeClient;
pub use error::ExchangeError;
pub use stats::QuotePrices;
pub use market_data::MarketData;
pub use orders::{Steps, Trade, run_attempt, run_leg, run_charge_leg};
pub use request_log::{LogBoard, LogRow};
pub use wallet_data::WalletData;
pub mod stream;
