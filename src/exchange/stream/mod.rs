//! One connection per venue, one latest snapshot per market. No trading tasks.
mod socket;

use super::{ExchangeClient, MarketData};
use crate::engine::domain::models::{ExchangeName, Market, OrderBook, OrderBookItem};
use reqwest::Client;
use std::{sync::Arc, time::Duration};
use tokio::{
    sync::{mpsc, watch},
    task::JoinSet,
    time::{Instant, MissedTickBehavior, interval},
};

const MAX_AGE: Duration = Duration::from_secs(30);
const REST_AGE: Duration = Duration::from_secs(8);

#[derive(Clone, Debug)]
pub struct Snapshot {
    book: Option<OrderBook>,
    pub source: &'static str,
    pub error: Option<String>,
    until: Instant,
}

impl Snapshot {
    pub fn current(&self) -> Option<&OrderBook> {
        self.book.as_ref().filter(|_| Instant::now() < self.until)
    }
    pub fn expires_at(&self) -> Option<Instant> {
        self.current().map(|_| self.until)
    }
    fn unavailable(reason: String) -> Self {
        Self {
            book: None,
            source: "-",
            error: Some(reason),
            until: Instant::now(),
        }
    }
}

enum Event {
    Data(usize, Change),
    Invalid(usize, String),
    Down(String),
}
enum Change {
    Both(Vec<OrderBookItem>, Vec<OrderBookItem>),
    Side(bool, Vec<OrderBookItem>),
}

struct Slot {
    tx: watch::Sender<Snapshot>,
    book: OrderBook,
    sides: [Option<Instant>; 2],
    ws: [bool; 2],
    last_request: Option<Instant>,
    revision: u64,
}

impl Slot {
    fn new(market: Market) -> Self {
        Self {
            tx: watch::channel(Snapshot::unavailable("waiting for depth".into())).0,
            book: OrderBook {
                market,
                bids: vec![],
                asks: vec![],
            },
            sides: [None; 2],
            ws: [false; 2],
            last_request: None,
            revision: 0,
        }
    }
    fn clear(&mut self, reason: String) {
        self.revision += 1;
        self.sides = [None; 2];
        self.ws = [false; 2];
        self.tx.send_replace(Snapshot::unavailable(reason));
    }
    fn apply(&mut self, change: Change, ws: bool) {
        self.revision += 1;
        let now = Instant::now();
        match change {
            Change::Both(b, a) => {
                self.book.bids = b;
                self.book.asks = a;
                self.sides = [Some(now); 2];
                self.ws = [ws; 2];
            }
            Change::Side(bids, levels) => {
                let i = usize::from(!bids);
                if bids {
                    self.book.bids = levels;
                } else {
                    self.book.asks = levels;
                }
                self.sides[i] = Some(now);
                self.ws[i] = true;
            }
        }
        let [Some(b), Some(a)] = self.sides else {
            return;
        };
        if matches!((self.book.bids.first(),self.book.asks.first()),(Some(b),Some(a)) if b.price>a.price)
        {
            self.clear("crossed order book".into());
            return;
        }
        let (source, until) = match self.ws {
            [true, true] => ("WS", b.min(a) + MAX_AGE),
            [false, false] => ("REST", b.min(a) + REST_AGE),
            _ => ("WS+REST", b.min(a) + MAX_AGE),
        };
        self.tx.send_replace(Snapshot {
            book: Some(self.book.clone()),
            source,
            error: None,
            until,
        });
    }
    // A late HTTP response must never replace a newer socket publication.
    fn finish_rest(&mut self, revision: u64, result: Result<OrderBook, super::ExchangeError>) {
        if self.revision == revision {
            match result {
                Ok(b) => self.apply(Change::Both(b.bids, b.asks), false),
                Err(e) => self.clear(e.to_string()),
            }
        }
    }
    fn expire(&mut self) {
        let stale = {
            let v = self.tx.borrow();
            v.book.is_some() && v.current().is_none()
        };
        if stale {
            self.clear("stale depth".into());
        }
    }
    fn due(&self, selected: bool) -> bool {
        let v = self.tx.borrow();
        let refresh = if selected { 2 } else { 25 };
        let delay = if v.source == "REST" || v.book.is_none() {
            refresh
        } else {
            25
        };
        self.last_request
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(delay))
            && (v.book.is_none()
                || v.source == "REST"
                || self
                    .sides
                    .iter()
                    .flatten()
                    .any(|t| t.elapsed() >= Duration::from_secs(25)))
    }
}

pub fn subscribe(
    venue: Arc<ExchangeClient>,
    http: Client,
    markets: Vec<Market>,
    focus: watch::Receiver<Arc<Market>>,
    use_ws: bool,
) -> Vec<watch::Receiver<Snapshot>> {
    let slots: Vec<_> = markets.iter().cloned().map(Slot::new).collect();
    let rx = slots.iter().map(|s| s.tx.subscribe()).collect();
    tokio::spawn(async move {
        let closed = slots.iter().map(|s| s.tx.clone()).collect::<Vec<_>>();
        tokio::select! {
            _ = drive(venue, http, markets, slots, focus, use_ws) => {}
            _ = async { for tx in closed { tx.closed().await; } } => {}
        }
    });
    rx
}

fn focused(markets: &[Market], focus: &watch::Receiver<Arc<Market>>) -> Option<usize> {
    let m = focus.borrow();
    markets
        .iter()
        .position(|p| p.base.symbol == m.base.symbol && p.quote.symbol == m.quote.symbol)
}

async fn drive(
    venue: Arc<ExchangeClient>,
    http: Client,
    markets: Vec<Market>,
    mut slots: Vec<Slot>,
    focus: watch::Receiver<Arc<Market>>,
    use_ws: bool,
) {
    if venue.name == ExchangeName::AbanTether {
        let mut cache = None;
        let mut delay = 2;
        loop {
            let active = focused(&markets, &focus);
            let results = venue.aban_batch(&http, &markets, active, &mut cache).await;
            let limited = results.iter().find_map(|r| match r {
                Err(super::ExchangeError::RateLimited { retry_after, .. }) => {
                    Some(retry_after.unwrap_or(0).clamp(delay, 86400))
                }
                _ => None,
            });
            for (slot, result) in slots.iter_mut().zip(results) {
                match result {
                    Ok(b) => slot.apply(Change::Both(b.bids, b.asks), false),
                    Err(e) => slot.clear(e.to_string()),
                }
            }
            tokio::time::sleep(Duration::from_secs(limited.unwrap_or(2))).await;
            delay = if limited.is_some() {
                (delay * 2).min(60)
            } else {
                2
            };
        }
    }
    let (tx, mut rx) = mpsc::channel(64);
    let socket = socket::run(&venue, &http, &markets, tx);
    tokio::pin!(socket);
    let mut tick = interval(Duration::from_millis(100));
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut rest: JoinSet<(usize, u64, Result<OrderBook, super::ExchangeError>)> = JoinSet::new();
    let mut next = Instant::now();
    let mut cursor = 0;
    let mut cooldown = 2;
    loop {
        tokio::select! {
            _ = &mut socket, if use_ws => break,
            Some(event) = rx.recv() => apply_event(venue.name, &mut slots, event),
            Some(Ok((i, revision, result))) = rest.join_next() => {
                if let Err(super::ExchangeError::RateLimited { retry_after, .. }) = &result {
                    let seconds = retry_after.unwrap_or(0).clamp(cooldown, 86400);
                    next = Instant::now() + Duration::from_secs(seconds);
                    cooldown = (cooldown * 2).min(60);
                } else if result.is_ok() {
                    cooldown = 2;
                }
                slots[i].finish_rest(revision, result);
            }
            _ = tick.tick() => {
                for slot in &mut slots {
                    slot.expire();
                }
                if !rest.is_empty() || Instant::now() < next {
                    continue;
                }
                let selected = focused(&markets, &focus);
                let Some(i) = next_request(&slots, selected, cursor) else { continue };
                if Some(i) != selected {
                    cursor = i + 1;
                }
                let revision = slots[i].revision;
                slots[i].last_request = Some(Instant::now());
                // Keep all depth requests below 60/minute per venue even during an outage.
                next = Instant::now() + Duration::from_millis(1100);
                let venue = venue.clone();
                let http = http.clone();
                let market = markets[i].clone();
                rest.spawn(async move {
                    (i, revision, venue.get_order_book(&http, &market).await)
                });
            }
        }
    }
}

fn next_request(slots: &[Slot], selected: Option<usize>, cursor: usize) -> Option<usize> {
    selected.filter(|&i| slots[i].due(true)).or_else(|| {
        (0..slots.len())
            .map(|n| (cursor + n) % slots.len())
            .find(|&i| Some(i) != selected && slots[i].due(false))
    })
}

fn apply_event(name: ExchangeName, slots: &mut [Slot], event: Event) {
    match event {
        Event::Data(i, change) => slots[i].apply(change, true),
        Event::Invalid(i, e) => slots[i].clear(e),
        Event::Down(e) => {
            super::request_log::socket_error(name, &e);
            for slot in slots {
                // Retry failures must not keep invalidating an in-flight REST fallback.
                if slot.ws.contains(&true) {
                    slot.clear(e.clone());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
