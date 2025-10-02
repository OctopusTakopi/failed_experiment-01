#![allow(dead_code)]
use crate::kline::Kline;
use std::collections::VecDeque;

pub struct KlineImbalance {
    window_size: usize,      // Number of klines in the rolling window
    total_vol: f64,          // Running sum of total volumes
    buy_vol: f64,            // Running sum of taker buy volumes (V_b)
    klines: VecDeque<Kline>, // Queue to track klines in the window
    imbalance_history: VecDeque<f64>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    current_inner_ema: f64,
    current_outer_ema: f64,
    initialized: bool,
    last_open_time: u64,       // Track the last added kline's open time
    new_kline_available: bool, // Flag to indicate if a new complete kline was added
}

impl KlineImbalance {
    // Create a new calculator with given window size.
    pub fn new(window_size: usize, inner_period: usize, outer_period: usize) -> Self {
        KlineImbalance {
            window_size,
            total_vol: 0.0,
            buy_vol: 0.0,
            klines: VecDeque::with_capacity(window_size),
            imbalance_history: VecDeque::with_capacity(window_size + 1),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            current_inner_ema: 0.0,
            current_outer_ema: 0.0,
            initialized: false,
            last_open_time: 0,
            new_kline_available: false,
        }
    }

    pub fn on_kline(&mut self, kline: Kline) {
        if self.klines.len() == self.window_size {
            if let Some(old_kline) = self.klines.pop_front() {
                self.total_vol -= old_kline.volume;
                self.buy_vol -= old_kline.taker_buy_volume;
            }
        }

        // Add the new kline
        self.total_vol += kline.volume;
        self.buy_vol += kline.taker_buy_volume;
        self.klines.push_back(kline);

        // Update imbalance history
        let imbalance = self.get_imbalance();
        self.imbalance_history.push_back(imbalance);
        if self.imbalance_history.len() > self.window_size {
            self.imbalance_history.pop_front();
        }

        // Online update for EMAs (approximation for efficiency)
        if !self.initialized {
            self.current_inner_ema = imbalance;
            self.current_outer_ema = imbalance;
            self.initialized = true;
        } else {
            self.current_inner_ema = (imbalance - self.current_inner_ema) * self.inner_multiplier
                + self.current_inner_ema;
            self.current_outer_ema = (self.current_inner_ema - self.current_outer_ema)
                * self.outer_multiplier
                + self.current_outer_ema;
        }
    }

    pub fn check_new_kline(&mut self) -> bool {
        let has_new = self.new_kline_available;
        self.new_kline_available = false;
        has_new
    }

    pub fn get_imbalance(&self) -> f64 {
        if self.total_vol == 0.0 {
            0.0
        } else {
            (2.0 * self.buy_vol - self.total_vol) / self.total_vol
        }
    }

    // EMA of EMA (using cached online update)
    pub fn ema_of_ema(&self) -> f64 {
        if !self.initialized {
            0.0
        } else {
            self.current_outer_ema
        }
    }

    pub fn slope(&self, period: usize) -> f64 {
        let imbalances = &self.imbalance_history;

        if imbalances.len() < period + 1 {
            return 0.0; // Slope can't be calculated with less than `period + 1` data points
        }

        // Calculate the slope: Δy / Δx = (y2 - y1) / (x2 - x1)
        let y2 = imbalances[imbalances.len() - 1]; // Latest imbalance
        let y1 = imbalances[imbalances.len() - period - 1]; // Imbalance at `period` ago

        let slope = (y2 - y1) / (period as f64); // Δy = y2 - y1, Δx = period

        slope
    }
}
