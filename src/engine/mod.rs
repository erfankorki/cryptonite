//! Arbitrage opportunity detection and calculation.

use rust_decimal::Decimal;

use crate::engine::domain::models::{ExchangeName, OrderBook, OrderBookItem};

pub mod domain;
pub mod execute;

/// One venue's book. Age is ignored; a stale print is still priced.
pub struct BookSnapshot<'a> {
    pub exchange: ExchangeName,
    pub book: &'a OrderBook,
}

/// The ask/bid pair with the greatest gain. Wallet caps belong to execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leg {
    pub buy: ExchangeName,
    pub sell: ExchangeName,
    pub amount: Decimal,
    pub ask: Decimal,
    pub bid: Decimal,
    pub net_percent: Decimal,
    pub gain: Decimal,
}

/// Net percent and quote gain for one buy/sell.
///
/// Net is `(bid - ask) / ask * 100 - fee_cost`. Gain is `ask * amount * net / 100`.
/// A non-positive ask yields zeros.
pub fn edge(ask: Decimal, bid: Decimal, amount: Decimal, fee_cost: Decimal) -> (Decimal, Decimal) {
    if ask <= Decimal::ZERO {
        return (Decimal::ZERO, Decimal::ZERO);
    }
    let hundred = Decimal::from(100);
    let net = (bid - ask) / ask * hundred - fee_cost;
    (net, ask * amount * net / hundred)
}

/// Directed pairs whose net percent clears `min_net_percent`.
///
/// Each ask on the buy book is paired with each bid on the sell book. The kept
/// leg is the pair with the greatest gain. Amount is the overlapping size of
/// that pair. Net and gain use [`edge`].
pub fn opportunities<F>(
    books: &[BookSnapshot<'_>],
    fee: F,
    min_net_percent: Decimal,
) -> Vec<Leg>
where
    F: Fn(ExchangeName) -> Decimal,
{
    let mut legs = Vec::new();
    for left in 0..books.len() {
        for right in (left + 1)..books.len() {
            if books[left].exchange == books[right].exchange {
                continue;
            }
            if let Some(leg) = leg(&books[left], &books[right], &fee, min_net_percent) {
                legs.push(leg);
            }
            if let Some(leg) = leg(&books[right], &books[left], &fee, min_net_percent) {
                legs.push(leg);
            }
        }
    }
    legs.sort_by(|left, right| {
        right
            .gain
            .cmp(&left.gain)
            .then(venue_rank(left.buy).cmp(&venue_rank(right.buy)))
            .then(venue_rank(left.sell).cmp(&venue_rank(right.sell)))
    });
    legs
}

fn leg<F>(
    buy: &BookSnapshot<'_>,
    sell: &BookSnapshot<'_>,
    fee: &F,
    min_net_percent: Decimal,
) -> Option<Leg>
where
    F: Fn(ExchangeName) -> Decimal,
{
    if !same_market(&buy.book, &sell.book) {
        return None;
    }
    let cost = fee(buy.exchange) + fee(sell.exchange);
    let mut best: Option<Leg> = None;
    for ask in tradable(&buy.book.asks) {
        for bid in tradable(&sell.book.bids) {
            let amount = ask.quantity.min(bid.quantity);
            let (net, gain) = edge(ask.price, bid.price, amount, cost);
            if net < min_net_percent {
                continue;
            }
            if best.as_ref().is_some_and(|current| current.gain >= gain) {
                continue;
            }
            best = Some(Leg {
                buy: buy.exchange,
                sell: sell.exchange,
                amount,
                ask: ask.price,
                bid: bid.price,
                net_percent: net,
                gain,
            });
        }
    }
    best
}

fn tradable(levels: &[OrderBookItem]) -> impl Iterator<Item = &OrderBookItem> {
    levels
        .iter()
        .filter(|level| level.price > Decimal::ZERO && level.quantity > Decimal::ZERO)
}

fn same_market(left: &OrderBook, right: &OrderBook) -> bool {
    left.market.base.symbol == right.market.base.symbol
        && left.market.quote.symbol == right.market.quote.symbol
}

fn venue_rank(name: ExchangeName) -> u8 {
    match name {
        ExchangeName::Nobitex => 0,
        ExchangeName::Wallex => 1,
        ExchangeName::Bitpin => 2,
        ExchangeName::Ramzinex => 3,
        ExchangeName::Tabdeal => 4,
    }
}
