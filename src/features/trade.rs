use crate::model::{SpotTradeEvent, TradeEvent};
use std::collections::{HashMap, VecDeque};
use std::marker::PhantomData;
use watermill::kurtosis::Kurtosis;
use watermill::skew::Skew;
use watermill::stats::Univariate;

pub trait TradeInfo {
    fn price(&self) -> f64;
    fn is_buyer_maker(&self) -> bool;
    fn quantity(&self) -> f64;
    fn trade_time(&self) -> u64;
}

impl TradeInfo for TradeEvent {
    #[inline]
    fn price(&self) -> f64 {
        self.price
    }
    #[inline]
    fn is_buyer_maker(&self) -> bool {
        self.is_buyer_maker
    }
    #[inline]
    fn quantity(&self) -> f64 {
        self.qty
    }
    #[inline]
    fn trade_time(&self) -> u64 {
        self.trade_time
    }
}

impl TradeInfo for SpotTradeEvent {
    fn price(&self) -> f64 {
        self.price
    }
    #[inline]
    fn is_buyer_maker(&self) -> bool {
        self.is_buyer_maker
    }
    #[inline]
    fn quantity(&self) -> f64 {
        self.qty
    }
    #[inline]
    fn trade_time(&self) -> u64 {
        self.trade_time
    }
}

pub struct TradeImbalance<T: TradeInfo + Clone> {
    window_size: usize,
    buy_vol: f64,
    sell_vol: f64,
    trades: VecDeque<T>,
    imbalance_history: VecDeque<f64>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    current_inner_ema: f64,
    current_outer_ema: f64,
    initialized: bool,
}

impl<T: TradeInfo + Clone> TradeImbalance<T> {
    pub fn new(window_size: usize, inner_period: usize, outer_period: usize) -> Self {
        TradeImbalance {
            window_size,
            buy_vol: 0.0,
            sell_vol: 0.0,
            trades: VecDeque::with_capacity(window_size + 1),
            imbalance_history: VecDeque::with_capacity(window_size + 1),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            current_inner_ema: 0.0,
            current_outer_ema: 0.0,
            initialized: false,
        }
    }

    pub fn on_trade(&mut self, trade: &T) {
        // Remove oldest trade if window is full
        if self.trades.len() == self.window_size {
            if let Some(old_trade) = self.trades.pop_front() {
                if old_trade.is_buyer_maker() {
                    self.sell_vol -= old_trade.quantity();
                } else {
                    self.buy_vol -= old_trade.quantity();
                }
            }
        }

        // Add the new trade
        if trade.is_buyer_maker() {
            self.sell_vol += trade.quantity();
        } else {
            self.buy_vol += trade.quantity();
        }
        self.trades.push_back(trade.clone());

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

    pub fn get_imbalance(&self) -> f64 {
        let total_vol = self.buy_vol + self.sell_vol;
        if total_vol == 0.0 {
            0.0
        } else {
            (self.buy_vol - self.sell_vol) / total_vol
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

pub struct VPIN<T: TradeInfo + Clone> {
    bucket_volume: f64,
    num_buckets: usize,
    current_buy_vol: f64,
    current_sell_vol: f64,
    current_total_vol: f64,
    bucket_imbalances: VecDeque<f64>,
    phantom: PhantomData<T>,
}

impl<T: TradeInfo + Clone> VPIN<T> {
    pub fn new(bucket_volume: f64, num_buckets: usize) -> Self {
        VPIN {
            bucket_volume,
            num_buckets,
            current_buy_vol: 0.0,
            current_sell_vol: 0.0,
            current_total_vol: 0.0,
            bucket_imbalances: VecDeque::with_capacity(num_buckets + 1),
            phantom: PhantomData,
        }
    }

    pub fn on_trade(&mut self, trade: &T) {
        let mut remaining_qty = trade.quantity();
        let is_buy_initiated = !trade.is_buyer_maker(); // !buyer_maker means buyer-initiated (buy_vol)

        while remaining_qty > 0.0 {
            let space_left = self.bucket_volume - self.current_total_vol;

            if space_left <= 0.0 {
                // Current bucket should already be completed; this shouldn't happen
                break;
            }

            let add_qty = remaining_qty.min(space_left);

            if is_buy_initiated {
                self.current_buy_vol += add_qty;
            } else {
                self.current_sell_vol += add_qty;
            }
            self.current_total_vol += add_qty;
            remaining_qty -= add_qty;

            if self.current_total_vol >= self.bucket_volume {
                // Complete the bucket
                let imbalance = (self.current_buy_vol - self.current_sell_vol).abs();
                self.bucket_imbalances.push_back(imbalance);
                if self.bucket_imbalances.len() > self.num_buckets {
                    self.bucket_imbalances.pop_front();
                }
                // Reset for next bucket
                self.current_buy_vol = 0.0;
                self.current_sell_vol = 0.0;
                self.current_total_vol = 0.0;
            }
        }
    }

    pub fn get_vpin(&self) -> f64 {
        let num = self.bucket_imbalances.len() as f64;
        if num == 0.0 {
            0.0
        } else {
            let sum_imbalance = self.bucket_imbalances.iter().sum::<f64>();
            sum_imbalance / (num * self.bucket_volume)
        }
    }

    // Optional: Get the current partial bucket's imbalance (fractional)
    pub fn get_current_imbalance(&self) -> f64 {
        if self.current_total_vol == 0.0 {
            0.0
        } else {
            (self.current_buy_vol - self.current_sell_vol).abs() / self.current_total_vol
        }
    }
}

/// Variant of Kaufman's Efficiency Ratio
pub struct InfRatio<T: TradeInfo + Clone> {
    window_size: usize,
    prices: VecDeque<f64>,
    inf_ratio_history: VecDeque<f64>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    current_inner_ema: f64,
    current_outer_ema: f64,
    initialized: bool,
    phantom: PhantomData<T>,
}

impl<T: TradeInfo + Clone> InfRatio<T> {
    pub fn new(window_size: usize, inner_period: usize, outer_period: usize) -> Self {
        InfRatio {
            window_size,
            prices: VecDeque::with_capacity(window_size + 1),
            inf_ratio_history: VecDeque::with_capacity(window_size + 1),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            current_inner_ema: 0.0,
            current_outer_ema: 0.0,
            initialized: false,
            phantom: PhantomData,
        }
    }

    pub fn on_trade(&mut self, trade: &T) {
        self.prices.push_back(trade.price());
        if self.prices.len() > self.window_size + 1 {
            self.prices.pop_front();
        }

        // Update inf_ratio history
        let inf_ratio = self.get_inf_ratio();
        self.inf_ratio_history.push_back(inf_ratio);
        if self.inf_ratio_history.len() > self.window_size {
            self.inf_ratio_history.pop_front();
        }

        // Online update for EMAs (approximation for efficiency)
        if !self.initialized {
            self.current_inner_ema = inf_ratio;
            self.current_outer_ema = inf_ratio;
            self.initialized = true;
        } else {
            self.current_inner_ema = (inf_ratio - self.current_inner_ema) * self.inner_multiplier
                + self.current_inner_ema;
            self.current_outer_ema = (self.current_inner_ema - self.current_outer_ema)
                * self.outer_multiplier
                + self.current_outer_ema;
        }
    }

    pub fn get_inf_ratio(&self) -> f64 {
        let len = self.prices.len();
        if len < self.window_size + 1 {
            0.5
        } else {
            let mut quasi = 0.0;
            for i in 1..len {
                quasi += (self.prices[i] - self.prices[i - 1]).abs();
            }
            let dif = (self.prices[len - 1] - self.prices[0]).abs();
            if quasi + dif == 0.0 {
                0.5
            } else {
                quasi / (quasi + dif)
            }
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
        let inf_ratios = &self.inf_ratio_history;

        if inf_ratios.len() < period + 1 {
            return 0.0; // Slope can't be calculated with less than `period + 1` data points
        }

        // Calculate the slope: Δy / Δx = (y2 - y1) / (x2 - x1)
        let y2 = inf_ratios[inf_ratios.len() - 1]; // Latest inf_ratio
        let y1 = inf_ratios[inf_ratios.len() - period - 1]; // inf_ratio at `period` ago

        let slope = (y2 - y1) / (period as f64); // Δy = y2 - y1, Δx = period

        slope
    }
}

/// Tis feature computes measures of whether buy or sell trade volumes are increasing or decreasing
/// over recent periods, using rolling sums over windows of size $n$ and $2n$.
///
/// For buy_increasing:
/// It filters to only positive volumes (assumed buyer-initiated trades, v > 0), setting sell volumes
/// (v < 0) to 0.
/// Computes the ratio $\frac{\sum_{t-2n+1}^{t} v_i + 1}{\sum_{t-n+1}^{t} v_i + 1}$, where $t$ is the
/// current trade, and fill with 1 if insufficient data (e.g., fewer than 2n trades).
/// Takes $\log(1 + \text{ratio})$.
///
/// This ratio is larger (> ~2) when past volume (first n) > recent volume (last n), i.e., buys
/// decreasing; smaller (< ~2) when buys increasing. The log1p transforms it to a logarithmic scale,
/// with +1 smoothing to avoid issues with small sums. Overall, lower values indicate increasing buys,
/// higher indicate decreasing.
///
/// For sell_increasing:
/// Filters to only negative volumes (seller-initiated, v < 0), setting buys (v > 0) to 0.
/// Computes the ratio $\frac{\sum_{t-2n+1}^{t} v_i - 1}{\sum_{t-n+1}^{t} v_i - 1}$, fill with 1 if insufficient.
/// Takes $\log(1 + \text{ratio})$.
///
/// Since sums are negative, the -1 adjustment keeps the ratio positive and similar interpretation:
/// lower values when sells increasing in magnitude (more selling recently), higher when decreasing.
/// It detects momentum in sell volume.
pub struct BuyIncreasing<T: TradeInfo + Clone> {
    window_size: usize,
    volumes: VecDeque<f64>,
    increasing_history: VecDeque<f64>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    current_inner_ema: f64,
    current_outer_ema: f64,
    initialized: bool,
    phantom: PhantomData<T>,
}

impl<T: TradeInfo + Clone> BuyIncreasing<T> {
    pub fn new(n: usize, inner_period: usize, outer_period: usize) -> Self {
        let window_size = 2 * n;
        BuyIncreasing {
            window_size,
            volumes: VecDeque::with_capacity(window_size + 1),
            increasing_history: VecDeque::with_capacity(161),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            current_inner_ema: 0.0,
            current_outer_ema: 0.0,
            initialized: false,
            phantom: PhantomData,
        }
    }

    pub fn on_trade(&mut self, trade: &T) {
        let v = if !trade.is_buyer_maker() {
            trade.quantity()
        } else {
            0.0
        };
        self.volumes.push_back(v);
        if self.volumes.len() > self.window_size {
            self.volumes.pop_front();
        }

        let increasing = self.get_increasing();
        self.increasing_history.push_back(increasing);
        if self.increasing_history.len() > 160 {
            self.increasing_history.pop_front();
        }

        if !self.initialized {
            self.current_inner_ema = increasing;
            self.current_outer_ema = increasing;
            self.initialized = true;
        } else {
            self.current_inner_ema = (increasing - self.current_inner_ema) * self.inner_multiplier
                + self.current_inner_ema;
            self.current_outer_ema = (self.current_inner_ema - self.current_outer_ema)
                * self.outer_multiplier
                + self.current_outer_ema;
        }
    }

    pub fn get_increasing(&self) -> f64 {
        let len = self.volumes.len();
        let n = self.window_size / 2;
        if len < self.window_size {
            0.0 // log1p(1) = 0
        } else {
            let sum_2n: f64 = self.volumes.iter().sum();
            let sum_n: f64 = self.volumes.range(len - n..).sum();
            let ratio = (sum_2n + 1.0) / (sum_n + 1.0);
            (1.0 + ratio).ln()
        }
    }

    pub fn ema_of_ema(&self) -> f64 {
        if !self.initialized {
            0.0
        } else {
            self.current_outer_ema
        }
    }

    pub fn slope(&self, period: usize) -> f64 {
        let history = &self.increasing_history;

        if history.len() < period + 1 {
            return 0.0;
        }

        let y2 = history[history.len() - 1];
        let y1 = history[history.len() - period - 1];

        (y2 - y1) / (period as f64)
    }
}

pub struct SellIncreasing<T: TradeInfo + Clone> {
    window_size: usize,
    volumes: VecDeque<f64>,
    increasing_history: VecDeque<f64>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    current_inner_ema: f64,
    current_outer_ema: f64,
    initialized: bool,
    phantom: PhantomData<T>,
}

impl<T: TradeInfo + Clone> SellIncreasing<T> {
    pub fn new(n: usize, inner_period: usize, outer_period: usize) -> Self {
        let window_size = 2 * n;
        SellIncreasing {
            window_size,
            volumes: VecDeque::with_capacity(window_size + 1),
            increasing_history: VecDeque::with_capacity(161),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            current_inner_ema: 0.0,
            current_outer_ema: 0.0,
            initialized: false,
            phantom: PhantomData,
        }
    }

    pub fn on_trade(&mut self, trade: &T) {
        let v = if trade.is_buyer_maker() {
            -trade.quantity()
        } else {
            0.0
        };
        self.volumes.push_back(v);
        if self.volumes.len() > self.window_size {
            self.volumes.pop_front();
        }

        let increasing = self.get_increasing();
        self.increasing_history.push_back(increasing);
        if self.increasing_history.len() > 160 {
            self.increasing_history.pop_front();
        }

        if !self.initialized {
            self.current_inner_ema = increasing;
            self.current_outer_ema = increasing;
            self.initialized = true;
        } else {
            self.current_inner_ema = (increasing - self.current_inner_ema) * self.inner_multiplier
                + self.current_inner_ema;
            self.current_outer_ema = (self.current_inner_ema - self.current_outer_ema)
                * self.outer_multiplier
                + self.current_outer_ema;
        }
    }

    pub fn get_increasing(&self) -> f64 {
        let len = self.volumes.len();
        let n = self.window_size / 2;
        if len < self.window_size {
            0.0 // log1p(1) = 0
        } else {
            let sum_2n: f64 = self.volumes.iter().sum();
            let sum_n: f64 = self.volumes.range(len - n..).sum();
            let ratio = (sum_2n - 1.0) / (sum_n - 1.0);
            (1.0 + ratio).ln()
        }
    }

    pub fn ema_of_ema(&self) -> f64 {
        if !self.initialized {
            0.0
        } else {
            self.current_outer_ema
        }
    }

    pub fn slope(&self, period: usize) -> f64 {
        let history = &self.increasing_history;

        if history.len() < period + 1 {
            return 0.0;
        }

        let y2 = history[history.len() - 1];
        let y1 = history[history.len() - period - 1];

        (y2 - y1) / (period as f64)
    }
}

pub struct ArriveRate<T: TradeInfo + Clone> {
    window_size: usize,
    timestamps: VecDeque<u64>,
    rate_history: VecDeque<f64>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    current_inner_ema: f64,
    current_outer_ema: f64,
    initialized: bool,
    phantom: PhantomData<T>,
}

impl<T: TradeInfo + Clone> ArriveRate<T> {
    pub fn new(n: usize, inner_period: usize, outer_period: usize) -> Self {
        ArriveRate {
            window_size: n,
            timestamps: VecDeque::with_capacity(n + 1),
            rate_history: VecDeque::with_capacity(161),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            current_inner_ema: 0.0,
            current_outer_ema: 0.0,
            initialized: false,
            phantom: PhantomData,
        }
    }

    pub fn on_trade(&mut self, trade: &T) {
        self.timestamps.push_back(trade.trade_time());
        if self.timestamps.len() > self.window_size + 1 {
            self.timestamps.pop_front();
        }

        let rate = self.get_rate();
        self.rate_history.push_back(rate);
        if self.rate_history.len() > 160 {
            self.rate_history.pop_front();
        }

        if !self.initialized {
            self.current_inner_ema = rate;
            self.current_outer_ema = rate;
            self.initialized = true;
        } else {
            self.current_inner_ema =
                (rate - self.current_inner_ema) * self.inner_multiplier + self.current_inner_ema;
            self.current_outer_ema = (self.current_inner_ema - self.current_outer_ema)
                * self.outer_multiplier
                + self.current_outer_ema;
        }
    }

    pub fn get_rate(&self) -> f64 {
        let len = self.timestamps.len();
        if len < self.window_size + 1 {
            0.0
        } else {
            let ts_current = self.timestamps[len - 1];
            let ts_lag = self.timestamps[0];
            (ts_lag - ts_current) as f64
        }
    }

    pub fn ema_of_ema(&self) -> f64 {
        if !self.initialized {
            0.0
        } else {
            self.current_outer_ema
        }
    }

    pub fn slope(&self, period: usize) -> f64 {
        let history = &self.rate_history;

        if history.len() < period + 1 {
            return 0.0;
        }

        let y2 = history[history.len() - 1];
        let y1 = history[history.len() - period - 1];

        (y2 - y1) / (period as f64)
    }
}

pub struct LastRange<T: TradeInfo + Clone> {
    window_size: usize,
    prices: VecDeque<f64>,
    range_history: VecDeque<f64>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    current_inner_ema: f64,
    current_outer_ema: f64,
    initialized: bool,
    phantom: PhantomData<T>,
}

impl<T: TradeInfo + Clone> LastRange<T> {
    pub fn new(window_size: usize, inner_period: usize, outer_period: usize) -> Self {
        LastRange {
            window_size,
            prices: VecDeque::with_capacity(window_size + 1),
            range_history: VecDeque::with_capacity(161),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            current_inner_ema: 0.0,
            current_outer_ema: 0.0,
            initialized: false,
            phantom: PhantomData,
        }
    }

    pub fn on_trade(&mut self, trade: &T) {
        self.prices.push_back(trade.price());
        if self.prices.len() > self.window_size + 1 {
            self.prices.pop_front();
        }

        let range_val = self.get_range();
        self.range_history.push_back(range_val);
        if self.range_history.len() > 160 {
            self.range_history.pop_front();
        }

        if !self.initialized {
            self.current_inner_ema = range_val;
            self.current_outer_ema = range_val;
            self.initialized = true;
        } else {
            self.current_inner_ema = (range_val - self.current_inner_ema) * self.inner_multiplier
                + self.current_inner_ema;
            self.current_outer_ema = (self.current_inner_ema - self.current_outer_ema)
                * self.outer_multiplier
                + self.current_outer_ema;
        }
    }

    pub fn get_range(&self) -> f64 {
        let len = self.prices.len();
        if len < 2 {
            0.0
        } else {
            let mut sum = 0.0;
            for i in 1..len {
                sum += (self.prices[i] - self.prices[i - 1]).abs();
            }
            sum
        }
    }

    pub fn ema_of_ema(&self) -> f64 {
        if !self.initialized {
            0.0
        } else {
            self.current_outer_ema
        }
    }

    pub fn slope(&self, period: usize) -> f64 {
        let history = &self.range_history;

        if history.len() < period + 1 {
            return 0.0;
        }

        let y2 = history[history.len() - 1];
        let y1 = history[history.len() - period - 1];

        (y2 - y1) / (period as f64)
    }
}

pub struct AbsVolumeKurt<T: TradeInfo + Clone> {
    window_size: usize,
    volumes: VecDeque<f64>,
    kurt_history: VecDeque<f64>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    current_inner_ema: f64,
    current_outer_ema: f64,
    initialized: bool,
    phantom: PhantomData<T>,
}

impl<T: TradeInfo + Clone> AbsVolumeKurt<T> {
    pub fn new(window_size: usize, inner_period: usize, outer_period: usize) -> Self {
        AbsVolumeKurt {
            window_size,
            volumes: VecDeque::with_capacity(window_size + 1),
            kurt_history: VecDeque::with_capacity(161),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            current_inner_ema: 0.0,
            current_outer_ema: 0.0,
            initialized: false,
            phantom: PhantomData,
        }
    }

    pub fn on_trade(&mut self, trade: &T) {
        let abs_vol = trade.quantity().abs();
        self.volumes.push_back(abs_vol);
        if self.volumes.len() > self.window_size {
            self.volumes.pop_front();
        }

        let kurt = self.get_kurt();
        self.kurt_history.push_back(kurt);
        if self.kurt_history.len() > 160 {
            self.kurt_history.pop_front();
        }

        if !self.initialized {
            self.current_inner_ema = kurt;
            self.current_outer_ema = kurt;
            self.initialized = true;
        } else {
            self.current_inner_ema =
                (kurt - self.current_inner_ema) * self.inner_multiplier + self.current_inner_ema;
            self.current_outer_ema = (self.current_inner_ema - self.current_outer_ema)
                * self.outer_multiplier
                + self.current_outer_ema;
        }
    }

    pub fn get_kurt(&self) -> f64 {
        let len = self.volumes.len();
        if len < 4 {
            // Kurtosis requires at least 4 samples
            0.0
        } else {
            let mut kurt_calc: Kurtosis<f64> = Kurtosis::default();
            for &v in &self.volumes {
                kurt_calc.update(v);
            }
            kurt_calc.get()
        }
    }

    pub fn ema_of_ema(&self) -> f64 {
        if !self.initialized {
            0.0
        } else {
            self.current_outer_ema
        }
    }

    pub fn slope(&self, period: usize) -> f64 {
        let history = &self.kurt_history;

        if history.len() < period + 1 {
            return 0.0;
        }

        let y2 = history[history.len() - 1];
        let y1 = history[history.len() - period - 1];

        (y2 - y1) / (period as f64)
    }
}

pub struct AbsVolumeSkew<T: TradeInfo + Clone> {
    window_size: usize,
    volumes: VecDeque<f64>,
    skew_history: VecDeque<f64>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    current_inner_ema: f64,
    current_outer_ema: f64,
    initialized: bool,
    phantom: PhantomData<T>,
}

impl<T: TradeInfo + Clone> AbsVolumeSkew<T> {
    pub fn new(window_size: usize, inner_period: usize, outer_period: usize) -> Self {
        AbsVolumeSkew {
            window_size,
            volumes: VecDeque::with_capacity(window_size + 1),
            skew_history: VecDeque::with_capacity(161),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            current_inner_ema: 0.0,
            current_outer_ema: 0.0,
            initialized: false,
            phantom: PhantomData,
        }
    }

    pub fn on_trade(&mut self, trade: &T) {
        let abs_vol = trade.quantity().abs();
        self.volumes.push_back(abs_vol);
        if self.volumes.len() > self.window_size {
            self.volumes.pop_front();
        }

        let skew = self.get_skew();
        self.skew_history.push_back(skew);
        if self.skew_history.len() > 160 {
            self.skew_history.pop_front();
        }

        if !self.initialized {
            self.current_inner_ema = skew;
            self.current_outer_ema = skew;
            self.initialized = true;
        } else {
            self.current_inner_ema =
                (skew - self.current_inner_ema) * self.inner_multiplier + self.current_inner_ema;
            self.current_outer_ema = (self.current_inner_ema - self.current_outer_ema)
                * self.outer_multiplier
                + self.current_outer_ema;
        }
    }

    pub fn get_skew(&self) -> f64 {
        let len = self.volumes.len();
        if len < 3 {
            // Skew requires at least 3 samples
            0.0
        } else {
            let mut skew_calc: Skew<f64> = Skew::default();
            for &v in &self.volumes {
                skew_calc.update(v);
            }
            skew_calc.get()
        }
    }

    pub fn ema_of_ema(&self) -> f64 {
        if !self.initialized {
            0.0
        } else {
            self.current_outer_ema
        }
    }

    pub fn slope(&self, period: usize) -> f64 {
        let history = &self.skew_history;

        if history.len() < period + 1 {
            return 0.0;
        }

        let y2 = history[history.len() - 1];
        let y1 = history[history.len() - period - 1];

        (y2 - y1) / (period as f64)
    }
}

pub struct VolumeKurt<T: TradeInfo + Clone> {
    window_size: usize,
    volumes: VecDeque<f64>,
    kurt_history: VecDeque<f64>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    current_inner_ema: f64,
    current_outer_ema: f64,
    initialized: bool,
    phantom: PhantomData<T>,
}

impl<T: TradeInfo + Clone> VolumeKurt<T> {
    pub fn new(window_size: usize, inner_period: usize, outer_period: usize) -> Self {
        VolumeKurt {
            window_size,
            volumes: VecDeque::with_capacity(window_size + 1),
            kurt_history: VecDeque::with_capacity(161),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            current_inner_ema: 0.0,
            current_outer_ema: 0.0,
            initialized: false,
            phantom: PhantomData,
        }
    }

    pub fn on_trade(&mut self, trade: &T) {
        let signed_vol = if !trade.is_buyer_maker() {
            trade.quantity()
        } else {
            -trade.quantity()
        };
        self.volumes.push_back(signed_vol);
        if self.volumes.len() > self.window_size {
            self.volumes.pop_front();
        }

        let kurt = self.get_kurt();
        self.kurt_history.push_back(kurt);
        if self.kurt_history.len() > 160 {
            self.kurt_history.pop_front();
        }

        if !self.initialized {
            self.current_inner_ema = kurt;
            self.current_outer_ema = kurt;
            self.initialized = true;
        } else {
            self.current_inner_ema =
                (kurt - self.current_inner_ema) * self.inner_multiplier + self.current_inner_ema;
            self.current_outer_ema = (self.current_inner_ema - self.current_outer_ema)
                * self.outer_multiplier
                + self.current_outer_ema;
        }
    }

    pub fn get_kurt(&self) -> f64 {
        let len = self.volumes.len();
        if len < 4 {
            0.0
        } else {
            let mut kurt_calc: Kurtosis<f64> = Kurtosis::default();
            for &v in &self.volumes {
                kurt_calc.update(v);
            }
            kurt_calc.get()
        }
    }

    pub fn ema_of_ema(&self) -> f64 {
        if !self.initialized {
            0.0
        } else {
            self.current_outer_ema
        }
    }

    pub fn slope(&self, period: usize) -> f64 {
        let history = &self.kurt_history;

        if history.len() < period + 1 {
            return 0.0;
        }

        let y2 = history[history.len() - 1];
        let y1 = history[history.len() - period - 1];

        (y2 - y1) / (period as f64)
    }
}

pub struct VolumeSkew<T: TradeInfo + Clone> {
    window_size: usize,
    volumes: VecDeque<f64>,
    skew_history: VecDeque<f64>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    current_inner_ema: f64,
    current_outer_ema: f64,
    initialized: bool,
    phantom: PhantomData<T>,
}

impl<T: TradeInfo + Clone> VolumeSkew<T> {
    pub fn new(window_size: usize, inner_period: usize, outer_period: usize) -> Self {
        VolumeSkew {
            window_size,
            volumes: VecDeque::with_capacity(window_size + 1),
            skew_history: VecDeque::with_capacity(161),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            current_inner_ema: 0.0,
            current_outer_ema: 0.0,
            initialized: false,
            phantom: PhantomData,
        }
    }

    pub fn on_trade(&mut self, trade: &T) {
        let signed_vol = if !trade.is_buyer_maker() {
            trade.quantity()
        } else {
            -trade.quantity()
        };
        self.volumes.push_back(signed_vol);
        if self.volumes.len() > self.window_size {
            self.volumes.pop_front();
        }

        let skew = self.get_skew();
        self.skew_history.push_back(skew);
        if self.skew_history.len() > 160 {
            self.skew_history.pop_front();
        }

        if !self.initialized {
            self.current_inner_ema = skew;
            self.current_outer_ema = skew;
            self.initialized = true;
        } else {
            self.current_inner_ema =
                (skew - self.current_inner_ema) * self.inner_multiplier + self.current_inner_ema;
            self.current_outer_ema = (self.current_inner_ema - self.current_outer_ema)
                * self.outer_multiplier
                + self.current_outer_ema;
        }
    }

    pub fn get_skew(&self) -> f64 {
        let len = self.volumes.len();
        if len < 3 {
            0.0
        } else {
            let mut skew_calc: Skew<f64> = Skew::default();
            for &v in &self.volumes {
                skew_calc.update(v);
            }
            skew_calc.get()
        }
    }

    pub fn ema_of_ema(&self) -> f64 {
        if !self.initialized {
            0.0
        } else {
            self.current_outer_ema
        }
    }

    pub fn slope(&self, period: usize) -> f64 {
        let history = &self.skew_history;

        if history.len() < period + 1 {
            return 0.0;
        }

        let y2 = history[history.len() - 1];
        let y1 = history[history.len() - period - 1];

        (y2 - y1) / (period as f64)
    }
}

pub struct PriceKurt<T: TradeInfo + Clone> {
    window_size: usize,
    prices: VecDeque<f64>,
    kurt_history: VecDeque<f64>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    current_inner_ema: f64,
    current_outer_ema: f64,
    initialized: bool,
    phantom: PhantomData<T>,
}

impl<T: TradeInfo + Clone> PriceKurt<T> {
    pub fn new(window_size: usize, inner_period: usize, outer_period: usize) -> Self {
        PriceKurt {
            window_size,
            prices: VecDeque::with_capacity(window_size + 1),
            kurt_history: VecDeque::with_capacity(161),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            current_inner_ema: 0.0,
            current_outer_ema: 0.0,
            initialized: false,
            phantom: PhantomData,
        }
    }

    pub fn on_trade(&mut self, trade: &T) {
        self.prices.push_back(trade.price());
        if self.prices.len() > self.window_size {
            self.prices.pop_front();
        }

        let kurt = self.get_kurt();
        self.kurt_history.push_back(kurt);
        if self.kurt_history.len() > 160 {
            self.kurt_history.pop_front();
        }

        if !self.initialized {
            self.current_inner_ema = kurt;
            self.current_outer_ema = kurt;
            self.initialized = true;
        } else {
            self.current_inner_ema =
                (kurt - self.current_inner_ema) * self.inner_multiplier + self.current_inner_ema;
            self.current_outer_ema = (self.current_inner_ema - self.current_outer_ema)
                * self.outer_multiplier
                + self.current_outer_ema;
        }
    }

    pub fn get_kurt(&self) -> f64 {
        let len = self.prices.len();
        if len < 4 {
            0.0
        } else {
            let mut kurt_calc: Kurtosis<f64> = Kurtosis::default();
            for &p in &self.prices {
                kurt_calc.update(p);
            }
            kurt_calc.get()
        }
    }

    pub fn ema_of_ema(&self) -> f64 {
        if !self.initialized {
            0.0
        } else {
            self.current_outer_ema
        }
    }

    pub fn slope(&self, period: usize) -> f64 {
        let history = &self.kurt_history;

        if history.len() < period + 1 {
            return 0.0;
        }

        let y2 = history[history.len() - 1];
        let y1 = history[history.len() - period - 1];

        (y2 - y1) / (period as f64)
    }
}

pub struct PriceSkew<T: TradeInfo + Clone> {
    window_size: usize,
    prices: VecDeque<f64>,
    skew_history: VecDeque<f64>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    current_inner_ema: f64,
    current_outer_ema: f64,
    initialized: bool,
    phantom: PhantomData<T>,
}

impl<T: TradeInfo + Clone> PriceSkew<T> {
    pub fn new(window_size: usize, inner_period: usize, outer_period: usize) -> Self {
        PriceSkew {
            window_size,
            prices: VecDeque::with_capacity(window_size + 1),
            skew_history: VecDeque::with_capacity(161),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            current_inner_ema: 0.0,
            current_outer_ema: 0.0,
            initialized: false,
            phantom: PhantomData,
        }
    }

    pub fn on_trade(&mut self, trade: &T) {
        self.prices.push_back(trade.price());
        if self.prices.len() > self.window_size {
            self.prices.pop_front();
        }

        let skew = self.get_skew();
        self.skew_history.push_back(skew);
        if self.skew_history.len() > 160 {
            self.skew_history.pop_front();
        }

        if !self.initialized {
            self.current_inner_ema = skew;
            self.current_outer_ema = skew;
            self.initialized = true;
        } else {
            self.current_inner_ema =
                (skew - self.current_inner_ema) * self.inner_multiplier + self.current_inner_ema;
            self.current_outer_ema = (self.current_inner_ema - self.current_outer_ema)
                * self.outer_multiplier
                + self.current_outer_ema;
        }
    }

    pub fn get_skew(&self) -> f64 {
        let len = self.prices.len();
        if len < 3 {
            0.0
        } else {
            let mut skew_calc: Skew<f64> = Skew::default();
            for &p in &self.prices {
                skew_calc.update(p);
            }
            skew_calc.get().abs()
        }
    }

    pub fn ema_of_ema(&self) -> f64 {
        if !self.initialized {
            0.0
        } else {
            self.current_outer_ema
        }
    }

    pub fn slope(&self, period: usize) -> f64 {
        let history = &self.skew_history;

        if history.len() < period + 1 {
            return 0.0;
        }

        let y2 = history[history.len() - 1];
        let y1 = history[history.len() - period - 1];

        (y2 - y1) / (period as f64)
    }
}
