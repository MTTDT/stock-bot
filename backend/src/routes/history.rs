use crate::state::{AppState, StrategyEvent};
use axum::{
    extract::State,
    Json,
};
use std::collections::HashMap;

pub async fn history(
    State(state): State<AppState>,
) -> Json<HashMap<String, Vec<StrategyEvent>>> {
    let history = state.inner.history.read().await;
    let snapshot = history
        .iter()
        .map(|(symbol, events)| (symbol.clone(), events.iter().cloned().collect()))
        .collect();
    Json(snapshot)
}
