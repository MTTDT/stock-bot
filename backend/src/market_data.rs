use crate::error::AppError;
use crate::state::AppState;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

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
struct MultiBarsResponse {
    bars: HashMap<String, Bar>,
}

#[derive(Debug, Deserialize)]
struct BarsResponse {
    bars: Vec<Bar>,
    next_page_token: Option<String>,
}

pub async fn fetch_latest_bars(
    state: &AppState,
    symbols: &[&str],
) -> Result<HashMap<String, Bar>, AppError> {
    if symbols.is_empty() {
        return Ok(HashMap::new());
    }
    let symbols_param = symbols.join(",");

    let url = format!(
        "https://data.alpaca.markets/v2/stocks/bars/latest?symbols={symbols_param}&feed=iex"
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

    let parsed: MultiBarsResponse = serde_json::from_str(&body)?;

    let bars = parsed
        .bars
        .into_iter()
        .map(|(symbol, mut bar)| {
            bar.symbol = symbol.clone();
            (symbol, bar)
        })
        .collect();

    Ok(bars)
}

/// Fetches historical bars for one symbol over [start, end), handling
/// Alpaca's pagination (next_page_token) automatically so callers get the
/// full range back in one Vec, in chronological order (Alpaca returns bars
/// oldest-first within a page, and pages are requested in order).
///
/// timeframe examples: "1Min", "15Min", "1Hour", "1Day".
pub async fn fetch_historical_bars(
    state: &AppState,
    symbol: &str,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    timeframe: &str,
) -> Result<Vec<Bar>, AppError> {
    let mut all_bars = Vec::new();
    let mut page_token: Option<String> = None;
    let url = format!("{}/v2/stocks/{}/bars", state.inner.data_base_url, symbol);

    loop {
        let mut query = vec![
            ("timeframe", timeframe.to_string()),
            ("start", start.to_rfc3339()),
            ("end", end.to_rfc3339()),
            ("limit", "10000".to_string()),
            ("adjustment", "raw".to_string()),
            ("feed", "iex".to_string()), // matches fetch_latest_bars — SIP needs a paid subscription
        ];
        if let Some(token) = &page_token {
            query.push(("page_token", token.clone()));
        }

        let response: reqwest::Response = state
            .inner
            .http_client
            .get(&url)
            .header("APCA-API-KEY-ID", &state.inner.api_key)
            .header("APCA-API-SECRET-KEY", &state.inner.api_secret)
            .query(&query)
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

        // Per-symbol endpoint doesn't echo the symbol on each bar the way
        // the multi-symbol /latest endpoint does — fill it in ourselves so
        // Bar.symbol is always populated, whichever fetch fn produced it.
        for mut bar in parsed.bars {
            bar.symbol = symbol.to_string();
            all_bars.push(bar);
        }

        match parsed.next_page_token {
            Some(token) => page_token = Some(token),
            None => break,
        }
    }

    Ok(all_bars)
}