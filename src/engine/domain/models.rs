//! Exchange domain models.

use rust_decimal::Decimal;
use uuid::{Uuid};

#[derive(Debug, PartialEq, Eq, Hash, Copy, Clone)]
pub enum ExchangeName {
    Nobitex,
    Wallex,
    Bitpin,
    Ramzinex,
    Tabdeal,
    AbanTether,
}

impl ExchangeName {
    pub const ALL: [ExchangeName; 6] = [
        Self::Nobitex,
        Self::Wallex,
        Self::Bitpin,
        Self::Ramzinex,
        Self::Tabdeal,
        Self::AbanTether,
    ];

    pub const COUNT: usize = Self::ALL.len();

    pub fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|&venue| venue == self)
            .expect("registered exchange")
    }
}

pub struct Exchange {
    pub name: ExchangeName,
}

#[derive(Debug, Clone)]
pub struct WalletBalance {
    pub coin: Coin,
    pub amount: Decimal,
}

#[derive(Debug, Clone)]
pub struct Wallet {
    pub exchange: ExchangeName,
    pub balances: Vec<WalletBalance>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderSide {
    Buy,
    Sell,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderStatus {
    Open,
    Filled,
    Partial,
    Cancelled,
    Uncertain,
}

#[derive(Debug, Clone)]
pub struct Order {
    /// Shared by the two legs of one attempt.
    pub attempt_id: Uuid,
    /// The exchange's own id. Empty until the create call is accepted.
    pub exchange_order_id: String,
    /// 32 uppercase hex characters, safe for every venue's client id.
    pub client_id: String,
    pub exchange: ExchangeName,
    pub market: Market,
    pub side: OrderSide,
    pub quantity: Decimal,
    pub filled: Decimal,
    pub price: Decimal,
    pub status: OrderStatus,
}

#[derive(Debug, Clone)]
pub struct Coin {
    pub symbol: String,
}

#[derive(Debug, Clone)]
pub struct Market {
    pub base: Coin,
    pub quote: Coin,
}

#[derive(Debug, Clone)]
pub struct OrderBookItem {
    pub price: Decimal,
    pub quantity: Decimal,
}

#[derive(Debug, Clone)]
pub struct OrderBook {
    pub market: Market,
    pub bids: Vec<OrderBookItem>,
    pub asks: Vec<OrderBookItem>,
}
