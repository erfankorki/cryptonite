use super::*;
use crate::engine::domain::models::{Coin, ExchangeName::*};
use serde_json::json;

fn market(base: &str, quote: &str) -> Market {
    Market {
        base: Coin {
            symbol: base.into(),
        },
        quote: Coin {
            symbol: quote.into(),
        },
    }
}

fn level(p: i32) -> Vec<OrderBookItem> {
    vec![OrderBookItem {
        price: p.into(),
        quantity: 1.into(),
    }]
}

#[test]
fn normalizes_public_snapshots_without_scaling_usdt() {
    let rows = json!({"bids":[["900","1"],["1000","2"]],"asks":[["1100","3"]]});
    let ram = json!({"buys":[[1000,2,2000,false,null]],"sells":[[1100,3,3300,false,null]]});
    for (venue, quote, payload, expected) in [
        (Nobitex, "IRT", rows.clone(), 100),
        (Nobitex, "USDT", rows.clone(), 1000),
        (Bitpin, "IRT", rows, 1000),
        (Ramzinex, "IRT", ram.clone(), 100),
        (Ramzinex, "USDT", json!(ram.to_string()), 1000),
        (
            Tabdeal,
            "IRT",
            json!({"e":"depthUpdate","s":"BTCIRT","b":[["1000","2"]],"a":[["1100","3"]]}),
            1000,
        ),
    ] {
        let Change::Both(b, a) =
            socket::decode(venue, &market("BTC", quote), "", &payload).unwrap()
        else {
            panic!()
        };
        assert_eq!(b[0].price, expected.into());
        assert_eq!(b[0].quantity, 2.into());
        assert_eq!(a[0].price, (expected * 11 / 10).into());
    }
}

#[test]
fn rejects_partial_or_misdirected_books() {
    let m = market("BTC", "IRT");
    assert!(socket::decode(Bitpin, &m, "", &json!({"bids":[]})).is_err());
    assert!(
        socket::decode(
            Tabdeal,
            &m,
            "",
            &json!({"e":"depthUpdate","s":"ETHIRT","a":[],"b":[]})
        )
        .is_err()
    );
    assert!(socket::decode(Nobitex, &m, "", &json!({"bids":[["x",1]],"asks":[]})).is_err());
}

#[tokio::test(start_paused = true)]
async fn wallex_requires_two_fresh_sides_and_replaces_levels() {
    let m = market("BTC", "IRT");
    let mut slot = Slot::new(m.clone());
    let bid = socket::decode(
        Wallex,
        &m,
        "orderbook:BTCTMN@buyDepth",
        &json!({"message":[{"price":10,"quantity":1}]}),
    )
    .unwrap();
    slot.apply(bid, true);
    assert!(slot.tx.borrow().current().is_none());
    slot.apply(Change::Side(false, level(12)), true);
    assert_eq!(slot.tx.borrow().source, "WS");
    tokio::time::advance(Duration::from_secs(22)).await;
    slot.apply(Change::Side(true, level(11)), true);
    assert_eq!(slot.tx.borrow().current().unwrap().bids.len(), 1);
    tokio::time::advance(Duration::from_secs(9)).await;
    slot.expire();
    assert!(slot.tx.borrow().current().is_none());
    slot.apply(Change::Side(false, level(9)), true);
    slot.apply(Change::Side(true, level(11)), true);
    assert!(slot.tx.borrow().current().is_none());
}

#[tokio::test(start_paused = true)]
async fn disconnect_fallback_and_recovery_never_replay_late_rest() {
    let mut slots = [
        Slot::new(market("BTC", "IRT")),
        Slot::new(market("ETH", "IRT")),
    ];
    apply_event(
        Nobitex,
        &mut slots,
        Event::Data(0, Change::Both(level(10), level(12))),
    );
    let rest = slots[0].book.clone();
    assert_eq!(next_request(&slots, Some(0), 0), Some(1));
    apply_event(Nobitex, &mut slots, Event::Down("test".into()));
    assert!(slots[0].tx.borrow().current().is_none());
    assert_eq!(next_request(&slots, Some(0), 1), Some(0));
    let rev = slots[0].revision;
    slots[0].finish_rest(rev, Ok(rest.clone()));
    assert_eq!(slots[0].tx.borrow().source, "REST");
    let rev = slots[0].revision;
    slots[0].apply(Change::Both(level(11), level(13)), true);
    slots[0].finish_rest(rev, Ok(rest));
    assert_eq!(
        slots[0].tx.borrow().current().unwrap().bids[0].price,
        11.into()
    );
    assert_eq!(slots[0].tx.borrow().source, "WS");
    assert_eq!(next_request(&slots, Some(1), 0), Some(1));
}
