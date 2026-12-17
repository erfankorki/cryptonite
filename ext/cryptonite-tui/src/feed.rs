use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use cryptonite::config::Settings;
use cryptonite::engine::domain::models::{ExchangeName, Market, Order, OrderBook, Wallet};
use cryptonite::engine::execute::{
    self, AttemptId, ExecRow, Intent, Notice, PairKey,
};
use cryptonite::exchange::{ExchangeClient, ExchangeError, MarketData, Steps, WalletData, run_attempt};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;

pub struct Update {
    pub market: Arc<Market>,
    pub name: ExchangeName,
    pub result: Result<OrderBook, ExchangeError>,
}

pub struct WalletUpdate {
    pub name: ExchangeName,
    pub result: Result<Wallet, ExchangeError>,
}

const POLL_EVERY: Duration = Duration::from_secs(2);
const WALLET_POLL_EVERY: Duration = Duration::from_secs(5);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

pub struct Boards {
    pub books: mpsc::Receiver<Update>,
    pub wallets: mpsc::Receiver<WalletUpdate>,
    pub executions: watch::Receiver<Board>,
    pub intents: watch::Sender<Intent>,
    pub dismiss: mpsc::Sender<Dismiss>,
}

#[derive(Clone, Debug, Default)]
pub struct Board {
    pub rows: Vec<ExecRow>,
    pub notices: Vec<Notice>,
}

pub struct Dismiss {
    pub exchange: String,
    pub coin: String,
}

pub fn start(
    settings: Settings,
    mut selection: watch::Receiver<Arc<Market>>,
) -> std::io::Result<Boards> {
    let (tx, rx) = mpsc::channel(8);
    let (wallet_tx, wallet_rx) = mpsc::channel(8);
    let (intent_tx, intent_rx) = watch::channel(Intent::default());
    let (dismiss_tx, dismiss_rx) = mpsc::channel(8);
    let (board_tx, board_rx) = watch::channel(Board::default());

    std::thread::Builder::new()
        .name("cryptonite-feed".into())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("cryptonite feed runtime");
            runtime.block_on(async move {
                let client = reqwest::Client::builder()
                    .timeout(REQUEST_TIMEOUT)
                    .build()
                    .expect("cryptonite http client");
                let trade_settings = settings.clone();
                let trade_client = client.clone();
                tokio::spawn(supervise(
                    trade_settings,
                    trade_client,
                    intent_rx,
                    dismiss_rx,
                    board_tx,
                ));
                for name in ExchangeName::ALL {
                    let wallet_tx = wallet_tx.clone();
                    let client = client.clone();
                    let exchange = ExchangeClient::from_settings(name, &settings);
                    tokio::spawn(async move {
                        loop {
                            let result = exchange.get_wallet_data(&client).await;
                            if wallet_tx
                                .send(WalletUpdate { name, result })
                                .await
                                .is_err()
                            {
                                break;
                            }
                            tokio::time::sleep(WALLET_POLL_EVERY).await;
                        }
                    });
                }
                drop(wallet_tx);
                loop {
                    let market = selection.borrow_and_update().clone();
                    let mut polls = JoinSet::new();
                    for name in ExchangeName::ALL {
                        let tx = tx.clone();
                        let client = client.clone();
                        let market = market.clone();
                        let exchange = ExchangeClient::from_settings(name, &settings);
                        polls.spawn(async move {
                            loop {
                                let result = exchange.get_order_book(&client, &market).await;
                                let update = Update {
                                    market: market.clone(),
                                    name,
                                    result,
                                };
                                if tx.send(update).await.is_err() {
                                    break;
                                }
                                tokio::time::sleep(POLL_EVERY).await;
                            }
                        });
                    }

                    tokio::select! {
                        changed = selection.changed() => {
                            if changed.is_err() {
                                break;
                            }
                        }
                        _ = tx.closed() => break,
                    }
                }
            });
        })?;

    Ok(Boards {
        books: rx,
        wallets: wallet_rx,
        executions: board_rx,
        intents: intent_tx,
        dismiss: dismiss_tx,
    })
}

enum Note {
    Orders([Order; 2]),
    Finished { key: PairKey, attempt: AttemptId },
}

struct Venues {
    nobitex: Arc<ExchangeClient>,
    wallex: Arc<ExchangeClient>,
    bitpin: Arc<ExchangeClient>,
}

impl Venues {
    fn new(settings: &Settings) -> Self {
        Self {
            nobitex: Arc::new(ExchangeClient::from_settings(ExchangeName::Nobitex, settings)),
            wallex: Arc::new(ExchangeClient::from_settings(ExchangeName::Wallex, settings)),
            bitpin: Arc::new(ExchangeClient::from_settings(ExchangeName::Bitpin, settings)),
        }
    }

    fn get(&self, name: ExchangeName) -> Arc<ExchangeClient> {
        match name {
            ExchangeName::Nobitex => Arc::clone(&self.nobitex),
            ExchangeName::Wallex => Arc::clone(&self.wallex),
            ExchangeName::Bitpin => Arc::clone(&self.bitpin),
        }
    }
}

struct Mute {
    exchange: ExchangeName,
    coin: String,
    balance: rust_decimal::Decimal,
}

async fn supervise(
    settings: Settings,
    http: reqwest::Client,
    mut intents: watch::Receiver<Intent>,
    mut dismissals: mpsc::Receiver<Dismiss>,
    board: watch::Sender<Board>,
) {
    let venues = Venues::new(&settings);
    let mut steps = Steps::empty();
    let mut steps_loaded = false;
    let mut rows = Vec::new();
    let mut notices = Vec::new();
    let mut muted = Vec::new();
    let mut in_flight: HashMap<PairKey, AttemptId> = HashMap::new();
    let (notes_tx, mut notes_rx) = mpsc::channel(64);

    loop {
        tokio::select! {
            changed = intents.changed() => {
                if changed.is_err() {
                    break;
                }
                let intent = intents.borrow_and_update().clone();
                if !steps_loaded && !intent.legs.is_empty() {
                    steps = Steps::load(
                        &http,
                        settings.exchanges.url(ExchangeName::Wallex),
                        settings.exchanges.url(ExchangeName::Bitpin),
                    ).await;
                    steps_loaded = true;
                }
                consider(
                    &intent,
                    &venues,
                    &http,
                    &steps,
                    &mut notices,
                    &mut muted,
                    &mut in_flight,
                    &notes_tx,
                ).await;
                publish(&board, &rows, &notices);
            }
            Some(dismiss) = dismissals.recv() => {
                dismiss_notice(&dismiss, &mut notices, &mut muted);
                publish(&board, &rows, &notices);
            }
            Some(note) = notes_rx.recv() => {
                match note {
                    Note::Orders(orders) => upsert(&mut rows, orders),
                    Note::Finished { key, attempt } => {
                        if in_flight.get(&key) == Some(&attempt) {
                            in_flight.remove(&key);
                        }
                    }
                }
                publish(&board, &rows, &notices);
            }
        }
    }
}

async fn consider(
    intent: &Intent,
    venues: &Venues,
    http: &reqwest::Client,
    steps: &Steps,
    notices: &mut Vec<Notice>,
    muted: &mut Vec<Mute>,
    in_flight: &mut HashMap<PairKey, AttemptId>,
    notes: &mpsc::Sender<Note>,
) {
    let mut chosen = Vec::new();
    let mut seen = HashSet::new();
    for leg in &intent.legs {
        let key = execute::pair_key(&intent.market, leg.buy, leg.sell);
        if !seen.insert(key.clone()) || in_flight.contains_key(&key) {
            continue;
        }
        chosen.push((key, leg.clone()));
    }

    let mut needed = HashSet::new();
    for (_, leg) in &chosen {
        needed.insert(leg.buy);
        needed.insert(leg.sell);
    }
    let mut wallets = HashMap::new();
    let mut failed = HashSet::new();
    for name in needed {
        // ponytail: Nobitex allows 20 wallet reads a minute and the panel already
        // polls every 5s. A rejected read skips the trade. Upgrade: reuse a snapshot
        // younger than a second instead of reading again.
        match venues.get(name).get_wallet_data(http).await {
            Ok(wallet) => {
                wallets.insert(name, wallet);
            }
            Err(_) => {
                failed.insert(name);
            }
        }
    }
    muted.retain(|mute| {
        wallets.get(&mute.exchange).is_none_or(|wallet| {
            execute::coin_free(wallet, &mute.coin) == mute.balance
        })
    });

    let mut next = Vec::new();
    for (key, leg) in chosen {
        if failed.contains(&leg.buy) || failed.contains(&leg.sell) {
            continue;
        }
        let sell = wallets.get(&leg.sell).expect("read or failed");
        let buy = wallets.get(&leg.buy).expect("read or failed");
        let sized = execute::size_leg(
            &leg,
            &intent.market,
            execute::coin_free(sell, &intent.market.base.symbol),
            execute::coin_free(buy, &intent.market.quote.symbol),
        );
        if sized.amount <= rust_decimal::Decimal::ZERO {
            push_notices(&sized.empty, &wallets, muted, &mut next);
            continue;
        }
        let amount = execute::fit(
            sized.amount,
            leg.ask,
            leg.bid,
            steps.get(leg.buy, &intent.market),
            steps.get(leg.sell, &intent.market),
        );
        let Some(amount) = amount else {
            continue;
        };
        let attempt = uuid_now();
        in_flight.insert(key.clone(), attempt);
        let http = http.clone();
        let buy_at = venues.get(leg.buy);
        let sell_at = venues.get(leg.sell);
        let market = intent.market.clone();
        let notes = notes.clone();
        tokio::spawn(async move {
            let (tx, mut rx) = mpsc::channel(8);
            let notes_forward = notes.clone();
            let forward = tokio::spawn(async move {
                while let Some(orders) = rx.recv().await {
                    if notes_forward.send(Note::Orders(orders)).await.is_err() {
                        break;
                    }
                }
            });
            run_attempt(&http, &buy_at, &sell_at, &market, &leg, amount, attempt, &tx).await;
            drop(tx);
            let _ = forward.await;
            let _ = notes.send(Note::Finished { key, attempt }).await;
        });
    }
    *notices = next;
}

fn uuid_now() -> AttemptId {
    AttemptId::now_v7()
}

fn push_notices(
    empty: &[(ExchangeName, String)],
    wallets: &HashMap<ExchangeName, Wallet>,
    muted: &[Mute],
    notices: &mut Vec<Notice>,
) {
    for (exchange, coin) in empty {
        let Some(wallet) = wallets.get(exchange) else {
            continue;
        };
        let balance = execute::coin_free(wallet, coin);
        let hidden = muted.iter().any(|mute| {
            mute.exchange == *exchange && mute.coin == *coin && mute.balance == balance
        });
        let listed = notices.iter().any(|notice| notice.exchange == *exchange && notice.coin == *coin);
        if hidden || listed {
            continue;
        }
        notices.push(Notice {
            exchange: *exchange,
            coin: coin.clone(),
            balance,
        });
    }
}

fn dismiss_notice(dismiss: &Dismiss, notices: &mut Vec<Notice>, muted: &mut Vec<Mute>) {
    let Some(index) = notices.iter().position(|notice| {
        format!("{:?}", notice.exchange) == dismiss.exchange && notice.coin == dismiss.coin
    }) else {
        return;
    };
    let notice = notices.remove(index);
    muted.push(Mute {
        exchange: notice.exchange,
        coin: notice.coin,
        balance: notice.balance,
    });
}

fn upsert(rows: &mut Vec<ExecRow>, orders: [Order; 2]) {
    let time = rows
        .iter()
        .find(|row| row.attempt_id == orders[0].attempt_id)
        .map(|row| row.time.clone())
        .unwrap_or_else(execute::clock);
    for order in orders {
        let next = execute::exec_row(&order, &time);
        if let Some(row) = rows.iter_mut().find(|row| {
            row.attempt_id == next.attempt_id && row.exchange == next.exchange
        }) {
            *row = next;
        } else {
            rows.push(next);
        }
    }
}

fn publish(board: &watch::Sender<Board>, rows: &[ExecRow], notices: &[Notice]) {
    board.send_replace(Board {
        rows: rows.to_vec(),
        notices: notices.to_vec(),
    });
}
