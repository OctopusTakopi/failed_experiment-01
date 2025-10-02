#![allow(dead_code)]
pub mod level;

use crate::local_orderbook::level::Level;
use crate::model::DiffBookDepthEvent;
use crate::model::OrderBookPartialResponse;
use std::collections::BTreeMap;

#[derive(Debug, Default, Clone)]
pub struct LocalOrderbook {
    pub is_synced: bool,
    pub best_bid: Option<Level>,
    pub best_ask: Option<Level>,
    pub bids: BTreeMap<u64, Level>,
    pub asks: BTreeMap<u64, Level>,
    /// U
    pub first_update_id: u64,
    /// u
    pub final_update_id: u64,
    /// pu
    pub last_update_id: u64,
    pub inv_tick_size: f64,
}

impl LocalOrderbook {
    pub fn new(tick_size: f64) -> Self {
        Self {
            is_synced: false,
            best_bid: None,
            best_ask: None,
            bids: BTreeMap::new(),
            asks: BTreeMap::new(),
            first_update_id: 0,
            final_update_id: 0,
            last_update_id: 0,
            inv_tick_size: 1.0 / tick_size,
        }
    }

    #[inline]
    pub fn process_partial_book_depth(&mut self, event: OrderBookPartialResponse) {
        self.bids.clear();
        self.asks.clear();
        self.last_update_id = event.last_update_id;

        for bid in &event.bids {
            let price_ticks = bid.price_ticks(self.inv_tick_size);
            self.bids
                .insert(price_ticks, Level::new(bid.price, bid.qty));
        }
        for ask in &event.asks {
            let price_ticks = ask.price_ticks(self.inv_tick_size);
            self.asks
                .insert(price_ticks, Level::new(ask.price, ask.qty));
        }
    }

    #[inline]
    pub fn process_diff_book_depth(&mut self, event: DiffBookDepthEvent) {
        self.first_update_id = event.first_update_id;
        self.final_update_id = event.final_update_id;
        self.last_update_id = event.last_update_id;

        let mut updated_best_bid = false;
        let mut updated_best_ask = false;

        for bid in &event.bids {
            let price_ticks = bid.price_ticks(self.inv_tick_size);
            if bid.qty == 0.0 {
                if let Some(removed) = self.bids.remove(&price_ticks)
                    && self
                        .best_bid
                        .as_ref()
                        .map(|b| b.price == removed.price)
                        .unwrap_or(false)
                {
                    updated_best_bid = true;
                }
            } else {
                self.bids
                    .insert(price_ticks, Level::new(bid.price, bid.qty));
                if !updated_best_bid {
                    if let Some(best_bid) = &self.best_bid {
                        if bid.price > best_bid.price {
                            updated_best_bid = true;
                        }
                    } else {
                        updated_best_bid = true;
                    }
                }
            }
        }
        for ask in &event.asks {
            let price_ticks = ask.price_ticks(self.inv_tick_size);
            if ask.qty == 0.0 {
                if let Some(removed) = self.asks.remove(&price_ticks)
                    && self
                        .best_ask
                        .as_ref()
                        .map(|a| a.price == removed.price)
                        .unwrap_or(false)
                {
                    updated_best_ask = true;
                }
            } else {
                self.asks
                    .insert(price_ticks, Level::new(ask.price, ask.qty));
                if !updated_best_ask {
                    if let Some(best_ask) = &self.best_ask {
                        if ask.price < best_ask.price {
                            updated_best_ask = true;
                        }
                    } else {
                        updated_best_ask = true;
                    }
                }
            }
        }

        if updated_best_bid || updated_best_ask {
            self.update_best_bid_ask();
        }

        self.is_synced = true;
    }

    #[inline]
    fn update_best_bid_ask(&mut self) {
        self.best_bid = self.bids.iter().next_back().map(|(_, level)| *level);
        self.best_ask = self.asks.iter().next().map(|(_, level)| *level);
    }

    pub fn best_bid(&self) -> Option<Level> {
        self.best_bid
    }

    pub fn best_ask(&self) -> Option<Level> {
        self.best_ask
    }

    #[inline]
    pub fn top_bids(&self, n: usize) -> Vec<Level> {
        self.bids.values().rev().take(n).cloned().collect()
    }

    #[inline]
    pub fn top_asks(&self, n: usize) -> Vec<Level> {
        self.asks.values().take(n).cloned().collect()
    }

    #[inline]
    pub fn midprice(&self) -> Option<f64> {
        if let (Some(best_bid), Some(best_ask)) = (self.best_bid, self.best_ask) {
            return Some((best_bid.price + best_ask.price) / 2.0);
        }

        None
    }

    #[inline]
    pub fn weighted_midprice(&self) -> Option<f64> {
        if let (Some(best_bid), Some(best_ask)) = (self.best_bid, self.best_ask) {
            let num = best_bid.qty * best_ask.price + best_bid.price * best_ask.qty;
            let den = best_bid.qty + best_ask.qty;
            return Some(num / den);
        }

        None
    }
}
