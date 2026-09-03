use crate::error::AppError;
use crate::market_data;
use crate::state::AppState;
use axum::{extract::Path, extract::State, Json};

// pub async fn get_bars(
//     State(state): State<AppState>,
//     Path(symbol): Path<String>,
// ) -> Result<Json<Vec<market_data::Bar>>, AppError> {
//     Err(e)
//     let bars = market_data::fetch_latest_bars(&state, &symbol).await?;
//     Ok(Json(bars))
// }