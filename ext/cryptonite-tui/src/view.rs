use cryptonite::engine::domain::models::{ExchangeName, OrderBook, OrderBookItem};
use cryptonite::exchange::ExchangeError;
use nsh_core::prelude::*;

pub const DEPTH: usize = 10;
pub const DEFAULT_BASE: &str = "BTC";
// Nobitex's /v2/options topCurrencies, excluding the quote USDT and 1K_SHIB.
const BASE_CURRENCIES: &[&str] = &[DEFAULT_BASE, "ETH", "DOGE", "TRX", "ADA", "LTC", "XRP"];
pub const QUOTE: &str = "USDT";

/// No book yet, a book ready to draw, or the last fetch failed.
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

#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct OrderBooks {
    pub base: String,
    pub quote: String,
    pub base_currencies: Vec<String>,
    pub books: Vec<Book>,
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
            books: initial(),
        }
    }
}

pub fn initial() -> Vec<Book> {
    ExchangeName::ALL.into_iter().map(pending).collect()
}

pub fn slot(name: ExchangeName) -> usize {
    ExchangeName::ALL
        .iter()
        .position(|exchange| *exchange == name)
        .expect("exchange is in ExchangeName::ALL")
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
