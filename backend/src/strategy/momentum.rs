use crate::indicators::{Ema, RateOfChange};
use crate::market_data::Bar;
use crate::models::{Position, Signal, StrategyStats};

#[derive(Clone, Copy)]
pub struct MomentumConfig {
    pub fast_period: u32,
    pub slow_period: u32,
    pub roc_period: usize,
    pub roc_entry_threshold: f64,
    pub stop_loss_pct: f64,
    pub trailing_stop_pct: f64,
    pub trail_activation_pct: f64,
}

pub struct MomentumStrategy {
    config: MomentumConfig,
    fast_ema: Ema,
    slow_ema: Ema,
    roc: RateOfChange,
    pub position: Option<Position>,
    pub stats: StrategyStats,
}

impl MomentumStrategy {
    pub fn new(config: MomentumConfig) -> Self {
        MomentumStrategy {
            fast_ema: Ema::new(config.fast_period),
            slow_ema: Ema::new(config.slow_period),
            roc: RateOfChange::new(config.roc_period),
            position: None,
            stats: StrategyStats::default(),
            config,
        }
    }

    pub fn on_bar(&mut self, bar: &Bar) -> Signal {
        let fast = self.fast_ema.update(bar.c);
        let slow = self.slow_ema.update(bar.c);
        let roc = self.roc.update(bar.c);

        match &mut self.position {
            None => {
                let trend_up = fast > slow;
                let velocity_confirmed = roc.map_or(false, |r| r > self.config.roc_entry_threshold);

                if trend_up && velocity_confirmed {
                    self.position = Some(Position {
                        entry_price: bar.c,
                        qty: 0.0,
                        highest_price: bar.c,
                    });
                    Signal::Enter
                } else {
                    Signal::Hold
                }
            }

            Some(pos) => {
                pos.highest_price = pos.highest_price.max(bar.c);

                let hard_stop = pos.entry_price * (1.0 - self.config.stop_loss_pct);

                let profit_pct = (pos.highest_price - pos.entry_price) / pos.entry_price;
                let trailing_active = profit_pct >= self.config.trail_activation_pct;
                let trailing_stop = pos.highest_price * (1.0 - self.config.trailing_stop_pct);

                let effective_stop = if trailing_active {
                    trailing_stop.max(hard_stop)
                } else {
                    hard_stop
                };

                let momentum_loss = fast < slow;

                if bar.c <= effective_stop || momentum_loss {
                    // Realized P&L assumes 1 unit, matching the hardcoded
                    // qty in run_momentum_loop — Position.qty is still the
                    // known placeholder (always 0.0), so it can't be used here.
                    let realized_pnl = bar.c - pos.entry_price;
                    self.position = None;
                    self.stats.record_close(realized_pnl);
                    Signal::Exit
                } else {
                    self.stats.mark_open(bar.c - pos.entry_price);
                    Signal::Hold
                }
            }
        }
    }

    pub fn get_fast_ema(&self) -> f64 {
        self.fast_ema.value().unwrap_or(0.0)
    }

    pub fn get_slow_ema(&self) -> f64 {
        self.slow_ema.value().unwrap_or(0.0)
    }

    pub fn get_stats(&self) -> StrategyStats {
        self.stats.clone()
    }
}

impl crate::models::Strategy for MomentumStrategy {
    fn on_bar(&mut self, bar: &Bar) -> Signal {
        MomentumStrategy::on_bar(self, bar)
    }
    fn stats(&self) -> StrategyStats {
        self.get_stats()
    }
    fn open_position(&self) -> Option<Position> {
        self.position.clone()
    }
    fn stop_loss_pct(&self) -> f64 {
        self.config.stop_loss_pct
    }
}

#[cfg(test)]
#[path = "../tests/momentum_tests.rs"]
mod tests;