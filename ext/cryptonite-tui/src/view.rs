use std::collections::HashMap;
use std::str::FromStr;

use cryptonite::engine::domain::models::{
    ExchangeName, OrderBook, OrderBookItem, OrderSide, OrderStatus, Wallet,
};
use cryptonite::engine::execute::{ExecRow, Notice};
use cryptonite::engine::Leg;
use cryptonite::exchange::{ExchangeError, QuotePrices, request_log};
use nsh_core::prelude::*;
use rust_decimal::Decimal;

pub const DEPTH: usize = 10;
pub use cryptonite::config::{BASE_CURRENCIES, DEFAULT_BASE, QUOTE, QUOTES};

/// No fetch yet, rows ready to draw, or the last fetch failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PropEnum)]
pub enum Status {
    /// No fetch for this exchange has finished.
    Pending,
    /// Rows are ready to draw.
    Ready,
    /// The last fetch failed. The rows are empty.
    Failed,
}

/// One price level. Every number is decimal text.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct Level {
    pub quantity: String,
    pub price: String,
    pub total: String,
}

/// One exchange's latest book, ready to display.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct Book {
    pub exchange: String,
    pub title: String,
    pub status: Status,
    pub error: Option<String>,
    pub asks: Vec<Level>,
    pub bids: Vec<Level>,
}

/// One theoretical leg. Every number is decimal text.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct Opportunity {
    pub route: String,
    pub buy: String,
    pub sell: String,
    pub amount: String,
    pub ask: String,
    pub bid: String,
    pub net_percent: String,
    pub gain: String,
    pub above_gain_threshold: bool,
    /// Sell venue free base is zero and that wallet is ready.
    pub sell_empty: bool,
}

/// Sized buy and sell a Manual Exec dialog opens with. Every number is decimal text.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct ManualTicket {
    pub buy: String,
    pub sell: String,
    pub base: String,
    pub quote: String,
    pub amount: String,
    pub buy_price: String,
    pub sell_price: String,
    pub buy_total: String,
    pub sell_total: String,
    /// Buy fee plus sell fee, in percent points. The dialog recomputes net from this.
    pub fee_cost: String,
}

/// One taker charge that restocks an empty venue. Every number is decimal text.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct ChargeTicket {
    pub plan_id: String,
    pub venue: String,
    pub side: String,
    pub missing: String,
    pub base: String,
    pub quote: String,
    pub amount: String,
    pub price: String,
    pub deficit: String,
    pub target: String,
    pub cost: String,
    pub budget: String,
    pub base_delta: String,
    pub quote_delta: String,
    pub expires_seconds: String,

}

#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct OrderBooks {
    pub base: String,
    pub quote: String,
    pub base_currencies: Vec<String>,
    pub quote_currencies: Vec<String>,
    pub books: Vec<Book>,
    pub opportunities: Vec<Opportunity>,
}

/// One currency's balance. `amount` is decimal text.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct WalletRow {
    pub currency: String,
    pub amount: String,
}

/// One exchange's latest balances, ready to display.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct ExchangeWallet {
    pub exchange: String,
    pub title: String,
    pub status: Status,
    pub error: Option<String>,
    pub rows: Vec<WalletRow>,
}

#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct Wallets {
    pub wallets: Vec<ExchangeWallet>,
}

/// Last stats snapshot kept for one exchange while the totals dialog is open.
#[derive(Clone, Debug, Default)]
pub struct ExchangeStats {
    pub usdt: Option<HashMap<String, Decimal>>,
    pub irt: Option<HashMap<String, Decimal>>,
    pub error: Option<String>,
    pub stale: bool,
}

/// One exchange's tracked holdings valued in the selected quote.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct ExchangeTotal {
    pub exchange: String,
    pub title: String,
    pub status: Status,
    pub error: Option<String>,
    pub total: String,
    pub stale: bool,
    pub incomplete: bool,
}

#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct QuoteTotals {
    pub exchanges: Vec<ExchangeTotal>,
    pub combined: String,
    pub incomplete: bool,
}

#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct Totals {
    pub usdt: QuoteTotals,
    pub irt: QuoteTotals,
}

/// One filled or resting leg.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct ExecutionRow {
    pub attempt_id: String,
    pub time: String,
    pub exchange: String,
    pub side: String,
    pub amount: String,
    pub price: String,
    pub status: String,
    pub filled: String,
    pub rebalance: bool,
    pub accounting: String,
}

#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct ExecutionList {
    pub rows: Vec<ExecutionRow>,
}

/// An empty wallet that blocked a pair.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct ChargeNotice {
    pub exchange: String,
    pub coin: String,
}

#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct ChargeList {
    pub notices: Vec<ChargeNotice>,
}

/// One HTTP call or cancel reason.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct LogRow {
    pub time: String,
    pub kind: String,
    pub exchange: String,
    pub endpoint: String,
    pub status: String,
    pub duration: String,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct LogList {
    pub rows: Vec<LogRow>,
}

impl Default for ExecutionList {
    fn default() -> Self {
        Self { rows: Vec::new() }
    }
}

impl Default for ChargeList {
    fn default() -> Self {
        Self { notices: Vec::new() }
    }
}

impl Default for LogList {
    fn default() -> Self {
        Self { rows: Vec::new() }
    }
}

pub fn project_logs(board: &request_log::LogBoard) -> Vec<LogRow> {
    board
        .rows
        .iter()
        .map(|row| LogRow {
            time: row.time.clone(),
            kind: row.kind.clone(),
            exchange: row.exchange.clone(),
            endpoint: row.endpoint.clone(),
            status: row.status.clone(),
            duration: row.duration.clone(),
            detail: row.detail.clone(),
        })
        .collect()
}

impl Default for Wallets {
    fn default() -> Self {
        Self {
            wallets: initial_wallets(),
        }
    }
}

impl Default for QuoteTotals {
    fn default() -> Self {
        Self {
            exchanges: ExchangeName::ALL.into_iter().map(pending_total).collect(),
            combined: String::new(),
            incomplete: false,
        }
    }
}

impl Default for Totals {
    fn default() -> Self {
        Self {
            usdt: QuoteTotals::default(),
            irt: QuoteTotals::default(),
        }
    }
}

impl Default for OrderBooks {
    fn default() -> Self {
        Self {
            base: DEFAULT_BASE.into(),
            quote: QUOTE.into(),
            base_currencies: BASE_CURRENCIES
                .iter()
                .map(|&symbol| symbol.into())
                .collect(),
            quote_currencies: QUOTES.iter().map(|&symbol| symbol.into()).collect(),
            books: initial(),
            opportunities: Vec::new(),
        }
    }
}

pub fn initial() -> Vec<Book> {
    ExchangeName::ALL.into_iter().map(pending).collect()
}

pub fn initial_wallets() -> Vec<ExchangeWallet> {
    ExchangeName::ALL.into_iter().map(pending_wallet).collect()
}

pub fn project_opportunities(legs: &[Leg], quote: &str) -> Vec<Opportunity> {
    let threshold = match quote {
        "IRT" => Some(Decimal::from(1_000_000)),
        "USDT" => Some(Decimal::from(5)),
        _ => None,
    };
    legs.iter()
        .map(|leg| Opportunity {
            route: format!("{:?} → {:?}", leg.buy, leg.sell),
            buy: format!("{:?}", leg.buy),
            sell: format!("{:?}", leg.sell),
            amount: text(leg.amount),
            ask: text(leg.ask),
            bid: text(leg.bid),
            net_percent: text(leg.net_percent),
            gain: text(leg.gain),
            above_gain_threshold: threshold.is_some_and(|min| leg.gain > min),
            sell_empty: false,
        })
        .collect()
}

pub fn mark_sell_empty(opportunities: &mut [Opportunity], wallets: &Wallets, base: &str) {
    for opp in opportunities {
        opp.sell_empty = wallet_base_empty(wallets, &opp.sell, base);
    }
}

fn wallet_base_empty(wallets: &Wallets, exchange: &str, base: &str) -> bool {
    let Some(wallet) = wallets
        .wallets
        .iter()
        .find(|wallet| wallet.exchange == exchange)
    else {
        return false;
    };
    if wallet.status != Status::Ready {
        return false;
    }
    wallet
        .rows
        .iter()
        .find(|row| row.currency.eq_ignore_ascii_case(base))
        .map(|row| Decimal::from_str(&row.amount).unwrap_or(Decimal::ZERO) <= Decimal::ZERO)
        .unwrap_or(true)
}

pub fn text(value: rust_decimal::Decimal) -> String {
    value.normalize().to_string()
}

pub fn parse_exchange(name: &str) -> Option<ExchangeName> {
    ExchangeName::ALL
        .into_iter()
        .find(|exchange| format!("{exchange:?}") == name)
}

pub fn project(name: ExchangeName, result: &Result<OrderBook, ExchangeError>) -> Book {
    let label = format!("{name:?}");
    match result {
        Err(err) => Book {
            exchange: label.clone(),
            title: label,
            status: Status::Failed,
            error: Some(err.to_string()),
            asks: Vec::new(),
            bids: Vec::new(),
        },
        Ok(book) => Book {
            exchange: label.clone(),
            title: label,
            status: Status::Ready,
            error: None,
            asks: side(&book.asks, false),
            bids: side(&book.bids, true),
        },
    }
}

pub fn project_executions(rows: &[ExecRow]) -> Vec<ExecutionRow> {
    rows.iter()
        .map(|row| ExecutionRow {
            attempt_id: row.attempt_id.to_string(),
            time: row.time.clone(),
            exchange: format!("{:?}", row.exchange),
            side: match row.side {
                OrderSide::Buy => "Buy",
                OrderSide::Sell => "Sell",
            }
            .into(),
            amount: text(row.amount),
            price: text(row.price),
            filled: text(row.filled),
            rebalance: row.rebalance.is_some(),
            accounting: row.rebalance.as_ref().map(|r| match r.observed {
                Some((base, quote, cost)) => format!("Wallet delta {} {}; {} {}; observed ref cost {} {}", text(base), row.market.base.symbol, text(quote), row.market.quote.symbol, text(cost), row.market.quote.symbol),
                None => format!("Estimated filled cost ≤ {} {} (awaiting wallet)", text(r.estimated_cost), row.market.quote.symbol),
            }).unwrap_or_default(),
            status: match row.status {
                OrderStatus::Open => "Open",
                OrderStatus::Filled => "Filled",
                OrderStatus::Partial => "Partial",
                OrderStatus::Cancelled => "Cancelled",
                OrderStatus::Uncertain => "Uncertain",
            }
            .into(),
        })
        .collect()
}

pub fn project_notices(notices: &[Notice]) -> Vec<ChargeNotice> {
    notices
        .iter()
        .map(|notice| ChargeNotice {
            exchange: format!("{:?}", notice.exchange),
            coin: notice.coin.clone(),
        })
        .collect()
}

pub fn project_wallet(name: ExchangeName, result: &Result<Wallet, ExchangeError>) -> ExchangeWallet {
    let label = format!("{name:?}");
    match result {
        Err(err) => ExchangeWallet {
            exchange: label.clone(),
            title: label,
            status: Status::Failed,
            error: Some(err.to_string()),
            rows: Vec::new(),
        },
        Ok(wallet) => ExchangeWallet {
            exchange: label.clone(),
            title: label,
            status: Status::Ready,
            error: None,
            rows: BASE_CURRENCIES
                .iter()
                .chain(QUOTES.iter())
                .map(|symbol| WalletRow {
                    currency: (*symbol).into(),
                    amount: wallet
                        .balances
                        .iter()
                        .find(|balance| balance.coin.symbol.eq_ignore_ascii_case(symbol))
                        .map(|balance| balance.amount.normalize().to_string())
                        .unwrap_or_else(|| "0".into()),
                })
                .collect(),
        },
    }
}

fn pending(name: ExchangeName) -> Book {
    let label = format!("{name:?}");
    Book {
        exchange: label.clone(),
        title: label,
        status: Status::Pending,
        error: None,
        asks: Vec::new(),
        bids: Vec::new(),
    }
}

pub fn apply_stats(slot: &mut ExchangeStats, result: &Result<QuotePrices, ExchangeError>) {
    match result {
        Ok(prices) => {
            slot.usdt = Some(prices.usdt.clone());
            slot.irt = Some(prices.irt.clone());
            slot.error = None;
            slot.stale = false;
        }
        Err(err) => {
            slot.error = Some(err.to_string());
            slot.stale = slot.usdt.is_some() || slot.irt.is_some();
        }
    }
}

pub fn project_totals(wallets: &Wallets, stats: &[ExchangeStats; ExchangeName::COUNT]) -> Totals {
    Totals {
        usdt: project_quote(wallets, stats, QUOTE),
        irt: project_quote(wallets, stats, "IRT"),
    }
}

fn project_quote(wallets: &Wallets, stats: &[ExchangeStats; ExchangeName::COUNT], quote: &str) -> QuoteTotals {
    let exchanges: Vec<ExchangeTotal> = wallets
        .wallets
        .iter()
        .enumerate()
        .map(|(index, wallet)| project_total(wallet, &stats[index], quote))
        .collect();
    let mut combined = Decimal::ZERO;
    let mut any_ready = false;
    for row in &exchanges {
        if row.status == Status::Ready {
            any_ready = true;
            if let Ok(value) = Decimal::from_str(&row.total) {
                combined += value;
            }
        }
    }
    let incomplete = exchanges
        .iter()
        .any(|row| row.status == Status::Failed || row.stale || (row.status == Status::Ready && row.incomplete))
        || (any_ready && exchanges.iter().any(|row| row.status != Status::Ready));
    QuoteTotals {
        exchanges,
        combined: if any_ready {
            text(combined)
        } else {
            String::new()
        },
        incomplete,
    }
}

fn project_total(wallet: &ExchangeWallet, stats: &ExchangeStats, quote: &str) -> ExchangeTotal {
    let pending = |error: Option<String>, status: Status| ExchangeTotal {
        exchange: wallet.exchange.clone(),
        title: wallet.title.clone(),
        status,
        error,
        total: String::new(),
        stale: false,
        incomplete: true,
    };
    let prices = if quote.eq_ignore_ascii_case("IRT") {
        &stats.irt
    } else {
        &stats.usdt
    };
    match wallet.status {
        Status::Pending => pending(None, Status::Pending),
        Status::Failed => pending(wallet.error.clone(), Status::Failed),
        Status::Ready => match (prices, &stats.error) {
            (None, None) => pending(None, Status::Pending),
            (None, Some(error)) => pending(Some(error.clone()), Status::Failed),
            (Some(prices), _) => {
                let (total, incomplete) = value_wallet(wallet, prices, quote);
                ExchangeTotal {
                    exchange: wallet.exchange.clone(),
                    title: wallet.title.clone(),
                    status: Status::Ready,
                    error: stats.error.clone(),
                    total: text(total),
                    stale: stats.stale,
                    incomplete,
                }
            }
        },
    }
}

fn value_wallet(
    wallet: &ExchangeWallet,
    prices: &HashMap<String, Decimal>,
    quote: &str,
) -> (Decimal, bool) {
    let mut total = Decimal::ZERO;
    let mut incomplete = false;
    for row in &wallet.rows {
        let amount = Decimal::from_str(&row.amount).unwrap_or(Decimal::ZERO);
        if row.currency.eq_ignore_ascii_case(quote) {
            total += amount;
            continue;
        }
        match prices.get(&row.currency.to_uppercase()) {
            Some(price) => total += amount * *price,
            None if amount != Decimal::ZERO => incomplete = true,
            None => {}
        }
    }
    (total, incomplete)
}

fn pending_total(name: ExchangeName) -> ExchangeTotal {
    let label = format!("{name:?}");
    ExchangeTotal {
        exchange: label.clone(),
        title: label,
        status: Status::Pending,
        error: None,
        total: String::new(),
        stale: false,
        incomplete: true,
    }
}

fn pending_wallet(name: ExchangeName) -> ExchangeWallet {
    let label = format!("{name:?}");
    ExchangeWallet {
        exchange: label.clone(),
        title: label,
        status: Status::Pending,
        error: None,
        rows: Vec::new(),
    }
}

fn side(levels: &[OrderBookItem], bids: bool) -> Vec<Level> {
    let mut levels = levels.to_vec();
    levels.sort_by(|left, right| left.price.cmp(&right.price));
    if bids {
        levels.reverse();
    }
    levels.truncate(DEPTH);
    if !bids {
        levels.reverse();
    }
    levels.iter().map(level_row).collect()
}

fn level_row(item: &OrderBookItem) -> Level {
    Level {
        quantity: item.quantity.normalize().to_string(),
        price: item.price.normalize().to_string(),
        total: (item.price * item.quantity).normalize().to_string(),
    }
}
