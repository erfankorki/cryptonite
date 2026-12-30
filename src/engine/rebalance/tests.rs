use super::*;
use crate::engine::domain::models::{Coin, Market, OrderBookItem};
use std::str::FromStr;
fn d(s: &str) -> Decimal {
    Decimal::from_str(s).unwrap()
}
fn leg() -> Leg {
    Leg {
        buy: ExchangeName::Wallex,
        sell: ExchangeName::Nobitex,
        amount: d("1"),
        ask: d("100"),
        bid: d("102"),
        net_percent: d("1.65"),
        gain: d("1.65"),
    }
}
fn book(bid: &str, ask: &str) -> OrderBook {
    OrderBook {
        market: Market {
            base: Coin {
                symbol: "BTC".into(),
            },
            quote: Coin {
                symbol: "USDT".into(),
            },
        },
        bids: vec![OrderBookItem {
            price: d(bid),
            quantity: d("10"),
        }],
        asks: vec![OrderBookItem {
            price: d(ask),
            quantity: d("10"),
        }],
    }
}
fn plan(
    venue: ExchangeName,
    b: &OrderBook,
    quote: &str,
    base: &str,
    source: &str,
) -> Result<ChargeQuote, String> {
    charge_quote(
        &leg(),
        venue,
        b,
        d(quote),
        d(base),
        d(source),
        d("0.0025"),
        d("0.001"),
        None,
        None,
    )
}
#[test]
fn two_deficits_are_not_an_arbitrage() {
    assert!(plan(leg().buy, &book("99.2", "102.8"), "0", "0", "10").is_err());
}
#[test]
fn old_half_net_counterexample_is_rejected() {
    assert!(plan(leg().buy, &book("99.2", "102.8"), "0", "2", "10").is_err());
}
#[test]
fn sell_charge_covers_actual_quote_deficit_and_fees() {
    let q = plan(leg().buy, &book("99.99", "102.01"), "50", "2", "10").unwrap();
    assert_eq!(q.deficit, d("50.25"));
    assert!(q.quote_delta >= q.deficit);
    assert!(q.quantity < d("1"));
    assert!(q.cost <= q.budget);
}
#[test]
fn buy_charge_covers_net_base_not_gross() {
    let q = plan(leg().sell, &book("101.99", "102.01"), "200", "0.5", "100").unwrap();
    assert!(q.base_delta >= q.deficit);
    assert!(q.quantity > q.deficit);
}
#[test]
fn rejects_insufficient_source_and_already_funded() {
    assert!(plan(leg().buy, &book("99.99", "102.01"), "50", "2", "0.1").is_err());
    assert!(plan(leg().buy, &book("99.99", "102.01"), "200", "2", "10").is_err());
}

#[test]
fn charge_uses_cumulative_depth_and_rejects_insufficient_depth() {
    let mut b = book("99.99", "102.01");
    b.bids[0].quantity = d("0.2");
    assert!(plan(leg().buy, &b, "50", "2", "10").is_err());
    b.bids.push(OrderBookItem {
        price: d("99.98"),
        quantity: d("1"),
    });
    let q = plan(leg().buy, &b, "50", "2", "10").unwrap();
    assert_eq!(q.limit, d("99.98"));
    assert!(q.quantity > d("0.2"));
    assert!(q.quote_delta >= q.deficit);
}

#[test]
fn rounds_charge_up_to_grid_without_underfunding() {
    let step = Step {
        decimals: 2,
        tick: Some(2),
        quote_dp: Some(2),
        min_qty: d("0.01"),
        min_notional: d("1"),
    };
    let q = charge_quote(
        &leg(),
        leg().buy,
        &book("100", "102.01"),
        d("50"),
        d("2"),
        d("10"),
        d("0.0025"),
        d("0.001"),
        Some(step),
        Some(step),
    )
    .unwrap();
    assert_eq!(q.quantity, d("0.51"));
    assert!(q.quote_delta >= q.deficit);
    assert_eq!(
        execute::fit(q.quantity, q.limit, q.limit, Some(step), Some(step)),
        Some(q.quantity)
    );
}
