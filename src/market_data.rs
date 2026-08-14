use crate::error::AppError;
use crate::state::AppState;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct Bar {
    #[serde(skip)]
    pub symbol: String,
    pub t: DateTime<Utc>,
    pub o: f64,
    pub h: f64,
    pub l: f64,
    pub c: f64,
    pub v: u64,
}

#[derive(Debug, Deserialize)]
struct BarsResponse {
    bars: Option<Vec<Bar>>,
    symbol: String,
}

pub async fn fetch_latest_bars(state: &AppState, symbol: &str) -> Result<Vec<Bar>, AppError> {
    let start = (Utc::now() - Duration::days(3))
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string();

    let url = format!(
        "https://data.alpaca.markets/v2/stocks/{symbol}/bars?timeframe=1Min&limit=50&feed=iex&start={start}"
    );

    let response = state
        .inner
        .http_client
        .get(&url)
        .header("APCA-API-KEY-ID", &state.inner.api_key)
        .header("APCA-API-SECRET-KEY", &state.inner.api_secret)
        .send()
        .await?;

    let status = response.status();
    let body = response.text().await?;

    if !status.is_success() {
        return Err(AppError::UpstreamStatus(format!(
            "Alpaca returned {status}: {body}"
        )));
    }

    let parsed: BarsResponse = serde_json::from_str(&body)?;
    let symbol_owned = parsed.symbol;

    let bars = parsed
        .bars
        .unwrap_or_default()
        .into_iter()
        .map(|mut bar| {
            bar.symbol = symbol_owned.clone();
            bar
        })
        .collect();

    

    Ok(bars)
}