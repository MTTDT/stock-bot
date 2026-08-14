mod error;
mod indicators;
mod market_data;
mod models;
mod orders;
mod routes;
mod state;
mod strategy;
mod tasks;

use state::AppState;
use std::env;

#[tokio::main]
async fn main() {
    dotenvy::dotenv().expect("failed to load .env file");
    tracing_subscriber::fmt::init();

    let api_key = env::var("APCA_API_KEY_ID").expect("APCA_API_KEY_ID not set");
    let api_secret = env::var("APCA_API_SECRET_KEY").expect("APCA_API_SECRET_KEY not set");

    let state = AppState::new(api_key, api_secret);

 
    tokio::spawn(tasks::run_momentum_loop(state.clone(), "AAPL".to_string()));

    let app = routes::build_router(state);

    let listener = tokio::net::TcpListener::bind("0.0.0.0:3000")
        .await
        .unwrap();

    tracing::info!("listening on {}", listener.local_addr().unwrap());

    axum::serve(listener, app).await.unwrap();
}