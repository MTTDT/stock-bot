use std::sync::Arc;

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
            }),
        }
    }
}