mod feed;
mod view;

use std::sync::Arc;

use cryptonite::engine::domain::models::{Coin, ExchangeName, Market, OrderBook};
use cryptonite::engine::{BookSnapshot, opportunities};
use nsh_core::prelude::*;
use tokio::sync::watch;

pub use view::{
    Book, ExchangeWallet, Level, Opportunity, OrderBooks, Status, WalletRow, Wallets,
};

type MarketSelection = watch::Sender<Arc<Market>>;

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
        let selection = ensure_feed()?;
        let board = global::<OrderBooks>();
        if board.with_untracked(|board| board.base != base && board.base_currencies.contains(&base))
        {
            selection.send_replace(market(base.clone()));
            board.update(|board| {
                board.base = base;
                board.books = view::initial();
                board.opportunities.clear();
            });
        }
        Ok(())
    }
}

fn ensure_feed() -> Result<MarketSelection, String> {
    let active = global::<Option<MarketSelection>>();
    if let Some(selection) = active.get_untracked() {
        return Ok(selection);
    }

    let settings = cryptonite::config::Settings::load().map_err(|err| err.to_string())?;
    let fees = settings.trade_fees;
    let min_net = settings.arbitrage.min_net_percent;
    let (selection, receiver) = watch::channel(market(view::DEFAULT_BASE.into()));
    let (mut updates, mut wallet_updates) =
        feed::start(settings, receiver).map_err(|err| err.to_string())?;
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
            board.update(|board| {
                board.books[index] = view::project(name, &result);
                board.opportunities = view::project_opportunities(&legs);
            });
        }
    });
    let wallets = global::<Wallets>();
    spawn(async move {
        while let Some(feed::WalletUpdate { name, result }) = wallet_updates.recv().await {
            let index = view::slot(name);
            wallets.update(|wallets| wallets.wallets[index] = view::project_wallet(name, &result));
        }
    });

    active.set(Some(selection.clone()));
    Ok(selection)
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
