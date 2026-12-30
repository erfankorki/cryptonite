mod feed;
mod view;

use std::sync::Arc;
use std::time::Duration;

use cryptonite::engine::domain::models::{Coin, ExchangeName, Market, OrderBook};
use cryptonite::engine::execute::Intent;
use cryptonite::engine::{BookSnapshot, opportunities};
use nsh_core::prelude::*;
use tokio::sync::watch;

pub use view::{
    Book, ChargeList, ChargeNotice, ExchangeTotal, ExchangeWallet, ExecutionList, ExecutionRow,
    ChargeTicket, Level, LogList, LogRow, ManualTicket, Opportunity, OrderBooks, QuoteTotals, Status,
    Totals, WalletRow, Wallets,
};

const MANUAL_WAIT: Duration = Duration::from_secs(20);

type MarketSelection = watch::Sender<Arc<Market>>;

#[derive(Clone)]
struct Live {
    selection: MarketSelection,
    intents: watch::Sender<Intent>,
    dismiss: tokio::sync::mpsc::Sender<feed::Dismiss>,
    totals_open: watch::Sender<bool>,
    halt: watch::Sender<bool>,
    manual: tokio::sync::mpsc::Sender<feed::Manual>,
    config_dryrun: bool,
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

    pub fn totals(_cx: &mut ModuleCx) -> Result<Signal<Totals>, String> {
        ensure_feed()?;
        Ok(global::<Totals>())
    }

    pub fn set_totals_open(open: bool, _cx: &mut ModuleCx) -> Result<(), String> {
        let live = ensure_feed()?;
        live.totals_open.send_replace(open);
        if !open {
            global::<Totals>().set(Totals::default());
        }
        Ok(())
    }

    pub fn select_base(base: String, _cx: &mut ModuleCx) -> Result<(), String> {
        let live = ensure_feed()?;
        let board = global::<OrderBooks>();
        if board.with_untracked(|board| board.base != base && board.base_currencies.contains(&base))
        {
            let quote = board.with_untracked(|board| board.quote.clone());
            let next = market(base.clone(), quote);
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

    pub fn select_quote(quote: String, _cx: &mut ModuleCx) -> Result<(), String> {
        let live = ensure_feed()?;
        let board = global::<OrderBooks>();
        if board.with_untracked(|board| {
            board.quote != quote && board.quote_currencies.contains(&quote)
        }) {
            let base = board.with_untracked(|board| board.base.clone());
            let next = market(base, quote.clone());
            live.selection.send_replace(Arc::clone(&next));
            let _ = live.intents.send_replace(Intent {
                market: (*next).clone(),
                legs: Vec::new(),
            });
            board.update(|board| {
                board.quote = quote;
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

    pub fn dry_run(_cx: &mut ModuleCx) -> Result<Signal<bool>, String> {
        ensure_feed()?;
        Ok(global::<bool>())
    }

    pub fn config_dry_run(_cx: &mut ModuleCx) -> Result<bool, String> {
        Ok(ensure_feed()?.config_dryrun)
    }

    pub fn set_dry_run(on: bool, _cx: &mut ModuleCx) -> Result<(), String> {
        let live = ensure_feed()?;
        if live.config_dryrun {
            return Ok(());
        }
        live.halt.send_replace(on);
        global::<bool>().set(on);
        Ok(())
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

    pub fn preview_manual_exec(
        buy: String,
        sell: String,
        _cx: &mut ModuleCx,
    ) -> Result<ManualTicket, String> {
        let live = ensure_feed()?;
        let (reply, rx) = std::sync::mpsc::channel();
        live.manual
            .try_send(feed::Manual::Preview { buy, sell, reply })
            .map_err(|err| err.to_string())?;
        rx.recv_timeout(MANUAL_WAIT)
            .map_err(|_| "manual preview timed out".to_string())?
    }

    pub fn execute_manual_exec(
        buy: String,
        sell: String,
        amount: String,
        buy_price: String,
        sell_price: String,
        _cx: &mut ModuleCx,
    ) -> Result<(), String> {
        let live = ensure_feed()?;
        let halted = live.config_dryrun || *live.halt.borrow();
        if !halted {
            return Err("dry run is off".into());
        }
        let (reply, rx) = std::sync::mpsc::channel();
        live.manual
            .try_send(feed::Manual::Execute {
                buy,
                sell,
                amount,
                buy_price,
                sell_price,
                reply,
            })
            .map_err(|err| err.to_string())?;
        rx.recv_timeout(MANUAL_WAIT)
            .map_err(|_| "manual execute timed out".to_string())?
    }

    pub fn retry_exec(
        attempt_id: String,
        exchange: String,
        _cx: &mut ModuleCx,
    ) -> Result<(), String> {
        let live = ensure_feed()?;
        let (reply, rx) = std::sync::mpsc::channel();
        live.manual
            .try_send(feed::Manual::Retry {
                attempt_id,
                exchange,
                reply,
            })
            .map_err(|err| err.to_string())?;
        rx.recv_timeout(MANUAL_WAIT)
            .map_err(|_| "retry timed out".to_string())?
    }

    pub fn preview_charge_wallet(
        buy: String,
        sell: String,
        venue: String,
        _cx: &mut ModuleCx,
    ) -> Result<ChargeTicket, String> {
        let live = ensure_feed()?;
        let (reply, rx) = std::sync::mpsc::channel();
        live.manual
            .try_send(feed::Manual::ChargePreview {
                buy,
                sell,
                venue,
                reply,
            })
            .map_err(|err| err.to_string())?;
        rx.recv_timeout(MANUAL_WAIT)
            .map_err(|_| "charge preview timed out".to_string())?
    }

    pub fn execute_charge_wallet(
        buy: String,
        sell: String,
        venue: String,
        amount: String,
        price: String,
        _cx: &mut ModuleCx,
    ) -> Result<(), String> {
        let live = ensure_feed()?;
        let halted = live.config_dryrun || *live.halt.borrow();
        if !halted {
            return Err("dry run is off".into());
        }
        let (reply, rx) = std::sync::mpsc::channel();
        live.manual
            .try_send(feed::Manual::ChargeExecute {
                buy,
                sell,
                venue,
                amount,
                price,
                reply,
            })
            .map_err(|err| err.to_string())?;
        rx.recv_timeout(MANUAL_WAIT)
            .map_err(|_| "charge execute timed out".to_string())?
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
    let config_dryrun = settings.dryrun;
    let (selection, receiver) = watch::channel(market(view::DEFAULT_BASE.into(), view::QUOTE.into()));
    let (totals_open, totals_watch) = watch::channel(false);
    let boards = feed::start(settings, receiver, totals_watch).map_err(|err| err.to_string())?;
    let mut updates = boards.books;
    let mut wallet_updates = boards.wallets;
    let mut stats_updates = boards.stats;
    let intents = boards.intents.clone();
    let mut execution_feed = boards.executions;
    let live = Live {
        selection: selection.clone(),
        intents: boards.intents,
        dismiss: boards.dismiss,
        totals_open: totals_open.clone(),
        halt: boards.halt,
        manual: boards.manual,
        config_dryrun,
    };
    let current = selection.clone();
    let board = global::<OrderBooks>();
    spawn(async move {
        while updates.changed().await.is_ok() {
            let Some(update) = updates.borrow_and_update().clone() else { continue };
            let market = update.market.clone();
            if !Arc::ptr_eq(&market, &current.borrow()) {
                continue;
            }
            let prints = std::array::from_fn(|i| update.snapshots[i].current().map(|book| CachedBook {
                market: market.clone(), book: book.clone(),
            }));
            let books = ExchangeName::ALL.into_iter().map(|name| {
                let snapshot = &update.snapshots[name.index()];
                let result = snapshot.current().cloned().ok_or_else(||
                    cryptonite::exchange::ExchangeError::Api(snapshot.error.clone().unwrap_or_else(|| "stale depth".into())));
                let mut book = view::project(name, &result);
                if result.is_ok() {
                    book.title = format!("{} · {}", book.title, snapshot.source);
                }
                book
            }).collect();
            let legs = opportunities(&snapshots(&prints, &market), |venue| fees.fee(venue), min_net);
            let _ = intents.send_replace(Intent {
                market: (*market).clone(),
                legs: legs.clone(),
            });
            board.update(|board| {
                board.books = books;
                board.opportunities = view::project_opportunities(&legs, &market.quote.symbol);
            });
            board.update(|board| {
                let base = board.base.clone();
                global::<Wallets>().with_untracked(|wallets| {
                    view::mark_sell_empty(&mut board.opportunities, wallets, &base);
                });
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
    let totals = global::<Totals>();
    spawn(async move {
        let mut stats: [view::ExchangeStats; ExchangeName::COUNT] = Default::default();
        let mut totals_watch = totals_open.subscribe();
        loop {
            tokio::select! {
                wallet = wallet_updates.recv() => {
                    let Some(feed::WalletUpdate { name, result }) = wallet else {
                        break;
                    };
                    let index = name.index();
                    wallets.update(|wallets| wallets.wallets[index] = view::project_wallet(name, &result));
                    global::<OrderBooks>().update(|board| {
                        let base = board.base.clone();
                        wallets.with_untracked(|wallets| {
                            view::mark_sell_empty(&mut board.opportunities, wallets, &base);
                        });
                    });
                    if *totals_watch.borrow() {
                        wallets.with_untracked(|wallets| {
                            totals.set(view::project_totals(wallets, &stats));
                        });
                    }
                }
                stats_update = stats_updates.recv() => {
                    let Some(feed::StatsUpdate { name, result }) = stats_update else {
                        break;
                    };
                    if !*totals_watch.borrow() {
                        continue;
                    }
                    view::apply_stats(&mut stats[name.index()], &result);
                    wallets.with_untracked(|wallets| {
                        totals.set(view::project_totals(wallets, &stats));
                    });
                }
                changed = totals_watch.changed() => {
                    if changed.is_err() {
                        break;
                    }
                    if *totals_watch.borrow() {
                        wallets.with_untracked(|wallets| {
                            totals.set(view::project_totals(wallets, &stats));
                        });
                    } else {
                        stats = Default::default();
                        totals.set(Totals::default());
                    }
                }
            }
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

    global::<bool>().set(true);
    active.set(Some(live.clone()));
    Ok(live)
}

struct CachedBook {
    market: Arc<Market>,
    book: OrderBook,
}

fn snapshots<'a>(
    prints: &'a [Option<CachedBook>; ExchangeName::COUNT],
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

fn market(base: String, quote: String) -> Arc<Market> {
    Arc::new(Market {
        base: Coin { symbol: base },
        quote: Coin { symbol: quote },
    })
}

#[native_module("cryptonite-tui")]
fn native(registry: &mut Registry) {
    registry.module::<Feed>();
}

#[cfg(test)]
mod tests {
    use super::*;
    use cryptonite::engine::domain::models::OrderBookItem;
    use rust_decimal::Decimal;

    #[test]
    fn opportunity_rows_prioritize_gain_over_percentage_and_mark_only_above_threshold() {
        for (quote, minimum) in [("IRT", 1_000_000), ("USDT", 5)] {
            let market = market("BTC".into(), quote.into());
            let book = |ask: bool, price: i32, quantity: Decimal| {
                let level = OrderBookItem { price: price.into(), quantity };
                OrderBook {
                    market: (*market).clone(),
                    asks: if ask { vec![level.clone()] } else { vec![] },
                    bids: if ask { vec![] } else { vec![level] },
                }
            };
            let min = Decimal::from(minimum);
            let above = min + Decimal::new(1, 3);
            let buy = book(true, 100, above);
            let high_percent = book(false, 102, min / Decimal::TWO);
            let high_gain = book(false, 101, above);
            let below = book(false, 101, min - Decimal::ONE);
            let books = [
                BookSnapshot { exchange: ExchangeName::Nobitex, book: &buy },
                BookSnapshot { exchange: ExchangeName::Wallex, book: &high_percent },
                BookSnapshot { exchange: ExchangeName::Bitpin, book: &high_gain },
                BookSnapshot { exchange: ExchangeName::Tabdeal, book: &below },
            ];
            let legs = opportunities(&books, |_| Decimal::ZERO, Decimal::ZERO);
            let rows = view::project_opportunities(&legs, quote);
            assert_eq!(rows.len(), 3);
            assert_eq!(rows[0].gain, above.to_string());
            assert_eq!(rows[0].net_percent, "1");
            assert!(rows[0].above_gain_threshold);
            assert_eq!(rows[1].gain, min.to_string());
            assert_eq!(rows[1].net_percent, "2");
            assert!(!rows[1].above_gain_threshold);
            assert!(!rows[2].above_gain_threshold);
        }
    }

    #[test]
    fn all_six_slots_follow_the_selection_and_drop_old_irt_quotes() {
        let irt = market("BTC".into(), "IRT".into());
        let usdt = market("BTC".into(), "USDT".into());
        let books = view::initial();
        let wallets = view::initial_wallets();
        let mut prints = [const { None }; ExchangeName::COUNT];
        for venue in ExchangeName::ALL {
            let i = venue.index();
            assert_eq!(view::parse_exchange(&books[i].exchange), Some(venue));
            assert_eq!(wallets[i].exchange, books[i].exchange);
            prints[i] = Some(CachedBook {
                market: irt.clone(),
                book: OrderBook {
                    market: (*irt).clone(),
                    asks: vec![OrderBookItem { price: 100.into(), quantity: 1.into() }],
                    bids: vec![],
                },
            });
        }
        let active = snapshots(&prints, &irt);
        assert_eq!(active.len(), 6);
        assert_eq!(active[5].exchange, ExchangeName::AbanTether);
        assert!(snapshots(&prints, &usdt).is_empty());
    }
}
