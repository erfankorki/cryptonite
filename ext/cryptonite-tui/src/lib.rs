mod feed;
mod view;

use std::sync::Arc;

use cryptonite::engine::domain::models::{Coin, ExchangeName, Market, OrderBook};
use cryptonite::engine::execute::Intent;
use cryptonite::engine::{BookSnapshot, opportunities};
use nsh_core::prelude::*;
use tokio::sync::watch;

pub use view::{
    Book, ChargeList, ChargeNotice, ExchangeWallet, ExecutionList, ExecutionRow, Level, LogList,
    LogRow, Opportunity, OrderBooks, Status, WalletRow, Wallets,
};

type MarketSelection = watch::Sender<Arc<Market>>;

#[derive(Clone)]
struct Live {
    selection: MarketSelection,
    intents: watch::Sender<Intent>,
    dismiss: tokio::sync::mpsc::Sender<feed::Dismiss>,
}

#[module]
pub struct Feed;

#[module]
impl Feed {
    pub fn order_books(_cx: &mut ModuleCx) -> Result<Signal<OrderBooks>, String> {
        ensure_feed()?;
        Ok(global::<OrderBooks>())
    }

    pub fn wallets(_cx: &mut ModuleCx) -> Result<Signal<Wallets>, String> {
        ensure_feed()?;
        Ok(global::<Wallets>())
    }

    pub fn select_base(base: String, _cx: &mut ModuleCx) -> Result<(), String> {
        let live = ensure_feed()?;
        let board = global::<OrderBooks>();
        if board.with_untracked(|board| board.base != base && board.base_currencies.contains(&base))
        {
            let next = market(base.clone());
            live.selection.send_replace(Arc::clone(&next));
            let _ = live.intents.send_replace(Intent {
                market: (*next).clone(),
                legs: Vec::new(),
            });
            board.update(|board| {
                board.base = base;
                board.books = view::initial();
                board.opportunities.clear();
            });
        }
        Ok(())
    }

    pub fn executions(_cx: &mut ModuleCx) -> Result<Signal<ExecutionList>, String> {
        ensure_feed()?;
        Ok(global::<ExecutionList>())
    }

    pub fn charges(_cx: &mut ModuleCx) -> Result<Signal<ChargeList>, String> {
        ensure_feed()?;
        Ok(global::<ChargeList>())
    }

    pub fn dismiss_charge(exchange: String, coin: String, _cx: &mut ModuleCx) -> Result<(), String> {
        let live = ensure_feed()?;
        live.dismiss
            .try_send(feed::Dismiss { exchange, coin })
            .map_err(|err| err.to_string())
    }

    pub fn logs(_cx: &mut ModuleCx) -> Result<Signal<LogList>, String> {
        ensure_feed()?;
        Ok(global::<LogList>())
    }

    pub fn clear_logs(_cx: &mut ModuleCx) -> Result<(), String> {
        cryptonite::exchange::request_log::clear();
        Ok(())
    }
}

fn ensure_feed() -> Result<Live, String> {
    let active = global::<Option<Live>>();
    if let Some(live) = active.get_untracked() {
        return Ok(live);
    }

    let settings = cryptonite::config::Settings::load().map_err(|err| err.to_string())?;
    let fees = settings.trade_fees;
    let min_net = settings.arbitrage.min_net_percent;
    let (selection, receiver) = watch::channel(market(view::DEFAULT_BASE.into()));
    let boards = feed::start(settings, receiver).map_err(|err| err.to_string())?;
    let mut updates = boards.books;
    let mut wallet_updates = boards.wallets;
    let intents = boards.intents.clone();
    let mut execution_feed = boards.executions;
    let live = Live {
        selection: selection.clone(),
        intents: boards.intents,
        dismiss: boards.dismiss,
    };
    let current = selection.clone();
    let board = global::<OrderBooks>();
    spawn(async move {
        let mut prints: [Option<CachedBook>; 3] = [None, None, None];
        while let Some(feed::Update {
            market,
            name,
            result,
        }) = updates.recv().await
        {
            // A previous request for the same pair can still be queued.
            if !Arc::ptr_eq(&market, &current.borrow()) {
                continue;
            }
            let index = view::slot(name);
            match &result {
                Ok(book) => {
                    prints[index] = Some(CachedBook {
                        market: Arc::clone(&market),
                        book: book.clone(),
                    })
                }
                Err(_) => prints[index] = None,
            }
            let legs = opportunities(&snapshots(&prints, &market), |venue| fees.fee(venue), min_net);
            let _ = intents.send_replace(Intent {
                market: (*market).clone(),
                legs: legs.clone(),
            });
            board.update(|board| {
                board.books[index] = view::project(name, &result);
                board.opportunities = view::project_opportunities(&legs);
            });
        }
    });
    let execution_rows = global::<ExecutionList>();
    let charge_rows = global::<ChargeList>();
    spawn(async move {
        loop {
            let snapshot = execution_feed.borrow_and_update().clone();
            let rows = view::project_executions(&snapshot.rows);
            let notices = view::project_notices(&snapshot.notices);
            execution_rows.update(|slot| slot.rows = rows);
            charge_rows.update(|slot| slot.notices = notices);
            if execution_feed.changed().await.is_err() {
                break;
            }
        }
    });
    let wallets = global::<Wallets>();
    spawn(async move {
        while let Some(feed::WalletUpdate { name, result }) = wallet_updates.recv().await {
            let index = view::slot(name);
            wallets.update(|wallets| wallets.wallets[index] = view::project_wallet(name, &result));
        }
    });
    let logs = global::<LogList>();
    spawn(async move {
        let mut updates = cryptonite::exchange::request_log::subscribe();
        loop {
            let snapshot = updates.borrow_and_update().clone();
            logs.update(|slot| slot.rows = view::project_logs(&snapshot));
            if updates.changed().await.is_err() {
                break;
            }
        }
    });

    active.set(Some(live.clone()));
    Ok(live)
}

struct CachedBook {
    market: Arc<Market>,
    book: OrderBook,
}

fn snapshots<'a>(
    prints: &'a [Option<CachedBook>; 3],
    market: &Arc<Market>,
) -> Vec<BookSnapshot<'a>> {
    prints
        .iter()
        .enumerate()
        .filter_map(|(index, slot)| {
            let print = slot.as_ref()?;
            if !Arc::ptr_eq(&print.market, market) {
                return None;
            }
            Some(BookSnapshot {
                exchange: ExchangeName::ALL[index],
                book: &print.book,
            })
        })
        .collect()
}

fn market(base: String) -> Arc<Market> {
    Arc::new(Market {
        base: Coin { symbol: base },
        quote: Coin {
            symbol: view::QUOTE.into(),
        },
    })
}

#[native_module("cryptonite-tui")]
fn native(registry: &mut Registry) {
    registry.module::<Feed>();
}
