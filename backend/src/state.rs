use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use tokio::sync::{RwLock, broadcast};
use serde::Serialize;
use axum::response::sse::{Event, Sse};
use futures::stream::Stream;
use std::convert::Infallible;
use axum::extract::State;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;
use axum::response::Json;
use crate::models::StrategyStats;

#[derive(Debug, Clone, Serialize)]
pub struct StrategyEvent {
    pub symbol: String,
    pub strategy: String,
    pub timestamp: chrono::DateTime<chrono::Utc>,
    pub price: f64,
    pub fast_ema: f64,
    pub slow_ema: f64,
    pub signal: String,
    pub message: Option<String>,
    pub stats: StrategyStats,
}

/// Composite key so momentum/ma_crossover/mean_reversion on the same symbol
/// don't clobber each other's history in the same VecDeque.
/// NOTE: this changes the shape of keys returned by GET /history from bare
/// symbols ("AAPL") to "AAPL:momentum" — update any frontend that parses
/// those keys directly.
pub fn history_key(symbol: &str, strategy: &str) -> String {
    format!("{symbol}:{strategy}")
}

#[derive(Clone)]
pub struct AppState {
    pub inner: Arc<AppStateInner>,
}

pub struct AppStateInner {
    pub http_client: reqwest::Client,
    pub api_key: String,
    pub api_secret: String,
    pub trading_base_url: String,
    pub data_base_url: String,
    pub history: RwLock<HashMap<String, VecDeque<StrategyEvent>>>,
    pub event_tx: broadcast::Sender<StrategyEvent>,
}

impl AppState {
    pub fn new(api_key: String, api_secret: String) -> Self {
        AppState {
            inner: Arc::new(AppStateInner {
                http_client: reqwest::Client::new(),
                api_key,
                api_secret,
                trading_base_url: "https://paper-api.alpaca.markets".to_string(),
                data_base_url: "https://data.alpaca.markets".to_string(),
                history: RwLock::new(HashMap::new()),
                event_tx: broadcast::channel(100).0,
            }),
        }
    }
}

async fn stream_events(
    State(state): State<AppState>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let rx = state.inner.event_tx.subscribe();
    let stream = tokio_stream::wrappers::BroadcastStream::new(rx).filter_map(|res| {
        res.ok()
            .and_then(|ev| serde_json::to_string(&ev).ok().map(|json| Ok(Event::default().data(json))))
    });
    Sse::new(stream)
}

async fn get_history(State(state): State<AppState>) -> Json<HashMap<String, Vec<StrategyEvent>>> {
    let history = state.inner.history.read().await;
    Json(history.iter().map(|(k, v)| (k.clone(), v.iter().cloned().collect())).collect())
}