#[derive(Debug, thiserror::Error)]
pub enum ExchangeError {
    #[error("http error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("api error: {0}")]
    Api(String),
    #[error("order book rate limited: {detail}")]
    RateLimited { retry_after: Option<u64>, detail: String },
    #[error("decimal parse error: {0}")]
    Decimal(#[from] rust_decimal::Error),
}
