//! Decide which legs can be sent, and how large. Placement lives with the venues.

use std::str::FromStr;

use rust_decimal::Decimal;
use uuid::Uuid;

pub type AttemptId = Uuid;

use super::domain::models::{
    Coin, ExchangeName, Market, Order, OrderBookItem, OrderSide, OrderStatus,
};
use super::Leg;

/// One venue's published size rule. Nobitex has none.
#[derive(Debug, Clone, Copy)]
pub struct Step {
    pub decimals: u32,
    /// Price decimal places. `None` when the venue publishes none.
    pub tick: Option<u32>,
    /// Decimal places allowed on price × quantity. `None` skips that grid.
    pub quote_dp: Option<u32>,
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
    pub market: Market,
    pub side: OrderSide,
    pub amount: Decimal,
    pub filled: Decimal,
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

/// Price snapped onto the venue's tick. No tick leaves it unchanged.
pub fn on_tick(price: Decimal, step: Option<Step>) -> Decimal {
    match step.and_then(|step| step.tick) {
        Some(tick) => trunc_places(price, tick),
        None => price,
    }
}

/// Buy limit snapped up so a taker still reaches the walked ask.
pub fn on_tick_up(price: Decimal, step: Option<Step>) -> Decimal {
    match step.and_then(|step| step.tick) {
        Some(tick) => ceil_places(price, tick),
        None => price,
    }
}

/// Half the arb net, in percent points. A 5% net yields 2.5.
pub fn charge_cap_percent(net_percent: Decimal) -> Decimal {
    net_percent / Decimal::from(2)
}

/// Highest charge buy price that still leaves half the net.
pub fn charge_cap(bid: Decimal, net_percent: Decimal) -> Decimal {
    bid * (Decimal::ONE + charge_cap_percent(net_percent) / Decimal::from(100))
}

/// Lowest charge sell price that still leaves half the net.
pub fn charge_floor(ask: Decimal, net_percent: Decimal) -> Decimal {
    ask * (Decimal::ONE - charge_cap_percent(net_percent) / Decimal::from(100))
}

/// Taker buy sized from the ask book without crossing `cap`.
#[derive(Debug, Clone)]
pub struct ChargeFill {
    pub amount: Decimal,
    pub price: Decimal,
    pub first: Decimal,
    pub detail: String,
}

pub fn charge_buy(
    asks: &[OrderBookItem],
    want: Decimal,
    bid: Decimal,
    net_percent: Decimal,
    step: Option<Step>,
) -> ChargeFill {
    let cap = charge_cap(bid, net_percent);
    let mut levels: Vec<&OrderBookItem> = asks
        .iter()
        .filter(|level| level.price > Decimal::ZERO && level.quantity > Decimal::ZERO)
        .collect();
    levels.sort_by(|left, right| left.price.cmp(&right.price));
    let (filled, worst, first) = walk_asks(&levels, want, cap, step);
    let mut amount = filled;
    let mut price = if worst > Decimal::ZERO {
        on_tick_up(worst, step)
    } else {
        Decimal::ZERO
    };
    if amount > Decimal::ZERO {
        amount = fit(amount, price, price, step, step).unwrap_or(Decimal::ZERO);
        if amount > Decimal::ZERO && amount < filled {
            let walked = walk_asks(&levels, amount, cap, step);
            amount = walked.0;
            price = if walked.1 > Decimal::ZERO {
                on_tick_up(walked.1, step)
            } else {
                Decimal::ZERO
            };
            amount = fit(amount, price, price, step, step).unwrap_or(Decimal::ZERO);
        }
    }
    if price > cap {
        amount = Decimal::ZERO;
        price = Decimal::ZERO;
    }
    let detail = if amount <= Decimal::ZERO {
        if levels.is_empty() {
            "No asks on the sell venue.".into()
        } else if on_tick_up(levels[0].price, step) > cap {
            "Best ask is above the half-net cap.".into()
        } else {
            "Book cannot fill a size that clears venue steps inside the cap.".into()
        }
    } else if amount < want {
        format!(
            "Cut from {} to {} so the limit stays inside the cap or the book.",
            want.normalize(),
            amount.normalize()
        )
    } else {
        format!(
            "Walked asks from {} to {}.",
            first.normalize(),
            worst.normalize()
        )
    };
    ChargeFill {
        amount,
        price,
        first,
        detail,
    }
}

/// Dialog values must still clear the cap, tick, steps, and latest asks.
pub fn charge_ok(
    asks: &[OrderBookItem],
    amount: Decimal,
    price: Decimal,
    bid: Decimal,
    net_percent: Decimal,
    step: Option<Step>,
) -> Result<(), String> {
    if amount <= Decimal::ZERO || price <= Decimal::ZERO {
        return Err("amount and price must be positive".into());
    }
    let cap = charge_cap(bid, net_percent);
    if price > cap {
        return Err("price eats more than half the net".into());
    }
    if on_tick(price, step) != price {
        return Err("price is off the venue tick".into());
    }
    if fit(amount, price, price, step, step) != Some(amount) {
        return Err("amount does not fit venue steps".into());
    }
    let mut levels: Vec<&OrderBookItem> = asks
        .iter()
        .filter(|level| level.price > Decimal::ZERO && level.quantity > Decimal::ZERO)
        .collect();
    levels.sort_by(|left, right| left.price.cmp(&right.price));
    let (filled, _, _) = walk_asks(&levels, amount, price.min(cap), step);
    if filled < amount {
        return Err("book cannot fill that amount at this price".into());
    }
    Ok(())
}

/// Taker sell sized from the bid book without crossing `floor`.
pub fn charge_sell(
    bids: &[OrderBookItem],
    want: Decimal,
    ask: Decimal,
    net_percent: Decimal,
    step: Option<Step>,
) -> ChargeFill {
    let floor = charge_floor(ask, net_percent);
    let mut levels: Vec<&OrderBookItem> = bids
        .iter()
        .filter(|level| level.price > Decimal::ZERO && level.quantity > Decimal::ZERO)
        .collect();
    levels.sort_by(|left, right| right.price.cmp(&left.price));
    let (filled, worst, first) = walk_bids(&levels, want, floor, step);
    let mut amount = filled;
    let mut price = if worst > Decimal::ZERO {
        on_tick(worst, step)
    } else {
        Decimal::ZERO
    };
    if amount > Decimal::ZERO {
        amount = fit(amount, price, price, step, step).unwrap_or(Decimal::ZERO);
        if amount > Decimal::ZERO && amount < filled {
            let walked = walk_bids(&levels, amount, floor, step);
            amount = walked.0;
            price = if walked.1 > Decimal::ZERO {
                on_tick(walked.1, step)
            } else {
                Decimal::ZERO
            };
            amount = fit(amount, price, price, step, step).unwrap_or(Decimal::ZERO);
        }
    }
    if price < floor {
        amount = Decimal::ZERO;
        price = Decimal::ZERO;
    }
    let detail = if amount <= Decimal::ZERO {
        if levels.is_empty() {
            "No bids on the buy venue.".into()
        } else if on_tick(levels[0].price, step) < floor {
            "Best bid is below the half-net floor.".into()
        } else {
            "Book cannot fill a size that clears venue steps inside the floor.".into()
        }
    } else if amount < want {
        format!(
            "Cut from {} to {} so the limit stays inside the floor or the book.",
            want.normalize(),
            amount.normalize()
        )
    } else {
        format!(
            "Walked bids from {} to {}.",
            first.normalize(),
            worst.normalize()
        )
    };
    ChargeFill {
        amount,
        price,
        first,
        detail,
    }
}

/// Dialog values must still clear the floor, tick, steps, and latest bids.
pub fn charge_sell_ok(
    bids: &[OrderBookItem],
    amount: Decimal,
    price: Decimal,
    ask: Decimal,
    net_percent: Decimal,
    step: Option<Step>,
) -> Result<(), String> {
    if amount <= Decimal::ZERO || price <= Decimal::ZERO {
        return Err("amount and price must be positive".into());
    }
    let floor = charge_floor(ask, net_percent);
    if price < floor {
        return Err("price eats more than half the net".into());
    }
    if on_tick(price, step) != price {
        return Err("price is off the venue tick".into());
    }
    if fit(amount, price, price, step, step) != Some(amount) {
        return Err("amount does not fit venue steps".into());
    }
    let mut levels: Vec<&OrderBookItem> = bids
        .iter()
        .filter(|level| level.price > Decimal::ZERO && level.quantity > Decimal::ZERO)
        .collect();
    levels.sort_by(|left, right| right.price.cmp(&left.price));
    let (filled, _, _) = walk_bids(&levels, amount, price.max(floor), step);
    if filled < amount {
        return Err("book cannot fill that amount at this price".into());
    }
    Ok(())
}

fn walk_asks(
    levels: &[&OrderBookItem],
    want: Decimal,
    cap: Decimal,
    step: Option<Step>,
) -> (Decimal, Decimal, Decimal) {
    let mut filled = Decimal::ZERO;
    let mut worst = Decimal::ZERO;
    let mut first = Decimal::ZERO;
    if want <= Decimal::ZERO {
        return (filled, worst, first);
    }
    for level in levels {
        if on_tick_up(level.price, step) > cap {
            break;
        }
        if first <= Decimal::ZERO {
            first = level.price;
        }
        let take = (want - filled).min(level.quantity);
        filled += take;
        worst = level.price;
        if filled >= want {
            break;
        }
    }
    (filled, worst, first)
}

fn walk_bids(
    levels: &[&OrderBookItem],
    want: Decimal,
    floor: Decimal,
    step: Option<Step>,
) -> (Decimal, Decimal, Decimal) {
    let mut filled = Decimal::ZERO;
    let mut worst = Decimal::ZERO;
    let mut first = Decimal::ZERO;
    if want <= Decimal::ZERO {
        return (filled, worst, first);
    }
    for level in levels {
        if on_tick(level.price, step) < floor {
            break;
        }
        if first <= Decimal::ZERO {
            first = level.price;
        }
        let take = (want - filled).min(level.quantity);
        filled += take;
        worst = level.price;
        if filled >= want {
            break;
        }
    }
    (filled, worst, first)
}

/// Round down to the coarser published step, then to a size whose notional
/// fits every venue that published a quote precision. `None` when a minimum
/// rejects it. Wallex cancels a toman order whose price × quantity is not a
/// whole toman (`quotePrecision` 0).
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
    let mut amount = match places {
        Some(places) => trunc_places(amount, places),
        None => amount,
    };
    if let Some(places) = places {
        let grid = fold_notional(1, ask, places, buy)?;
        let grid = fold_notional(grid, bid, places, sell)?;
        let unit = Decimal::from(10u64.pow(places.min(18)));
        let step = Decimal::from_str(&grid.to_string()).ok()?;
        let lots = (amount * unit / step).trunc();
        amount = lots * step / unit;
    }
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
        market: order.market.clone(),
        side: order.side,
        amount: order.quantity,
        filled: order.filled,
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

fn ceil_places(value: Decimal, places: u32) -> Decimal {
    let factor = Decimal::from(10u64.pow(places.min(18)));
    let scaled = value * factor;
    let trunc = scaled.trunc();
    if scaled > trunc {
        (trunc + Decimal::ONE) / factor
    } else {
        trunc / factor
    }
}

/// `ponytail:` the modulus is a u128. A price that does not fit skips the leg
/// rather than sending a notional Wallex will cancel.
fn fold_notional(grid: u128, price: Decimal, qty_dp: u32, step: Option<Step>) -> Option<u128> {
    let Some(quote_dp) = step.and_then(|step| step.quote_dp) else {
        return Some(grid);
    };
    lcm(grid, notional_lots(price, qty_dp, quote_dp)?)
}

fn notional_lots(price: Decimal, qty_dp: u32, quote_dp: u32) -> Option<u128> {
    let price = price.normalize();
    if price <= Decimal::ZERO {
        return None;
    }
    let price_scale = price.scale();
    let need = qty_dp as i32 + price_scale as i32 - quote_dp as i32;
    if need <= 0 {
        return Some(1);
    }
    if need > 18 || price_scale > 18 {
        return None;
    }
    let modulus = 10u128.pow(need as u32);
    let price_int = dec_u128(price * Decimal::from(10u64.pow(price_scale)))?;
    Some(modulus / gcd(price_int, modulus))
}

fn dec_u128(value: Decimal) -> Option<u128> {
    let value = value.normalize();
    if value.scale() != 0 || value.is_sign_negative() {
        return None;
    }
    u128::try_from(value.mantissa()).ok()
}

fn gcd(mut left: u128, mut right: u128) -> u128 {
    while right != 0 {
        let rest = left % right;
        left = right;
        right = rest;
    }
    left
}

fn lcm(left: u128, right: u128) -> Option<u128> {
    if left == 0 || right == 0 {
        return None;
    }
    left.checked_div(gcd(left, right))?.checked_mul(right)
}

fn rank(name: ExchangeName) -> u8 {
    match name {
        ExchangeName::Nobitex => 0,
        ExchangeName::Wallex => 1,
        ExchangeName::Bitpin => 2,
        ExchangeName::Ramzinex => 3,
        ExchangeName::Tabdeal => 4,
    }
}
