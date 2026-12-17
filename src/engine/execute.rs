//! Decide which legs can be sent, and how large. Placement lives with the venues.

use rust_decimal::Decimal;
use uuid::Uuid;

pub type AttemptId = Uuid;

use super::domain::models::{Coin, ExchangeName, Market, Order, OrderSide, OrderStatus};
use super::Leg;

/// One venue's published size rule. Nobitex has none.
#[derive(Debug, Clone, Copy)]
pub struct Step {
    pub decimals: u32,
    pub min_qty: Decimal,
    pub min_notional: Decimal,
}

/// What one leg may send. `empty` is set only when a required free balance is zero.
#[derive(Debug, Clone)]
pub struct SizedLeg {
    pub amount: Decimal,
    pub empty: Vec<(ExchangeName, String)>,
}

#[derive(Clone, Debug)]
pub struct Intent {
    pub market: Market,
    pub legs: Vec<Leg>,
}

impl Default for Intent {
    fn default() -> Self {
        Self {
            market: Market {
                base: Coin {
                    symbol: String::new(),
                },
                quote: Coin {
                    symbol: String::new(),
                },
            },
            legs: Vec::new(),
        }
    }
}

/// One resting leg, ready to draw.
#[derive(Clone, Debug)]
pub struct ExecRow {
    pub attempt_id: Uuid,
    pub time: String,
    pub exchange: ExchangeName,
    pub side: OrderSide,
    pub amount: Decimal,
    pub price: Decimal,
    pub status: OrderStatus,
}

/// A free balance of zero that blocked a pair.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub exchange: ExchangeName,
    pub coin: String,
    pub balance: Decimal,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PairKey {
    pub base: String,
    pub quote: String,
    pub low: ExchangeName,
    pub high: ExchangeName,
}

pub fn pair_key(market: &Market, left: ExchangeName, right: ExchangeName) -> PairKey {
    let (low, high) = if rank(left) <= rank(right) {
        (left, right)
    } else {
        (right, left)
    };
    PairKey {
        base: market.base.symbol.clone(),
        quote: market.quote.symbol.clone(),
        low,
        high,
    }
}

/// Size is the tighter of the book and the two free balances. No fee buffer.
pub fn size_leg(leg: &Leg, market: &Market, sell_base: Decimal, buy_quote: Decimal) -> SizedLeg {
    let by_quote = if leg.ask > Decimal::ZERO {
        buy_quote / leg.ask
    } else {
        Decimal::ZERO
    };
    let amount = leg
        .amount
        .min(sell_base.max(Decimal::ZERO))
        .min(by_quote.max(Decimal::ZERO));
    if amount > Decimal::ZERO {
        return SizedLeg {
            amount,
            empty: Vec::new(),
        };
    }
    let mut empty = Vec::new();
    if sell_base <= Decimal::ZERO {
        empty.push((leg.sell, market.base.symbol.clone()));
    }
    if buy_quote <= Decimal::ZERO {
        empty.push((leg.buy, market.quote.symbol.clone()));
    }
    SizedLeg {
        amount: Decimal::ZERO,
        empty,
    }
}

/// Round down to the coarser published step. `None` when a published minimum rejects it.
pub fn fit(
    amount: Decimal,
    ask: Decimal,
    bid: Decimal,
    buy: Option<Step>,
    sell: Option<Step>,
) -> Option<Decimal> {
    let places = match (buy.map(|step| step.decimals), sell.map(|step| step.decimals)) {
        (Some(left), Some(right)) => Some(left.min(right)),
        (Some(places), None) | (None, Some(places)) => Some(places),
        (None, None) => None,
    };
    let amount = match places {
        Some(places) => trunc_places(amount, places),
        None => amount,
    };
    if amount <= Decimal::ZERO {
        return None;
    }
    if buy.is_some_and(|step| !clears(amount, ask, step)) {
        return None;
    }
    if sell.is_some_and(|step| !clears(amount, bid, step)) {
        return None;
    }
    Some(amount)
}

pub fn coin_free(wallet: &crate::engine::domain::models::Wallet, symbol: &str) -> Decimal {
    wallet
        .balances
        .iter()
        .find(|balance| balance.coin.symbol.eq_ignore_ascii_case(symbol))
        .map(|balance| balance.amount)
        .unwrap_or(Decimal::ZERO)
}

pub fn clock() -> String {
    chrono::Local::now().format("%H:%M:%S").to_string()
}

pub fn exec_row(order: &Order, time: &str) -> ExecRow {
    ExecRow {
        attempt_id: order.attempt_id,
        time: time.to_string(),
        exchange: order.exchange,
        side: order.side,
        amount: order.quantity,
        price: order.price,
        status: order.status,
    }
}

fn clears(amount: Decimal, price: Decimal, step: Step) -> bool {
    (step.min_qty <= Decimal::ZERO || amount >= step.min_qty)
        && (step.min_notional <= Decimal::ZERO || amount * price >= step.min_notional)
}

fn trunc_places(value: Decimal, places: u32) -> Decimal {
    let factor = Decimal::from(10u64.pow(places.min(18)));
    (value * factor).trunc() / factor
}

fn rank(name: ExchangeName) -> u8 {
    match name {
        ExchangeName::Nobitex => 0,
        ExchangeName::Wallex => 1,
        ExchangeName::Bitpin => 2,
    }
}
