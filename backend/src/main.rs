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

use crate::strategy::{backtesting, ma_crossover, momentum};
use crate::strategy::sizers::{PositionSizer, RunningTradeStats};

#[tokio::main]
async fn main() {

    dotenvy::dotenv().expect("failed to load .env file");
    tracing_subscriber::fmt::init();

    let api_key = env::var("APCA_API_KEY_ID").expect("APCA_API_KEY_ID not set");
    let api_secret = env::var("APCA_API_SECRET_KEY").expect("APCA_API_SECRET_KEY not set");

    let state = AppState::new(api_key, api_secret);
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("sweep-universe") {
        let timeframe_arg = args.get(2).map(String::as_str).unwrap_or("hour");
        let days: i64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(30);
     
        let config_timeframe = match timeframe_arg {
            "minute" => backtesting::ConfigTimeframe::Minute,
            "hour" => backtesting::ConfigTimeframe::Hour,
            other => {
                eprintln!("unknown timeframe '{other}' — use 'minute' or 'hour'");
                return;
            }
        };
     
        let api_key = std::env::var("APCA_API_KEY_ID").expect("APCA_API_KEY_ID not set");
        let api_secret = std::env::var("APCA_API_SECRET_KEY").expect("APCA_API_SECRET_KEY not set");
        let state = AppState::new(api_key, api_secret);
     
        let symbols = backtesting::default_symbol_universe();
        println!("Running sweep across {} symbols ({days} days, {timeframe_arg})...\n", symbols.len());
     
        let results = match backtesting::run_universe_sweep(&state, &symbols, days, config_timeframe, 100000.0).await {
            Ok(r) => r,
            Err(e) => {
                eprintln!("universe sweep failed: {e}");
                return;
            }
        };
     
        backtesting::print_universe_sweep(&results, symbols.len(), 100);
        return;
    }
    
    





    let watchlist: Vec<String> = vec![
        "AAPL", "MSFT", "NVDA", "AMD", "TSLA",
        "META", "AMZN", "GOOGL", "NFLX", "AVGO",
        "COIN", "MSTR", "PLTR", "SMCI", "SOFI",
        "SNAP", "UBER", "SHOP", "ROKU", "MRNA",
    ]
    // let watchlist: Vec<String> = vec![
    //     "AAPL"
    // ]
.into_iter()
.map(String::from)
.collect();

    let momentum_config = momentum::MomentumConfig { fast_period: 7, slow_period: 21, roc_period: 7, roc_entry_threshold: 0.22, stop_loss_pct: 0.0060, trailing_stop_pct: 0.0035, trail_activation_pct: 0.0022 };
    let ma_crossover_config = ma_crossover::MaCrossoverConfig { fast_period: 5,  slow_period: 15, stop_loss_pct: 0.0040, trailing_stop_pct: 0.0025, trail_activation_pct: 0.0016, min_hold_bars: 3, crossover_band_pct: 0.0007 };

    tokio::spawn(tasks::run_momentum_loop(state.clone(), watchlist.clone(), Some(momentum_config), PositionSizer::FixedFractional { risk_pct: 0.01 }));
    tokio::spawn(tasks::run_ma_crossover_loop(state.clone(), watchlist.clone(), Some(ma_crossover_config), PositionSizer::FixedFractional { risk_pct: 0.01 }));

    let app = routes::build_router(state);
    
    let port: u16 = std::env::var("PORT")
        .unwrap_or_else(|_| "3000".to_string())
        .parse()
        .expect("PORT must be a valid port number");

        let addr = std::net::SocketAddr::from(([0, 0, 0, 0], port));
        tracing::info!("Listening on {}", addr);

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .unwrap();

    tracing::info!("listening on {}", listener.local_addr().unwrap());

    axum::serve(listener, app).await.unwrap();
}