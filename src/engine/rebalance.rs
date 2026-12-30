//! Opportunity-triggered inventory conversion; not an arbitrage leg.
use rust_decimal::Decimal;

use super::domain::models::{ExchangeName, OrderBook, OrderSide};
use super::{
    Leg,
    execute::{self, Step},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChargeQuote {
    pub venue: ExchangeName,
    pub side: OrderSide,
    pub quantity: Decimal,
    pub limit: Decimal,
    pub target: Decimal,
    pub deficit: Decimal,
    pub reference: Decimal,
    pub cost: Decimal,
    pub budget: Decimal,
    pub quote_delta: Decimal,
    pub base_delta: Decimal,
}

pub fn fee_rate(percent: Decimal) -> Decimal {
    percent / Decimal::from(100)
}

/// Fees may be deducted in either asset. Reserve a conservative upper bound
/// on the debit and lower bound on the credit independently.
pub fn debit(side: OrderSide, quantity: Decimal, price: Decimal, fee: Decimal) -> Decimal {
    let gross = match side {
        OrderSide::Buy => quantity * price,
        OrderSide::Sell => quantity,
    };
    gross * (Decimal::ONE + fee)
}

pub fn profit(leg: &Leg, quantity: Decimal, buy_fee: Decimal, sell_fee: Decimal) -> Decimal {
    // Use the worse of quote- and base-denominated fees at replacement prices.
    let buy_cost = leg.ask + leg.ask.max(leg.bid) * buy_fee;
    let sell_credit = leg.bid - leg.bid.max(leg.ask) * sell_fee;
    quantity * (sell_credit - buy_cost)
}

pub fn charge_quote(
    leg: &Leg,
    venue: ExchangeName,
    book: &OrderBook,
    buy_quote: Decimal,
    sell_base: Decimal,
    source: Decimal,
    buy_fee: Decimal,
    sell_fee: Decimal,
    buy_step: Option<Step>,
    sell_step: Option<Step>,
) -> Result<ChargeQuote, String> {
    if !(Decimal::ZERO..Decimal::ONE).contains(&buy_fee)
        || !(Decimal::ZERO..Decimal::ONE).contains(&sell_fee)
    {
        return Err("invalid fee rate".into());
    }
    if leg.ask <= Decimal::ZERO || leg.bid <= Decimal::ZERO || source <= Decimal::ZERO {
        return Err("no available funding asset or invalid price".into());
    }
    let target = execute::fit(leg.amount, leg.ask, leg.bid, buy_step, sell_step)
        .ok_or("opportunity does not fit venue steps")?;
    let quote_need = debit(OrderSide::Buy, target, leg.ask, buy_fee);
    let base_need = debit(OrderSide::Sell, target, leg.bid, sell_fee);
    let quote_deficit = (quote_need - buy_quote).max(Decimal::ZERO);
    let base_deficit = (base_need - sell_base).max(Decimal::ZERO);
    if quote_deficit > Decimal::ZERO && base_deficit > Decimal::ZERO {
        return Err("both venues lack funding for this size; use a smaller arbitrage or rebalance separately".into());
    }
    let (side, deficit, fee, reference, step, levels) = if venue == leg.buy {
        (
            OrderSide::Sell,
            quote_deficit,
            buy_fee,
            leg.ask,
            buy_step,
            &book.bids,
        )
    } else if venue == leg.sell {
        (
            OrderSide::Buy,
            base_deficit,
            sell_fee,
            leg.bid,
            sell_step,
            &book.asks,
        )
    } else {
        return Err("venue is not in this opportunity".into());
    };
    if deficit <= Decimal::ZERO {
        return Err("wallet already has enough funds".into());
    }
    let funded = execute::fit(
        target
            .min(buy_quote / debit(OrderSide::Buy, Decimal::ONE, leg.ask, buy_fee))
            .min(sell_base / (Decimal::ONE + sell_fee)),
        leg.ask,
        leg.bid,
        buy_step,
        sell_step,
    )
    .unwrap_or_default();
    let budget = profit(leg, target - funded, buy_fee, sell_fee) / Decimal::from(2);
    if budget <= Decimal::ZERO {
        return Err("no positive incremental arbitrage gain".into());
    }
    let mut levels: Vec<_> = levels
        .iter()
        .filter(|l| l.price > Decimal::ZERO && l.quantity > Decimal::ZERO)
        .collect();
    levels.sort_by(|a, b| match side {
        OrderSide::Buy => a.price.cmp(&b.price),
        OrderSide::Sell => b.price.cmp(&a.price),
    });
    let mut depth = Decimal::ZERO;
    for level in levels {
        depth += level.quantity;
        let limit = match side {
            OrderSide::Buy => execute::on_tick_up(level.price, step),
            OrderSide::Sell => execute::on_tick(level.price, step),
        };
        if limit <= Decimal::ZERO {
            continue;
        }
        let net_credit = match side {
            OrderSide::Buy => Decimal::ONE - fee,
            OrderSide::Sell => limit * (Decimal::ONE - fee),
        };
        let Some(quantity) = execute::fit_up(deficit / net_credit, limit, step) else {
            continue;
        };
        if quantity > depth || debit(side, quantity, limit, fee) > source {
            continue;
        }
        let (quote_delta, base_delta, cost) = match side {
            OrderSide::Sell => (
                quantity * limit * (Decimal::ONE - fee),
                -quantity * (Decimal::ONE + fee),
                quantity * (reference - limit + fee * reference.max(limit)),
            ),
            OrderSide::Buy => (
                -quantity * limit * (Decimal::ONE + fee),
                quantity * (Decimal::ONE - fee),
                quantity * (limit - reference + fee * reference.max(limit)),
            ),
        };
        if cost > budget {
            continue;
        }
        return Ok(ChargeQuote {
            venue,
            side,
            quantity,
            limit,
            target,
            deficit,
            reference,
            cost,
            budget,
            quote_delta,
            base_delta,
        });
    }
    Err("cannot fund the deficit within available balance, depth, venue rules and incremental profit budget".into())
}

#[cfg(test)]
mod tests;
