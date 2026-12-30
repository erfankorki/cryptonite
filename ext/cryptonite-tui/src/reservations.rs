use cryptonite::engine::domain::models::{ExchangeName, Market, OrderStatus, Wallet};
use cryptonite::engine::execute::{self, AttemptId, ExecRow, PairKey, RebalanceReport};
use cryptonite::engine::rebalance::ChargeQuote;
use rust_decimal::Decimal;
use std::collections::HashMap;
use tokio::time::Instant;

#[derive(Clone)]
pub struct WalletPrint {
    pub wallet: Wallet,
    pub started: Instant,
}
pub type WalletPrints = [Option<WalletPrint>; ExchangeName::COUNT];
pub type Wallets = [Option<Wallet>; ExchangeName::COUNT];
pub fn fresh(prints: &WalletPrints) -> Wallets {
    std::array::from_fn(|i| {
        prints[i]
            .as_ref()
            .filter(|p| p.started.elapsed().as_secs() <= 20)
            .map(|p| p.wallet.clone())
    })
}

type Asset = (ExchangeName, String);
fn assets(market: &Market, venues: &[ExchangeName]) -> Vec<Asset> {
    venues
        .iter()
        .flat_map(|&v| {
            [
                (v, market.base.symbol.clone()),
                (v, market.quote.symbol.clone()),
            ]
        })
        .collect()
}
struct ChargeRecord {
    quote: ChargeQuote,
    before_base: Decimal,
    before_quote: Decimal,
}
struct Reservation {
    attempt: AttemptId,
    assets: Vec<Asset>,
    finished: Option<Instant>,
    charge: Option<ChargeRecord>,
}
#[derive(Default)]
pub struct Reservations(HashMap<PairKey, Reservation>);
impl Reservations {
    pub fn contains_key(&self, key: &PairKey) -> bool {
        self.0.contains_key(key)
    }
    pub fn check(
        &self,
        key: &PairKey,
        market: &Market,
        venues: &[ExchangeName],
    ) -> Result<(), String> {
        let requested = assets(market, venues);
        if self.contains_key(key)
            || self
                .0
                .values()
                .any(|r| r.assets.iter().any(|a| requested.contains(a)))
        {
            return Err(
                "market assets reserved by an execution or awaiting wallet reconciliation".into(),
            );
        }
        Ok(())
    }
    pub fn reserve(
        &mut self,
        key: PairKey,
        attempt: AttemptId,
        market: &Market,
        venues: &[ExchangeName],
        charge: Option<(ChargeQuote, &Wallet)>,
    ) -> Result<(), String> {
        self.check(&key, market, venues)?;
        let charge = charge.map(|(quote, wallet)| ChargeRecord {
            quote,
            before_base: execute::coin_free(wallet, &market.base.symbol),
            before_quote: execute::coin_free(wallet, &market.quote.symbol),
        });
        self.0.insert(
            key,
            Reservation {
                attempt,
                assets: assets(market, venues),
                finished: None,
                charge,
            },
        );
        Ok(())
    }
    pub fn annotate(&self, rows: &mut [ExecRow]) {
        for r in self.0.values() {
            if let Some(c) = &r.charge {
                for row in rows.iter_mut().filter(|row| row.attempt_id == r.attempt) {
                    row.rebalance = Some(RebalanceReport {
                        estimated_cost: c.quote.cost * row.filled / c.quote.quantity,
                        observed: None,
                    });
                }
            }
        }
    }
    pub fn finish(&mut self, key: &PairKey, attempt: AttemptId, rows: &[ExecRow]) {
        if let Some(r) = self.0.get_mut(key).filter(|r| r.attempt == attempt) {
            let mut matching = rows
                .iter()
                .filter(|row| row.attempt_id == attempt)
                .peekable();
            if matching.peek().is_none()
                || matching
                    .any(|row| matches!(row.status, OrderStatus::Uncertain | OrderStatus::Open))
            {
                return;
            }
            r.finished = Some(Instant::now());
        }
    }
    pub fn reconcile(&mut self, prints: &WalletPrints, rows: &mut [ExecRow]) {
        self.0.retain(|_, r| {
            let Some(finished) = r.finished else {
                return true;
            };
            if !r.assets.iter().all(|(venue, _)| {
                prints[venue.index()]
                    .as_ref()
                    .is_some_and(|p| p.started > finished)
            }) {
                return true;
            }
            if let Some(c) = &r.charge {
                let wallet = &prints[c.quote.venue.index()].as_ref().unwrap().wallet;
                if let Some(row) = rows.iter_mut().find(|row| row.attempt_id == r.attempt) {
                    let base = execute::coin_free(wallet, &row.market.base.symbol) - c.before_base;
                    let quote =
                        execute::coin_free(wallet, &row.market.quote.symbol) - c.before_quote;
                    if row.filled > Decimal::ZERO {
                        // Do not release on an unchanged, eventually consistent wallet snapshot.
                        let ratio = row.filled / c.quote.quantity;
                        let observed_fill = match c.quote.side {
                            cryptonite::engine::domain::models::OrderSide::Buy => {
                                base >= c.quote.base_delta * ratio && quote < Decimal::ZERO
                            }
                            cryptonite::engine::domain::models::OrderSide::Sell => {
                                quote >= c.quote.quote_delta * ratio && base < Decimal::ZERO
                            }
                        };
                        if !observed_fill {
                            return true;
                        }
                        if let Some(report) = &mut row.rebalance {
                            report.observed =
                                Some((base, quote, -(quote + base * c.quote.reference)));
                        }
                    } else if let Some(report) = &mut row.rebalance {
                        report.observed = Some((Decimal::ZERO, Decimal::ZERO, Decimal::ZERO));
                    }
                }
            }
            false
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cryptonite::engine::domain::models::{Coin, OrderSide, WalletBalance};
    fn market(base: &str, quote: &str) -> Market {
        Market {
            base: Coin {
                symbol: base.into(),
            },
            quote: Coin {
                symbol: quote.into(),
            },
        }
    }
    fn wallet(venue: ExchangeName, base: i64, quote: i64) -> Wallet {
        Wallet {
            exchange: venue,
            balances: vec![
                WalletBalance {
                    coin: Coin {
                        symbol: "BTC".into(),
                    },
                    amount: base.into(),
                },
                WalletBalance {
                    coin: Coin {
                        symbol: "USDT".into(),
                    },
                    amount: quote.into(),
                },
            ],
        }
    }
    fn new_row(attempt: AttemptId, market: &Market, status: OrderStatus) -> ExecRow {
        ExecRow {
            attempt_id: attempt,
            time: String::new(),
            exchange: ExchangeName::Wallex,
            market: market.clone(),
            side: OrderSide::Sell,
            amount: 2.into(),
            filled: 1.into(),
            price: 99.into(),
            status,
            rebalance: None,
        }
    }
    #[test]
    fn same_asset_on_different_pair_is_reserved_until_fresh_wallet() {
        let a = ExchangeName::Wallex;
        let b = ExchangeName::Nobitex;
        let c = ExchangeName::Bitpin;
        let m = market("BTC", "USDT");
        let other = market("ETH", "USDT");
        let key = execute::pair_key(&m, a, b);
        let other_key = execute::pair_key(&other, a, c);
        let id = AttemptId::now_v7();
        let mut gate = Reservations::default();
        gate.reserve(key.clone(), id, &m, &[a, b], None).unwrap();
        assert!(gate.check(&other_key, &other, &[a, c]).is_err());
        let mut rows = vec![new_row(id, &m, OrderStatus::Partial)];
        let old = Instant::now();
        gate.finish(&key, id, &rows);
        let mut prints: WalletPrints = [const { None }; ExchangeName::COUNT];
        prints[a.index()] = Some(WalletPrint {
            wallet: wallet(a, 10, 10),
            started: old,
        });
        prints[b.index()] = Some(WalletPrint {
            wallet: wallet(b, 10, 10),
            started: old,
        });
        gate.reconcile(&prints, &mut rows);
        assert!(gate.contains_key(&key));
        let later = Instant::now() + std::time::Duration::from_secs(1);
        prints[a.index()].as_mut().unwrap().started = later;
        prints[b.index()].as_mut().unwrap().started = later;
        gate.reconcile(&prints, &mut rows);
        assert!(!gate.contains_key(&key));
    }
    #[test]
    fn charge_partial_settlement_waits_for_observed_fill_and_keeps_cost_separate() {
        let a = ExchangeName::Wallex;
        let b = ExchangeName::Nobitex;
        let m = market("BTC", "USDT");
        let key = execute::pair_key(&m, a, b);
        let id = AttemptId::now_v7();
        let mut gate = Reservations::default();
        let q = ChargeQuote {
            venue: a,
            side: OrderSide::Sell,
            quantity: 2.into(),
            limit: 99.into(),
            target: 2.into(),
            deficit: 198.into(),
            reference: 100.into(),
            cost: 2.into(),
            budget: 3.into(),
            quote_delta: 198.into(),
            base_delta: (-2).into(),
        };
        gate.reserve(key.clone(), id, &m, &[a], Some((q, &wallet(a, 10, 0))))
            .unwrap();
        let mut rows = vec![new_row(id, &m, OrderStatus::Partial)];
        gate.annotate(&mut rows);
        assert_eq!(
            rows[0].rebalance.as_ref().unwrap().estimated_cost,
            Decimal::ONE
        );
        gate.finish(&key, id, &rows);
        let mut prints: WalletPrints = [const { None }; ExchangeName::COUNT];
        let later = Instant::now() + std::time::Duration::from_secs(1);
        prints[a.index()] = Some(WalletPrint {
            wallet: wallet(a, 10, 0),
            started: later,
        });
        gate.reconcile(&prints, &mut rows);
        assert!(gate.contains_key(&key));
        prints[a.index()] = Some(WalletPrint {
            wallet: wallet(a, 9, 99),
            started: later,
        });
        gate.reconcile(&prints, &mut rows);
        assert!(!gate.contains_key(&key));
        assert_eq!(
            rows[0].rebalance.as_ref().unwrap().observed,
            Some(((-1).into(), 99.into(), 1.into()))
        );
    }
    #[test]
    fn uncertain_create_does_not_unlock_on_wallet_poll() {
        let a = ExchangeName::Wallex;
        let b = ExchangeName::Nobitex;
        let m = market("BTC", "USDT");
        let key = execute::pair_key(&m, a, b);
        let id = AttemptId::now_v7();
        let mut gate = Reservations::default();
        gate.reserve(key.clone(), id, &m, &[a], None).unwrap();
        let mut rows = vec![new_row(id, &m, OrderStatus::Uncertain)];
        gate.finish(&key, id, &rows);
        let mut prints: WalletPrints = [const { None }; ExchangeName::COUNT];
        prints[a.index()] = Some(WalletPrint {
            wallet: wallet(a, 9, 99),
            started: Instant::now() + std::time::Duration::from_secs(1),
        });
        gate.reconcile(&prints, &mut rows);
        assert!(gate.contains_key(&key));
    }
}
