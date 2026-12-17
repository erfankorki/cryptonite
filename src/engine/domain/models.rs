//! Exchange domain models.

use rust_decimal::Decimal;
use uuid::{Uuid};

#[derive(Debug, PartialEq, Eq, Hash, Copy, Clone)]
pub enum ExchangeName {
    Nobitex,
    Wallex,
    Bitpin,
}

impl ExchangeName {
    pub const ALL: [ExchangeName; 3] = [Self::Nobitex, Self::Wallex, Self::Bitpin];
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

#[derive(PartialEq, Eq)]
pub enum OrderSide {
    Buy,
    Sell,
}

#[derive(PartialEq, Eq)]
pub enum OrderStatus {
    Ongoing,
    Filled,
    Cancelled,
}

pub struct Order {
    pub id: Uuid,
    pub exchange: ExchangeName,
    pub market: Market,
    pub side: OrderSide,
    pub quantity: Decimal,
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
