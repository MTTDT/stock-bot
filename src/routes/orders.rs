use crate::error::AppError;
use crate::orders::{self, PlaceOrderRequest, OrderResponse};
use crate::state::AppState;
use axum::{extract::State, Json};

pub async fn place_order(
    State(state): State<AppState>,
    Json(req): Json<PlaceOrderRequest>,
) -> Result<Json<OrderResponse>, AppError> {
    let order= orders::place_order(&state, req).await?;
    Ok(Json(order))
}