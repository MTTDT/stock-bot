use crate::indicators::{Ema, RateOfChange};
use crate::market_data::Bar;
use crate::models::{Position, Signal};

use crate::strategy::momentum::{MomentumConfig, MomentumStrategy};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::market_data::Bar;
    use chrono::Utc;

    /// Builds a minimal synthetic Bar with the given close price.
    /// o/h/l are set equal to c since the strategy only reads `c`.
    fn bar(close: f64) -> Bar {
        Bar {
            symbol: "TEST".to_string(),
            t: Utc::now(),
            o: close,
            h: close,
            l: close,
            c: close,
            v: 0,
        }
    }

    fn fast_config() -> MomentumConfig {
        // Small periods so tests don't need hundreds of bars to warm up.
        MomentumConfig {
            fast_period: 3,
            slow_period: 5,
            roc_period: 3,
            roc_entry_threshold: 0.5,
            stop_loss_pct: 0.05,
            trailing_stop_pct: 0.03,
            trail_activation_pct: 0.02,
        }
    }

    #[test]
    fn enters_on_sustained_uptrend() {
        let mut strategy = MomentumStrategy::new(fast_config());
        let prices = [100.0, 101.0, 102.0, 104.0, 107.0, 111.0, 116.0, 122.0];

        let mut entered = false;
        for p in prices {
            let signal = strategy.on_bar(&bar(p));
            if signal == Signal::Enter {
                entered = true;
                break;
            }
        }

        assert!(entered, "expected an Enter signal during a clean uptrend");
        assert!(strategy.position.is_some(), "position should be set after Enter");
    }

    #[test]
    fn stays_flat_when_prices_are_flat() {
        let mut strategy = MomentumStrategy::new(fast_config());

        // No trend, no velocity -> should never enter.
        for _ in 0..15 {
            let signal = strategy.on_bar(&bar(100.0));
            assert_eq!(signal, Signal::Hold);
        }
        assert!(strategy.position.is_none());
    }

    #[test]
    fn exits_on_hard_stop_loss() {
        let mut strategy = MomentumStrategy::new(fast_config());
        let rising = [100.0, 101.0, 102.0, 104.0, 107.0, 111.0];

        let mut entry_price = None;
        for p in rising {
            if strategy.on_bar(&bar(p)) == Signal::Enter {
                entry_price = strategy.position.as_ref().map(|pos| pos.entry_price);
                break;
            }
        }
        let entry_price = entry_price.expect("strategy should have entered during rising sequence");

        // Crash hard immediately, well past the 5% hard stop, before any
        // trailing-stop activation could kick in.
        let crash_price = entry_price * 0.90;
        let signal = strategy.on_bar(&bar(crash_price));

        assert_eq!(signal, Signal::Exit, "sharp drop below hard stop should exit");
        assert!(strategy.position.is_none());
    }

    #[test]
    fn exits_on_trailing_stop_after_activation() {
        let mut strategy = MomentumStrategy::new(fast_config());
        let rising = [100.0, 101.0, 102.0, 104.0, 107.0, 111.0];

        for p in rising {
            if strategy.on_bar(&bar(p)) == Signal::Enter {
                break;
            }
        }
        assert!(strategy.position.is_some(), "should have entered before running up further");

        // Keep pushing price up so highest_price climbs well past the
        // 2% trail-activation threshold.
        let run_up = [116.0, 122.0, 129.0, 137.0];
        for p in run_up {
            let signal = strategy.on_bar(&bar(p));
            assert_eq!(signal, Signal::Hold, "should still be holding during the run-up");
        }

        let highest = strategy.position.as_ref().unwrap().highest_price;
        let entry_price = strategy.position.as_ref().unwrap().entry_price;

        // Pull back below the trailing stop, but keep it comfortably above
        // the entry-based hard stop so we know it's the trailing logic firing.
        let pullback = highest * 0.95;
        assert!(
            pullback > entry_price * 0.95,
            "test setup: pullback should still be above the hard stop"
        );

        let signal = strategy.on_bar(&bar(pullback));
        assert_eq!(signal, Signal::Exit, "pullback below trailing stop should exit");
        assert!(strategy.position.is_none());
    }

    #[test]
    fn exits_on_momentum_loss_without_hitting_price_stops() {
        let mut strategy = MomentumStrategy::new(fast_config());
        let rising = [100.0, 101.0, 102.0, 104.0, 107.0, 111.0];

        for p in rising {
            if strategy.on_bar(&bar(p)) == Signal::Enter {
                break;
            }
        }
        let entry_price = strategy
            .position
            .as_ref()
            .expect("should have entered")
            .entry_price;

        // Flatline at the last price: fast EMA (reacts quickly) will drift
        // down toward it faster than the slow EMA, eventually crossing
        // below it, well before price itself ever approaches the hard stop.
        let flat_price = 111.0;
        let mut exited_on_flat = false;
        for _ in 0..20 {
            let signal = strategy.on_bar(&bar(flat_price));
            if signal == Signal::Exit {
                exited_on_flat = true;
                break;
            }
        }

        assert!(exited_on_flat, "expected momentum-loss exit while price stayed flat");
        assert!(
            flat_price > entry_price * (1.0 - 0.05),
            "sanity check: flat price never breached the hard stop"
        );
    }
}