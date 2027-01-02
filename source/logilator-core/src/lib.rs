//! Logilator position sizing, ported from Logilator 16.1.
//!
//! `preview` mirrors the live numbers of the browser calculator.
//! `build_plan` mirrors the server's order plan, which rounds to the exchange's
//! price and quantity steps. Only `build_plan` may ever feed an order.
//!
//! Quantities are in the base coin. Exchanges that size in contracts must
//! convert, and test that conversion, before using these numbers.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Long,
    Short,
}

/// Fee rates as fractions (0.0002 = 0.02%).
#[derive(Clone, Copy, Debug)]
pub struct Fees {
    pub maker: f64,
    pub taker: f64,
}

impl Default for Fees {
    fn default() -> Self {
        Self {
            maker: 0.0002,
            taker: 0.00055,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Trade {
    pub side: Side,
    pub balance: f64,
    pub risk_amount: f64,
    pub entry: f64,
    pub stop_loss: f64,
    pub take_profit: f64,
}

/// Exchange limits for one market. Steps stay as text to keep their decimals.
#[derive(Clone, Debug)]
pub struct Instrument<'a> {
    pub tick_size: &'a str,
    pub qty_step: &'a str,
    pub min_qty: f64,
    pub max_qty: f64,
    pub min_leverage: f64,
    pub max_leverage: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SizingError {
    /// A value is missing, not finite, zero or negative.
    InvalidInput,
    RiskExceedsBalance,
    /// Stop loss or take profit is on the wrong side of the entry.
    WrongSide,
    BelowMinimumQty,
    AboveMaximumQty,
    LeverageTooHigh,
    /// Estimated liquidation would happen before the stop loss triggers.
    LiquidationBeforeStop,
}

#[derive(Clone, Debug)]
pub struct Preview {
    pub notional: f64,
    pub qty: f64,
    pub leverage: f64,
    pub risk_reward: f64,
    pub margin: f64,
    pub fee_reserve: f64,
    pub gross_profit: f64,
    pub net_profit: f64,
    pub net_loss: f64,
    pub liquidation: f64,
    pub liquidation_before_stop: bool,
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub entry: String,
    pub stop_loss: String,
    pub take_profit: String,
    pub qty: String,
    pub notional: f64,
    pub leverage: f64,
    pub risk: f64,
    pub gross_profit: f64,
    pub net_profit: f64,
    pub loss_with_fees: f64,
    pub liquidation: f64,
}

fn validate(t: &Trade) -> Result<(), SizingError> {
    let values = [
        t.balance,
        t.risk_amount,
        t.entry,
        t.stop_loss,
        t.take_profit,
    ];
    if values.iter().any(|v| !v.is_finite() || *v <= 0.0) {
        return Err(SizingError::InvalidInput);
    }
    if t.risk_amount > t.balance {
        return Err(SizingError::RiskExceedsBalance);
    }
    Ok(())
}

fn right_sides(side: Side, entry: f64, stop: f64, target: f64) -> bool {
    match side {
        Side::Long => stop < entry && target > entry,
        Side::Short => stop > entry && target < entry,
    }
}

/// Live estimate, without exchange rounding.
pub fn preview(t: &Trade, fees: Fees) -> Result<Preview, SizingError> {
    validate(t)?;
    if !right_sides(t.side, t.entry, t.stop_loss, t.take_profit) {
        return Err(SizingError::WrongSide);
    }
    let long = t.side == Side::Long;
    let stop_dist = (t.entry - t.stop_loss).abs();
    let target_dist = (t.entry - t.take_profit).abs();
    let notional = t.risk_amount / (stop_dist / t.entry);
    let qty = notional / t.entry;
    let gross_profit = qty * target_dist;
    let leverage = (notional / t.balance).ceil();
    let inv = if long {
        1.0 - 1.0 / leverage
    } else {
        1.0 + 1.0 / leverage
    };
    let margin = notional / leverage;
    let fee_reserve = notional * fees.taker + notional * inv * fees.taker;
    let entry_fee = notional * fees.maker;
    let target_fee = qty * t.take_profit * fees.taker;
    let stop_fee = qty * t.stop_loss * fees.taker;
    let liquidation = t.entry * inv;
    Ok(Preview {
        notional,
        qty,
        leverage,
        risk_reward: gross_profit / t.risk_amount,
        margin,
        fee_reserve,
        gross_profit,
        net_profit: gross_profit - (entry_fee + target_fee),
        net_loss: t.risk_amount + (entry_fee + stop_fee),
        liquidation,
        liquidation_before_stop: if long {
            liquidation >= t.stop_loss
        } else {
            liquidation <= t.stop_loss
        },
    })
}

/// Liquidation estimate (isolated margin) with a maintenance-margin safety
/// buffer in percent. An estimate only: the exchange's tiers decide the real one.
pub fn liquidation_estimate(side: Side, entry: f64, leverage: f64, buffer_pct: f64) -> f64 {
    let buffer = buffer_pct / 100.0;
    match side {
        Side::Long => entry * (1.0 - 1.0 / leverage + buffer),
        Side::Short => entry * (1.0 + 1.0 / leverage - buffer),
    }
}

fn decimals_of(step: &str) -> usize {
    if let Some((mantissa, exp)) = step.split_once("e-") {
        let frac = mantissa.split_once('.').map_or(0, |(_, f)| f.len());
        return exp.parse::<usize>().unwrap_or(0) + frac;
    }
    step.split_once('.').map_or(0, |(_, f)| f.len())
}

#[derive(Clone, Copy)]
enum Round {
    Nearest,
    Floor,
}

fn round_step(value: f64, step: &str, mode: Round) -> Result<String, SizingError> {
    let decimals = decimals_of(step);
    let scale = 10f64.powi(decimals as i32);
    let step_value: f64 = step.parse().map_err(|_| SizingError::InvalidInput)?;
    let step_int = (step_value * scale).round();
    if step_int.is_nan() || step_int <= 0.0 {
        return Err(SizingError::InvalidInput);
    }
    let x = value * scale / step_int;
    let n = match mode {
        Round::Nearest => x.round(),
        Round::Floor => (x + 1e-9).floor(),
    };
    Ok(format!("{:.*}", decimals, n * step_int / scale))
}

fn number(text: &str) -> Result<f64, SizingError> {
    text.parse().map_err(|_| SizingError::InvalidInput)
}

/// The order plan. `liq_buffer_pct` is the safety margin added to the
/// liquidation estimate, in percent.
pub fn build_plan(
    t: &Trade,
    inst: &Instrument<'_>,
    fees: Fees,
    liq_buffer_pct: f64,
) -> Result<Plan, SizingError> {
    validate(t)?;
    let entry = round_step(t.entry, inst.tick_size, Round::Nearest)?;
    let stop_loss = round_step(t.stop_loss, inst.tick_size, Round::Nearest)?;
    let take_profit = round_step(t.take_profit, inst.tick_size, Round::Nearest)?;
    let (e, s, tp) = (number(&entry)?, number(&stop_loss)?, number(&take_profit)?);
    if !right_sides(t.side, e, s, tp) {
        return Err(SizingError::WrongSide);
    }
    let long = t.side == Side::Long;
    let stop_dist = (e - s).abs();
    // rounded down: never risk more than requested
    let qty = round_step(t.risk_amount / stop_dist, inst.qty_step, Round::Floor)?;
    let q = number(&qty)?;
    if q.is_nan() || q < inst.min_qty {
        return Err(SizingError::BelowMinimumQty);
    }
    if q > inst.max_qty {
        return Err(SizingError::AboveMaximumQty);
    }
    let notional = q * e;
    let leverage = (notional / t.balance - 1e-9)
        .ceil()
        .max(1.0)
        .max(inst.min_leverage.ceil());
    if leverage > inst.max_leverage {
        return Err(SizingError::LeverageTooHigh);
    }
    let liquidation = liquidation_estimate(t.side, e, leverage, liq_buffer_pct);
    if (long && liquidation >= s) || (!long && liquidation <= s) {
        return Err(SizingError::LiquidationBeforeStop);
    }
    let risk = q * stop_dist;
    let gross_profit = q * (tp - e).abs();
    let entry_fee = notional * fees.maker;
    Ok(Plan {
        entry,
        stop_loss,
        take_profit,
        qty,
        notional,
        leverage,
        risk,
        gross_profit,
        net_profit: gross_profit - entry_fee - q * tp * fees.taker,
        loss_with_fees: risk + entry_fee + q * s * fees.taker,
        liquidation,
    })
}

/// Base-tier USDT perpetual fees, checked 1 January 2027. Accounts with
/// discounts pay less; these are the safe (higher) figures.
impl Fees {
    /// `exchange` is a chart's exchange name, such as `OKXLinear`. Unknown
    /// names get Bybit's rates, the highest of the list.
    pub fn for_exchange(exchange: &str) -> (&'static str, Fees) {
        let of = |maker, taker| Fees { maker, taker };
        if exchange.starts_with("OKX") {
            ("OKX", of(0.0002, 0.0005))
        } else if exchange.starts_with("Binance") {
            ("Binance", of(0.0002, 0.0005))
        } else if exchange.starts_with("Hyperliquid") {
            ("Hyperliquid", of(0.00015, 0.00045))
        } else if exchange.starts_with("MEXC") {
            ("MEXC", of(0.0, 0.0002))
        } else {
            ("Bybit", Fees::default())
        }
    }
}
