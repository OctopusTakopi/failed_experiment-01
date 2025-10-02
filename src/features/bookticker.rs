use crate::model::{BookTickerEvent, SpotBookTickerEvent};
use std::collections::VecDeque;
use std::marker::PhantomData;

pub trait BookTickerInfo {
    fn best_bid(&self) -> f64;
    fn best_bid_quantity(&self) -> f64;

    fn best_ask(&self) -> f64;
    fn best_ask_quantity(&self) -> f64;
}

impl BookTickerInfo for BookTickerEvent {
    #[inline]
    fn best_bid(&self) -> f64 {
        self.best_bid
    }
    #[inline]
    fn best_bid_quantity(&self) -> f64 {
        self.best_bid_qty
    }
    #[inline]
    fn best_ask(&self) -> f64 {
        self.best_ask
    }
    #[inline]
    fn best_ask_quantity(&self) -> f64 {
        self.best_ask_qty
    }
}

impl BookTickerInfo for SpotBookTickerEvent {
    #[inline]
    fn best_bid(&self) -> f64 {
        self.best_bid
    }
    #[inline]
    fn best_bid_quantity(&self) -> f64 {
        self.best_bid_qty
    }
    #[inline]
    fn best_ask(&self) -> f64 {
        self.best_ask
    }
    #[inline]
    fn best_ask_quantity(&self) -> f64 {
        self.best_ask_qty
    }
}

pub struct BookTickerSpread<T: BookTickerInfo + Clone> {
    window_size: usize,
    tick_size: f64,
    spread_history: VecDeque<f64>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    current_inner_ema: f64,
    current_outer_ema: f64,
    initialized: bool,
    phantom: PhantomData<T>,
}

impl<T: BookTickerInfo + Clone> BookTickerSpread<T> {
    pub fn new(
        window_size: usize,
        tick_size: f64,
        inner_period: usize,
        outer_period: usize,
    ) -> Self {
        BookTickerSpread {
            window_size,
            tick_size,
            spread_history: VecDeque::with_capacity(window_size + 1),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            current_inner_ema: 0.0,
            current_outer_ema: 0.0,
            initialized: false,
            phantom: PhantomData,
        }
    }

    pub fn on_book_ticker(&mut self, ticker: T) {
        // Compute current spread from the new ticker
        let spread = self.compute_spread(&ticker);

        // Update spread history
        self.spread_history.push_back(spread);
        if self.spread_history.len() > self.window_size {
            self.spread_history.pop_front();
        }

        // Online update for EMAs
        if !self.initialized {
            self.current_inner_ema = spread;
            self.current_outer_ema = spread;
            self.initialized = true;
        } else {
            self.current_inner_ema =
                (spread - self.current_inner_ema) * self.inner_multiplier + self.current_inner_ema;
            self.current_outer_ema = (self.current_inner_ema - self.current_outer_ema)
                * self.outer_multiplier
                + self.current_outer_ema;
        }
    }

    fn compute_spread(&self, ticker: &T) -> f64 {
        ((ticker.best_ask() - ticker.best_bid()) / self.tick_size).round()
    }

    pub fn get_spread(&self) -> f64 {
        self.spread_history.back().copied().unwrap_or(0.0)
    }

    pub fn ema_of_ema(&self) -> f64 {
        if !self.initialized {
            0.0
        } else {
            self.current_outer_ema
        }
    }

    pub fn slope(&self, period: usize) -> f64 {
        let spreads = &self.spread_history;

        if spreads.len() < period + 1 {
            return 0.0;
        }

        let y2 = spreads[spreads.len() - 1];
        let y1 = spreads[spreads.len() - period - 1];

        (y2 - y1) / (period as f64)
    }
}

pub struct BookTickerImbalance<T: BookTickerInfo + Clone> {
    window_size: usize,
    imbalance_history: VecDeque<f64>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    current_inner_ema: f64,
    current_outer_ema: f64,
    initialized: bool,
    phantom: PhantomData<T>,
}

impl<T: BookTickerInfo + Clone> BookTickerImbalance<T> {
    pub fn new(window_size: usize, inner_period: usize, outer_period: usize) -> Self {
        BookTickerImbalance {
            window_size,
            imbalance_history: VecDeque::with_capacity(window_size + 1),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            current_inner_ema: 0.0,
            current_outer_ema: 0.0,
            initialized: false,
            phantom: PhantomData,
        }
    }

    pub fn on_book_ticker(&mut self, ticker: T) {
        // Compute current imbalance from the new ticker
        let imbalance = self.compute_imbalance(&ticker);

        // Update imbalance history
        self.imbalance_history.push_back(imbalance);
        if self.imbalance_history.len() > self.window_size {
            self.imbalance_history.pop_front();
        }

        // Online update for EMAs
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

    fn compute_imbalance(&self, ticker: &T) -> f64 {
        let bid_qty = ticker.best_bid_quantity();
        let ask_qty = ticker.best_ask_quantity();
        let total_qty = bid_qty + ask_qty;
        if total_qty == 0.0 {
            0.0
        } else {
            (bid_qty - ask_qty) / total_qty
        }
    }

    pub fn get_imbalance(&self) -> f64 {
        self.imbalance_history.back().copied().unwrap_or(0.0)
    }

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
            return 0.0;
        }

        let y2 = imbalances[imbalances.len() - 1];
        let y1 = imbalances[imbalances.len() - period - 1];

        (y2 - y1) / (period as f64)
    }
}

pub struct AskBidPriceRange<T: BookTickerInfo + Clone> {
    window_size: usize,
    ask_prices: VecDeque<f64>,
    bid_prices: VecDeque<f64>,
    ask_range_history: VecDeque<f64>,
    bid_range_history: VecDeque<f64>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    ask_current_inner_ema: f64,
    ask_current_outer_ema: f64,
    bid_current_inner_ema: f64,
    bid_current_outer_ema: f64,
    ask_initialized: bool,
    bid_initialized: bool,
    phantom: PhantomData<T>,
}

impl<T: BookTickerInfo + Clone> AskBidPriceRange<T> {
    pub fn new(window_size: usize, inner_period: usize, outer_period: usize) -> Self {
        AskBidPriceRange {
            window_size,
            ask_prices: VecDeque::with_capacity(window_size + 1),
            bid_prices: VecDeque::with_capacity(window_size + 1),
            ask_range_history: VecDeque::with_capacity(161),
            bid_range_history: VecDeque::with_capacity(161),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            ask_current_inner_ema: 0.0,
            ask_current_outer_ema: 0.0,
            bid_current_inner_ema: 0.0,
            bid_current_outer_ema: 0.0,
            ask_initialized: false,
            bid_initialized: false,
            phantom: PhantomData,
        }
    }

    pub fn on_book_ticker(&mut self, ap1: f64, bp1: f64) {
        self.ask_prices.push_back(ap1);
        self.bid_prices.push_back(bp1);
        if self.ask_prices.len() > self.window_size {
            self.ask_prices.pop_front();
        }
        if self.bid_prices.len() > self.window_size {
            self.bid_prices.pop_front();
        }

        let ask_price_range = self.get_ask_price_range();
        let bid_price_range = self.get_bid_price_range();
        self.ask_range_history.push_back(ask_price_range);
        self.bid_range_history.push_back(bid_price_range);
        if self.ask_range_history.len() > 160 {
            self.ask_range_history.pop_front();
        }
        if self.bid_range_history.len() > 160 {
            self.bid_range_history.pop_front();
        }

        if !self.ask_initialized {
            self.ask_current_inner_ema = ask_price_range;
            self.ask_current_outer_ema = ask_price_range;
            self.ask_initialized = true;
        } else {
            self.ask_current_inner_ema = (ask_price_range - self.ask_current_inner_ema)
                * self.inner_multiplier
                + self.ask_current_inner_ema;
            self.ask_current_outer_ema = (self.ask_current_inner_ema - self.ask_current_outer_ema)
                * self.outer_multiplier
                + self.ask_current_outer_ema;
        }

        if !self.bid_initialized {
            self.bid_current_inner_ema = bid_price_range;
            self.bid_current_outer_ema = bid_price_range;
            self.bid_initialized = true;
        } else {
            self.bid_current_inner_ema = (bid_price_range - self.bid_current_inner_ema)
                * self.inner_multiplier
                + self.bid_current_inner_ema;
            self.bid_current_outer_ema = (self.bid_current_inner_ema - self.bid_current_outer_ema)
                * self.outer_multiplier
                + self.bid_current_outer_ema;
        }
    }

    pub fn get_ask_price_range(&self) -> f64 {
        if self.ask_prices.is_empty() {
            0.0
        } else {
            let mut max_p = f64::MIN;
            let mut min_p = f64::MAX;
            for &p in &self.ask_prices {
                if p > max_p {
                    max_p = p;
                }
                if p < min_p {
                    min_p = p;
                }
            }
            if min_p == 0.0 {
                0.0
            } else {
                max_p / min_p - 1.0
            }
        }
    }

    pub fn get_bid_price_range(&self) -> f64 {
        if self.bid_prices.is_empty() {
            0.0
        } else {
            let mut max_p = f64::MIN;
            let mut min_p = f64::MAX;
            for &p in &self.bid_prices {
                if p > max_p {
                    max_p = p;
                }
                if p < min_p {
                    min_p = p;
                }
            }
            if min_p == 0.0 {
                0.0
            } else {
                max_p / min_p - 1.0
            }
        }
    }

    pub fn ask_ema_of_ema(&self) -> f64 {
        if !self.ask_initialized {
            0.0
        } else {
            self.ask_current_outer_ema
        }
    }

    pub fn bid_ema_of_ema(&self) -> f64 {
        if !self.bid_initialized {
            0.0
        } else {
            self.bid_current_outer_ema
        }
    }

    pub fn ask_slope(&self, period: usize) -> f64 {
        let history = &self.ask_range_history;

        if history.len() < period + 1 {
            return 0.0;
        }

        let y2 = *history.back().unwrap();
        let y1 = history[history.len() - period - 1];

        (y2 - y1) / (period as f64)
    }

    pub fn bid_slope(&self, period: usize) -> f64 {
        let history = &self.bid_range_history;

        if history.len() < period + 1 {
            return 0.0;
        }

        let y2 = *history.back().unwrap();
        let y1 = history[history.len() - period - 1];

        (y2 - y1) / (period as f64)
    }
}

pub struct AskBidAge<T: BookTickerInfo + Clone> {
    window_size: usize,
    ask_prices: VecDeque<f64>,
    bid_prices: VecDeque<f64>,
    ask_age_history: VecDeque<f64>,
    bid_age_history: VecDeque<f64>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    ask_current_inner_ema: f64,
    ask_current_outer_ema: f64,
    bid_current_inner_ema: f64,
    bid_current_outer_ema: f64,
    ask_initialized: bool,
    bid_initialized: bool,
    phantom: PhantomData<T>,
}

impl<T: BookTickerInfo + Clone> AskBidAge<T> {
    pub fn new(window_size: usize, inner_period: usize, outer_period: usize) -> Self {
        AskBidAge {
            window_size,
            ask_prices: VecDeque::with_capacity(window_size + 1),
            bid_prices: VecDeque::with_capacity(window_size + 1),
            ask_age_history: VecDeque::with_capacity(161),
            bid_age_history: VecDeque::with_capacity(161),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            ask_current_inner_ema: 0.0,
            ask_current_outer_ema: 0.0,
            bid_current_inner_ema: 0.0,
            bid_current_outer_ema: 0.0,
            ask_initialized: false,
            bid_initialized: false,
            phantom: PhantomData,
        }
    }

    pub fn on_book_ticker(&mut self, ap1: f64, bp1: f64) {
        self.ask_prices.push_back(ap1);
        self.bid_prices.push_back(bp1);
        if self.ask_prices.len() > self.window_size {
            self.ask_prices.pop_front();
        }
        if self.bid_prices.len() > self.window_size {
            self.bid_prices.pop_front();
        }

        let ask_age = self.get_ask_age();
        let bid_age = self.get_bid_age();
        self.ask_age_history.push_back(ask_age);
        self.bid_age_history.push_back(bid_age);
        if self.ask_age_history.len() > 160 {
            self.ask_age_history.pop_front();
        }
        if self.bid_age_history.len() > 160 {
            self.bid_age_history.pop_front();
        }

        if !self.ask_initialized {
            self.ask_current_inner_ema = ask_age;
            self.ask_current_outer_ema = ask_age;
            self.ask_initialized = true;
        } else {
            self.ask_current_inner_ema = (ask_age - self.ask_current_inner_ema)
                * self.inner_multiplier
                + self.ask_current_inner_ema;
            self.ask_current_outer_ema = (self.ask_current_inner_ema - self.ask_current_outer_ema)
                * self.outer_multiplier
                + self.ask_current_outer_ema;
        }

        if !self.bid_initialized {
            self.bid_current_inner_ema = bid_age;
            self.bid_current_outer_ema = bid_age;
            self.bid_initialized = true;
        } else {
            self.bid_current_inner_ema = (bid_age - self.bid_current_inner_ema)
                * self.inner_multiplier
                + self.bid_current_inner_ema;
            self.bid_current_outer_ema = (self.bid_current_inner_ema - self.bid_current_outer_ema)
                * self.outer_multiplier
                + self.bid_current_outer_ema;
        }
    }

    pub fn get_ask_age(&self) -> f64 {
        let len = self.ask_prices.len();
        if len < 2 {
            0.0
        } else {
            let last_value = self.ask_prices[len - 1];
            let mut age = 0.0;
            for i in (1..len).rev() {
                if self.ask_prices[i] != last_value {
                    break;
                }
                age += 1.0;
            }
            age
        }
    }

    pub fn get_bid_age(&self) -> f64 {
        let len = self.bid_prices.len();
        if len < 2 {
            0.0
        } else {
            let last_value = self.bid_prices[len - 1];
            let mut age = 0.0;
            for i in (1..len).rev() {
                if self.bid_prices[i] != last_value {
                    break;
                }
                age += 1.0;
            }
            age
        }
    }

    pub fn ask_ema_of_ema(&self) -> f64 {
        if !self.ask_initialized {
            0.0
        } else {
            self.ask_current_outer_ema
        }
    }

    pub fn bid_ema_of_ema(&self) -> f64 {
        if !self.bid_initialized {
            0.0
        } else {
            self.bid_current_outer_ema
        }
    }

    pub fn ask_slope(&self, period: usize) -> f64 {
        let history = &self.ask_age_history;

        if history.len() < period + 1 {
            return 0.0;
        }

        let y2 = *history.back().unwrap();
        let y1 = history[history.len() - period - 1];

        (y2 - y1) / (period as f64)
    }

    pub fn bid_slope(&self, period: usize) -> f64 {
        let history = &self.bid_age_history;

        if history.len() < period + 1 {
            return 0.0;
        }

        let y2 = *history.back().unwrap();
        let y1 = history[history.len() - period - 1];

        (y2 - y1) / (period as f64)
    }
}

/// "The Price Impact of Order Book Events" by Rama Cont, Arseniy Kukanov, and Sasha Stoikov (2014).
/// Mathematically, for each update $ n $ of the order book:
/// $ e_n = I_{\{P_n^b \geq P_{n-1}^b\}} \cdot Q_n^b - I_{\{P_n^b \leq P_{n-1}^b\}} \cdot Q_{n-1}^b - I_{\{P_n^a \leq P_{n-1}^a\}} \cdot Q_n^a + I_{\{P_n^a \geq P_{n-1}^a\}} \cdot Q_{n-1}^a $
/// where:
///
/// $ P_n^b $: best bid price at update $ n $
/// $ Q_n^b $: best bid quantity at update $ n $
/// $ P_n^a $: best ask price at update $ n $
/// $ Q_n^a $: best ask quantity at update $ n $
/// $ I_{\{\cdot\}} $: indicator function (1 if the condition is true, 0 otherwise)
///
/// This measure quantifies the net imbalance in order flow at the best bid and ask levels:
///
/// Positive contributions from increases in bid price (new buy liquidity) or cancellations/executions on the ask side (removal of sell liquidity)
/// Negative contributions from decreases in bid price (removal of buy liquidity) or increases in ask liquidity (new sell orders)
pub struct OrderFlowImbalance<T: BookTickerInfo + Clone> {
    ofi_history: VecDeque<f64>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    current_inner_ema: f64,
    current_outer_ema: f64,
    initialized: bool,
    prev_bp: Option<f64>,
    prev_bv: Option<f64>,
    prev_ap: Option<f64>,
    prev_av: Option<f64>,
    phantom_data: PhantomData<T>,
}

impl<T: BookTickerInfo + Clone> OrderFlowImbalance<T> {
    pub fn new(inner_period: usize, outer_period: usize) -> Self {
        OrderFlowImbalance {
            ofi_history: VecDeque::with_capacity(161),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            current_inner_ema: 0.0,
            current_outer_ema: 0.0,
            initialized: false,
            prev_bp: None,
            prev_bv: None,
            prev_ap: None,
            prev_av: None,
            phantom_data: PhantomData,
        }
    }

    pub fn on_book_ticker(&mut self, ap: f64, av: f64, bp: f64, bv: f64) {
        let ofi = if let (Some(prev_bp), Some(prev_bv), Some(prev_ap), Some(prev_av)) =
            (self.prev_bp, self.prev_bv, self.prev_ap, self.prev_av)
        {
            let diff_b = bp - prev_bp;
            let diff_a = ap - prev_ap;
            let a = if diff_b >= 0.0 { bv } else { 0.0 };
            let b = if diff_b <= 0.0 { prev_bv } else { 0.0 };
            let c = if diff_a <= 0.0 { av } else { 0.0 };
            let d = if diff_a >= 0.0 { prev_av } else { 0.0 };
            a - b - c + d
        } else {
            0.0
        };

        self.ofi_history.push_back(ofi);
        if self.ofi_history.len() > 160 {
            self.ofi_history.pop_front();
        }

        if !self.initialized {
            self.current_inner_ema = ofi;
            self.current_outer_ema = ofi;
            self.initialized = true;
        } else {
            self.current_inner_ema =
                (ofi - self.current_inner_ema) * self.inner_multiplier + self.current_inner_ema;
            self.current_outer_ema = (self.current_inner_ema - self.current_outer_ema)
                * self.outer_multiplier
                + self.current_outer_ema;
        }

        self.prev_bp = Some(bp);
        self.prev_bv = Some(bv);
        self.prev_ap = Some(ap);
        self.prev_av = Some(av);
    }

    pub fn get_ofi(&self) -> f64 {
        *self.ofi_history.back().unwrap_or(&0.0)
    }

    pub fn ema_of_ema(&self) -> f64 {
        if !self.initialized {
            0.0
        } else {
            self.current_outer_ema
        }
    }

    pub fn slope(&self, period: usize) -> f64 {
        let history = &self.ofi_history;

        if history.len() < period + 1 {
            return 0.0;
        }

        let y2 = *history.back().unwrap();
        let y1 = history[history.len() - period - 1];

        (y2 - y1) / (period as f64)
    }
}

/// These features compute the normalized percentile rank of the current best bid price (bp_rank) or
/// best ask price (ap_rank) within a rolling window of the last $n$ observations of the respective
/// prices.
/// Mathematically, for a sequence of best bid prices $p_1, p_2, \dots, p_t$ (where $t$ is the current
/// update):
///
/// Consider the window $W = \{p_{t-n+1}, \dots, p_{t-1}, p_t\}$ (if $t < n$, return 0).
/// Compute the average rank $r$ of $p_t$ within $W$: Let $k$ be the number of prices in $W$ strictly
/// less than $p_t$, and $m$ the number equal to $p_t$. Then $r = k + \frac{m + 1}{2}$.
/// Normalize to $[-1, 1]$: $\frac{2r}{n} - 1$ (or more generally $\frac{2r}{|W|} - 1$,
/// but since $|W| = n$ when full).
///
/// This yields a value near 1 if the current price is among the highest in the recent window (potentially
/// indicating upward pressure), near -1 if among the lowest (downward pressure), and near 0 if middling.
/// It handles ties via average ranking. The ap_rank is analogous for ask prices.
pub struct AskBidPriceRank<T: BookTickerInfo + Clone> {
    window_size: usize,
    ask_prices: VecDeque<f64>,
    bid_prices: VecDeque<f64>,
    ask_rank_history: VecDeque<f64>,
    bid_rank_history: VecDeque<f64>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    ask_current_inner_ema: f64,
    ask_current_outer_ema: f64,
    bid_current_inner_ema: f64,
    bid_current_outer_ema: f64,
    ask_initialized: bool,
    bid_initialized: bool,
    phantom: PhantomData<T>,
}

impl<T: BookTickerInfo + Clone> AskBidPriceRank<T> {
    pub fn new(window_size: usize, inner_period: usize, outer_period: usize) -> Self {
        AskBidPriceRank {
            window_size,
            ask_prices: VecDeque::with_capacity(window_size + 1),
            bid_prices: VecDeque::with_capacity(window_size + 1),
            ask_rank_history: VecDeque::with_capacity(161),
            bid_rank_history: VecDeque::with_capacity(161),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            ask_current_inner_ema: 0.0,
            ask_current_outer_ema: 0.0,
            bid_current_inner_ema: 0.0,
            bid_current_outer_ema: 0.0,
            ask_initialized: false,
            bid_initialized: false,
            phantom: PhantomData,
        }
    }

    pub fn on_book_ticker(&mut self, ap1: f64, bp1: f64) {
        self.ask_prices.push_back(ap1);
        self.bid_prices.push_back(bp1);
        if self.ask_prices.len() > self.window_size {
            self.ask_prices.pop_front();
        }
        if self.bid_prices.len() > self.window_size {
            self.bid_prices.pop_front();
        }

        let ask_rank = self.get_ask_rank();
        let bid_rank = self.get_bid_rank();
        self.ask_rank_history.push_back(ask_rank);
        self.bid_rank_history.push_back(bid_rank);
        if self.ask_rank_history.len() > 160 {
            self.ask_rank_history.pop_front();
        }
        if self.bid_rank_history.len() > 160 {
            self.bid_rank_history.pop_front();
        }

        if !self.ask_initialized {
            self.ask_current_inner_ema = ask_rank;
            self.ask_current_outer_ema = ask_rank;
            self.ask_initialized = true;
        } else {
            self.ask_current_inner_ema = (ask_rank - self.ask_current_inner_ema)
                * self.inner_multiplier
                + self.ask_current_inner_ema;
            self.ask_current_outer_ema = (self.ask_current_inner_ema - self.ask_current_outer_ema)
                * self.outer_multiplier
                + self.ask_current_outer_ema;
        }

        if !self.bid_initialized {
            self.bid_current_inner_ema = bid_rank;
            self.bid_current_outer_ema = bid_rank;
            self.bid_initialized = true;
        } else {
            self.bid_current_inner_ema = (bid_rank - self.bid_current_inner_ema)
                * self.inner_multiplier
                + self.bid_current_inner_ema;
            self.bid_current_outer_ema = (self.bid_current_inner_ema - self.bid_current_outer_ema)
                * self.outer_multiplier
                + self.bid_current_outer_ema;
        }
    }

    pub fn get_ask_rank(&self) -> f64 {
        let len = self.ask_prices.len();
        if len < self.window_size {
            return 0.0;
        }
        if let Some(&current) = self.ask_prices.back() {
            let num_less = self.ask_prices.iter().filter(|&&x| x < current).count() as f64;
            let num_equal = self.ask_prices.iter().filter(|&&x| x == current).count() as f64;
            let avg_rank = num_less + (num_equal + 1.0) / 2.0;
            (avg_rank / len as f64) * 2.0 - 1.0
        } else {
            0.0
        }
    }

    pub fn get_bid_rank(&self) -> f64 {
        let len = self.bid_prices.len();
        if len < self.window_size {
            return 0.0;
        }
        if let Some(&current) = self.bid_prices.back() {
            let num_less = self.bid_prices.iter().filter(|&&x| x < current).count() as f64;
            let num_equal = self.bid_prices.iter().filter(|&&x| x == current).count() as f64;
            let avg_rank = num_less + (num_equal + 1.0) / 2.0;
            (avg_rank / len as f64) * 2.0 - 1.0
        } else {
            0.0
        }
    }

    pub fn ask_ema_of_ema(&self) -> f64 {
        if !self.ask_initialized {
            0.0
        } else {
            self.ask_current_outer_ema
        }
    }

    pub fn bid_ema_of_ema(&self) -> f64 {
        if !self.bid_initialized {
            0.0
        } else {
            self.bid_current_outer_ema
        }
    }

    pub fn ask_slope(&self, period: usize) -> f64 {
        let history = &self.ask_rank_history;

        if history.len() < period + 1 {
            return 0.0;
        }

        let y2 = *history.back().unwrap();
        let y1 = history[history.len() - period - 1];

        (y2 - y1) / (period as f64)
    }

    pub fn bid_slope(&self, period: usize) -> f64 {
        let history = &self.bid_rank_history;

        if history.len() < period + 1 {
            return 0.0;
        }

        let y2 = *history.back().unwrap();
        let y1 = history[history.len() - period - 1];

        (y2 - y1) / (period as f64)
    }
}

pub struct RollingReturn<T: BookTickerInfo + Clone> {
    window_size: usize,
    mid_prices: VecDeque<f64>,
    return_history: VecDeque<f64>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    current_inner_ema: f64,
    current_outer_ema: f64,
    initialized: bool,
    phantom: PhantomData<T>,
}

impl<T: BookTickerInfo + Clone> RollingReturn<T> {
    pub fn new(window_size: usize, inner_period: usize, outer_period: usize) -> Self {
        RollingReturn {
            window_size,
            mid_prices: VecDeque::with_capacity(window_size + 1),
            return_history: VecDeque::with_capacity(161),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            current_inner_ema: 0.0,
            current_outer_ema: 0.0,
            initialized: false,
            phantom: PhantomData,
        }
    }

    pub fn on_book_ticker(&mut self, ap1: f64, bp1: f64) {
        let mp = (ap1 + bp1) / 2.0;
        self.mid_prices.push_back(mp);
        if self.mid_prices.len() > self.window_size + 1 {
            self.mid_prices.pop_front();
        }

        let rolling_ret = if self.mid_prices.len() <= self.window_size || mp == 0.0 {
            0.0
        } else {
            let lag_mp = *self.mid_prices.front().unwrap();
            (mp - lag_mp) / mp
        };

        self.return_history.push_back(rolling_ret);
        if self.return_history.len() > 160 {
            self.return_history.pop_front();
        }

        if !self.initialized {
            self.current_inner_ema = rolling_ret;
            self.current_outer_ema = rolling_ret;
            self.initialized = true;
        } else {
            self.current_inner_ema = (rolling_ret - self.current_inner_ema) * self.inner_multiplier
                + self.current_inner_ema;
            self.current_outer_ema = (self.current_inner_ema - self.current_outer_ema)
                * self.outer_multiplier
                + self.current_outer_ema;
        }
    }

    pub fn get_rolling_return(&self) -> f64 {
        *self.return_history.back().unwrap_or(&0.0)
    }

    pub fn ema_of_ema(&self) -> f64 {
        if !self.initialized {
            0.0
        } else {
            self.current_outer_ema
        }
    }

    pub fn slope(&self, period: usize) -> f64 {
        let history = &self.return_history;

        if history.len() < period + 1 {
            return 0.0;
        }

        let y2 = *history.back().unwrap();
        let y1 = history[history.len() - period - 1];

        (y2 - y1) / (period as f64)
    }
}

///The function price_idxmax computes the 1-based position (index) of the first occurrence of the
/// maximum value within a rolling window of size $n$ for the series of best ask prices (ap1).
/// If the window has fewer than $n$ observations, it returns 0.
/// Mathematically, for each time $t$ and window $W_t = [p_{t-n+1}, p_{t-n+2}, \dots, p_t]$
/// (where $p_i$ is the best ask price at time $i$):
///
/// If $|W_t| < n$, return 0.
/// Otherwise, let $m = \max(W_t)$. Find the smallest $k \in \{1, 2, \dots, n\}$ such that
/// $p_{t-n+k} = m$, and return $k$.
///
/// This can indicate how recently the peak price in the window occurred: smaller values mean the
/// max was earlier (potentially fading momentum), larger mean more recent (building momentum).
pub struct PriceIdxmax<T: BookTickerInfo + Clone> {
    window_size: usize,
    prices: VecDeque<f64>,
    idxmax_history: VecDeque<f64>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    current_inner_ema: f64,
    current_outer_ema: f64,
    initialized: bool,
    phantom: PhantomData<T>,
}

impl<T: BookTickerInfo + Clone> PriceIdxmax<T> {
    pub fn new(window_size: usize, inner_period: usize, outer_period: usize) -> Self {
        PriceIdxmax {
            window_size,
            prices: VecDeque::with_capacity(window_size + 1),
            idxmax_history: VecDeque::with_capacity(161),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            current_inner_ema: 0.0,
            current_outer_ema: 0.0,
            initialized: false,
            phantom: PhantomData,
        }
    }

    pub fn on_book_ticker(&mut self, ap1: f64) {
        self.prices.push_back(ap1);
        if self.prices.len() > self.window_size {
            self.prices.pop_front();
        }

        let idxmax = self.get_idxmax();
        self.idxmax_history.push_back(idxmax);
        if self.idxmax_history.len() > 160 {
            self.idxmax_history.pop_front();
        }

        if !self.initialized {
            self.current_inner_ema = idxmax;
            self.current_outer_ema = idxmax;
            self.initialized = true;
        } else {
            self.current_inner_ema =
                (idxmax - self.current_inner_ema) * self.inner_multiplier + self.current_inner_ema;
            self.current_outer_ema = (self.current_inner_ema - self.current_outer_ema)
                * self.outer_multiplier
                + self.current_outer_ema;
        }
    }

    pub fn get_idxmax(&self) -> f64 {
        let len = self.prices.len();
        if len < self.window_size {
            0.0
        } else {
            let mut max_value = f64::NEG_INFINITY;
            for &p in &self.prices {
                if p > max_value {
                    max_value = p;
                }
            }
            let mut loc = 1.0;
            for &p in &self.prices {
                if p == max_value {
                    return loc;
                }
                loc += 1.0;
            }
            0.0 // Should not reach here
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
        let history = &self.idxmax_history;

        if history.len() < period + 1 {
            return 0.0;
        }

        let y2 = *history.back().unwrap();
        let y1 = history[history.len() - period - 1];

        (y2 - y1) / (period as f64)
    }
}

/// The function center_deri_two computes an approximation of the average second central derivative
/// over the rolling window of size $n$ for the best ask prices, using a specific finite difference
/// formula averaged across overlapping subwindows.
/// Mathematically, for each window $x = [x_0, x_1, \dots, x_{n-1}]$:
///
/// If $n \leq 5$, return 0.
/// Compute $s = \sum_{loc=0}^{n-6} \frac{x_{loc+5} - 2 x_{loc+3} + x_{loc}}{2}$
/// Return $\frac{s}{2 (n - 5)}$
///
/// This is equivalent to averaging the second-order central differences $(x_{i+2} - 2x_i + x_{i-2})/4$
/// but shifted and with the /2 outside, over i from 3 to n-3, but the formula uses /2 inside sum and
/// extra /2 in denominator. Assuming unit spacing (h=1), the second derivative approximation at
/// point i is (x_{i+1} - 2x_i + x_{i-1})/h^2 = x_{i+1} - 2x_i + x_{i-1}, but here it's a wider
/// stencil (x_{i+2} - 2x_i + x_{i-2})/ (2h)^2 = /4, but the code has /2, so it's scaled differently.
/// The intent is to measure average concavity/acceleration in price changes over the window; positive
/// values indicate upward convexity (accelerating up), negative downward.
pub struct CenterDeriTwo<T: BookTickerInfo + Clone> {
    window_size: usize,
    prices: VecDeque<f64>,
    deri_history: VecDeque<f64>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    current_inner_ema: f64,
    current_outer_ema: f64,
    initialized: bool,
    phantom: PhantomData<T>,
}

impl<T: BookTickerInfo + Clone> CenterDeriTwo<T> {
    pub fn new(window_size: usize, inner_period: usize, outer_period: usize) -> Self {
        CenterDeriTwo {
            window_size,
            prices: VecDeque::with_capacity(window_size + 1),
            deri_history: VecDeque::with_capacity(161),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            current_inner_ema: 0.0,
            current_outer_ema: 0.0,
            initialized: false,
            phantom: PhantomData,
        }
    }

    pub fn on_book_ticker(&mut self, ap1: f64) {
        self.prices.push_back(ap1);
        if self.prices.len() > self.window_size {
            self.prices.pop_front();
        }

        let deri = self.get_deri();
        self.deri_history.push_back(deri);
        if self.deri_history.len() > 160 {
            self.deri_history.pop_front();
        }

        if !self.initialized {
            self.current_inner_ema = deri;
            self.current_outer_ema = deri;
            self.initialized = true;
        } else {
            self.current_inner_ema =
                (deri - self.current_inner_ema) * self.inner_multiplier + self.current_inner_ema;
            self.current_outer_ema = (self.current_inner_ema - self.current_outer_ema)
                * self.outer_multiplier
                + self.current_outer_ema;
        }
    }

    pub fn get_deri(&self) -> f64 {
        let len = self.prices.len();
        if len < self.window_size || len < 6 {
            0.0
        } else {
            let mut sum_value = 0.0;
            for loc in 0..(len - 5) {
                sum_value +=
                    (self.prices[loc + 5] - 2.0 * self.prices[loc + 3] + self.prices[loc]) / 2.0;
            }
            sum_value / (2.0 * (len as f64 - 5.0))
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
        let history = &self.deri_history;

        if history.len() < period + 1 {
            return 0.0;
        }

        let y2 = *history.back().unwrap();
        let y1 = history[history.len() - period - 1];

        (y2 - y1) / (period as f64)
    }
}

pub struct Quasi<T: BookTickerInfo + Clone> {
    window_size: usize,
    prices: VecDeque<f64>,
    quasi_history: VecDeque<f64>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    current_inner_ema: f64,
    current_outer_ema: f64,
    initialized: bool,
    phantom: PhantomData<T>,
}

impl<T: BookTickerInfo + Clone> Quasi<T> {
    pub fn new(window_size: usize, inner_period: usize, outer_period: usize) -> Self {
        Quasi {
            window_size,
            prices: VecDeque::with_capacity(window_size + 1),
            quasi_history: VecDeque::with_capacity(161),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            current_inner_ema: 0.0,
            current_outer_ema: 0.0,
            initialized: false,
            phantom: PhantomData,
        }
    }

    pub fn on_book_ticker(&mut self, ap1: f64) {
        self.prices.push_back(ap1);
        if self.prices.len() > self.window_size {
            self.prices.pop_front();
        }

        let quasi = self.get_quasi();
        self.quasi_history.push_back(quasi);
        if self.quasi_history.len() > 160 {
            self.quasi_history.pop_front();
        }

        if !self.initialized {
            self.current_inner_ema = quasi;
            self.current_outer_ema = quasi;
            self.initialized = true;
        } else {
            self.current_inner_ema =
                (quasi - self.current_inner_ema) * self.inner_multiplier + self.current_inner_ema;
            self.current_outer_ema = (self.current_inner_ema - self.current_outer_ema)
                * self.outer_multiplier
                + self.current_outer_ema;
        }
    }

    pub fn get_quasi(&self) -> f64 {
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
        let history = &self.quasi_history;

        if history.len() < period + 1 {
            return 0.0;
        }

        let y2 = *history.back().unwrap();
        let y1 = history[history.len() - period - 1];

        (y2 - y1) / (period as f64)
    }
}

pub struct AvgSpread<T: BookTickerInfo + Clone> {
    window_size: usize,
    spreads: VecDeque<f64>,
    avg_history: VecDeque<f64>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    current_inner_ema: f64,
    current_outer_ema: f64,
    initialized: bool,
    phantom: PhantomData<T>,
}

impl<T: BookTickerInfo + Clone> AvgSpread<T> {
    pub fn new(window_size: usize, inner_period: usize, outer_period: usize) -> Self {
        AvgSpread {
            window_size,
            spreads: VecDeque::with_capacity(window_size + 1),
            avg_history: VecDeque::with_capacity(161),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            current_inner_ema: 0.0,
            current_outer_ema: 0.0,
            initialized: false,
            phantom: PhantomData,
        }
    }

    pub fn on_book_ticker(&mut self, ap1: f64, bp1: f64) {
        let spread = ap1 - bp1;
        self.spreads.push_back(spread);
        if self.spreads.len() > self.window_size {
            self.spreads.pop_front();
        }

        let avg = self.get_avg();
        self.avg_history.push_back(avg);
        if self.avg_history.len() > 160 {
            self.avg_history.pop_front();
        }

        if !self.initialized {
            self.current_inner_ema = avg;
            self.current_outer_ema = avg;
            self.initialized = true;
        } else {
            self.current_inner_ema =
                (avg - self.current_inner_ema) * self.inner_multiplier + self.current_inner_ema;
            self.current_outer_ema = (self.current_inner_ema - self.current_outer_ema)
                * self.outer_multiplier
                + self.current_outer_ema;
        }
    }

    pub fn get_avg(&self) -> f64 {
        let len = self.spreads.len();
        if len < self.window_size {
            0.0
        } else {
            self.spreads.iter().sum::<f64>() / len as f64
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
        let history = &self.avg_history;

        if history.len() < period + 1 {
            return 0.0;
        }

        let y2 = *history.back().unwrap();
        let y1 = history[history.len() - period - 1];

        (y2 - y1) / (period as f64)
    }
}
