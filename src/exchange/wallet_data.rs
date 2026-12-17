use crate::engine::domain::models::Wallet;

use super::error::ExchangeError;

pub trait WalletData {
    async fn get_wallet_data(&self, client: &reqwest::Client) -> Result<Wallet, ExchangeError>;
}
