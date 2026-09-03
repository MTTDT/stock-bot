use crate::indicators::BollingerBands;
use crate::market_data::Bar;
use crate::models::{Position, Signal, StrategyStats};

/// Contrarian strategy: bets that price snaps back toward its recent average
/// after an extreme move, rather than continuing to trend. Opposite thesis to
/// momentum/MA crossover — this one buys weakness instead of strength.
#[derive(Clone)]
pub struct MeanReversionConfig {
    pub period: usize,
    /// Enter when price is this many std devs BELOW the rolling mean
    /// (e.g. 2.0 = "oversold").
    pub entry_z_score: f64,
    /// Exit when price recovers to this many std devs from the mean
    /// (e.g. 0.0 = back to the mean, 0.5 = doesn't need to fully revert).
    pub exit_z_score: f64,
    pub stop_loss_pct: f64,
    /// Optional bar-count cap: mean reversion can be "wrong" and price just
    /// keeps drifting away from the mean instead of reverting. Without a time
    /// stop you're relying on the stop-loss alone to cut a broken thesis.
    pub max_hold_bars: Option<u32>,
}

pub struct MeanReversionStrategy {
    config: MeanReversionConfig,
    bands: BollingerBands,
    pub position: Option<Position>,
    bars_in_position: u32,
    last_mean: f64,
    last_std_dev: f64,
    pub stats: StrategyStats,
}

impl MeanReversionStrategy {
    pub fn new(config: MeanReversionConfig) -> Self {
        MeanReversionStrategy {
            bands: BollingerBands::new(config.period),
            position: None,
            bars_in_position: 0,
            last_mean: 0.0,
            last_std_dev: 0.0,
            stats: StrategyStats::default(),
            config,
        }
    }

    pub fn on_bar(&mut self, bar: &Bar) -> Signal {
        let stats = match self.bands.update(bar.c) {
            Some(s) => s,
            None => return Signal::Hold, // window not full yet
        };
        self.last_mean = stats.mean;
        self.last_std_dev = stats.std_dev;

        // A zero-variance window (e.g. stale/flat feed) makes z-score
        // division blow up — bail out rather than divide by zero.
        if stats.std_dev == 0.0 {
            return Signal::Hold;
        }

        let z_score = (bar.c - stats.mean) / stats.std_dev;

        match &mut self.position {
            None => {
                if z_score <= -self.config.entry_z_score {
                    self.position = Some(Position {
                        entry_price: bar.c,
                        qty: 0.0,
                        highest_price: bar.c,
                    });
                    self.bars_in_position = 0;
                    Signal::Enter
                } else {
                    Signal::Hold
                }
            }
            Some(pos) => {
                self.bars_in_position += 1;
                pos.highest_price = pos.highest_price.max(bar.c);

                // Fixed stop only (no trailing stop) — mean reversion trades
                // are meant to be short-lived, so a trailing stop mostly just
                // adds noise rather than protecting meaningful open profit.
                let hard_stop = pos.entry_price * (1.0 - self.config.stop_loss_pct);
                let reverted = z_score >= self.config.exit_z_score;
                let timed_out = self
                    .config
                    .max_hold_bars
                    .map_or(false, |max| self.bars_in_position >= max);

                if bar.c <= hard_stop || reverted || timed_out {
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

    pub fn get_mean(&self) -> f64 {
        self.last_mean
    }

    pub fn get_std_dev(&self) -> f64 {
        self.last_std_dev
    }

    pub fn get_stats(&self) -> StrategyStats {
        self.stats.clone()
    }
}

impl crate::models::Strategy for MeanReversionStrategy {
    fn on_bar(&mut self, bar: &Bar) -> Signal {
        MeanReversionStrategy::on_bar(self, bar)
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
