mod feed;
mod view;

use std::sync::Arc;

use cryptonite::engine::domain::models::{Coin, Market};
use nsh_core::prelude::*;
use tokio::sync::watch;

pub use view::{Book, ExchangeWallet, Level, OrderBooks, Status, WalletRow, Wallets};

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
    let (selection, receiver) = watch::channel(market(view::DEFAULT_BASE.into()));
    let (mut updates, mut wallet_updates) =
        feed::start(settings, receiver).map_err(|err| err.to_string())?;
    let current = selection.clone();
    let board = global::<OrderBooks>();
    spawn(async move {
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
            board.update(|board| board.books[index] = view::project(name, &result));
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
