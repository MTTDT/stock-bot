mod market_data;
mod orders;
mod history;
mod stream;

use crate::state::AppState;
use axum::{routing::{get, post}, Router};

pub fn build_router(state: AppState) -> Router {
    Router::new()
        // .route("/market-data/{symbol}", get(market_data::get_bars))
        .route("/orders", post(orders::place_order))
        .route("/health", get(|| async { "ok" }))
        .route("/history", get(history::history))
        .route("/stream", get(stream::stream))
        .with_state(state)
}