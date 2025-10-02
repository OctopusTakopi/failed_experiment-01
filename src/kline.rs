#![allow(dead_code)]
use crate::features::trade::TradeInfo;
use crate::model::{SpotTradeEvent, TradeEvent};
use std::collections::VecDeque;
use std::marker::PhantomData;

pub trait KlineTradeInfo {
    fn price(&self) -> f64;
    fn is_buyer_maker(&self) -> bool;
    fn quantity(&self) -> f64;
    fn trade_time(&self) -> u64;
}

impl KlineTradeInfo for TradeEvent {
    fn price(&self) -> f64 {
        self.price
    }
    fn is_buyer_maker(&self) -> bool {
        self.is_buyer_maker
    }
    fn quantity(&self) -> f64 {
        self.qty
    }
    fn trade_time(&self) -> u64 {
        self.trade_time
    }
}

impl KlineTradeInfo for SpotTradeEvent {
    fn price(&self) -> f64 {
        self.price
    }
    fn is_buyer_maker(&self) -> bool {
        self.is_buyer_maker
    }
    fn quantity(&self) -> f64 {
        self.qty
    }
    fn trade_time(&self) -> u64 {
        self.trade_time
    }
}

#[derive(Debug, Copy, Clone)]
pub struct Kline {
    pub open_time: u64,   // Timestamp (in seconds) when the 1-second period started
    pub open_price: f64,  // Open price (first trade in the interval)
    pub close_price: f64, // Close price (last trade in the interval)
    pub high_price: f64,  // Highest price in the interval
    pub low_price: f64,   // Lowest price in the interval
    pub volume: f64,      // Total volume traded during the interval
    pub taker_buy_volume: f64,
    pub trade_count: f64,
}

/// Manages K-lines by processing trades and maintaining a history of up to 500 K-lines.
pub struct KlineManager<T: KlineTradeInfo + Clone> {
    num_of_kline: usize,
    current_kline: Option<Kline>,
    trades_in_current_second: VecDeque<(f64, f64)>, // (price, volume)
    pub kline_history: VecDeque<Kline>,             // Stores the last 500 Klines
    last_timestamp: u64,
    phantom: PhantomData<T>,
    pub last_open_time: u64,
    pub new_kline_available: bool,
}

impl<T: KlineTradeInfo + Clone> KlineManager<T> {
    /// Creates a new `KlineManager` with empty state.
    pub fn new(num_of_kline: usize) -> Self {
        Self {
            num_of_kline,
            current_kline: None,
            trades_in_current_second: VecDeque::new(),
            kline_history: VecDeque::with_capacity(500),
            last_timestamp: 0,
            phantom: PhantomData,
            last_open_time: 0,
            new_kline_available: false,
        }
    }

    /// Updates the manager with a new trade.
    ///
    /// # Arguments
    /// * `price` - The trade price (must be non-negative and finite).
    /// * `volume` - The trade volume (must be non-negative and finite).
    /// * `timestamp_ms` - The timestamp in milliseconds.
    ///
    /// # Panics
    /// Panics if `price` or `volume` is negative, `NaN`, or infinite.
    pub fn on_trade(&mut self, trade: &T) {
        // Calculate the second portion of the timestamp
        let timestamp_sec = trade.trade_time() / 1000;

        if timestamp_sec > self.last_open_time {
            self.new_kline_available = true;
            self.last_open_time = timestamp_sec;
        }

        // If the timestamp has changed, flush the current K-line
        if timestamp_sec != self.last_timestamp {
            self.flush_kline();
            self.last_timestamp = timestamp_sec;
        }

        // Add trade to the current second's data
        self.trades_in_current_second
            .push_back((trade.price(), trade.quantity()));

        let tbv = if !trade.is_buyer_maker() {
            trade.quantity()
        } else {
            0.0
        };
        // Initialize or update the current K-line
        if self.current_kline.is_none() {
            self.current_kline = Some(Kline {
                open_time: timestamp_sec,
                open_price: trade.price(),
                close_price: trade.price(),
                high_price: trade.price(),
                low_price: trade.price(),
                volume: trade.quantity(),
                taker_buy_volume: tbv,
                trade_count: 1.0,
            });
        } else if let Some(kline) = &mut self.current_kline {
            kline.close_price = trade.price(); // Update close price
            kline.high_price = kline.high_price.max(trade.price()); // Update high price
            kline.low_price = kline.low_price.min(trade.price()); // Update low price
            kline.volume += trade.quantity(); // Accumulate volume
            kline.taker_buy_volume += tbv;
            kline.trade_count += 1.0;
        }
    }

    /// Finalizes the current K-line and starts a new one.
    fn flush_kline(&mut self) {
        if let Some(kline) = self.current_kline.take() {
            // Only store K-lines with non-zero volume
            if kline.volume > 0.0 {
                self.kline_history.push_back(kline);
                // Maintain only the last 500 K-lines
                if self.kline_history.len() > self.num_of_kline {
                    self.kline_history.pop_front();
                }
            }
        }

        // Start a new K-line only if there are trades
        if !self.trades_in_current_second.is_empty() {
            let first_trade_price = self
                .trades_in_current_second
                .back()
                .map_or(0.0, |(price, _)| *price);

            self.current_kline = Some(Kline {
                open_time: self.last_timestamp,
                open_price: first_trade_price,
                close_price: first_trade_price,
                high_price: first_trade_price,
                low_price: first_trade_price,
                volume: 0.0,
                taker_buy_volume: 0.0,
                trade_count: 0.0,
            });
            self.trades_in_current_second.clear();
        }
    }

    /// Prints the K-line history (up to 500 K-lines).
    pub fn print_kline_history(&self) {
        for kline in &self.kline_history {
            println!("{:?}", kline);
        }
    }

    pub fn get_newest_kline(&self) -> Option<Kline> {
        self.kline_history.back().copied()
    }

    pub fn check_new_kline(&mut self) -> bool {
        let has_new = self.new_kline_available;
        self.new_kline_available = false;
        has_new
    }
}
