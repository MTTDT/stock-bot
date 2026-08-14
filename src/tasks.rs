use crate::market_data;
use crate::models::Signal;
use crate::orders::{self, OrderSide, OrderType, PlaceOrderRequest, TimeInForce};
use crate::strategy::momentum::{MomentumConfig, MomentumStrategy};
use crate::state::AppState;
use std::time::Duration;

pub async fn run_momentum_loop(state: AppState, symbol: String) {
    let config = MomentumConfig {
        fast_period: 12,
        slow_period: 26,
        roc_period: 10,
        roc_entry_threshold: 1.0,
        stop_loss_pct: 0.05,
        trailing_stop_pct: 0.03,
        trail_activation_pct: 0.02,
    };

    let mut strategy = MomentumStrategy::new(config);

    loop {
        match market_data::fetch_latest_bars(&state, &symbol).await {
            Ok(bars) => {
                if let Some(latest_bar) = bars.last() {
                    let signal = strategy.on_bar(latest_bar);

                    match signal {
                        Signal::Enter => {
                            let req = PlaceOrderRequest {
                                symbol: symbol.clone(),
                                qty: 1.0,
                                side: OrderSide::Buy,
                                order_type: OrderType::Market,
                                time_in_force: TimeInForce::Day,
                                limit_price: None,
                                stop_price: None,
                            };
                            if let Err(e) = orders::place_order(&state, req).await {
                                tracing::error!(symbol, error = %e, "failed to place entry order");
                            } else {
                                tracing::info!(symbol, "entered position");
                            }
                        }
                        Signal::Exit => {
                            let req = PlaceOrderRequest {
                                symbol: symbol.clone(),
                                qty: 1.0,
                                side: OrderSide::Sell,
                                order_type: OrderType::Market,
                                time_in_force: TimeInForce::Day,
                                limit_price: None,
                                stop_price: None,
                            };
                            if let Err(e) = orders::place_order(&state, req).await {
                                tracing::error!(symbol, error = %e, "failed to place exit order");
                            } else {
                                tracing::info!(symbol, "exited position");
                            }
                        }
                        Signal::Hold => {
                            tracing::debug!(symbol, "holding, no signal");
                        }
                    }
                }
            }
            Err(e) => {
                tracing::error!(symbol, error = %e, "failed to fetch bars, skipping this tick");
            }
        }

        tokio::time::sleep(Duration::from_secs(60)).await;
    }
}