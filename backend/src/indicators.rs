use std::collections::VecDeque;

pub struct Ema {
    alpha: f64,
    value: Option<f64>,
}

impl Ema {
    pub fn new(period: u32) -> Self {
        Ema {
            alpha: 2.0 / (period as f64 + 1.0),
            value: None,
        }
    }

    pub fn update(&mut self, price: f64) -> f64 {
        let new_value = match self.value {
            None => price,
            Some(prev) => self.alpha * price + (1.0 - self.alpha) * prev,
        };
        self.value = Some(new_value);
        new_value
    }

    pub fn value(&self) -> Option<f64> {
        self.value
    }
}

pub struct RateOfChange {
    period: usize,
    prices: VecDeque<f64>,
}

impl RateOfChange {
    pub fn new(period: usize) -> Self {
        RateOfChange {
            period,
            prices: VecDeque::with_capacity(period + 1),
        }
    }

    pub fn update(&mut self, price: f64) -> Option<f64> {
        self.prices.push_back(price);
        if self.prices.len() > self.period + 1 {
            self.prices.pop_front();
        }

        if self.prices.len() == self.period + 1 {
            let old_price = self.prices.front().unwrap();
            Some((price - old_price) / old_price * 100.0)
        } else {
            None
        }
    }
}

/// Simple Moving Average over a fixed window. Unlike Ema, every point in the
/// window is weighted equally, and the window is strictly bounded to `period`
/// (oldest point drops off as soon as a new one comes in).
pub struct Sma {
    period: usize,
    window: VecDeque<f64>,
    sum: f64,
}

impl Sma {
    pub fn new(period: usize) -> Self {
        Sma {
            period,
            window: VecDeque::with_capacity(period),
            sum: 0.0,
        }
    }

    pub fn update(&mut self, price: f64) -> Option<f64> {
        self.window.push_back(price);
        self.sum += price;
        if self.window.len() > self.period {
            if let Some(old) = self.window.pop_front() {
                self.sum -= old;
            }
        }
        self.value()
    }

    pub fn value(&self) -> Option<f64> {
        if self.window.len() == self.period {
            Some(self.sum / self.period as f64)
        } else {
            None // not enough bars yet to fill the window
        }
    }
}

/// Average True Range over a fixed window — measures recent volatility in
/// price terms, used for volatility-based stop distances / position sizing
/// (wider stops when volatile, tighter when calm, for equivalent $ risk).
/// This is a simplified SMA-of-true-range version, not Wilder's original
/// smoothing — fine for relative sizing decisions, less precise than the
/// textbook version if you need the exact indicator value itself.
pub struct Atr {
    period: usize,
    window: VecDeque<f64>,
    sum: f64,
    prev_close: Option<f64>,
}

impl Atr {
    pub fn new(period: usize) -> Self {
        Atr {
            period,
            window: VecDeque::with_capacity(period),
            sum: 0.0,
            prev_close: None,
        }
    }

    pub fn update(&mut self, high: f64, low: f64, close: f64) -> Option<f64> {
        let true_range = match self.prev_close {
            None => high - low,
            Some(prev_close) => (high - low)
                .max((high - prev_close).abs())
                .max((low - prev_close).abs()),
        };
        self.prev_close = Some(close);

        self.window.push_back(true_range);
        self.sum += true_range;
        if self.window.len() > self.period {
            if let Some(old) = self.window.pop_front() {
                self.sum -= old;
            }
        }

        if self.window.len() == self.period {
            Some(self.sum / self.period as f64)
        } else {
            None
        }
    }
}

/// Rolling mean + standard deviation over a fixed window — the basis for
/// Bollinger Bands / z-score mean reversion.
pub struct BollingerStats {
    pub mean: f64,
    pub std_dev: f64,
}

pub struct BollingerBands {
    period: usize,
    window: VecDeque<f64>,
}

impl BollingerBands {
    pub fn new(period: usize) -> Self {
        BollingerBands {
            period,
            window: VecDeque::with_capacity(period),
        }
    }

    pub fn update(&mut self, price: f64) -> Option<BollingerStats> {
        self.window.push_back(price);
        if self.window.len() > self.period {
            self.window.pop_front();
        }
        if self.window.len() < self.period {
            return None; // not enough bars yet
        }

        let mean = self.window.iter().sum::<f64>() / self.period as f64;
        let variance = self
            .window
            .iter()
            .map(|p| (p - mean).powi(2))
            .sum::<f64>()
            / self.period as f64;

        Some(BollingerStats {
            mean,
            std_dev: variance.sqrt(),
        })
    }
}