use crate::error::AppError;
use crate::state::AppState;
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum OrderSide {
    Buy,
    Sell,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrderType {
    Market,
    Limit,
    Stop,
    StopLimit,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TimeInForce {
    Day, // expires at the end of the trading day
    Gtc, // good till canceled
    Ioc, // immediate or cancel
    Fok, // fill or kill
}

#[derive(Debug, Deserialize)]
pub struct PlaceOrderRequest {
    pub symbol: String,
    pub qty: f64,
    pub side: OrderSide,
    pub order_type: OrderType,
    pub time_in_force: TimeInForce,
    pub limit_price: Option<f64>,
    pub stop_price: Option<f64>,
}

#[derive(Debug, Serialize)]
struct AlpacaOrderPayload {
    symbol: String,
    qty: String,
    side: OrderSide,
    #[serde(rename = "type")]
    order_type: OrderType,
    time_in_force: TimeInForce,
    #[serde(skip_serializing_if = "Option::is_none")]
    limit_price: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stop_price: Option<String>,
}
#[derive(Debug, Deserialize)]
struct AccountResponse {
    equity: String,
}
#[derive(Debug, Deserialize, Serialize)]
pub struct OrderResponse {
    pub id: String,
    pub client_order_id: String,
    pub symbol: String,
    pub side: OrderSide,
    #[serde(rename = "type")]
    pub order_type: OrderType,
    pub status: String,
    pub qty: Option<String>,
    pub filled_qty: Option<String>,
    pub filled_avg_price: Option<String>,
}

impl PlaceOrderRequest {
    fn validate(&self) -> Result<(), AppError> {
        match self.order_type {
            OrderType::Limit => {
                if self.limit_price.is_none() {
                    return Err(AppError::Deserialize(
                        "Limit price must be provided for limit orders".to_string(),
                    ));
                }
            }
            OrderType::Stop => {
                if self.stop_price.is_none() {
                    return Err(AppError::Deserialize(
                        "Stop price must be provided for stop orders".to_string(),
                    ));
                }
            }
            OrderType::StopLimit => {
                if self.limit_price.is_none() || self.stop_price.is_none() {
                    return Err(AppError::Deserialize(
                        "Both limit price and stop price must be provided for stop limit orders"
                            .to_string(),
                    ));
                }
            }
            OrderType::Market =>{}
        }       
        if self.qty <= 0.0 {
            return Err(AppError::Deserialize(
                "Quantity must be greater than zero".to_string(),
            ));
        }

        Ok(())
    }
}

pub async fn place_order(
    state: &AppState,
    req: PlaceOrderRequest,
) -> Result<OrderResponse, AppError> {
    req.validate()?;

    let payload = AlpacaOrderPayload {
        symbol: req.symbol.clone(),
        qty: req.qty.to_string(),
        side: req.side,
        order_type: req.order_type,
        time_in_force: req.time_in_force,
        limit_price: req.limit_price.map(|p| p.to_string()),
        stop_price: req.stop_price.map(|p| p.to_string()),
    };

    let url = format!("{}/v2/orders", state.inner.trading_base_url);

    let response = state
        .inner
        .http_client
        .post(&url)
        .header("APCA-API-KEY-ID", &state.inner.api_key)
        .header("APCA-API-SECRET-KEY", &state.inner.api_secret)
        .json(&payload)
        .send()
        .await?;

    let status = response.status();

    let request_id = response
        .headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("unknown")
        .to_string();

    let body = response.text().await?;
    tracing::info!(request_id, %status, "alpaca order request completed");

    if !status.is_success() {
        return Err(AppError::UpstreamStatus(format!(
            "Alpaca returned {status} (request_id: {request_id}): {body}"
        )));
    }

    let order: OrderResponse = serde_json::from_str(&body)?;
    Ok(order)
}

pub async fn fetch_account_equity(state: &AppState) -> Result<f64, AppError> {
    let url = format!("{}/v2/account", state.inner.trading_base_url);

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
            "Alpaca account fetch returned {status}: {body}"
        )));
    }

    let account: AccountResponse = serde_json::from_str(&body)?;

    account.equity.parse::<f64>().map_err(|e| {
        AppError::Deserialize(format!("failed to parse account equity '{}': {e}", account.equity))
    })
}