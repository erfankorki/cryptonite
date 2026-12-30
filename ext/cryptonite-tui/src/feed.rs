use std::collections::HashSet;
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
use cryptonite::engine::{Leg, rebalance::{self, ChargeQuote}};
use crate::reservations::{self, Reservations, WalletPrint, WalletPrints};
use tokio::time::Instant;
use cryptonite::exchange::{
    ExchangeClient, ExchangeError, stream, QuotePrices, Steps, WalletData, run_attempt, run_leg, run_charge_leg,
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
        plan_id: String,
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
                    selection.clone(),
                ));
                for name in ExchangeName::ALL {
                    let wallet_tx = wallet_tx.clone();
                    let wallet_watch = wallet_watch.clone();
                    let client = client.clone();
                    let exchange = ExchangeClient::from_settings(name, &settings);
                    tokio::spawn(async move {
                        loop {
                            let started = Instant::now();
                            let result = exchange.get_wallet_data(&client).await;
                            wallet_watch.send_modify(|slots| {
                                slots[name.index()] = result.as_ref().ok().cloned().map(|wallet| WalletPrint { wallet, started });
                            });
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
    mut wallet_watch: watch::Receiver<WalletPrints>,
    book_watch: Depth,
    selection: watch::Receiver<Arc<Market>>,
) {
    let config_dryrun = settings.dryrun;
    let mut latest = Intent::default();
    let mut rows = Vec::new();
    let mut notices = Vec::new();
    let mut muted = Vec::new();
    let mut in_flight = Reservations::default();
    let mut charge_plan: Option<ChargePlan> = None;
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
                if charge_plan.as_ref().is_some_and(|p| !p.matches_market(&latest.market)) { charge_plan = None; }
                if halted(config_dryrun, &halt) {
                    continue;
                }
                let wallets = reservations::fresh(&wallet_watch.borrow());
                consider(
                    &latest,
                    &book_watch,
                    &venues,
                    &http,
                    &steps,
                    &wallets,
                    &settings.trade_fees,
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
                let wallets = reservations::fresh(&wallet_watch.borrow());
                consider(
                    &latest,
                    &book_watch,
                    &venues,
                    &http,
                    &steps,
                    &wallets,
                    &settings.trade_fees,
                    &mut in_flight,
                    &mut notices,
                    &muted,
                    &notes_tx,
                    config_dryrun,
                    &halt,
                ).await;
                publish(&board, &rows, &notices);
            }
            changed = wallet_watch.changed() => {
                if changed.is_err() { break; }
                in_flight.reconcile(&wallet_watch.borrow_and_update(), &mut rows);
                publish(&board, &rows, &notices);
            }
            Some(dismiss) = dismissals.recv() => {
                dismiss_notice(&dismiss, &mut notices, &mut muted);
                publish(&board, &rows, &notices);
            }
            Some(manual) = manuals.recv() => {
                let wallets = reservations::fresh(&wallet_watch.borrow());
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
                            &wallets,
                            &settings.trade_fees,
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
                            &wallets,
                            &settings.trade_fees,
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
                        charge_plan = None;
                        let selected = selection.borrow().clone();
                        let result = if selected.base.symbol == latest.market.base.symbol && selected.quote.symbol == latest.market.quote.symbol {
                            plan_charge(&latest, &buy, &sell, &venue, &steps, &books,
                                &wallets, &settings.trade_fees, &in_flight, &venues)
                        } else { Err("market selection changed; reopen preview".into()) };
                        let ticket = result.map(|plan| {
                            let ticket = plan.ticket();
                            charge_plan = Some(plan);
                            ticket
                        });
                        let _ = reply.send(ticket);
                    }
                    Manual::ChargeExecute { plan_id, reply } => {
                        let books = current_books(&book_watch, &latest.market);
                        let result = if charge_plan.as_ref().is_some_and(|p| p.id.to_string() == plan_id && p.matches_market(&selection.borrow())) {
                            execute_charge(charge_plan.take().unwrap(), &latest, &steps, &books, &wallets,
                                &settings.trade_fees, &venues, &http, &mut in_flight, &notes_tx,
                                config_dryrun, &halt)
                        } else { Err("charge plan is missing or already used".into()) };
                        let _ = reply.send(result);
                    }
                }
            }
            Some(note) = notes_rx.recv() => {
                match note {
                    Note::Orders(orders) => { upsert(&mut rows, orders); in_flight.annotate(&mut rows); },
                    Note::Finished { key, attempt } => {
                        in_flight.finish(&key, attempt, &rows);
                        in_flight.reconcile(&wallet_watch.borrow(), &mut rows);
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
    fees: &TradeFees,
    in_flight: &mut Reservations,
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
            fees,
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
    fees: &TradeFees,
    notices: &mut Vec<Notice>,
    muted: &[Mute],
) -> Option<Decimal> {
    let buy_fee = rebalance::fee_rate(fees.fee(leg.buy));
    let sell_fee = rebalance::fee_rate(fees.fee(leg.sell));
    if !(Decimal::ZERO..Decimal::ONE).contains(&buy_fee) || !(Decimal::ZERO..Decimal::ONE).contains(&sell_fee) { return None; }
    // The order is sent at these prices, so the notional grid must use them.
    leg.ask = execute::on_tick_up(leg.ask, buy_step);
    leg.bid = execute::on_tick(leg.bid, sell_step);
    let sized = execute::size_leg(
        leg,
        market,
        execute::coin_free(sell_wallet, &market.base.symbol) / (Decimal::ONE + sell_fee),
        execute::coin_free(buy_wallet, &market.quote.symbol) / (Decimal::ONE + buy_fee),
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
            fees,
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

const CHARGE_TTL: Duration = Duration::from_secs(10);

struct ChargePlan {
    id: AttemptId,
    market: Market,
    buy: ExchangeName,
    sell: ExchangeName,
    quote: ChargeQuote,
    expires: Instant,
}
impl ChargePlan {
    fn matches_market(&self, market: &Market) -> bool {
        self.market.base.symbol == market.base.symbol && self.market.quote.symbol == market.quote.symbol
    }
    fn validate(&self, market: &Market, now: Instant) -> Result<(), String> {
        if now >= self.expires || !self.matches_market(market) { return Err("charge plan expired or market changed; reopen preview".into()); }
        Ok(())
    }
    fn ticket(&self) -> ChargeTicket {
        let q = &self.quote;
        ChargeTicket {
            plan_id: self.id.to_string(),
            venue: format!("{:?}", q.venue),
            side: if q.side == OrderSide::Sell { "Sell" } else { "Buy" }.into(),
            missing: if q.side == OrderSide::Sell { self.market.quote.symbol.clone() } else { self.market.base.symbol.clone() },
            base: self.market.base.symbol.clone(),
            quote: self.market.quote.symbol.clone(),
            amount: view::text(q.quantity),
            price: view::text(q.limit),
            deficit: view::text(q.deficit),
            target: view::text(q.target),
            cost: view::text(q.cost),
            budget: view::text(q.budget),
            base_delta: view::text(q.base_delta),
            quote_delta: view::text(q.quote_delta),
            expires_seconds: CHARGE_TTL.as_secs().to_string(),
        }
    }
}

fn wallet_at(wallets: &reservations::Wallets, venue: ExchangeName) -> Result<&Wallet, String> {
    wallets[venue.index()].as_ref().ok_or_else(|| format!("{venue:?} wallet unavailable or stale"))
}
fn check_funds(wallets: &reservations::Wallets, venue: ExchangeName, market: &Market,
    side: OrderSide, amount: Decimal, price: Decimal, fees: &TradeFees) -> Result<(), String> {
    let coin = if side == OrderSide::Buy { &market.quote.symbol } else { &market.base.symbol };
    let fee = rebalance::fee_rate(fees.fee(venue));
    if !(Decimal::ZERO..Decimal::ONE).contains(&fee) { return Err("invalid fee configuration".into()); }
    let required = rebalance::debit(side, amount, price, fee);
    if execute::coin_free(wallet_at(wallets, venue)?, coin) < required { return Err(format!("{venue:?} insufficient {coin} including fee reserve")); }
    Ok(())
}
fn plan_charge(
    intent: &Intent, buy: &str, sell: &str, venue: &str, steps: &Steps,
    books: &[Option<OrderBook>; ExchangeName::COUNT], wallets: &reservations::Wallets,
    fees: &TradeFees, in_flight: &Reservations, venues: &Venues,
) -> Result<ChargePlan, String> {
    let buy = view::parse_exchange(buy).ok_or("unknown buy exchange")?;
    let sell = view::parse_exchange(sell).ok_or("unknown sell exchange")?;
    let venue = view::parse_exchange(venue).ok_or("unknown charge exchange")?;
    let mut leg = intent.legs.iter().find(|l| l.buy == buy && l.sell == sell).cloned().ok_or("opportunity is gone")?;
    let market = &intent.market;
    let key = execute::pair_key(market, buy, sell);
    in_flight.check(&key, market, &[buy, sell])?;
    if !books[buy.index()].as_ref().is_some_and(|b| b.asks.iter().any(|l| l.price == leg.ask && l.quantity >= leg.amount))
        || !books[sell.index()].as_ref().is_some_and(|b| b.bids.iter().any(|l| l.price == leg.bid && l.quantity >= leg.amount)) {
        return Err("opportunity depth changed".into());
    }
    let buy_step = steps.get(buy, market);
    let sell_step = steps.get(sell, market);
    if (buy != ExchangeName::Nobitex && buy_step.is_none()) || (sell != ExchangeName::Nobitex && sell_step.is_none()) {
        return Err("venue size rules unavailable; reload market before charging".into());
    }
    leg.ask = execute::on_tick_up(leg.ask, buy_step);
    leg.bid = execute::on_tick(leg.bid, sell_step);
    let buy_wallet = wallet_at(wallets, buy)?;
    let sell_wallet = wallet_at(wallets, sell)?;
    let wallet = wallet_at(wallets, venue)?;
    let book = books[venue.index()].as_ref().ok_or("charge book unavailable")?;
    let quote = rebalance::charge_quote(&leg, venue, book,
        execute::coin_free(buy_wallet, &market.quote.symbol), execute::coin_free(sell_wallet, &market.base.symbol),
        execute::coin_free(wallet, if venue == buy { &market.base.symbol } else { &market.quote.symbol }),
        rebalance::fee_rate(fees.fee(buy)), rebalance::fee_rate(fees.fee(sell)), buy_step, sell_step)?;
    venues.get(venue).validate_limit(market, quote.side, quote.quantity, quote.limit).map_err(|e| e.to_string())?;
    venues.get(buy).validate_limit(market, OrderSide::Buy, quote.target, leg.ask).map_err(|e| e.to_string())?;
    venues.get(sell).validate_limit(market, OrderSide::Sell, quote.target, leg.bid).map_err(|e| e.to_string())?;
    Ok(ChargePlan { id: uuid_now(), market: market.clone(), buy, sell, quote, expires: Instant::now() + CHARGE_TTL })
}
fn execute_charge(
    plan: ChargePlan, intent: &Intent, steps: &Steps, books: &[Option<OrderBook>; ExchangeName::COUNT],
    wallets: &reservations::Wallets, fees: &TradeFees, venues: &Venues, http: &reqwest::Client,
    in_flight: &mut Reservations, notes: &mpsc::Sender<Note>, config_dryrun: bool, halt: &watch::Receiver<bool>,
) -> Result<(), String> {
    if !halted(config_dryrun, halt) { return Err("dry run is off".into()); }
    plan.validate(&intent.market, Instant::now())?;
    let fresh = plan_charge(intent, &format!("{:?}", plan.buy), &format!("{:?}", plan.sell),
        &format!("{:?}", plan.quote.venue), steps, books, wallets, fees, in_flight, venues)?;
    if fresh.quote != plan.quote { return Err("charge terms changed; reopen preview".into()); }
    let q = plan.quote;
    let wallet = wallet_at(wallets, q.venue)?;
    let key = execute::pair_key(&plan.market, plan.buy, plan.sell);
    launch_leg(venues, http, &plan.market, q.venue, q.side, q.quantity, q.limit, key,
        in_flight, notes, Some((q, wallet)))
}

fn execute_manual(
    intent: &Intent,
    books: &[Option<OrderBook>; ExchangeName::COUNT],
    buy: &str,
    sell: &str,
    amount: &str,
    buy_price: &str,
    sell_price: &str,
    wallets: &reservations::Wallets,
    fees: &TradeFees,
    venues: &Venues,
    http: &reqwest::Client,
    in_flight: &mut Reservations,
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
    check_funds(wallets, buy_name, &intent.market, OrderSide::Buy, amount, ask, fees)?;
    check_funds(wallets, sell_name, &intent.market, OrderSide::Sell, amount, bid, fees)?;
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
    in_flight: &mut Reservations,
    notes: &mpsc::Sender<Note>,
) -> Result<(), String> {
    let buy_at = venues.get(leg.buy);
    let sell_at = venues.get(leg.sell);
    buy_at.validate_limit(market, OrderSide::Buy, amount, leg.ask).map_err(|e| e.to_string())?;
    sell_at.validate_limit(market, OrderSide::Sell, amount, leg.bid).map_err(|e| e.to_string())?;
    let attempt = uuid_now();
    in_flight.reserve(key.clone(), attempt, market, &[leg.buy, leg.sell], None)?;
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
    wallets: &reservations::Wallets,
    fees: &TradeFees,
    venues: &Venues,
    http: &reqwest::Client,
    in_flight: &mut Reservations,
    notes: &mpsc::Sender<Note>,
) -> Result<(), String> {
    let attempt = AttemptId::parse_str(attempt_id).map_err(|_| "order is gone".to_string())?;
    let name = view::parse_exchange(exchange).ok_or_else(|| format!("unknown exchange {exchange}"))?;
    let row = rows
        .iter()
        .find(|row| row.attempt_id == attempt && row.exchange == name)
        .ok_or_else(|| "order is gone".to_string())?;
    if row.rebalance.is_some() { return Err("reopen charge preview for remaining deficit".into()); }
    let remaining = retry_amount(row)?;
    check_funds(wallets, name, &row.market, row.side, remaining, row.price, fees)?;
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
        None,
    )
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
    in_flight: &mut Reservations,
    notes: &mpsc::Sender<Note>,
    charge: Option<(ChargeQuote, &Wallet)>,
) -> Result<(), String> {
    let attempt = uuid_now();
    venues.get(name).validate_limit(market, side, amount, price).map_err(|e| e.to_string())?;
    let is_charge = charge.is_some();
    in_flight.reserve(key.clone(), attempt, market, &[name], charge)?;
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
        if is_charge { run_charge_leg(&http, &venue, &market, side, amount, price, attempt, &tx).await; }
        else { run_leg(&http, &venue, &market, side, amount, price, attempt, &tx).await; }
        drop(tx);
        let _ = forward.await;
        let _ = notes.send(Note::Finished { key, attempt }).await;
    });
    Ok(())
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
        assert_eq!(Decimal::from_str(&ticket(&wallets).amount).unwrap().round_dp(2), Decimal::new(498, 2));
        wallets[sell.index()] = None;
        assert_eq!(ticket(&wallets).amount, "0");
    }

    #[test]
    fn charge_plan_is_bound_to_market_and_deadline() {
        let market = intent().market;
        let quote = ChargeQuote {
            venue: ExchangeName::Nobitex, side: OrderSide::Buy, quantity: 1.into(), limit: 1.into(),
            target: 1.into(), deficit: 1.into(), reference: 1.into(), cost: Decimal::ZERO,
            budget: 1.into(), quote_delta: (-1).into(), base_delta: 1.into(),
        };
        let now = Instant::now();
        let plan = ChargePlan { id: uuid_now(), market: market.clone(), buy: ExchangeName::AbanTether,
            sell: ExchangeName::Nobitex, quote, expires: now + CHARGE_TTL };
        assert!(plan.validate(&market, now).is_ok());
        let mut other = market.clone();
        other.quote.symbol = "USDT".into();
        assert!(plan.validate(&other, now).is_err());
        assert!(plan.validate(&market, now + CHARGE_TTL).is_err());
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
            rebalance: None,
        };
        assert_eq!(retry_amount(&row).unwrap(), Decimal::from(6));
        row.status = OrderStatus::Open;
        assert!(retry_amount(&row).is_err());
        row.status = OrderStatus::Cancelled;
        row.filled = Decimal::ZERO;
        assert_eq!(retry_amount(&row).unwrap(), Decimal::TEN);
    }
}
