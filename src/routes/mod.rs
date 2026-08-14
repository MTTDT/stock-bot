mod market_data;
mod orders;

use crate::state::AppState;
use axum::{routing::{get, post}, Router};

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/market-data/{symbol}", get(market_data::get_bars))
        .route("/orders", post(orders::place_order))
        .with_state(state)
}