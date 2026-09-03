//! Position sizing algorithms, shared between backtesting and live trading.
//!
//! Moved out of backtest.rs so the live loop (run_momentum_loop) can use
//! the exact same sizing logic that was validated in the backtest sweep —
//! previously the live loop hardcoded qty: 1.0, which is just the
//! FixedQty(1.0) sizer with no way to swap it out.

// ---------------------------------------------------------------------
// Running trade stats (needed by FractionalKelly)
// ---------------------------------------------------------------------

/// Running per-share (not dollar) win/loss stats, used by FractionalKelly
/// to estimate its own edge as trading progresses. Per-share rather than
/// dollar-scaled deliberately — the win/loss RATIO Kelly needs is the same
/// regardless of how many shares were actually bought, so tracking it in
/// dollars would just add noise from qty changing trade to trade.
///
/// In backtesting this resets per (strategy, sizer, symbol) run. In live
/// trading, keep one RunningTradeStats per (symbol, sizer) pair alive for
/// the life of the process — it's meant to accumulate across many trades,
/// not reset every loop iteration.
#[derive(Debug, Clone, Default)]
pub struct RunningTradeStats {
    pub trades: u32,
    pub wins: u32,
    pub sum_win_per_share: f64,
    pub sum_loss_per_share: f64, // stored positive (magnitude of losses)
}

impl RunningTradeStats {
    pub fn record(&mut self, pnl_per_share: f64) {
        self.trades += 1;
        if pnl_per_share > 0.0 {
            self.wins += 1;
            self.sum_win_per_share += pnl_per_share;
        } else {
            self.sum_loss_per_share += pnl_per_share.abs();
        }
    }

    pub fn win_rate(&self) -> f64 {
        if self.trades == 0 {
            0.0
        } else {
            self.wins as f64 / self.trades as f64
        }
    }

    pub fn avg_win_per_share(&self) -> f64 {
        if self.wins == 0 {
            0.0
        } else {
            self.sum_win_per_share / self.wins as f64
        }
    }

    pub fn avg_loss_per_share(&self) -> f64 {
        let losses = self.trades - self.wins;
        if losses == 0 {
            0.0
        } else {
            self.sum_loss_per_share / losses as f64
        }
    }
}

// ---------------------------------------------------------------------
// Position sizer
// ---------------------------------------------------------------------

/// The four sizing algorithms from the risk-management discussion. All of
/// them ultimately answer one question: "given this entry price and this
/// stop price, how many shares?" — they just disagree on how much dollar
/// risk to put behind that stop distance.
#[derive(Debug, Clone, Copy)]
pub enum PositionSizer {
    /// Always trade a fixed share count. This is what the live loop did
    /// before this module existed (qty: 1.0) — kept as the baseline every
    /// other sizer gets compared against.
    FixedQty(f64),
    /// Risk a fixed % of current equity per trade, sized by the strategy's
    /// own stop_loss_pct.
    FixedFractional { risk_pct: f64 },
    /// Same idea as FixedFractional, but the stop distance comes from
    /// recent volatility (ATR) instead of a flat %. Wider stops (smaller
    /// size) when the symbol's been choppy lately, tighter stops (bigger
    /// size) when it's been calm — same dollar risk either way.
    VolatilityAtr {
        risk_pct: f64,
        atr_multiplier: f64,
    },
    /// Fractional Kelly, sized off this strategy's own running win rate /
    /// avg win / avg loss as trading progresses. Falls back to a small
    /// fixed-fractional bet until enough trades have closed to estimate
    /// those reliably, and sits out entirely (qty 0) once Kelly's own math
    /// says there's no edge — sizing can't rescue a strategy with negative
    /// expectancy, it can only right-size one that already has an edge.
    FractionalKelly {
        kelly_fraction: f64,
        min_trades_before_kelly: u32,
        fallback_risk_pct: f64,
    },
}

impl PositionSizer {
    pub fn name(&self) -> &'static str {
        match self {
            PositionSizer::FixedQty(_) => "fixed_qty",
            PositionSizer::FixedFractional { .. } => "fixed_fractional",
            PositionSizer::VolatilityAtr { .. } => "volatility_atr",
            PositionSizer::FractionalKelly { .. } => "fractional_kelly",
        }
    }

    /// entry_price/stop_price come from the strategy + (for VolatilityAtr)
    /// the current ATR reading. `running` is this symbol+sizer's own trade
    /// history so far — Kelly needs it, the others ignore it.
    pub fn calculate_qty(
        &self,
        equity: f64,
        entry_price: f64,
        stop_price: f64,
        running: &RunningTradeStats,
    ) -> f64 {
        let stop_distance = (entry_price - stop_price).abs();
        if stop_distance <= 0.0 || equity <= 0.0 {
            return 0.0; // can't size safely — skip the trade rather than divide by zero
        }

        match self {
            PositionSizer::FixedQty(qty) => *qty,

            PositionSizer::FixedFractional { risk_pct } => (equity * risk_pct) / stop_distance,

            PositionSizer::VolatilityAtr { risk_pct, .. } => (equity * risk_pct) / stop_distance,

            PositionSizer::FractionalKelly {
                kelly_fraction,
                min_trades_before_kelly,
                fallback_risk_pct,
            } => {
                let avg_loss = running.avg_loss_per_share();
                if running.trades < *min_trades_before_kelly || avg_loss <= 0.0 {
                    return (equity * fallback_risk_pct) / stop_distance;
                }

                let win_rate = running.win_rate();
                let b = running.avg_win_per_share() / avg_loss; // win/loss ratio
                let kelly_f = win_rate - (1.0 - win_rate) / b;
                let effective_risk_pct = (kelly_f * kelly_fraction).max(0.0);

                if effective_risk_pct <= 0.0 {
                    0.0 // Kelly's own math says no edge right now — sit out
                } else {
                    (equity * effective_risk_pct) / stop_distance
                }
            }
        }
    }
}

/// The sizers to run in a full comparison sweep (backtesting use).
pub fn default_sizers() -> Vec<PositionSizer> {
    vec![
        PositionSizer::FixedQty(1.0),
        PositionSizer::FixedFractional { risk_pct: 0.01 },
        PositionSizer::VolatilityAtr {
            risk_pct: 0.01,
            atr_multiplier: 2.0,
        },
        PositionSizer::FractionalKelly {
            kelly_fraction: 0.5,
            min_trades_before_kelly: 10,
            fallback_risk_pct: 0.01,
        },
    ]
}