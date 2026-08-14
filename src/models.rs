use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Signal {
    Enter,
    Exit,
    Hold,
}

#[derive(Debug, Clone)]
pub struct Position {
    pub entry_price: f64,
    pub qty: f64,
    pub highest_price: f64, // tracks the peak since entry, for the trailing stop
}