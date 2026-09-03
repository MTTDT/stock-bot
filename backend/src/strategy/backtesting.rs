use crate::error::AppError;
use crate::indicators::Atr;
use crate::market_data::{self, Bar};
use crate::models::{Signal, Strategy, StrategyStats};
use crate::state::AppState;
use crate::strategy::ma_crossover::{MaCrossoverConfig, MaCrossoverStrategy};
use crate::strategy::mean_reversion::{MeanReversionConfig, MeanReversionStrategy};
use crate::strategy::momentum::{MomentumConfig, MomentumStrategy};
use crate::tasks::{ma_crossover_default_config, momentum_default_config};
use crate::strategy::sizers::{default_sizers, PositionSizer, RunningTradeStats};
use chrono::{DateTime, Utc};
use std::collections::HashMap;



// ---------------------------------------------------------------------
// Backtest runner
// ---------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct TradeLogEntry {
    pub timestamp: DateTime<Utc>,
    pub signal: Signal,
    pub price: f64,
    pub qty: f64,
}

pub struct BacktestResult {
    pub strategy_name: String,
    pub sizer_name: String,
    pub symbol: String,
    pub trades_closed: u32,
    pub win_rate: f64,
    pub total_pnl_dollars: f64,
    pub ending_equity: f64,
    pub max_drawdown_dollars: f64,
    pub max_drawdown_pct: f64,
    pub trade_log: Vec<TradeLogEntry>,
}

const ATR_PERIOD: usize = 14;

/// Runs one strategy with one position sizer over historical bars, tracking
/// real dollar equity (starting_equity, compounding trade to trade) rather
/// than the strategy's own per-share StrategyStats — necessary because qty
/// now varies trade to trade depending on the sizer, and StrategyStats was
/// built assuming a fixed 1-share trade (matching what's actually live).
pub fn run_backtest_with_sizing<S: Strategy>(
    mut strategy: S,
    symbol: &str,
    strategy_name: &str,
    sizer: PositionSizer,
    starting_equity: f64,
    bars: &[Bar],
) -> BacktestResult {
    let mut equity = starting_equity;
    let mut peak_equity = starting_equity;
    let mut max_dd_dollars: f64 = 0.0;
    let mut trade_log = Vec::new();
    let mut atr = Atr::new(ATR_PERIOD);
    let mut open_trade: Option<(f64, f64)> = None; // (entry_price, qty)
    let mut running = RunningTradeStats::default();

    for bar in bars {
        let atr_value = atr.update(bar.h, bar.l, bar.c);
        let signal = strategy.on_bar(bar);

        match signal {
            Signal::Enter => {
                let fallback_stop_price = bar.c * (1.0 - strategy.stop_loss_pct());
                let stop_price = match sizer {
                    PositionSizer::VolatilityAtr { atr_multiplier, .. } => atr_value
                        .map(|a| bar.c - atr_multiplier * a)
                        .unwrap_or(fallback_stop_price),
                    _ => fallback_stop_price,
                };

                let qty = sizer.calculate_qty(equity, bar.c, stop_price, &running);
                // Cap at what's actually affordable, allowing fractional
                // shares (Alpaca supports this for most symbols) rather
                // than skipping the trade outright when the sizer's raw
                // qty would cost more than current equity.
                let max_affordable_qty = if bar.c > 0.0 { equity / bar.c } else { 0.0 };
                let qty = qty.min(max_affordable_qty);

                if qty > 0.0001 {
                    open_trade = Some((bar.c, qty));
                    trade_log.push(TradeLogEntry {
                        timestamp: bar.t,
                        signal,
                        price: bar.c,
                        qty,
                    });
                }
            }
            Signal::Exit => {
                if let Some((entry_price, qty)) = open_trade.take() {
                    let pnl_per_share = bar.c - entry_price;
                    let pnl_dollars = pnl_per_share * qty;
                    equity += pnl_dollars;
                    running.record(pnl_per_share);

                    trade_log.push(TradeLogEntry {
                        timestamp: bar.t,
                        signal,
                        price: bar.c,
                        qty,
                    });
                }
            }
            Signal::Hold => {}
        }

        if equity > peak_equity {
            peak_equity = equity;
        }
        let drawdown = peak_equity - equity;
        if drawdown > max_dd_dollars {
            max_dd_dollars = drawdown;
        }
    }

    BacktestResult {
        strategy_name: strategy_name.to_string(),
        sizer_name: sizer.name().to_string(),
        symbol: symbol.to_string(),
        trades_closed: running.trades,
        win_rate: running.win_rate(),
        total_pnl_dollars: equity - starting_equity,
        ending_equity: equity,
        max_drawdown_dollars: max_dd_dollars,
        max_drawdown_pct: if peak_equity > 0.0 {
            max_dd_dollars / peak_equity * 100.0
        } else {
            0.0
        },
        trade_log,
    }
}

/// Runs all three strategies against all four default sizers — 12 runs
/// total — for one symbol, so you can see which strategy+sizer PAIR
/// performs best, not just which strategy.
pub fn run_full_comparison(symbol: &str, bars: &[Bar], starting_equity: f64) -> Vec<BacktestResult> {
    let mut results = Vec::new();

    for sizer in default_sizers() {
        results.push(run_backtest_with_sizing(
            MomentumStrategy::new(momentum_default_config()),
            symbol,
            "momentum",
            sizer,
            starting_equity,
            bars,
        ));
        results.push(run_backtest_with_sizing(
            MaCrossoverStrategy::new(ma_crossover_default_config()),
            symbol,
            "ma_crossover",
            sizer,
            starting_equity,
            bars,
        ));
       
    }

    results.sort_by(|a, b| b.total_pnl_dollars.partial_cmp(&a.total_pnl_dollars).unwrap());
    results
}

pub fn print_comparison(results: &[BacktestResult]) {
    println!(
        "{:<16} {:<18} {:<8} {:>7} {:>7} {:>12} {:>14} {:>10} {:>8}",
        "strategy", "sizer", "symbol", "trades", "win %", "total pnl", "end equity", "max dd $", "max dd %"
    );
    for r in results {
        println!(
            "{:<16} {:<18} {:<8} {:>7} {:>6.0}% {:>12.2} {:>14.2} {:>10.2} {:>7.1}%",
            r.strategy_name,
            r.sizer_name,
            r.symbol,
            r.trades_closed,
            r.win_rate * 100.0,
            r.total_pnl_dollars,
            r.ending_equity,
            r.max_drawdown_dollars,
            r.max_drawdown_pct,
        );
    }
}

// ---------------------------------------------------------------------
// Timeframe-specific config sweep
// ---------------------------------------------------------------------
//
// Minute and hour bars have genuinely different volatility character per
// bar — an hourly bar aggregates 60x the price movement of a 1-minute bar
// — so a config tuned for one is usually wrong for the other (same issue
// that broke the earlier minute-bar backtest run: daily-tuned config on
// intraday data). These are two SEPARATE sets per strategy, not one set
// reused across timeframes.
//
// IMPORTANT: fetch bars with a MATCHING timeframe string before calling
// the "minute" sweep on "1Min" bars, or "hour" sweep on "1Hour" bars — this
// module has no way to verify the bars you pass in actually match the
// label you're using.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigTimeframe {
    Minute,
    Hour,
}

fn momentum_minute_configs() -> Vec<MomentumConfig> {
    vec![
        // MomentumConfig { fast_period: 3, slow_period: 8, roc_period: 3, roc_entry_threshold: 0.08, stop_loss_pct: 0.0025, trailing_stop_pct: 0.0015, trail_activation_pct: 0.0010 },
        // MomentumConfig { fast_period: 3, slow_period: 10, roc_period: 3, roc_entry_threshold: 0.10, stop_loss_pct: 0.0030, trailing_stop_pct: 0.0020, trail_activation_pct: 0.0012 },
        // MomentumConfig { fast_period: 5, slow_period: 12, roc_period: 4, roc_entry_threshold: 0.12, stop_loss_pct: 0.0035, trailing_stop_pct: 0.0022, trail_activation_pct: 0.0014 },
        // MomentumConfig { fast_period: 5, slow_period: 15, roc_period: 5, roc_entry_threshold: 0.15, stop_loss_pct: 0.0040, trailing_stop_pct: 0.0025, trail_activation_pct: 0.0016 },
        // MomentumConfig { fast_period: 5, slow_period: 18, roc_period: 5, roc_entry_threshold: 0.18, stop_loss_pct: 0.0045, trailing_stop_pct: 0.0028, trail_activation_pct: 0.0018 },
        // MomentumConfig { fast_period: 6, slow_period: 20, roc_period: 6, roc_entry_threshold: 0.20, stop_loss_pct: 0.0050, trailing_stop_pct: 0.0030, trail_activation_pct: 0.0020 },
        MomentumConfig { fast_period: 7, slow_period: 21, roc_period: 7, roc_entry_threshold: 0.22, stop_loss_pct: 0.0060, trailing_stop_pct: 0.0035, trail_activation_pct: 0.0022 },
        // MomentumConfig { fast_period: 8, slow_period: 24, roc_period: 8, roc_entry_threshold: 0.25, stop_loss_pct: 0.0070, trailing_stop_pct: 0.0040, trail_activation_pct: 0.0025 },
        // MomentumConfig { fast_period: 9, slow_period: 27, roc_period: 8, roc_entry_threshold: 0.28, stop_loss_pct: 0.0080, trailing_stop_pct: 0.0045, trail_activation_pct: 0.0030 },
        // MomentumConfig { fast_period: 10, slow_period: 30, roc_period: 10, roc_entry_threshold: 0.30, stop_loss_pct: 0.0100, trailing_stop_pct: 0.0050, trail_activation_pct: 0.0035 },
    ]
}

fn momentum_hour_configs() -> Vec<MomentumConfig> {
    vec![
        MomentumConfig { fast_period: 3, slow_period: 9, roc_period: 3, roc_entry_threshold: 0.30, stop_loss_pct: 0.010, trailing_stop_pct: 0.006, trail_activation_pct: 0.004 },
        MomentumConfig { fast_period: 4, slow_period: 12, roc_period: 4, roc_entry_threshold: 0.40, stop_loss_pct: 0.012, trailing_stop_pct: 0.007, trail_activation_pct: 0.0045 },
        MomentumConfig { fast_period: 5, slow_period: 15, roc_period: 5, roc_entry_threshold: 0.50, stop_loss_pct: 0.014, trailing_stop_pct: 0.008, trail_activation_pct: 0.005 },
        MomentumConfig { fast_period: 6, slow_period: 18, roc_period: 6, roc_entry_threshold: 0.60, stop_loss_pct: 0.016, trailing_stop_pct: 0.009, trail_activation_pct: 0.006 },
        MomentumConfig { fast_period: 7, slow_period: 21, roc_period: 7, roc_entry_threshold: 0.70, stop_loss_pct: 0.018, trailing_stop_pct: 0.010, trail_activation_pct: 0.007 },
        MomentumConfig { fast_period: 8, slow_period: 24, roc_period: 8, roc_entry_threshold: 0.80, stop_loss_pct: 0.020, trailing_stop_pct: 0.012, trail_activation_pct: 0.008 },
        MomentumConfig { fast_period: 9, slow_period: 28, roc_period: 9, roc_entry_threshold: 0.90, stop_loss_pct: 0.022, trailing_stop_pct: 0.013, trail_activation_pct: 0.009 },
        MomentumConfig { fast_period: 10, slow_period: 32, roc_period: 10, roc_entry_threshold: 1.00, stop_loss_pct: 0.025, trailing_stop_pct: 0.015, trail_activation_pct: 0.010 },
        MomentumConfig { fast_period: 12, slow_period: 38, roc_period: 10, roc_entry_threshold: 1.20, stop_loss_pct: 0.030, trailing_stop_pct: 0.018, trail_activation_pct: 0.012 },
        MomentumConfig { fast_period: 15, slow_period: 45, roc_period: 12, roc_entry_threshold: 1.50, stop_loss_pct: 0.035, trailing_stop_pct: 0.020, trail_activation_pct: 0.014 },
    ]
}

fn ma_crossover_minute_configs() -> Vec<MaCrossoverConfig> {
    vec![
        MaCrossoverConfig { fast_period: 3,  slow_period: 9,  stop_loss_pct: 0.0030, trailing_stop_pct: 0.0020, trail_activation_pct: 0.0012, min_hold_bars: 2, crossover_band_pct: 0.0005 },
        MaCrossoverConfig { fast_period: 4,  slow_period: 12, stop_loss_pct: 0.0035, trailing_stop_pct: 0.0022, trail_activation_pct: 0.0014, min_hold_bars: 2, crossover_band_pct: 0.0006 },
        MaCrossoverConfig { fast_period: 5,  slow_period: 15, stop_loss_pct: 0.0040, trailing_stop_pct: 0.0025, trail_activation_pct: 0.0016, min_hold_bars: 3, crossover_band_pct: 0.0007 },
        MaCrossoverConfig { fast_period: 5,  slow_period: 18, stop_loss_pct: 0.0045, trailing_stop_pct: 0.0028, trail_activation_pct: 0.0018, min_hold_bars: 3, crossover_band_pct: 0.0008 },
        MaCrossoverConfig { fast_period: 6,  slow_period: 20, stop_loss_pct: 0.0050, trailing_stop_pct: 0.0030, trail_activation_pct: 0.0020, min_hold_bars: 3, crossover_band_pct: 0.0009 },
        MaCrossoverConfig { fast_period: 7,  slow_period: 24, stop_loss_pct: 0.0060, trailing_stop_pct: 0.0035, trail_activation_pct: 0.0022, min_hold_bars: 4, crossover_band_pct: 0.0010 },
        MaCrossoverConfig { fast_period: 8,  slow_period: 27, stop_loss_pct: 0.0070, trailing_stop_pct: 0.0040, trail_activation_pct: 0.0025, min_hold_bars: 4, crossover_band_pct: 0.0012 },
        MaCrossoverConfig { fast_period: 9,  slow_period: 30, stop_loss_pct: 0.0080, trailing_stop_pct: 0.0045, trail_activation_pct: 0.0030, min_hold_bars: 5, crossover_band_pct: 0.0014 },
        MaCrossoverConfig { fast_period: 10, slow_period: 33, stop_loss_pct: 0.0090, trailing_stop_pct: 0.0050, trail_activation_pct: 0.0032, min_hold_bars: 5, crossover_band_pct: 0.0016 },
        MaCrossoverConfig { fast_period: 12, slow_period: 36, stop_loss_pct: 0.0100, trailing_stop_pct: 0.0060, trail_activation_pct: 0.0040, min_hold_bars: 6, crossover_band_pct: 0.0018 },
    ]
}

fn ma_crossover_hour_configs() -> Vec<MaCrossoverConfig> {
    vec![
        MaCrossoverConfig { fast_period: 3,  slow_period: 9,  stop_loss_pct: 0.012, trailing_stop_pct: 0.007, trail_activation_pct: 0.0045, min_hold_bars: 1, crossover_band_pct: 0.0015 },
        MaCrossoverConfig { fast_period: 4,  slow_period: 12, stop_loss_pct: 0.014, trailing_stop_pct: 0.008, trail_activation_pct: 0.005,  min_hold_bars: 1, crossover_band_pct: 0.0018 },
        MaCrossoverConfig { fast_period: 5,  slow_period: 15, stop_loss_pct: 0.016, trailing_stop_pct: 0.009, trail_activation_pct: 0.006,  min_hold_bars: 2, crossover_band_pct: 0.0022 },
        MaCrossoverConfig { fast_period: 6,  slow_period: 18, stop_loss_pct: 0.018, trailing_stop_pct: 0.010, trail_activation_pct: 0.007,  min_hold_bars: 2, crossover_band_pct: 0.0026 },
        MaCrossoverConfig { fast_period: 7,  slow_period: 21, stop_loss_pct: 0.020, trailing_stop_pct: 0.012, trail_activation_pct: 0.008,  min_hold_bars: 2, crossover_band_pct: 0.0030 },
        MaCrossoverConfig { fast_period: 8,  slow_period: 24, stop_loss_pct: 0.022, trailing_stop_pct: 0.013, trail_activation_pct: 0.009,  min_hold_bars: 2, crossover_band_pct: 0.0034 },
        MaCrossoverConfig { fast_period: 9,  slow_period: 27, stop_loss_pct: 0.024, trailing_stop_pct: 0.014, trail_activation_pct: 0.010,  min_hold_bars: 3, crossover_band_pct: 0.0038 },
        MaCrossoverConfig { fast_period: 10, slow_period: 30, stop_loss_pct: 0.026, trailing_stop_pct: 0.015, trail_activation_pct: 0.011,  min_hold_bars: 3, crossover_band_pct: 0.0042 },
        MaCrossoverConfig { fast_period: 12, slow_period: 36, stop_loss_pct: 0.030, trailing_stop_pct: 0.018, trail_activation_pct: 0.013,  min_hold_bars: 3, crossover_band_pct: 0.0048 },
        MaCrossoverConfig { fast_period: 15, slow_period: 45, stop_loss_pct: 0.035, trailing_stop_pct: 0.020, trail_activation_pct: 0.015,  min_hold_bars: 3, crossover_band_pct: 0.0055 },
    ]
}

fn mean_reversion_minute_configs() -> Vec<MeanReversionConfig> {
    vec![
        MeanReversionConfig { period: 8, entry_z_score: 1.5, exit_z_score: 0.0, stop_loss_pct: 0.0025, max_hold_bars: Some(4) },
        MeanReversionConfig { period: 10, entry_z_score: 1.6, exit_z_score: 0.0, stop_loss_pct: 0.0030, max_hold_bars: Some(5) },
        MeanReversionConfig { period: 12, entry_z_score: 1.8, exit_z_score: 0.0, stop_loss_pct: 0.0035, max_hold_bars: Some(6) },
        MeanReversionConfig { period: 12, entry_z_score: 1.8, exit_z_score: -0.3, stop_loss_pct: 0.0035, max_hold_bars: Some(6) },
        MeanReversionConfig { period: 15, entry_z_score: 2.0, exit_z_score: 0.0, stop_loss_pct: 0.0040, max_hold_bars: Some(8) },
        MeanReversionConfig { period: 15, entry_z_score: 2.0, exit_z_score: 0.2, stop_loss_pct: 0.0040, max_hold_bars: Some(8) },
        MeanReversionConfig { period: 18, entry_z_score: 2.2, exit_z_score: 0.0, stop_loss_pct: 0.0045, max_hold_bars: Some(10) },
        MeanReversionConfig { period: 20, entry_z_score: 2.0, exit_z_score: 0.0, stop_loss_pct: 0.0050, max_hold_bars: Some(12) },
        MeanReversionConfig { period: 20, entry_z_score: 2.5, exit_z_score: 0.0, stop_loss_pct: 0.0060, max_hold_bars: Some(12) },
        MeanReversionConfig { period: 25, entry_z_score: 2.5, exit_z_score: 0.0, stop_loss_pct: 0.0070, max_hold_bars: Some(15) },
    ]
}

fn mean_reversion_hour_configs() -> Vec<MeanReversionConfig> {
    vec![
        MeanReversionConfig { period: 8, entry_z_score: 1.5, exit_z_score: 0.0, stop_loss_pct: 0.012, max_hold_bars: Some(6) },
        MeanReversionConfig { period: 10, entry_z_score: 1.8, exit_z_score: 0.0, stop_loss_pct: 0.015, max_hold_bars: Some(8) },
        MeanReversionConfig { period: 12, entry_z_score: 2.0, exit_z_score: 0.0, stop_loss_pct: 0.017, max_hold_bars: Some(10) },
        MeanReversionConfig { period: 12, entry_z_score: 2.0, exit_z_score: -0.3, stop_loss_pct: 0.017, max_hold_bars: Some(10) },
        MeanReversionConfig { period: 15, entry_z_score: 2.0, exit_z_score: 0.0, stop_loss_pct: 0.020, max_hold_bars: Some(12) },
        MeanReversionConfig { period: 15, entry_z_score: 2.2, exit_z_score: 0.2, stop_loss_pct: 0.020, max_hold_bars: Some(12) },
        MeanReversionConfig { period: 18, entry_z_score: 2.2, exit_z_score: 0.0, stop_loss_pct: 0.022, max_hold_bars: Some(15) },
        MeanReversionConfig { period: 20, entry_z_score: 2.0, exit_z_score: 0.0, stop_loss_pct: 0.025, max_hold_bars: Some(18) },
        MeanReversionConfig { period: 20, entry_z_score: 2.5, exit_z_score: 0.0, stop_loss_pct: 0.028, max_hold_bars: Some(18) },
        MeanReversionConfig { period: 25, entry_z_score: 2.5, exit_z_score: 0.0, stop_loss_pct: 0.030, max_hold_bars: Some(24) },
    ]
}

pub struct ConfigSweepResult {
    pub symbol: String,
    pub timeframe: ConfigTimeframe,
    pub config_label: String,
    pub sizer_name: String,
    pub total_pnl_dollars: f64,
    pub win_rate: f64,
    pub trades_closed: u32,
    pub max_drawdown_pct: f64,
}

/// Runs every (strategy config, sizer) combination for the given timeframe
/// — 10 configs x 3 strategies x 4 sizers = 120 runs per call. Make sure
/// `bars` was actually fetched at the matching timeframe (1Min for
/// ConfigTimeframe::Minute, 1Hour for ConfigTimeframe::Hour) — this
/// function has no way to check that for you.
pub fn run_config_sweep(
    symbol: &str,
    bars: &[Bar],
    starting_equity: f64,
    timeframe: ConfigTimeframe,
) -> Vec<ConfigSweepResult> {
    let (momentum_cfgs, ma_cfgs, mr_cfgs) = match timeframe {
        ConfigTimeframe::Minute => (
            momentum_minute_configs(),
            ma_crossover_minute_configs(),
            mean_reversion_minute_configs(),
        ),
        ConfigTimeframe::Hour => (
            momentum_hour_configs(),
            ma_crossover_hour_configs(),
            mean_reversion_hour_configs(),
        ),
    };

    let sizers = default_sizers();
    let mut results = Vec::new();

    for (idx, cfg) in momentum_cfgs.into_iter().enumerate() {
        let label = format!("momentum_cfg_{}", idx + 1);
        for sizer in &sizers {
            let strat = MomentumStrategy::new(cfg.clone());
            let res = run_backtest_with_sizing(strat, symbol, &label, *sizer, starting_equity, bars);
            results.push(ConfigSweepResult {
                symbol: symbol.to_string(),
                timeframe,
                config_label: label.clone(),
                sizer_name: res.sizer_name,
                total_pnl_dollars: res.total_pnl_dollars,
                win_rate: res.win_rate,
                trades_closed: res.trades_closed,
                max_drawdown_pct: res.max_drawdown_pct,
            });
        }
    }

    for (idx, cfg) in ma_cfgs.into_iter().enumerate() {
        let label = format!("ma_crossover_cfg_{}", idx + 1);
        for sizer in &sizers {
            let strat = MaCrossoverStrategy::new(cfg.clone());
            let res = run_backtest_with_sizing(strat, symbol, &label, *sizer, starting_equity, bars);
            results.push(ConfigSweepResult {
                symbol: symbol.to_string(),
                timeframe,
                config_label: label.clone(),
                sizer_name: res.sizer_name,
                total_pnl_dollars: res.total_pnl_dollars,
                win_rate: res.win_rate,
                trades_closed: res.trades_closed,
                max_drawdown_pct: res.max_drawdown_pct,
            });
        }
    }

    for (idx, cfg) in mr_cfgs.into_iter().enumerate() {
        let label = format!("mean_reversion_cfg_{}", idx + 1);
        for sizer in &sizers {
            let strat = MeanReversionStrategy::new(cfg.clone());
            let res = run_backtest_with_sizing(strat, symbol, &label, *sizer, starting_equity, bars);
            results.push(ConfigSweepResult {
                symbol: symbol.to_string(),
                timeframe,
                config_label: label.clone(),
                sizer_name: res.sizer_name,
                total_pnl_dollars: res.total_pnl_dollars,
                win_rate: res.win_rate,
                trades_closed: res.trades_closed,
                max_drawdown_pct: res.max_drawdown_pct,
            });
        }
    }

    results.sort_by(|a, b| b.total_pnl_dollars.partial_cmp(&a.total_pnl_dollars).unwrap());
    results
}

pub fn print_config_sweep(results: &[ConfigSweepResult], top_n: usize) {
    println!(
        "Tested {} (config, sizer) combinations. With this many comparisons on one \
         dataset, expect the top result to be partly luck — re-test the winner on a \
         different symbol or a later time window you haven't looked at before trusting it.\n",
        results.len()
    );

    println!(
        "{:<20} {:<18} {:>7} {:>7} {:>12} {:>8}",
        "config", "sizer", "trades", "win %", "total pnl", "max dd %"
    );
    for r in results.iter().take(top_n) {
        println!(
            "{:<20} {:<18} {:>7} {:>6.0}% {:>12.2} {:>7.1}%",
            r.config_label,
            r.sizer_name,
            r.trades_closed,
            r.win_rate * 100.0,
            r.total_pnl_dollars,
            r.max_drawdown_pct,
        );
    }
}

// ---------------------------------------------------------------------
// Multi-symbol universe sweep
// ---------------------------------------------------------------------

/// A diverse-ish default universe — mixes market cap, sector, and
/// volatility/trend character deliberately, not just more large-cap tech.
/// A strategy that only gets tested on names that move together (AAPL,
/// MSFT, GOOGL, NVDA) hasn't really been tested multiple times, it's been
/// tested once with noise. Swap this for whatever you actually want to
/// trade — this is a reasonable default, not a recommendation.
pub fn default_symbol_universe() -> Vec<String> {
    [
        "AAPL", "MSFT", "NVDA", "TSLA", "KO", "JNJ", "JPM", "BAC", "XOM", "UNH", "PFE", "WMT",
        "DIS", "AMD", "COIN",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

pub struct AggregatedSweepResult {
    pub config_label: String,
    pub sizer_name: String,
    pub symbols_tested: usize,
    pub avg_total_pnl_dollars: f64,
    pub avg_win_rate: f64,
    pub avg_trades_closed: f64,
    pub avg_max_drawdown_pct: f64,
}

/// Runs the full (config, sizer) sweep independently on every symbol,
/// then AVERAGES each (config, sizer) pair's results across symbols — so
/// the ranking reflects "does this hold up across a diverse set of
/// stocks," not "does this happen to fit one stock's specific history."
///
/// Fetches each symbol's bars once. A symbol that fails to fetch (bad
/// ticker, no data at this timeframe/range) is skipped with a warning
/// printed to stderr rather than failing the whole run — with 15 symbols,
/// one bad ticker shouldn't cost you the other 14.
pub async fn run_universe_sweep(
    state: &AppState,
    symbols: &[String],
    days: i64,
    timeframe: ConfigTimeframe,
    starting_equity: f64,
) -> Result<Vec<AggregatedSweepResult>, AppError> {
    let alpaca_timeframe = match timeframe {
        ConfigTimeframe::Minute => "1Min",
        ConfigTimeframe::Hour => "1Hour",
    };

    let end = Utc::now();
    let start = end - chrono::Duration::days(days);

    // (config_label, sizer_name) -> collected results across symbols
    let mut grouped: HashMap<(String, String), Vec<ConfigSweepResult>> = HashMap::new();
    let mut symbols_used = 0usize;

    for symbol in symbols {
        let bars = match market_data::fetch_historical_bars(state, symbol, start, end, alpaca_timeframe).await {
            Ok(b) if !b.is_empty() => b,
            Ok(_) => {
                eprintln!("skipping {symbol}: no bars returned for this timeframe/range");
                continue;
            }
            Err(e) => {
                eprintln!("skipping {symbol}: failed to fetch bars ({e})");
                continue;
            }
        };

        symbols_used += 1;
        for r in run_config_sweep(symbol, &bars, starting_equity, timeframe) {
            grouped
                .entry((r.config_label.clone(), r.sizer_name.clone()))
                .or_default()
                .push(r);
        }
    }

    if symbols_used == 0 {
        return Err(AppError::UpstreamStatus(
            "no symbols in the universe returned usable bar data".to_string(),
        ));
    }

    let mut aggregated: Vec<AggregatedSweepResult> = grouped
        .into_iter()
        .map(|((config_label, sizer_name), results)| {
            let n = results.len() as f64;
            AggregatedSweepResult {
                symbols_tested: results.len(),
                avg_total_pnl_dollars: results.iter().map(|r| r.total_pnl_dollars).sum::<f64>() / n,
                avg_win_rate: results.iter().map(|r| r.win_rate).sum::<f64>() / n,
                avg_trades_closed: results.iter().map(|r| r.trades_closed as f64).sum::<f64>() / n,
                avg_max_drawdown_pct: results.iter().map(|r| r.max_drawdown_pct).sum::<f64>() / n,
                config_label,
                sizer_name,
            }
        })
        .collect();

    aggregated.sort_by(|a, b| b.avg_total_pnl_dollars.partial_cmp(&a.avg_total_pnl_dollars).unwrap());
    Ok(aggregated)
}

pub fn print_universe_sweep(results: &[AggregatedSweepResult], symbols_tested: usize, top_n: usize) {
    println!(
        "Averaged across {symbols_tested} symbols. A pair that wins here held up across a \
         diverse set of stocks, not just one — still worth re-testing on a fresh time \
         window before trusting it further.\n"
    );

    println!(
        "{:<20} {:<18} {:>7} {:>7} {:>12} {:>9} {:>12}",
        "config", "sizer", "n syms", "win %", "avg pnl", "avg dd %", "avg trades"
    );
    for r in results.iter().take(top_n) {
        println!(
            "{:<20} {:<18} {:>7} {:>6.0}% {:>12.2} {:>8.1}% {:>12.1}",
            r.config_label,
            r.sizer_name,
            r.symbols_tested,
            r.avg_win_rate * 100.0,
            r.avg_total_pnl_dollars,
            r.avg_max_drawdown_pct,
            r.avg_trades_closed,
        );
    }
}