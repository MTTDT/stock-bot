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
            Some(prev) => self.alpha * price + (1.0 - self.alpha) *prev,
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
    prices: std::collections::VecDeque<f64>,
}
impl RateOfChange{
    pub fn new(period: usize) -> Self {
        RateOfChange {
            period,
            prices: std::collections::VecDeque::with_capacity(period + 1),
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