use crate::state::{AppState};
use axum::{
    extract::State,
    response::sse::{Event, Sse},
};
use std::convert::Infallible;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::StreamExt;
 
/// GET /stream — live Server-Sent Events feed of every strategy event
/// (price ticks, EMA values, signals, logs) as they happen.
pub async fn stream(
    State(state): State<AppState>,
) -> Sse<impl futures::Stream<Item = Result<Event, Infallible>>> {
    let rx = state.inner.event_tx.subscribe();
 
    let stream = BroadcastStream::new(rx).filter_map(|res| {
        res.ok().and_then(|ev| {
            serde_json::to_string(&ev)
                .ok()
                .map(|json| Ok(Event::default().data(json)))
        })
    });
 
    Sse::new(stream)
}
