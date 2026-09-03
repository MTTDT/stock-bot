use serde::{Deserialize, Serialize};
use crate::market_data::Bar;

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
    pub highest_price: f64, 
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StrategyStats {
    pub trades_closed: u32,
    pub wins: u32,
    pub losses: u32,
    /// wins / trades_closed. Stays 0.0 until the first trade closes.
    pub win_rate: f64,
    /// Sum of realized P&L across all closed trades.
    pub total_pnl: f64,
    /// Mark-to-market P&L on the currently open position. 0.0 while flat.
    pub open_pnl: f64,
}
 
impl StrategyStats {
    /// Call once, at the moment a position closes (on Signal::Exit), with
    /// the realized P&L for that trade (exit_price - entry_price, assuming
    /// 1 unit — see note in each strategy's on_bar about the qty=0.0 bug).
    pub fn record_close(&mut self, pnl: f64) {
        self.trades_closed += 1;
        if pnl > 0.0 {
            self.wins += 1;
        } else {
            self.losses += 1;
        }
        self.win_rate = self.wins as f64 / self.trades_closed as f64;
        self.total_pnl += pnl;
        self.open_pnl = 0.0;
    }
 
    /// Call every bar a position stays open, with the current unrealized P&L.
    pub fn mark_open(&mut self, pnl: f64) {
        self.open_pnl = pnl;
    }
}

pub trait Strategy{
    fn on_bar(&mut self, bar: &Bar) -> Signal;
    fn stats(&self) -> StrategyStats;

    fn open_position(&self) -> Option<Position>;
    fn stop_loss_pct(&self) -> f64;

}
