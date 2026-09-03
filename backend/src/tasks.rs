use crate::market_data;
use crate::orders::{self, OrderSide, OrderType, PlaceOrderRequest, TimeInForce};
use crate::state::{self, AppState, StrategyEvent};
use crate::strategy::ma_crossover::{self, MaCrossoverConfig, MaCrossoverStrategy};
use crate::strategy::mean_reversion::{MeanReversionConfig, MeanReversionStrategy};
use crate::strategy::momentum::{MomentumConfig, MomentumStrategy};
use crate::strategy::sizers::{PositionSizer, RunningTradeStats};
use std::collections::{HashMap, VecDeque};
use std::time::Duration;
use crate::models::{Position, Signal, Strategy};

// ---------------------------------------------------------------------
// momentum
// ---------------------------------------------------------------------

const MOMENTUM_STRATEGY_NAME: &str = "momentum";

pub fn momentum_default_config() -> MomentumConfig {
    MomentumConfig {
        fast_period: 5,           // Reduced from 12 to react faster to micro-trends
        slow_period: 15,          // Reduced from 26 to limit lag on quick reversals
        roc_period: 5,            // 5 minutes of lookback instead of 10
        roc_entry_threshold: 0.15,// Lowered significantly (0.15% - 0.30% depending on asset volatility)
        stop_loss_pct: 0.005,     // 0.5% max loss per trade
        trailing_stop_pct: 0.003, // 0.3% trailing stop to lock in quick gains
        trail_activation_pct: 0.002, // Activate trail once up 0.2%
    }
}

pub async fn run_momentum_loop(state: AppState, symbols: Vec<String>, config: Option<MomentumConfig>, sizer: PositionSizer) {
    let set_config = config.unwrap_or_else(momentum_default_config);
    let mut strategies: HashMap<String, MomentumStrategy> = symbols
        .iter()
        .map(|s| (s.clone(), MomentumStrategy::new(set_config.clone())))
        .collect();

    let mut running_stats: HashMap<String, RunningTradeStats> =
        symbols.iter().map(|s| (s.clone(), RunningTradeStats::default())).collect();
    // NEW — tracks how many shares the sizer actually bought per symbol,
    // so the exit order sells the same qty rather than a hardcoded 1.0.
    let mut held_qty: HashMap<String, f64> = symbols.iter().map(|s| (s.clone(), 0.0)).collect();

    loop {
        let symbol_refs: Vec<&str> = symbols.iter().map(|s| s.as_str()).collect();

        match market_data::fetch_latest_bars(&state, &symbol_refs).await {
            Ok(symbols_bars) => {
                for (symbol, bar) in &symbols_bars {
                    let Some(strategy) = strategies.get_mut(symbol) else {
                        tracing::warn!(symbol, "no strategy found for symbol, skipping");
                        continue;
                    };

                    // Must capture BEFORE on_bar — on_bar clears the position
                    // internally the same tick it emits Signal::Exit, so this
                    // is the only chance to read the entry price for pnl bookkeeping.
                    let prev_entry_price = strategy.open_position().map(|p| p.entry_price);
                    let stop_loss_pct = strategy.stop_loss_pct();

                    let signal = strategy.on_bar(bar);

                    let event = StrategyEvent {
                        symbol: symbol.clone(),
                        strategy: MOMENTUM_STRATEGY_NAME.to_string(),
                        timestamp: bar.t,
                        price: bar.c,
                        fast_ema: strategy.get_fast_ema(),
                        slow_ema: strategy.get_slow_ema(),
                        signal: format!("{:?}", signal),
                        message: None,
                        stats: strategy.get_stats(),
                    };

                    {
                        let key = state::history_key(symbol, MOMENTUM_STRATEGY_NAME);
                        let mut history = state.inner.history.write().await;
                        let buf = history.entry(key).or_insert_with(|| VecDeque::with_capacity(500));
                        buf.push_back(event.clone());
                        if buf.len() > 500 {
                            buf.pop_front();
                        }
                    }
                    let _ = state.inner.event_tx.send(event);

                    tracing::info!(
                        symbol,
                        current_price = bar.c,
                        win_rate = strategy.get_stats().win_rate,
                        total_pnl = strategy.get_stats().total_pnl,
                        "momentum: processed bar"
                    );

                    let stats_entry = running_stats.entry(symbol.clone()).or_default();
                    let qty_entry = held_qty.entry(symbol.clone()).or_insert(0.0);

                    handle_signal(
                        &state,
                        symbol,
                        signal,
                        MOMENTUM_STRATEGY_NAME,
                        sizer,
                        bar.c,
                        stop_loss_pct,
                        prev_entry_price,
                        stats_entry,
                        qty_entry,
                    )
                    .await;
                }
            }
            Err(e) => {
                tracing::error!(error = %e, "momentum: failed to fetch bars, skipping this tick");
            }
        }

        tokio::time::sleep(Duration::from_secs(60)).await;
    }
}

// ---------------------------------------------------------------------
// ma_crossover
// ---------------------------------------------------------------------

const MA_CROSSOVER_STRATEGY_NAME: &str = "ma_crossover";

pub fn ma_crossover_default_config() -> MaCrossoverConfig {
    MaCrossoverConfig {
        fast_period: 10,
        slow_period: 30,
        stop_loss_pct: 0.05,
        trailing_stop_pct: 0.03,
        trail_activation_pct: 0.02,
        crossover_band_pct: 0.001, // 0.1% band to avoid whipsaws
        min_hold_bars: 3,          // Hold for at least 3 bars before considering exit
    }
}

pub async fn run_ma_crossover_loop(state: AppState, symbols: Vec<String>, config: Option<MaCrossoverConfig>, sizer: PositionSizer) {

    let ma_crossover_config = config.unwrap_or_else(ma_crossover_default_config);
    let mut strategies: HashMap<String, MaCrossoverStrategy> = symbols
        .iter()
        .map(|s| (s.clone(), MaCrossoverStrategy::new(ma_crossover_config.clone())))
        .collect();

    let mut running_stats: HashMap<String, RunningTradeStats> =
        symbols.iter().map(|s| (s.clone(), RunningTradeStats::default())).collect();
    let mut held_qty: HashMap<String, f64> = symbols.iter().map(|s| (s.clone(), 0.0)).collect();

    loop {
        let symbol_refs: Vec<&str> = symbols.iter().map(|s| s.as_str()).collect();

        match market_data::fetch_latest_bars(&state, &symbol_refs).await {
            Ok(symbols_bars) => {
                for (symbol, bar) in &symbols_bars {
                    let Some(strategy) = strategies.get_mut(symbol) else {
                        tracing::warn!(symbol, "no strategy found for symbol, skipping");
                        continue;
                    };

                    let prev_entry_price = strategy.open_position().map(|p| p.entry_price);
                    let stop_loss_pct = strategy.stop_loss_pct();

                    let signal = strategy.on_bar(bar);

                    let event = StrategyEvent {
                        symbol: symbol.clone(),
                        strategy: MA_CROSSOVER_STRATEGY_NAME.to_string(),
                        timestamp: bar.t,
                        price: bar.c,
                        fast_ema: strategy.get_fast_ma(),
                        slow_ema: strategy.get_slow_ma(),
                        signal: format!("{:?}", signal),
                        message: None,
                        stats: strategy.get_stats(),
                    };

                    {
                        let key = state::history_key(symbol, MA_CROSSOVER_STRATEGY_NAME);
                        let mut history = state.inner.history.write().await;
                        let buf = history.entry(key).or_insert_with(|| VecDeque::with_capacity(500));
                        buf.push_back(event.clone());
                        if buf.len() > 500 {
                            buf.pop_front();
                        }
                    }
                    let _ = state.inner.event_tx.send(event);

                    tracing::info!(
                        symbol,
                        current_price = bar.c,
                        win_rate = strategy.get_stats().win_rate,
                        total_pnl = strategy.get_stats().total_pnl,
                        "ma_crossover: processed bar"
                    );

                    let stats_entry = running_stats.entry(symbol.clone()).or_default();
                    let qty_entry = held_qty.entry(symbol.clone()).or_insert(0.0);

                    handle_signal(
                        &state,
                        symbol,
                        signal,
                        MA_CROSSOVER_STRATEGY_NAME,
                        sizer,
                        bar.c,
                        stop_loss_pct,
                        prev_entry_price,
                        stats_entry,
                        qty_entry,
                    )
                    .await;
                }
            }
            Err(e) => {
                tracing::error!(error = %e, "ma_crossover: failed to fetch bars, skipping this tick");
            }
        }

        tokio::time::sleep(Duration::from_secs(60)).await;
    }
}



// ---------------------------------------------------------------------
// shared order-placement helper
// ---------------------------------------------------------------------


async fn handle_signal(
    state: &AppState,
    symbol: &str,
    signal: Signal,
    strategy_name: &str,
    sizer: PositionSizer,
    bar_price: f64,
    stop_loss_pct: f64,
    prev_entry_price: Option<f64>,
    running_stats: &mut RunningTradeStats,
    held_qty: &mut f64,
) {
    match signal {
        Signal::Enter => {
            // TODO: replace with your actual account-equity call — I don't
            // have orders.rs/account.rs in front of me, so I can't tell you
            // the real function name. It needs to return current buying
            // power / equity as f64 from Alpaca's account endpoint.
            let equity = match orders::fetch_account_equity(state).await {
                Ok(e) => e,
                Err(e) => {
                    tracing::error!(symbol, strategy = strategy_name, error = %e, "failed to fetch account equity, skipping entry");
                    return;
                }
            };

            let stop_price = bar_price * (1.0 - stop_loss_pct);
            let qty = sizer.calculate_qty(equity, bar_price, stop_price, running_stats);

            if qty <= 0.0001 {
                tracing::info!(symbol, strategy = strategy_name, "sizer returned ~0 qty, skipping entry");
                return;
            }

            let req = PlaceOrderRequest {
                symbol: symbol.to_string(),
                qty,
                side: OrderSide::Buy,
                order_type: OrderType::Market,
                time_in_force: TimeInForce::Day,
                limit_price: None,
                stop_price: None,
            };
            match orders::place_order(state, req).await {
                Ok(_) => {
                    *held_qty = qty;
                    tracing::info!(symbol, strategy = strategy_name, qty, "entered position");
                }
                Err(e) => {
                    tracing::error!(symbol, strategy = strategy_name, error = %e, "failed to place entry order");
                }
            }
        }
        Signal::Exit => {
            let qty = *held_qty;
            if qty <= 0.0001 {
                tracing::warn!(symbol, strategy = strategy_name, "exit signal but no tracked held qty, skipping order");
                return;
            }

            let req = PlaceOrderRequest {
                symbol: symbol.to_string(),
                qty,
                side: OrderSide::Sell,
                order_type: OrderType::Market,
                time_in_force: TimeInForce::Day,
                limit_price: None,
                stop_price: None,
            };
            match orders::place_order(state, req).await {
                Ok(_) => {
                    if let Some(entry_price) = prev_entry_price {
                        running_stats.record(bar_price - entry_price);
                    }
                    *held_qty = 0.0;
                    tracing::info!(symbol, strategy = strategy_name, qty, "exited position");
                }
                Err(e) => {
                    tracing::error!(symbol, strategy = strategy_name, error = %e, "failed to place exit order");
                }
            }
        }
        Signal::Hold => {
            tracing::debug!(symbol, strategy = strategy_name, "holding, no signal");
        }
    }
}