use std::collections::{HashMap, HashSet};
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use cryptonite::config::{Settings, TradeFees};
use cryptonite::engine::domain::models::{
    ExchangeName, Market, Order, OrderBook, OrderSide, OrderStatus, Wallet,
};
use cryptonite::engine::execute::{
    self, AttemptId, ExecRow, Intent, Notice, PairKey,
};
use cryptonite::engine::Leg;
use cryptonite::exchange::{
    ExchangeClient, ExchangeError, stream, QuotePrices, Steps, WalletData, run_attempt, run_leg,
};
use rust_decimal::Decimal;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;

use crate::view::{self, ChargeTicket, ManualTicket};

pub struct Update {
    pub market: Arc<Market>,
    pub snapshots: [stream::Snapshot; ExchangeName::COUNT],
}

type Depth = watch::Receiver<Option<Arc<Update>>>;

fn current_books(depth: &Depth, market: &Market) -> [Option<OrderBook>; ExchangeName::COUNT] {
    let latest = depth.borrow();
    let Some(update) = latest.as_ref().filter(|u| {
        u.market.base.symbol == market.base.symbol && u.market.quote.symbol == market.quote.symbol
    }) else {
        return [const { None }; ExchangeName::COUNT];
    };
    std::array::from_fn(|i| update.snapshots[i].current().cloned())
}

pub struct WalletUpdate {
    pub name: ExchangeName,
    pub result: Result<Wallet, ExchangeError>,
}

pub struct StatsUpdate {
    pub name: ExchangeName,
    pub result: Result<QuotePrices, ExchangeError>,
}

const WALLET_POLL_EVERY: Duration = Duration::from_secs(10);
const STATS_POLL_EVERY: Duration = Duration::from_secs(8);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

pub struct Boards {
    pub books: Depth,
    pub wallets: mpsc::Receiver<WalletUpdate>,
    pub stats: mpsc::Receiver<StatsUpdate>,
    pub executions: watch::Receiver<Board>,
    pub intents: watch::Sender<Intent>,
    pub dismiss: mpsc::Sender<Dismiss>,
    pub halt: watch::Sender<bool>,
    pub manual: mpsc::Sender<Manual>,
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

pub enum Manual {
    Preview {
        buy: String,
        sell: String,
        reply: std::sync::mpsc::Sender<Result<ManualTicket, String>>,
    },
    Execute {
        buy: String,
        sell: String,
        amount: String,
        buy_price: String,
        sell_price: String,
        reply: std::sync::mpsc::Sender<Result<(), String>>,
    },
    Retry {
        attempt_id: String,
        exchange: String,
        reply: std::sync::mpsc::Sender<Result<(), String>>,
    },
    ChargePreview {
        buy: String,
        sell: String,
        venue: String,
        reply: std::sync::mpsc::Sender<Result<ChargeTicket, String>>,
    },
    ChargeExecute {
        buy: String,
        sell: String,
        venue: String,
        amount: String,
        price: String,
        reply: std::sync::mpsc::Sender<Result<(), String>>,
    },
}

pub fn start(
    settings: Settings,
    mut selection: watch::Receiver<Arc<Market>>,
    totals_open: watch::Receiver<bool>,
) -> std::io::Result<Boards> {
    let (tx, rx) = watch::channel(None);
    let book_rx_exec = rx.clone();
    let (wallet_tx, wallet_rx) = mpsc::channel(8);
    let (stats_tx, stats_rx) = mpsc::channel(8);
    let (intent_tx, intent_rx) = watch::channel(Intent::default());
    let (dismiss_tx, dismiss_rx) = mpsc::channel(8);
    let (board_tx, board_rx) = watch::channel(Board::default());
    let (halt_tx, halt_rx) = watch::channel(true);
    let (manual_tx, manual_rx) = mpsc::channel(8);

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
                let venues = Venues::new(&settings);
                let trade_client = client.clone();
                let (wallet_watch, wallet_rx_exec) = watch::channel([const { None }; ExchangeName::COUNT]);
                tokio::spawn(supervise(
                    settings.clone(),
                    venues.clone(),
                    trade_client,
                    intent_rx,
                    dismiss_rx,
                    manual_rx,
                    board_tx,
                    halt_rx,
                    wallet_rx_exec,
                    book_rx_exec,
                ));
                for name in ExchangeName::ALL {
                    let wallet_tx = wallet_tx.clone();
                    let wallet_watch = wallet_watch.clone();
                    let client = client.clone();
                    let exchange = ExchangeClient::from_settings(name, &settings);
                    tokio::spawn(async move {
                        loop {
                            let result = exchange.get_wallet_data(&client).await;
                            if result.is_ok() || name == ExchangeName::AbanTether {
                                wallet_watch.send_modify(|slots| {
                                    slots[name.index()] = result.as_ref().ok().cloned();
                                });
                            }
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
                tokio::spawn(poll_stats(settings.clone(), client.clone(), stats_tx, totals_open));
                let markets = cryptonite::config::monitored_markets();
                let mut feeds = ExchangeName::ALL.map(|name| stream::subscribe(
                    venues.get(name), client.clone(), markets.clone(), selection.clone(),
                    settings.market_data.websocket(name),
                ));
                let mut tick = tokio::time::interval(Duration::from_millis(100));
                tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                loop {
                    let market = selection.borrow_and_update().clone();
                    let index = markets.iter().position(|m| m.base.symbol == market.base.symbol
                        && m.quote.symbol == market.quote.symbol).expect("known TUI market");
                    let mut refresh = true;
                    let mut expiry = None;
                    loop {
                        tokio::select! {
                            changed = selection.changed() => {
                                if changed.is_err() { return; }
                                break;
                            }
                            _ = tick.tick() => {
                                if !refresh && !expiry.is_some_and(|at| tokio::time::Instant::now() >= at) && !feeds.iter().any(|f| f[index].has_changed().unwrap_or(false)) {
                                    continue;
                                }
                                refresh = false;
                                let snapshots: [_; ExchangeName::COUNT] = std::array::from_fn(|i| feeds[i][index].borrow_and_update().clone());
                                expiry = snapshots.iter().filter_map(|s| s.expires_at()).min();
                                tx.send_replace(Some(Arc::new(Update { market: market.clone(), snapshots })));
                            }
                        }
                    }
                }
            });
        })?;

    Ok(Boards {
        books: rx,
        wallets: wallet_rx,
        stats: stats_rx,
        executions: board_rx,
        intents: intent_tx,
        dismiss: dismiss_tx,
        halt: halt_tx,
        manual: manual_tx,
    })
}

async fn poll_stats(
    settings: Settings,
    client: reqwest::Client,
    stats_tx: mpsc::Sender<StatsUpdate>,
    mut totals_open: watch::Receiver<bool>,
) {
    loop {
        while !*totals_open.borrow() {
            if totals_open.changed().await.is_err() {
                return;
            }
        }
        let mut polls = JoinSet::new();
        for name in ExchangeName::ALL {
            let stats_tx = stats_tx.clone();
            let client = client.clone();
            let exchange = ExchangeClient::from_settings(name, &settings);
            let mut open = totals_open.clone();
            polls.spawn(async move {
                loop {
                    if !*open.borrow() {
                        break;
                    }
                    let result = exchange.get_quote_prices(&client).await;
                    if stats_tx.send(StatsUpdate { name, result }).await.is_err() {
                        break;
                    }
                    tokio::select! {
                        _ = tokio::time::sleep(STATS_POLL_EVERY) => {}
                        changed = open.changed() => {
                            if changed.is_err() || !*open.borrow() {
                                break;
                            }
                        }
                    }
                }
            });
        }
        loop {
            if totals_open.changed().await.is_err() {
                polls.abort_all();
                return;
            }
            if !*totals_open.borrow() {
                polls.abort_all();
                break;
            }
        }
    }
}

enum Note {
    Orders(Vec<Order>),
    Finished { key: PairKey, attempt: AttemptId },
}

#[derive(Clone)]
struct Venues([Arc<ExchangeClient>; ExchangeName::COUNT]);

impl Venues {
    fn new(settings: &Settings) -> Self {
        Self(ExchangeName::ALL.map(|name| Arc::new(ExchangeClient::from_settings(name, settings))))
    }

    fn get(&self, name: ExchangeName) -> Arc<ExchangeClient> {
        Arc::clone(&self.0[name.index()])
    }
}

struct Mute {
    exchange: ExchangeName,
    coin: String,
    balance: rust_decimal::Decimal,
}

fn halted(config_dryrun: bool, halt: &watch::Receiver<bool>) -> bool {
    config_dryrun || *halt.borrow()
}

async fn supervise(
    settings: Settings,
    venues: Venues,
    http: reqwest::Client,
    mut intents: watch::Receiver<Intent>,
    mut dismissals: mpsc::Receiver<Dismiss>,
    mut manuals: mpsc::Receiver<Manual>,
    board: watch::Sender<Board>,
    mut halt: watch::Receiver<bool>,
    wallet_watch: watch::Receiver<[Option<Wallet>; ExchangeName::COUNT]>,
    book_watch: Depth,
) {
    let config_dryrun = settings.dryrun;
    let mut latest = Intent::default();
    let mut rows = Vec::new();
    let mut notices = Vec::new();
    let mut muted = Vec::new();
    let mut in_flight: HashMap<PairKey, AttemptId> = HashMap::new();
    let (notes_tx, mut notes_rx) = mpsc::channel(64);
    let steps = Steps::load(
        &http,
        settings.exchanges.url(ExchangeName::Wallex),
        settings.exchanges.url(ExchangeName::Bitpin),
        settings.exchanges.public_url(ExchangeName::Ramzinex),
        settings.exchanges.url(ExchangeName::Tabdeal),
    )
    .await
    .with_abantether(&venues.get(ExchangeName::AbanTether));

    loop {
        tokio::select! {
            changed = intents.changed() => {
                if changed.is_err() {
                    break;
                }
                latest = intents.borrow_and_update().clone();
                if halted(config_dryrun, &halt) {
                    continue;
                }
                let wallets = wallet_watch.borrow().clone();
                consider(
                    &latest,
                    &book_watch,
                    &venues,
                    &http,
                    &steps,
                    &wallets,
                    &mut in_flight,
                    &mut notices,
                    &muted,
                    &notes_tx,
                    config_dryrun,
                    &halt,
                ).await;
                publish(&board, &rows, &notices);
            }
            changed = halt.changed() => {
                if changed.is_err() {
                    break;
                }
                halt.borrow_and_update();
                if halted(config_dryrun, &halt) {
                    continue;
                }
                let wallets = wallet_watch.borrow().clone();
                consider(
                    &latest,
                    &book_watch,
                    &venues,
                    &http,
                    &steps,
                    &wallets,
                    &mut in_flight,
                    &mut notices,
                    &muted,
                    &notes_tx,
                    config_dryrun,
                    &halt,
                ).await;
                publish(&board, &rows, &notices);
            }
            Some(dismiss) = dismissals.recv() => {
                dismiss_notice(&dismiss, &mut notices, &mut muted);
                publish(&board, &rows, &notices);
            }
            Some(manual) = manuals.recv() => {
                let wallets = wallet_watch.borrow().clone();
                match manual {
                    Manual::Preview { buy, sell, reply } => {
                        let ticket = preview_manual(
                            &latest,
                            &buy,
                            &sell,
                            &steps,
                            &wallets,
                            &settings.trade_fees,
                            &mut notices,
                            &muted,
                        );
                        if ticket.is_ok() {
                            publish(&board, &rows, &notices);
                        }
                        let _ = reply.send(ticket);
                    }
                    Manual::Execute {
                        buy,
                        sell,
                        amount,
                        buy_price,
                        sell_price,
                        reply,
                    } => {
                        let result = execute_manual(
                            &latest,
                            &current_books(&book_watch, &latest.market),
                            &buy,
                            &sell,
                            &amount,
                            &buy_price,
                            &sell_price,
                            &venues,
                            &http,
                            &mut in_flight,
                            &notes_tx,
                            config_dryrun,
                            &halt,
                        );
                        let _ = reply.send(result);
                    }
                    Manual::Retry {
                        attempt_id,
                        exchange,
                        reply,
                    } => {
                        let result = retry_leg(
                            &rows,
                            &attempt_id,
                            &exchange,
                            &venues,
                            &http,
                            &mut in_flight,
                            &notes_tx,
                        );
                        let _ = reply.send(result);
                    }
                    Manual::ChargePreview {
                        buy,
                        sell,
                        venue,
                        reply,
                    } => {
                        let books = current_books(&book_watch, &latest.market);
                        let ticket = preview_charge(
                            &latest,
                            &buy,
                            &sell,
                            &venue,
                            &steps,
                            &books,
                            &settings.trade_fees,
                        );
                        let _ = reply.send(ticket);
                    }
                    Manual::ChargeExecute {
                        buy,
                        sell,
                        venue,
                        amount,
                        price,
                        reply,
                    } => {
                        let books = current_books(&book_watch, &latest.market);
                        let result = execute_charge(
                            &latest,
                            &buy,
                            &sell,
                            &venue,
                            &amount,
                            &price,
                            &steps,
                            &books,
                            &venues,
                            &http,
                            &mut in_flight,
                            &notes_tx,
                            config_dryrun,
                            &halt,
                        );
                        let _ = reply.send(result);
                    }
                }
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
    depth: &Depth,
    venues: &Venues,
    http: &reqwest::Client,
    steps: &Steps,
    wallets: &[Option<Wallet>; ExchangeName::COUNT],
    in_flight: &mut HashMap<PairKey, AttemptId>,
    notices: &mut Vec<Notice>,
    muted: &[Mute],
    notes: &mpsc::Sender<Note>,
    config_dryrun: bool,
    halt: &watch::Receiver<bool>,
) {
    if halted(config_dryrun, halt) {
        return;
    }
    notices.retain(|notice| {
        wallets[notice.exchange.index()]
            .as_ref()
            .map(|wallet| execute::coin_free(wallet, &notice.coin) <= Decimal::ZERO)
            .unwrap_or(true)
    });
    let mut chosen = Vec::new();
    let mut seen = HashSet::new();
    let books = current_books(depth, &intent.market);
    for leg in &intent.legs {
        if !books[leg.buy.index()].as_ref().is_some_and(|b| b.asks.iter().any(|l| l.price == leg.ask && l.quantity >= leg.amount))
            || !books[leg.sell.index()].as_ref().is_some_and(|b| b.bids.iter().any(|l| l.price == leg.bid && l.quantity >= leg.amount)) {
            continue;
        }
        let key = execute::pair_key(&intent.market, leg.buy, leg.sell);
        if !seen.insert(key.clone()) || in_flight.contains_key(&key) {
            continue;
        }
        chosen.push((key, leg.clone()));
    }

    for (key, mut leg) in chosen {
        if halted(config_dryrun, halt) {
            return;
        }
        let Some(buy_wallet) = wallets[leg.buy.index()].as_ref() else {
            continue;
        };
        let Some(sell_wallet) = wallets[leg.sell.index()].as_ref() else {
            continue;
        };
        let buy_step = steps.get(leg.buy, &intent.market);
        let sell_step = steps.get(leg.sell, &intent.market);
        let Some(amount) = sized_amount(
            &mut leg,
            &intent.market,
            buy_wallet,
            sell_wallet,
            buy_step,
            sell_step,
            notices,
            muted,
        ) else {
            continue;
        };
        if let Err(err) = launch_attempt(
            venues,
            http,
            &intent.market,
            leg,
            amount,
            key,
            in_flight,
            notes,
        ) {
            cryptonite::exchange::request_log::reason(ExchangeName::AbanTether, err);
        }
    }
}

fn sized_amount(
    leg: &mut Leg,
    market: &Market,
    buy_wallet: &Wallet,
    sell_wallet: &Wallet,
    buy_step: Option<execute::Step>,
    sell_step: Option<execute::Step>,
    notices: &mut Vec<Notice>,
    muted: &[Mute],
) -> Option<Decimal> {
    // The order is sent at these prices, so the notional grid must use them.
    leg.ask = execute::on_tick(leg.ask, buy_step);
    leg.bid = execute::on_tick(leg.bid, sell_step);
    let sized = execute::size_leg(
        leg,
        market,
        execute::coin_free(sell_wallet, &market.base.symbol),
        execute::coin_free(buy_wallet, &market.quote.symbol),
    );
    if sized.amount <= Decimal::ZERO {
        for (exchange, coin) in sized.empty {
            remember_empty(notices, muted, exchange, coin);
        }
        return None;
    }
    execute::fit(sized.amount, leg.ask, leg.bid, buy_step, sell_step)
}

fn preview_manual(
    intent: &Intent,
    buy: &str,
    sell: &str,
    steps: &Steps,
    wallets: &[Option<Wallet>; ExchangeName::COUNT],
    fees: &TradeFees,
    notices: &mut Vec<Notice>,
    muted: &[Mute],
) -> Result<ManualTicket, String> {
    let buy_name = view::parse_exchange(buy).ok_or_else(|| format!("unknown exchange {buy}"))?;
    let sell_name = view::parse_exchange(sell).ok_or_else(|| format!("unknown exchange {sell}"))?;
    let mut leg = intent
        .legs
        .iter()
        .find(|leg| leg.buy == buy_name && leg.sell == sell_name)
        .cloned()
        .ok_or_else(|| "opportunity is gone".to_string())?;
    let buy_step = steps.get(leg.buy, &intent.market);
    let sell_step = steps.get(leg.sell, &intent.market);
    let amount = match (
        wallets[leg.buy.index()].as_ref(),
        wallets[leg.sell.index()].as_ref(),
    ) {
        (Some(buy_wallet), Some(sell_wallet)) => sized_amount(
            &mut leg,
            &intent.market,
            buy_wallet,
            sell_wallet,
            buy_step,
            sell_step,
            notices,
            muted,
        )
        .unwrap_or(Decimal::ZERO),
        _ => {
            leg.ask = execute::on_tick(leg.ask, buy_step);
            leg.bid = execute::on_tick(leg.bid, sell_step);
            Decimal::ZERO
        }
    };
    Ok(ManualTicket {
        buy: format!("{:?}", leg.buy),
        sell: format!("{:?}", leg.sell),
        base: intent.market.base.symbol.clone(),
        quote: intent.market.quote.symbol.clone(),
        amount: view::text(amount),
        buy_price: view::text(leg.ask),
        sell_price: view::text(leg.bid),
        buy_total: view::text(amount * leg.ask),
        sell_total: view::text(amount * leg.bid),
        fee_cost: view::text(fees.fee(leg.buy) + fees.fee(leg.sell)),
    })
}

fn preview_charge(
    intent: &Intent,
    buy: &str,
    sell: &str,
    venue: &str,
    steps: &Steps,
    books: &[Option<OrderBook>; ExchangeName::COUNT],
    fees: &TradeFees,
) -> Result<ChargeTicket, String> {
    let buy_name = view::parse_exchange(buy).ok_or_else(|| format!("unknown exchange {buy}"))?;
    let sell_name = view::parse_exchange(sell).ok_or_else(|| format!("unknown exchange {sell}"))?;
    let venue_name = view::parse_exchange(venue).ok_or_else(|| format!("unknown exchange {venue}"))?;
    let leg = intent
        .legs
        .iter()
        .find(|leg| leg.buy == buy_name && leg.sell == sell_name)
        .ok_or_else(|| "opportunity is gone".to_string())?;
    let buy_side = venue_name == leg.buy;
    if !buy_side && venue_name != leg.sell {
        return Err("venue is not in this opportunity".into());
    }
    let missing = if buy_side {
        &intent.market.quote.symbol
    } else {
        &intent.market.base.symbol
    };
    let book = books[venue_name.index()].as_ref();
    let step = steps.get(venue_name, &intent.market);
    let fill = if buy_side {
        let bids = book.map(|book| book.bids.as_slice()).unwrap_or_default();
        execute::charge_sell(bids, leg.amount, leg.ask, leg.net_percent, step)
    } else {
        let asks = book.map(|book| book.asks.as_slice()).unwrap_or_default();
        execute::charge_buy(asks, leg.amount, leg.bid, leg.net_percent, step)
    };
    Ok(ChargeTicket {
        buy: format!("{:?}", leg.buy),
        sell: format!("{:?}", leg.sell),
        venue: format!("{venue_name:?}"),
        side: if buy_side { "Sell" } else { "Buy" }.into(),
        missing: missing.clone(),
        base: intent.market.base.symbol.clone(),
        quote: intent.market.quote.symbol.clone(),
        amount: view::text(fill.amount),
        price: view::text(fill.price),
        total: view::text(fill.amount * fill.price),
        fee: view::text(fees.fee(venue_name)),
        cap_percent: view::text(execute::charge_cap_percent(leg.net_percent)),
        bid: view::text(if buy_side { leg.ask } else { leg.bid }),
        detail: fill.detail,
        can_execute: fill.amount > Decimal::ZERO,
    })
}

fn execute_charge(
    intent: &Intent,
    buy: &str,
    sell: &str,
    venue: &str,
    amount: &str,
    price: &str,
    steps: &Steps,
    books: &[Option<OrderBook>; ExchangeName::COUNT],
    venues: &Venues,
    http: &reqwest::Client,
    in_flight: &mut HashMap<PairKey, AttemptId>,
    notes: &mpsc::Sender<Note>,
    config_dryrun: bool,
    halt: &watch::Receiver<bool>,
) -> Result<(), String> {
    if !halted(config_dryrun, halt) {
        return Err("dry run is off".into());
    }
    let buy_name = view::parse_exchange(buy).ok_or_else(|| format!("unknown exchange {buy}"))?;
    let sell_name = view::parse_exchange(sell).ok_or_else(|| format!("unknown exchange {sell}"))?;
    let venue_name = view::parse_exchange(venue).ok_or_else(|| format!("unknown exchange {venue}"))?;
    let amount = parse_positive(amount, "amount")?;
    let price = parse_positive(price, "price")?;
    let key = execute::pair_key(&intent.market, buy_name, sell_name);
    if in_flight.contains_key(&key) {
        return Err("pair is already in flight".into());
    }
    let leg = intent
        .legs
        .iter()
        .find(|leg| leg.buy == buy_name && leg.sell == sell_name)
        .ok_or_else(|| "opportunity is gone".to_string())?;
    let buy_side = venue_name == leg.buy;
    if !buy_side && venue_name != leg.sell {
        return Err("venue is not in this opportunity".into());
    }
    let book = books[venue_name.index()]
        .as_ref()
        .ok_or_else(|| "book is not ready".to_string())?;
    let step = steps.get(venue_name, &intent.market);
    if buy_side {
        execute::charge_sell_ok(&book.bids, amount, price, leg.ask, leg.net_percent, step)?;
    } else {
        execute::charge_ok(&book.asks, amount, price, leg.bid, leg.net_percent, step)?;
    }
    launch_leg(
        venues,
        http,
        &intent.market,
        venue_name,
        if buy_side {
            OrderSide::Sell
        } else {
            OrderSide::Buy
        },
        amount,
        price,
        key,
        in_flight,
        notes,
    );
    Ok(())
}

fn execute_manual(
    intent: &Intent,
    books: &[Option<OrderBook>; ExchangeName::COUNT],
    buy: &str,
    sell: &str,
    amount: &str,
    buy_price: &str,
    sell_price: &str,
    venues: &Venues,
    http: &reqwest::Client,
    in_flight: &mut HashMap<PairKey, AttemptId>,
    notes: &mpsc::Sender<Note>,
    config_dryrun: bool,
    halt: &watch::Receiver<bool>,
) -> Result<(), String> {
    if !halted(config_dryrun, halt) {
        return Err("dry run is off".into());
    }
    let buy_name = view::parse_exchange(buy).ok_or_else(|| format!("unknown exchange {buy}"))?;
    let sell_name = view::parse_exchange(sell).ok_or_else(|| format!("unknown exchange {sell}"))?;
    let amount = parse_positive(amount, "amount")?;
    let ask = parse_positive(buy_price, "buy price")?;
    let bid = parse_positive(sell_price, "sell price")?;
    if !books[buy_name.index()].as_ref().is_some_and(|b| b.asks.iter().any(|l| l.price <= ask))
        || !books[sell_name.index()].as_ref().is_some_and(|b| b.bids.iter().any(|l| l.price >= bid)) {
        return Err("depth unavailable or prices changed, refresh preview".into());
    }
    let key = execute::pair_key(&intent.market, buy_name, sell_name);
    if in_flight.contains_key(&key) {
        return Err("pair is already in flight".into());
    }
    let template = intent
        .legs
        .iter()
        .find(|leg| leg.buy == buy_name && leg.sell == sell_name);
    let leg = Leg {
        buy: buy_name,
        sell: sell_name,
        amount,
        ask,
        bid,
        net_percent: template.map(|leg| leg.net_percent).unwrap_or(Decimal::ZERO),
        gain: template.map(|leg| leg.gain).unwrap_or(Decimal::ZERO),
    };
    launch_attempt(
        venues, http, &intent.market, leg, amount, key, in_flight, notes,
    )
}

fn parse_positive(text: &str, label: &str) -> Result<Decimal, String> {
    let value = Decimal::from_str(text.trim()).map_err(|_| format!("{label} is invalid"))?;
    if value <= Decimal::ZERO {
        return Err(format!("{label} must be positive"));
    }
    Ok(value)
}

fn launch_attempt(
    venues: &Venues,
    http: &reqwest::Client,
    market: &Market,
    leg: Leg,
    amount: Decimal,
    key: PairKey,
    in_flight: &mut HashMap<PairKey, AttemptId>,
    notes: &mpsc::Sender<Note>,
) -> Result<(), String> {
    let buy_at = venues.get(leg.buy);
    let sell_at = venues.get(leg.sell);
    buy_at.validate_limit(market, OrderSide::Buy, amount, leg.ask).map_err(|e| e.to_string())?;
    sell_at.validate_limit(market, OrderSide::Sell, amount, leg.bid).map_err(|e| e.to_string())?;
    let attempt = uuid_now();
    in_flight.insert(key.clone(), attempt);
    let http = http.clone();
    let market = market.clone();
    let notes = notes.clone();
    tokio::spawn(async move {
        let (tx, mut rx) = mpsc::channel::<[Order; 2]>(8);
        let notes_forward = notes.clone();
        let forward = tokio::spawn(async move {
            while let Some(orders) = rx.recv().await {
                if notes_forward.send(Note::Orders(orders.to_vec())).await.is_err() {
                    break;
                }
            }
        });
        run_attempt(&http, &buy_at, &sell_at, &market, &leg, amount, attempt, &tx).await;
        drop(tx);
        let _ = forward.await;
        let _ = notes.send(Note::Finished { key, attempt }).await;
    });
    Ok(())
}

fn uuid_now() -> AttemptId {
    AttemptId::now_v7()
}

fn remember_empty(notices: &mut Vec<Notice>, muted: &[Mute], exchange: ExchangeName, coin: String) {
    if muted
        .iter()
        .any(|mute| mute.exchange == exchange && mute.coin == coin)
        || notices
            .iter()
            .any(|notice| notice.exchange == exchange && notice.coin == coin)
    {
        return;
    }
    notices.push(Notice {
        exchange,
        coin,
        balance: Decimal::ZERO,
    });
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

fn retry_amount(row: &ExecRow) -> Result<Decimal, String> {
    if !matches!(row.status, OrderStatus::Cancelled | OrderStatus::Partial) {
        return Err("order is not failed".into());
    }
    let remaining = row.amount - row.filled;
    if remaining <= Decimal::ZERO {
        return Err("nothing left to retry".into());
    }
    Ok(remaining)
}

fn retry_leg(
    rows: &[ExecRow],
    attempt_id: &str,
    exchange: &str,
    venues: &Venues,
    http: &reqwest::Client,
    in_flight: &mut HashMap<PairKey, AttemptId>,
    notes: &mpsc::Sender<Note>,
) -> Result<(), String> {
    let attempt = AttemptId::parse_str(attempt_id).map_err(|_| "order is gone".to_string())?;
    let name = view::parse_exchange(exchange).ok_or_else(|| format!("unknown exchange {exchange}"))?;
    let row = rows
        .iter()
        .find(|row| row.attempt_id == attempt && row.exchange == name)
        .ok_or_else(|| "order is gone".to_string())?;
    let remaining = retry_amount(row)?;
    let key = attempt_key(rows, attempt, &row.market, name);
    if in_flight.contains_key(&key) {
        return Err("pair is already in flight".into());
    }
    launch_leg(
        venues,
        http,
        &row.market,
        name,
        row.side,
        remaining,
        row.price,
        key,
        in_flight,
        notes,
    );
    Ok(())
}

fn attempt_key(rows: &[ExecRow], attempt: AttemptId, market: &Market, fallback: ExchangeName) -> PairKey {
    let buy = rows
        .iter()
        .find(|row| row.attempt_id == attempt && row.side == OrderSide::Buy)
        .map(|row| row.exchange)
        .unwrap_or(fallback);
    let sell = rows
        .iter()
        .find(|row| row.attempt_id == attempt && row.side == OrderSide::Sell)
        .map(|row| row.exchange)
        .unwrap_or(fallback);
    execute::pair_key(market, buy, sell)
}

fn launch_leg(
    venues: &Venues,
    http: &reqwest::Client,
    market: &Market,
    name: ExchangeName,
    side: OrderSide,
    amount: Decimal,
    price: Decimal,
    key: PairKey,
    in_flight: &mut HashMap<PairKey, AttemptId>,
    notes: &mpsc::Sender<Note>,
) {
    let attempt = uuid_now();
    in_flight.insert(key.clone(), attempt);
    let http = http.clone();
    let venue = venues.get(name);
    let market = market.clone();
    let notes = notes.clone();
    tokio::spawn(async move {
        let (tx, mut rx) = mpsc::channel::<Order>(8);
        let notes_forward = notes.clone();
        let forward = tokio::spawn(async move {
            while let Some(order) = rx.recv().await {
                if notes_forward.send(Note::Orders(vec![order])).await.is_err() {
                    break;
                }
            }
        });
        run_leg(&http, &venue, &market, side, amount, price, attempt, &tx).await;
        drop(tx);
        let _ = forward.await;
        let _ = notes.send(Note::Finished { key, attempt }).await;
    });
}

fn upsert(rows: &mut Vec<ExecRow>, orders: Vec<Order>) {
    let Some(first) = orders.first() else {
        return;
    };
    let time = rows
        .iter()
        .find(|row| row.attempt_id == first.attempt_id)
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

#[cfg(test)]
mod tests {
    use super::*;
    use cryptonite::engine::domain::models::{Coin, WalletBalance};

    fn intent() -> Intent {
        Intent {
            market: (*crate::market("XRP".into(), "IRT".into())).clone(),
            legs: vec![Leg {
                buy: ExchangeName::AbanTether,
                sell: ExchangeName::Nobitex,
                amount: 10.into(),
                ask: 200000.into(),
                bid: 202000.into(),
                net_percent: Decimal::new(5, 1),
                gain: 10000.into(),
            }],
        }
    }

    fn wallet(exchange: ExchangeName, symbol: &str, amount: i32) -> Wallet {
        Wallet {
            exchange,
            balances: vec![WalletBalance {
                coin: Coin { symbol: symbol.into() },
                amount: amount.into(),
            }],
        }
    }

    #[test]
    fn missing_wallet_keeps_prices_and_zeroes_manual_ticket() {
        let fees = TradeFees {
            nobitex: Decimal::new(1, 1),
            wallex: Decimal::ZERO,
            bitpin: Decimal::ZERO,
            ramzinex: Decimal::ZERO,
            tabdeal: Decimal::ZERO,
            abantether: Decimal::new(4, 1),
        };
        let ticket = |wallets: &[Option<Wallet>; ExchangeName::COUNT]| {
            preview_manual(
                &intent(), "AbanTether", "Nobitex", &Steps::empty(), wallets,
                &fees, &mut Vec::new(), &[],
            ).unwrap()
        };
        let mut wallets = [const { None }; ExchangeName::COUNT];
        let buy = ExchangeName::AbanTether;
        let sell = ExchangeName::Nobitex;
        wallets[sell.index()] = Some(wallet(sell, "XRP", 8));
        let empty = ticket(&wallets);
        assert_eq!(empty.amount, "0");
        assert_eq!(empty.buy_total, "0");
        assert_eq!(empty.sell_total, "0");
        assert_eq!(empty.buy_price, "200000");
        assert_eq!(empty.sell_price, "202000");
        assert_eq!(empty.fee_cost, "0.5");
        wallets[buy.index()] = Some(wallet(buy, "IRT", 1000000));
        assert_eq!(ticket(&wallets).amount, "5");
        wallets[sell.index()] = None;
        assert_eq!(ticket(&wallets).amount, "0");
    }

    #[test]
    fn manual_retry_keeps_the_unfilled_amount_of_this_leg() {
        let mut row = ExecRow {
            attempt_id: uuid_now(),
            time: String::new(),
            exchange: ExchangeName::AbanTether,
            market: intent().market,
            side: OrderSide::Sell,
            amount: 10.into(),
            filled: 4.into(),
            price: 200000.into(),
            status: OrderStatus::Partial,
        };
        assert_eq!(retry_amount(&row).unwrap(), Decimal::from(6));
        row.status = OrderStatus::Open;
        assert!(retry_amount(&row).is_err());
        row.status = OrderStatus::Cancelled;
        row.filled = Decimal::ZERO;
        assert_eq!(retry_amount(&row).unwrap(), Decimal::TEN);
    }
}
