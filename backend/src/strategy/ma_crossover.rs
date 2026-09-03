use crate::indicators::Sma;
use crate::market_data::Bar;
use crate::models::{Position, Signal, StrategyStats};

/// A deliberately "bare" trend-following strategy: enter on any fast/slow SMA
/// crossover, no confirmation filter. Useful as a baseline to compare against
/// MomentumStrategy — it shows you what you'd get WITHOUT the ROC velocity
/// gate, i.e. how much whipsaw that filter is actually saving you from.
#[derive(Clone)]
pub struct MaCrossoverConfig {
    pub fast_period: usize,
    pub slow_period: usize,
    pub stop_loss_pct: f64,
    pub trailing_stop_pct: f64,
    pub trail_activation_pct: f64,
    pub crossover_band_pct: f64,
    pub min_hold_bars: usize,
}

pub struct MaCrossoverStrategy {
    config: MaCrossoverConfig,
    fast_sma: Sma,
    slow_sma: Sma,
    pub position: Option<Position>,
    pub stats: StrategyStats,
    bars_held: usize,
}

impl MaCrossoverStrategy {
    pub fn new(config: MaCrossoverConfig) -> Self {
        MaCrossoverStrategy {
            fast_sma: Sma::new(config.fast_period),
            slow_sma: Sma::new(config.slow_period),
            position: None,
            stats: StrategyStats::default(),
            bars_held: 0,
            config,
        }
    }

    pub fn on_bar(&mut self, bar: &Bar) -> Signal {
        let fast = self.fast_sma.update(bar.c);
        let slow = self.slow_sma.update(bar.c);

        // Both windows need to be full before the crossover means anything —
        // otherwise you're comparing a real average to a partially-formed one.
        let (fast, slow) = match (fast, slow) {
            (Some(f), Some(s)) => (f, s),
            _ => return Signal::Hold,
        };

        match &mut self.position {
            None => {
                if fast > slow * (1.0 + self.config.crossover_band_pct) {
                    self.position = Some(Position {
                        entry_price: bar.c,
                        qty: 0.0,
                        highest_price: bar.c,
                    });
                    self.bars_held = 0;
                    Signal::Enter
                } else {
                    Signal::Hold
                }
            }
            Some(pos) => {
                self.bars_held += 1;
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

                let crossed_down = fast < slow * (1.0 + self.config.crossover_band_pct);

                if bar.c <= effective_stop || (crossed_down && self.bars_held >= self.config.min_hold_bars) {
                    let realized_pnl = bar.c - pos.entry_price; // assumes 1 unit, see momentum.rs note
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

    pub fn get_fast_ma(&self) -> f64 {
        self.fast_sma.value().unwrap_or(0.0)
    }

    pub fn get_slow_ma(&self) -> f64 {
        self.slow_sma.value().unwrap_or(0.0)
    }

    pub fn get_stats(&self) -> StrategyStats {
        self.stats.clone()
    }
}

impl crate::models::Strategy for MaCrossoverStrategy {
    fn on_bar(&mut self, bar: &Bar) -> Signal {
        MaCrossoverStrategy::on_bar(self, bar)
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

