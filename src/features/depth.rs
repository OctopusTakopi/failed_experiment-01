use crate::local_orderbook::level::Level;
use std::collections::VecDeque;
use watermill::kurtosis::Kurtosis;
use watermill::skew::Skew;
use watermill::stats::Univariate;

/// We using [5, 10, 20, 40, 80, 160] as window_size
pub struct DepthImbalance {
    window_size: Vec<usize>,
    imbalance_history: VecDeque<Vec<f64>>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    current_inner_ema: Vec<f64>,
    current_outer_ema: Vec<f64>,
    initialized: bool,
}

impl DepthImbalance {
    pub fn new(window_size: Vec<usize>, inner_period: usize, outer_period: usize) -> Self {
        let max_depth = window_size.iter().max().copied().unwrap_or(0);
        DepthImbalance {
            window_size: window_size.clone(),
            imbalance_history: VecDeque::with_capacity(max_depth + 1),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            current_inner_ema: vec![0.0; window_size.len()],
            current_outer_ema: vec![0.0; window_size.len()],
            initialized: false,
        }
    }

    // the Vec<Level> is 160 depth, so we can just take less to compute for smaller window.
    // it should put 6 type of depth imbalance to imbalance_history
    pub fn on_depth_level(&mut self, asks: &Vec<Level>, bids: &Vec<Level>) {
        let mut imbalances = Vec::with_capacity(self.window_size.len());
        for &depth in &self.window_size {
            let qb: f64 = bids.iter().take(depth).map(|l| l.qty).sum();
            let qa: f64 = asks.iter().take(depth).map(|l| l.qty).sum();
            let total = qb + qa;
            let imbalance = if total == 0.0 { 0.0 } else { (qb - qa) / total };
            imbalances.push(imbalance);
        }

        // Update imbalance history
        self.imbalance_history.push_back(imbalances.clone());
        let max_depth = self.window_size.iter().max().copied().unwrap_or(0);
        if self.imbalance_history.len() > max_depth {
            self.imbalance_history.pop_front();
        }

        // Online update for EMAs per depth
        if !self.initialized {
            for i in 0..imbalances.len() {
                self.current_inner_ema[i] = imbalances[i];
                self.current_outer_ema[i] = imbalances[i];
            }
            self.initialized = true;
        } else {
            for i in 0..imbalances.len() {
                self.current_inner_ema[i] = (imbalances[i] - self.current_inner_ema[i])
                    * self.inner_multiplier
                    + self.current_inner_ema[i];
                self.current_outer_ema[i] = (self.current_inner_ema[i] - self.current_outer_ema[i])
                    * self.outer_multiplier
                    + self.current_outer_ema[i];
            }
        }
    }

    pub fn get_imbalance(&self) -> Vec<f64> {
        self.imbalance_history
            .back()
            .cloned()
            .unwrap_or(vec![0.0; self.window_size.len()])
    }

    pub fn ema_of_ema(&self) -> Vec<f64> {
        if !self.initialized {
            vec![0.0; self.window_size.len()]
        } else {
            self.current_outer_ema.clone()
        }
    }

    pub fn slope(&self, period: usize) -> Vec<f64> {
        let history = &self.imbalance_history;
        let num_depths = self.window_size.len();

        if period == 0 {
            return vec![0.0; num_depths];
        }

        if history.len() < period + 1 {
            return vec![0.0; num_depths];
        }

        let mut slopes = Vec::with_capacity(num_depths);
        let y2 = history.back().unwrap();
        let y1 = history.get(history.len() - period - 1).unwrap();

        for i in 0..num_depths {
            let slope = (y2[i] - y1[i]) / (period as f64);
            slopes.push(slope);
        }

        slopes
    }
}

/// We using [5, 10, 20, 40, 80, 160] as window_size
pub struct NotionalDepthImbalance {
    window_size: Vec<usize>,
    imbalance_history: VecDeque<Vec<f64>>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    current_inner_ema: Vec<f64>,
    current_outer_ema: Vec<f64>,
    initialized: bool,
}

impl NotionalDepthImbalance {
    pub fn new(window_size: Vec<usize>, inner_period: usize, outer_period: usize) -> Self {
        let max_depth = window_size.iter().max().copied().unwrap_or(0);
        NotionalDepthImbalance {
            window_size: window_size.clone(),
            imbalance_history: VecDeque::with_capacity(max_depth + 1),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            current_inner_ema: vec![0.0; window_size.len()],
            current_outer_ema: vec![0.0; window_size.len()],
            initialized: false,
        }
    }

    // the Vec<Level> is 160 depth, so we can just take less to compute for smaller window.
    // it should put 6 type of depth imbalance to imbalance_history
    pub fn on_depth_level(&mut self, asks: &Vec<Level>, bids: &Vec<Level>) {
        let mut imbalances = Vec::with_capacity(self.window_size.len());
        for &depth in &self.window_size {
            let nb: f64 = bids.iter().take(depth).map(|l| l.qty * l.price).sum();
            let na: f64 = asks.iter().take(depth).map(|l| l.qty * l.price).sum();
            let total = nb + na;
            let imbalance = if total == 0.0 { 0.0 } else { (nb - na) / total };
            imbalances.push(imbalance);
        }

        // Update imbalance history
        self.imbalance_history.push_back(imbalances.clone());
        let max_depth = self.window_size.iter().max().copied().unwrap_or(0);
        if self.imbalance_history.len() > max_depth {
            self.imbalance_history.pop_front();
        }

        // Online update for EMAs per depth
        if !self.initialized {
            for i in 0..imbalances.len() {
                self.current_inner_ema[i] = imbalances[i];
                self.current_outer_ema[i] = imbalances[i];
            }
            self.initialized = true;
        } else {
            for i in 0..imbalances.len() {
                self.current_inner_ema[i] = (imbalances[i] - self.current_inner_ema[i])
                    * self.inner_multiplier
                    + self.current_inner_ema[i];
                self.current_outer_ema[i] = (self.current_inner_ema[i] - self.current_outer_ema[i])
                    * self.outer_multiplier
                    + self.current_outer_ema[i];
            }
        }
    }

    pub fn get_imbalance(&self) -> Vec<f64> {
        self.imbalance_history
            .back()
            .cloned()
            .unwrap_or(vec![0.0; self.window_size.len()])
    }

    pub fn ema_of_ema(&self) -> Vec<f64> {
        if !self.initialized {
            vec![0.0; self.window_size.len()]
        } else {
            self.current_outer_ema.clone()
        }
    }

    pub fn slope(&self, period: usize) -> Vec<f64> {
        let history = &self.imbalance_history;
        let num_depths = self.window_size.len();

        if period == 0 {
            return vec![0.0; num_depths];
        }

        if history.len() < period + 1 {
            return vec![0.0; num_depths];
        }

        let mut slopes = Vec::with_capacity(num_depths);
        let y2 = history.back().unwrap();
        let y1 = history.get(history.len() - period - 1).unwrap();

        for i in 0..num_depths {
            let slope = (y2[i] - y1[i]) / (period as f64);
            slopes.push(slope);
        }

        slopes
    }
}

pub struct LiquidityCost {
    notionals: Vec<f64>,
    slippage_history: VecDeque<Vec<f64>>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    current_inner_ema: Vec<f64>,
    current_outer_ema: Vec<f64>,
    initialized: bool,
}

impl LiquidityCost {
    pub fn new(notionals: Vec<f64>, inner_period: usize, outer_period: usize) -> Self {
        let num_items = notionals.len() * 2; // For buy and sell per notional
        LiquidityCost {
            notionals: notionals.clone(),
            slippage_history: VecDeque::with_capacity(161),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            current_inner_ema: vec![0.0; num_items],
            current_outer_ema: vec![0.0; num_items],
            initialized: false,
        }
    }

    pub fn on_depth_level(&mut self, asks: &Vec<Level>, bids: &Vec<Level>) {
        let mut slippages = Vec::with_capacity(self.notionals.len() * 2);

        // Compute buy slippages (first half)
        for &notional in &self.notionals {
            slippages.push(self.compute_buy_slippage(asks, notional));
        }

        // Compute sell slippages (second half)
        for &notional in &self.notionals {
            slippages.push(self.compute_sell_slippage(bids, notional));
        }

        self.slippage_history.push_back(slippages.clone());
        if self.slippage_history.len() > 160 {
            self.slippage_history.pop_front();
        }

        if !self.initialized {
            for i in 0..slippages.len() {
                self.current_inner_ema[i] = slippages[i];
                self.current_outer_ema[i] = slippages[i];
            }
            self.initialized = true;
        } else {
            for i in 0..slippages.len() {
                self.current_inner_ema[i] = (slippages[i] - self.current_inner_ema[i])
                    * self.inner_multiplier
                    + self.current_inner_ema[i];
                self.current_outer_ema[i] = (self.current_inner_ema[i] - self.current_outer_ema[i])
                    * self.outer_multiplier
                    + self.current_outer_ema[i];
            }
        }
    }

    fn compute_buy_slippage(&self, asks: &Vec<Level>, notional: f64) -> f64 {
        if asks.is_empty() || notional <= 0.0 {
            return 0.0;
        }

        let best_ask = asks[0].price;
        if best_ask <= 0.0 {
            return 10000.0; // Invalid best price; treat as high slippage
        }

        let mut spent = 0.0;
        let mut received = 0.0;

        for level in asks.iter() {
            if level.qty <= 0.0 || level.price <= 0.0 {
                continue;
            }
            let cost = level.qty * level.price;
            if spent + cost <= notional {
                spent += cost;
                received += level.qty;
            } else {
                let needed = (notional - spent) / level.price;
                let actual_qty = needed.min(level.qty);
                spent += actual_qty * level.price;
                received += actual_qty;
                break;
            }
        }

        if received == 0.0 {
            return 0.0;
        }

        let avg_price = spent / received;
        let mut bps = ((avg_price - best_ask) / best_ask * 10000.0).max(0.0);
        if bps.abs() < f32::EPSILON as f64 {
            bps = 0.0;
        }
        if spent < notional {
            // Not enough liquidity; add a penalty
            bps += 10000.0;
        }

        bps
    }

    fn compute_sell_slippage(&self, bids: &Vec<Level>, notional: f64) -> f64 {
        if bids.is_empty() || notional <= 0.0 {
            return 0.0;
        }

        let best_bid = bids[0].price;
        if best_bid <= 0.0 {
            return 10000.0; // Invalid best price; treat as high slippage
        }

        let mut received_quote = 0.0;
        let mut sold_base = 0.0;

        for level in bids.iter() {
            if level.qty <= 0.0 || level.price <= 0.0 {
                continue;
            }
            let quote_from_level = level.qty * level.price;
            if received_quote + quote_from_level <= notional {
                received_quote += quote_from_level;
                sold_base += level.qty;
            } else {
                let needed_quote = notional - received_quote;
                let needed_base = needed_quote / level.price;
                let actual_base = needed_base.min(level.qty);
                received_quote += actual_base * level.price;
                sold_base += actual_base;
                break;
            }
        }

        if sold_base == 0.0 {
            return 0.0;
        }

        let avg_price = received_quote / sold_base;
        let mut bps = ((best_bid - avg_price) / best_bid * 10000.0).max(0.0); // Clamp to avoid fp negative
        if bps.abs() < f32::EPSILON as f64 {
            bps = 0.0;
        }
        if received_quote < notional {
            // Not enough liquidity; add a penalty
            bps += 10000.0;
        }

        bps
    }

    pub fn get_buy_slippage(&self) -> Vec<f64> {
        match self.slippage_history.back() {
            Some(slippages) => slippages[0..self.notionals.len()].to_vec(),
            None => vec![0.0; self.notionals.len()],
        }
    }

    pub fn get_sell_slippage(&self) -> Vec<f64> {
        match self.slippage_history.back() {
            Some(slippages) => slippages[self.notionals.len()..].to_vec(),
            None => vec![0.0; self.notionals.len()],
        }
    }

    pub fn buy_slippage_ema_of_ema(&self) -> Vec<f64> {
        if !self.initialized {
            vec![0.0; self.notionals.len()]
        } else {
            self.current_outer_ema[0..self.notionals.len()].to_vec()
        }
    }

    pub fn sell_slippage_ema_of_ema(&self) -> Vec<f64> {
        if !self.initialized {
            vec![0.0; self.notionals.len()]
        } else {
            self.current_outer_ema[self.notionals.len()..].to_vec()
        }
    }

    pub fn buy_slippage_slope(&self, period: usize) -> Vec<f64> {
        let history = &self.slippage_history;
        let num_notionals = self.notionals.len();

        if period == 0 {
            return vec![0.0; num_notionals];
        }

        if history.len() < period + 1 {
            return vec![0.0; num_notionals];
        }

        let mut slopes = Vec::with_capacity(num_notionals);
        let y2 = history.back().unwrap();
        let y1 = history.get(history.len() - period - 1).unwrap();

        for i in 0..num_notionals {
            let slope = (y2[i] - y1[i]) / (period as f64);
            slopes.push(slope);
        }

        slopes
    }

    pub fn sell_slippage_slope(&self, period: usize) -> Vec<f64> {
        let history = &self.slippage_history;
        let num_notionals = self.notionals.len();

        if period == 0 {
            return vec![0.0; num_notionals];
        }

        if history.len() < period + 1 {
            return vec![0.0; num_notionals];
        }

        let mut slopes = Vec::with_capacity(num_notionals);
        let y2 = history.back().unwrap();
        let y1 = history.get(history.len() - period - 1).unwrap();

        for i in 0..num_notionals {
            let slope = (y2[num_notionals + i] - y1[num_notionals + i]) / (period as f64);
            slopes.push(slope);
        }

        slopes
    }
}

/// The feature computes a measure of "price impact" based on the top $n$ levels of the order book
/// for both the ask and bid sides. It calculates the volume-weighted average price (VWAP) over those
/// levels and then quantifies the relative deviation of the best (top-level) price from this VWAP,
/// combining the deviations from both sides with specific signs.
/// Mathematically, for the ask side with prices $a_1, a_2, \dots, a_n$ (where $a_1$ is the best ask)
/// and quantities $q^a_1, q^a_2, \dots, q^a_n$:
///
/// VWAP_ask = $\frac{\sum_{i=1}^n a_i \cdot q^a_i}{\sum_{i=1}^n q^a_i}$
///
/// For the bid side with prices $b_1, b_2, \dots, b_n$ (where $b_1$ is the best bid) and quantities
/// $q^b_1, q^b_2, \dots, q^b_n$:
///
/// VWAP_bid = $\frac{\sum_{i=1}^n b_i \cdot q^b_i}{\sum_{i=1}^n q^b_i}$
///
/// The price impact is then:
///
/// $-\frac{a_1 - \text{VWAP\_ask}}{a_1} - \frac{b_1 - \text{VWAP\_bid}}{b_1}$
///
/// Typically, VWAP_ask > $a_1$ (deeper asks are higher priced), so $a_1 - \text{VWAP\_ask} < 0$,
/// making the first term positive after the negative sign. Similarly, VWAP_bid < $b_1$ (deeper bids
/// are lower priced), so $b_1 - \text{VWAP\_bid} > 0$, making the second term negative. The result
/// is a net value that reflects the asymmetry in liquidity depth or potential slippage impact from
/// the best price when walking the book for a large order. Positive values might indicate stronger
/// bid-side support (less downward impact), while negative values suggest stronger ask-side
/// resistance (less upward impact), though the exact interpretation depends on market context.
/// If quantities sum to zero, VWAP defaults to 1 to avoid division by zero, but the impact defaults
/// to zero in practice for empty levels.
pub struct PriceImpact {
    n: usize,
    impact_history: VecDeque<f64>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    current_inner_ema: f64,
    current_outer_ema: f64,
    initialized: bool,
}

impl PriceImpact {
    pub fn new(n: usize, inner_period: usize, outer_period: usize) -> Self {
        PriceImpact {
            n,
            impact_history: VecDeque::with_capacity(161),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            current_inner_ema: 0.0,
            current_outer_ema: 0.0,
            initialized: false,
        }
    }

    pub fn on_depth_level(&mut self, asks: &Vec<Level>, bids: &Vec<Level>) {
        if asks.is_empty() || bids.is_empty() {
            return;
        }

        let mut ask_sum = 0.0;
        let mut ask_v = 0.0;
        let mut bid_sum = 0.0;
        let mut bid_v = 0.0;

        let effective_n = self.n.min(asks.len().min(bids.len()));

        for i in 0..effective_n {
            ask_sum += asks[i].price * asks[i].qty;
            ask_v += asks[i].qty;
            bid_sum += bids[i].price * bids[i].qty;
            bid_v += bids[i].qty;
        }

        let vwap_ask = if ask_v != 0.0 { ask_sum / ask_v } else { 0.0 };
        let vwap_bid = if bid_v != 0.0 { bid_sum / bid_v } else { 0.0 };

        let ap1 = asks[0].price;
        let bp1 = bids[0].price;

        let impact = if ap1 != 0.0 && bp1 != 0.0 {
            -(ap1 - vwap_ask) / ap1 - (bp1 - vwap_bid) / bp1
        } else {
            0.0
        };

        self.impact_history.push_back(impact);
        if self.impact_history.len() > 160 {
            self.impact_history.pop_front();
        }

        if !self.initialized {
            self.current_inner_ema = impact;
            self.current_outer_ema = impact;
            self.initialized = true;
        } else {
            self.current_inner_ema =
                (impact - self.current_inner_ema) * self.inner_multiplier + self.current_inner_ema;
            self.current_outer_ema = (self.current_inner_ema - self.current_outer_ema)
                * self.outer_multiplier
                + self.current_outer_ema;
        }
    }

    pub fn get_price_impact(&self) -> f64 {
        *self.impact_history.back().unwrap_or(&0.0)
    }

    pub fn ema_of_ema(&self) -> f64 {
        if !self.initialized {
            0.0
        } else {
            self.current_outer_ema
        }
    }

    pub fn slope(&self, period: usize) -> f64 {
        let history = &self.impact_history;

        if history.len() < period + 1 {
            return 0.0;
        }

        let y2 = *history.back().unwrap();
        let y1 = history[history.len() - period - 1];

        (y2 - y1) / (period as f64)
    }
}

pub struct DepthPriceSkewAndKurt {
    skew_history: VecDeque<f64>,
    kurt_history: VecDeque<f64>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    skew_current_inner_ema: f64,
    skew_current_outer_ema: f64,
    kurt_current_inner_ema: f64,
    kurt_current_outer_ema: f64,
    skew_initialized: bool,
    kurt_initialized: bool,
}

impl DepthPriceSkewAndKurt {
    pub fn new(inner_period: usize, outer_period: usize) -> Self {
        DepthPriceSkewAndKurt {
            skew_history: VecDeque::with_capacity(161),
            kurt_history: VecDeque::with_capacity(161),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            skew_current_inner_ema: 0.0,
            skew_current_outer_ema: 0.0,
            kurt_current_inner_ema: 0.0,
            kurt_current_outer_ema: 0.0,
            skew_initialized: false,
            kurt_initialized: false,
        }
    }

    pub fn on_depth_level(&mut self, asks: &Vec<Level>, bids: &Vec<Level>) {
        let mut prices: Vec<f64> = Vec::with_capacity(10);

        // Collect top 5 bid prices (bp5 to bp1, assuming bids[0] is bp1, bids[1] bp2, etc.)
        for i in (0..5).rev() {
            if bids.len() > i {
                prices.push(bids[i].price);
            } else {
                // If fewer levels, perhaps skip or use last, but for simplicity, return if not enough
                return;
            }
        }

        // Collect top 5 ask prices (ap1 to ap5, asks[0] ap1, etc.)
        for i in 0..5 {
            if asks.len() > i {
                prices.push(asks[i].price);
            } else {
                return;
            }
        }

        // Compute skew
        let mut skew_calc: Skew<f64> = Skew::default();
        for &p in &prices {
            skew_calc.update(p);
        }
        let skew = skew_calc.get();

        // Compute kurt
        let mut kurt_calc: Kurtosis<f64> = Kurtosis::default();
        for &p in &prices {
            kurt_calc.update(p);
        }
        let kurt = kurt_calc.get();

        self.skew_history.push_back(skew);
        self.kurt_history.push_back(kurt);
        if self.skew_history.len() > 160 {
            self.skew_history.pop_front();
        }
        if self.kurt_history.len() > 160 {
            self.kurt_history.pop_front();
        }

        if !self.skew_initialized {
            self.skew_current_inner_ema = skew;
            self.skew_current_outer_ema = skew;
            self.skew_initialized = true;
        } else {
            self.skew_current_inner_ema = (skew - self.skew_current_inner_ema)
                * self.inner_multiplier
                + self.skew_current_inner_ema;
            self.skew_current_outer_ema =
                (self.skew_current_inner_ema - self.skew_current_outer_ema) * self.outer_multiplier
                    + self.skew_current_outer_ema;
        }

        if !self.kurt_initialized {
            self.kurt_current_inner_ema = kurt;
            self.kurt_current_outer_ema = kurt;
            self.kurt_initialized = true;
        } else {
            self.kurt_current_inner_ema = (kurt - self.kurt_current_inner_ema)
                * self.inner_multiplier
                + self.kurt_current_inner_ema;
            self.kurt_current_outer_ema =
                (self.kurt_current_inner_ema - self.kurt_current_outer_ema) * self.outer_multiplier
                    + self.kurt_current_outer_ema;
        }
    }

    pub fn get_skew(&self) -> f64 {
        *self.skew_history.back().unwrap_or(&0.0)
    }

    pub fn get_kurt(&self) -> f64 {
        *self.kurt_history.back().unwrap_or(&0.0)
    }

    pub fn skew_ema_of_ema(&self) -> f64 {
        if !self.skew_initialized {
            0.0
        } else {
            self.skew_current_outer_ema
        }
    }

    pub fn kurt_ema_of_ema(&self) -> f64 {
        if !self.kurt_initialized {
            0.0
        } else {
            self.kurt_current_outer_ema
        }
    }

    pub fn skew_slope(&self, period: usize) -> f64 {
        let history = &self.skew_history;

        if history.len() < period + 1 {
            return 0.0;
        }

        let y2 = *history.back().unwrap();
        let y1 = history[history.len() - period - 1];

        (y2 - y1) / (period as f64)
    }

    pub fn kurt_slope(&self, period: usize) -> f64 {
        let history = &self.kurt_history;

        if history.len() < period + 1 {
            return 0.0;
        }

        let y2 = *history.back().unwrap();
        let y1 = history[history.len() - period - 1];

        (y2 - y1) / (period as f64)
    }
}

pub struct AvgDepthQuantity {
    window_size: usize,
    sum_qty: VecDeque<f64>,
    avg_history: VecDeque<f64>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    current_inner_ema: f64,
    current_outer_ema: f64,
    initialized: bool,
}

impl AvgDepthQuantity {
    pub fn new(window_size: usize, inner_period: usize, outer_period: usize) -> Self {
        AvgDepthQuantity {
            window_size,
            sum_qty: VecDeque::with_capacity(window_size + 1),
            avg_history: VecDeque::with_capacity(161),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            current_inner_ema: 0.0,
            current_outer_ema: 0.0,
            initialized: false,
        }
    }

    pub fn on_depth_level(&mut self, asks: &Vec<Level>, bids: &Vec<Level>) {
        let mut total_qty = 0.0;
        let max_levels = 10;
        for i in 0..max_levels {
            if i < asks.len() {
                total_qty += asks[i].qty;
            }
            if i < bids.len() {
                total_qty += bids[i].qty;
            }
        }
        self.sum_qty.push_back(total_qty);
        if self.sum_qty.len() > self.window_size {
            self.sum_qty.pop_front();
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
        let len = self.sum_qty.len();
        if len < self.window_size {
            0.0
        } else {
            self.sum_qty.iter().sum::<f64>() / len as f64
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

pub struct BvDivideTn {
    n: usize,
    volumes: VecDeque<f64>, // signed volumes from trades
    ratio_history: VecDeque<f64>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    current_inner_ema: f64,
    current_outer_ema: f64,
    initialized: bool,
}

impl BvDivideTn {
    pub fn new(n: usize, inner_period: usize, outer_period: usize) -> Self {
        BvDivideTn {
            n,
            volumes: VecDeque::with_capacity(n + 1),
            ratio_history: VecDeque::with_capacity(161),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            current_inner_ema: 0.0,
            current_outer_ema: 0.0,
            initialized: false,
        }
    }

    pub fn on_trade(&mut self, signed_v: f64) {
        self.volumes.push_back(signed_v);
        if self.volumes.len() > self.n {
            self.volumes.pop_front();
        }
    }

    pub fn on_depth_level(&mut self, bids: &Vec<Level>) {
        let mut bvs = 0.0;
        for i in 0..10.min(bids.len()) {
            bvs += bids[i].qty;
        }

        let mut sum_v = 0.0;
        for &v in &self.volumes {
            if v < 0.0 {
                sum_v += v;
            }
        }

        let ratio = if bvs == 0.0 { 0.0 } else { sum_v / bvs };

        self.ratio_history.push_back(ratio);
        if self.ratio_history.len() > 160 {
            self.ratio_history.pop_front();
        }

        if !self.initialized {
            self.current_inner_ema = ratio;
            self.current_outer_ema = ratio;
            self.initialized = true;
        } else {
            self.current_inner_ema =
                (ratio - self.current_inner_ema) * self.inner_multiplier + self.current_inner_ema;
            self.current_outer_ema = (self.current_inner_ema - self.current_outer_ema)
                * self.outer_multiplier
                + self.current_outer_ema;
        }
    }

    pub fn get_ratio(&self) -> f64 {
        *self.ratio_history.back().unwrap_or(&0.0)
    }

    pub fn ema_of_ema(&self) -> f64 {
        if !self.initialized {
            0.0
        } else {
            self.current_outer_ema
        }
    }

    pub fn slope(&self, period: usize) -> f64 {
        let history = &self.ratio_history;

        if history.len() < period + 1 {
            return 0.0;
        }

        let y2 = *history.back().unwrap();
        let y1 = history[history.len() - period - 1];

        (y2 - y1) / (period as f64)
    }
}

pub struct AvDivideTn {
    n: usize,
    volumes: VecDeque<f64>, // signed volumes from trades
    ratio_history: VecDeque<f64>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    current_inner_ema: f64,
    current_outer_ema: f64,
    initialized: bool,
}

impl AvDivideTn {
    pub fn new(n: usize, inner_period: usize, outer_period: usize) -> Self {
        AvDivideTn {
            n,
            volumes: VecDeque::with_capacity(n + 1),
            ratio_history: VecDeque::with_capacity(161),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            current_inner_ema: 0.0,
            current_outer_ema: 0.0,
            initialized: false,
        }
    }

    pub fn on_trade(&mut self, signed_v: f64) {
        self.volumes.push_back(signed_v);
        if self.volumes.len() > self.n {
            self.volumes.pop_front();
        }
    }

    pub fn on_depth_level(&mut self, asks: &Vec<Level>) {
        let mut avs = 0.0;
        for i in 0..10.min(asks.len()) {
            avs += asks[i].qty;
        }

        let mut sum_v = 0.0;
        for &v in &self.volumes {
            if v > 0.0 {
                sum_v += v;
            }
        }

        let ratio = if avs == 0.0 { 0.0 } else { sum_v / avs };

        self.ratio_history.push_back(ratio);
        if self.ratio_history.len() > 160 {
            self.ratio_history.pop_front();
        }

        if !self.initialized {
            self.current_inner_ema = ratio;
            self.current_outer_ema = ratio;
            self.initialized = true;
        } else {
            self.current_inner_ema =
                (ratio - self.current_inner_ema) * self.inner_multiplier + self.current_inner_ema;
            self.current_outer_ema = (self.current_inner_ema - self.current_outer_ema)
                * self.outer_multiplier
                + self.current_outer_ema;
        }
    }

    pub fn get_ratio(&self) -> f64 {
        *self.ratio_history.back().unwrap_or(&0.0)
    }

    pub fn ema_of_ema(&self) -> f64 {
        if !self.initialized {
            0.0
        } else {
            self.current_outer_ema
        }
    }

    pub fn slope(&self, period: usize) -> f64 {
        let history = &self.ratio_history;

        if history.len() < period + 1 {
            return 0.0;
        }

        let y2 = *history.back().unwrap();
        let y1 = history[history.len() - period - 1];

        (y2 - y1) / (period as f64)
    }
}

pub struct WeightedPriceToMid {
    levels: usize,
    alpha: f64,
    wmid_history: VecDeque<f64>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    current_inner_ema: f64,
    current_outer_ema: f64,
    initialized: bool,
}

impl WeightedPriceToMid {
    pub fn new(levels: usize, alpha: f64, inner_period: usize, outer_period: usize) -> Self {
        WeightedPriceToMid {
            levels,
            alpha,
            wmid_history: VecDeque::with_capacity(161),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            current_inner_ema: 0.0,
            current_outer_ema: 0.0,
            initialized: false,
        }
    }

    pub fn on_depth_level(&mut self, asks: &Vec<Level>, bids: &Vec<Level>) {
        if asks.is_empty() || bids.is_empty() {
            return;
        }
        let mp = (asks[0].price + bids[0].price) / 2.0;

        let mut num = 0.0;
        let mut den = 0.0;
        for i in 0..self.levels {
            if i < asks.len() {
                num += asks[i].qty * asks[i].price;
                den += asks[i].qty;
            }
            if i < bids.len() {
                num += bids[i].qty * bids[i].price;
                den += bids[i].qty;
            }
        }

        let wmid = if den == 0.0 { 0.0 } else { num / den - mp };

        self.wmid_history.push_back(wmid);
        if self.wmid_history.len() > 160 {
            self.wmid_history.pop_front();
        }

        if !self.initialized {
            self.current_inner_ema = wmid;
            self.current_outer_ema = wmid;
            self.initialized = true;
        } else {
            self.current_inner_ema =
                (wmid - self.current_inner_ema) * self.inner_multiplier + self.current_inner_ema;
            self.current_outer_ema = (self.current_inner_ema - self.current_outer_ema)
                * self.outer_multiplier
                + self.current_outer_ema;
        }
    }

    pub fn get_wmid(&self) -> f64 {
        *self.wmid_history.back().unwrap_or(&0.0)
    }

    pub fn ema_of_ema(&self) -> f64 {
        if !self.initialized {
            0.0
        } else {
            self.current_outer_ema
        }
    }

    pub fn slope(&self, period: usize) -> f64 {
        let history = &self.wmid_history;

        if history.len() < period + 1 {
            return 0.0;
        }

        let y2 = *history.back().unwrap();
        let y1 = history[history.len() - period - 1];

        (y2 - y1) / (period as f64)
    }
}

pub struct AskWithdraws {
    prev_asks: Vec<Level>,
    withdraw_history: VecDeque<f64>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    current_inner_ema: f64,
    current_outer_ema: f64,
    initialized: bool,
}

impl AskWithdraws {
    pub fn new(inner_period: usize, outer_period: usize) -> Self {
        AskWithdraws {
            prev_asks: Vec::new(),
            withdraw_history: VecDeque::with_capacity(161),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            current_inner_ema: 0.0,
            current_outer_ema: 0.0,
            initialized: false,
        }
    }

    pub fn on_depth_level(&mut self, asks: &Vec<Level>) {
        let withdraws = if self.prev_asks.is_empty() {
            0.0
        } else {
            let mut w = 0.0;
            let levels = 10.min(asks.len().min(self.prev_asks.len()));
            for i in 0..levels {
                let now_p = asks[i].price;
                for j in 0..levels {
                    if self.prev_asks[j].price == now_p {
                        let diff = asks[i].qty - self.prev_asks[j].qty;
                        w -= diff.min(0.0);
                    }
                }
            }
            w
        };

        self.withdraw_history.push_back(withdraws);
        if self.withdraw_history.len() > 160 {
            self.withdraw_history.pop_front();
        }

        if !self.initialized {
            self.current_inner_ema = withdraws;
            self.current_outer_ema = withdraws;
            self.initialized = true;
        } else {
            self.current_inner_ema = (withdraws - self.current_inner_ema) * self.inner_multiplier
                + self.current_inner_ema;
            self.current_outer_ema = (self.current_inner_ema - self.current_outer_ema)
                * self.outer_multiplier
                + self.current_outer_ema;
        }

        self.prev_asks = asks.clone();
    }

    pub fn get_withdraws(&self) -> f64 {
        *self.withdraw_history.back().unwrap_or(&0.0)
    }

    pub fn ema_of_ema(&self) -> f64 {
        if !self.initialized {
            0.0
        } else {
            self.current_outer_ema
        }
    }

    pub fn slope(&self, period: usize) -> f64 {
        let history = &self.withdraw_history;

        if history.len() < period + 1 {
            return 0.0;
        }

        let y2 = *history.back().unwrap();
        let y1 = history[history.len() - period - 1];

        (y2 - y1) / (period as f64)
    }
}

pub struct BidWithdraws {
    prev_bids: Vec<Level>,
    withdraw_history: VecDeque<f64>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    current_inner_ema: f64,
    current_outer_ema: f64,
    initialized: bool,
}

impl BidWithdraws {
    pub fn new(inner_period: usize, outer_period: usize) -> Self {
        BidWithdraws {
            prev_bids: Vec::new(),
            withdraw_history: VecDeque::with_capacity(161),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            current_inner_ema: 0.0,
            current_outer_ema: 0.0,
            initialized: false,
        }
    }

    pub fn on_depth_level(&mut self, bids: &Vec<Level>) {
        let withdraws = if self.prev_bids.is_empty() {
            0.0
        } else {
            let mut w = 0.0;
            let levels = 10.min(bids.len().min(self.prev_bids.len()));
            for i in 0..levels {
                let now_p = bids[i].price;
                for j in 0..levels {
                    if self.prev_bids[j].price == now_p {
                        let diff = bids[i].qty - self.prev_bids[j].qty;
                        w -= diff.min(0.0);
                    }
                }
            }
            w
        };

        self.withdraw_history.push_back(withdraws);
        if self.withdraw_history.len() > 160 {
            self.withdraw_history.pop_front();
        }

        if !self.initialized {
            self.current_inner_ema = withdraws;
            self.current_outer_ema = withdraws;
            self.initialized = true;
        } else {
            self.current_inner_ema = (withdraws - self.current_inner_ema) * self.inner_multiplier
                + self.current_inner_ema;
            self.current_outer_ema = (self.current_inner_ema - self.current_outer_ema)
                * self.outer_multiplier
                + self.current_outer_ema;
        }

        self.prev_bids = bids.clone();
    }

    pub fn get_withdraws(&self) -> f64 {
        *self.withdraw_history.back().unwrap_or(&0.0)
    }

    pub fn ema_of_ema(&self) -> f64 {
        if !self.initialized {
            0.0
        } else {
            self.current_outer_ema
        }
    }

    pub fn slope(&self, period: usize) -> f64 {
        let history = &self.withdraw_history;

        if history.len() < period + 1 {
            return 0.0;
        }

        let y2 = *history.back().unwrap();
        let y1 = history[history.len() - period - 1];

        (y2 - y1) / (period as f64)
    }
}

pub struct AvgDistanceDiff {
    diff_history: VecDeque<f64>,
    inner_multiplier: f64,
    outer_multiplier: f64,
    current_inner_ema: f64,
    current_outer_ema: f64,
    initialized: bool,
}

impl AvgDistanceDiff {
    pub fn new(inner_period: usize, outer_period: usize) -> Self {
        AvgDistanceDiff {
            diff_history: VecDeque::with_capacity(161),
            inner_multiplier: 2.0 / (inner_period as f64 + 1.0),
            outer_multiplier: 2.0 / (outer_period as f64 + 1.0),
            current_inner_ema: 0.0,
            current_outer_ema: 0.0,
            initialized: false,
        }
    }

    pub fn on_depth_level(&mut self, asks: &Vec<Level>, bids: &Vec<Level>) {
        let diff = if asks.len() >= 10 && bids.len() >= 10 {
            let ask_distance = asks[19].price - asks[0].price;
            let bid_distance = bids[0].price - bids[19].price;
            bid_distance - ask_distance
        } else {
            0.0
        };

        self.diff_history.push_back(diff);
        if self.diff_history.len() > 160 {
            self.diff_history.pop_front();
        }

        if !self.initialized {
            self.current_inner_ema = diff;
            self.current_outer_ema = diff;
            self.initialized = true;
        } else {
            self.current_inner_ema =
                (diff - self.current_inner_ema) * self.inner_multiplier + self.current_inner_ema;
            self.current_outer_ema = (self.current_inner_ema - self.current_outer_ema)
                * self.outer_multiplier
                + self.current_outer_ema;
        }
    }

    pub fn get_diff(&self) -> f64 {
        *self.diff_history.back().unwrap_or(&0.0)
    }

    pub fn ema_of_ema(&self) -> f64 {
        if !self.initialized {
            0.0
        } else {
            self.current_outer_ema
        }
    }

    pub fn slope(&self, period: usize) -> f64 {
        let history = &self.diff_history;

        if history.len() < period + 1 {
            return 0.0;
        }

        let y2 = *history.back().unwrap();
        let y1 = history[history.len() - period - 1];

        (y2 - y1) / (period as f64)
    }
}
