use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
use std::fmt;

#[derive(Debug)]
pub enum AppError {
    UpstreamRequest(String),  // network-level failure calling Alpaca
    UpstreamStatus(String),   // Alpaca responded with a non-2xx status
    Deserialize(String),      // response body didn't match what we expected
    InvalidOrder(String),
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            AppError::UpstreamRequest(msg) => (StatusCode::BAD_GATEWAY, msg),
            AppError::UpstreamStatus(msg) => (StatusCode::BAD_GATEWAY, msg),
            AppError::Deserialize(msg) => (StatusCode::INTERNAL_SERVER_ERROR, msg),
            AppError::InvalidOrder(msg) => (StatusCode::BAD_REQUEST, msg),
        };

        let body = Json(json!({ "error": message }));
        (status, body).into_response()
    }
}

impl From<reqwest::Error> for AppError {
    fn from(err: reqwest::Error) -> Self {
        AppError::UpstreamRequest(err.to_string())
    }
}

impl From<serde_json::Error> for AppError {
    fn from(err: serde_json::Error) -> Self {
        AppError::Deserialize(err.to_string())
    }
}
impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AppError::UpstreamRequest(msg) => write!(f, "upstream request failed: {msg}"),
            AppError::UpstreamStatus(msg) => write!(f, "upstream returned error: {msg}"),
            AppError::Deserialize(msg) => write!(f, "failed to parse response: {msg}"),
            AppError::InvalidOrder(msg) => write!(f, "invalid order: {msg}"),
        }
    }
}

impl std::error::Error for AppError {}