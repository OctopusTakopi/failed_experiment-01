#![allow(dead_code)]
use crate::local_orderbook::level::Level;
use crate::utils::*;
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum Event {
    BookTicker(BookTickerRoot),
    SpotBookTicker(SpotBookTickerRoot),
    Trade(TradeRoot),
    SpotTrade(SpotTradeRoot),
    // AggTrade(AggTradeRoot),
    DiffBookDepth(DiffBookDepthRoot),
    OrderBookPartial(OrderBookPartialResponse),
    Others(serde_json::Value),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookTickerRoot {
    pub stream: String,
    pub data: BookTickerEvent,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookTickerEvent {
    #[serde(rename = "e")]
    pub event_type: SymbolStr,
    #[serde(rename = "u")]
    pub update_id: u64,
    #[serde(rename = "s")]
    pub symbol: SymbolStr,
    #[serde(rename = "b", with = "string_or_float")]
    pub best_bid: f64,
    #[serde(rename = "B", with = "string_or_float")]
    pub best_bid_qty: f64,
    #[serde(rename = "a", with = "string_or_float")]
    pub best_ask: f64,
    #[serde(rename = "A", with = "string_or_float")]
    pub best_ask_qty: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpotBookTickerRoot {
    pub stream: String,
    pub data: SpotBookTickerEvent,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpotBookTickerEvent {
    #[serde(rename = "u")]
    pub update_id: u64,
    #[serde(rename = "s")]
    pub symbol: SymbolStr,
    #[serde(rename = "b", with = "string_or_float")]
    pub best_bid: f64,
    #[serde(rename = "B", with = "string_or_float")]
    pub best_bid_qty: f64,
    #[serde(rename = "a", with = "string_or_float")]
    pub best_ask: f64,
    #[serde(rename = "A", with = "string_or_float")]
    pub best_ask_qty: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AggTradeEvent {
    #[serde(rename = "e")]
    pub event_type: SymbolStr,
    #[serde(rename = "E")]
    pub event_time: u64,
    #[serde(rename = "s")]
    pub symbol: SymbolStr,
    #[serde(rename = "a")]
    pub aggregate_trade_id: u64,
    #[serde(rename = "p", with = "string_or_float")]
    pub price: f64,
    #[serde(rename = "q", with = "string_or_float")]
    pub qty: f64,
    #[serde(rename = "f")]
    pub first_trade_id: u64,
    #[serde(rename = "l")]
    pub last_trade_id: u64,
    #[serde(rename = "T")]
    pub trade_time: u64,
    #[serde(rename = "m")]
    pub is_buyer_maker: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AggTradeRoot {
    pub stream: String,
    pub data: AggTradeEvent,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TradeEvent {
    #[serde(rename = "e")]
    pub event_type: SymbolStr,
    #[serde(rename = "E")]
    pub event_time: u64,
    #[serde(rename = "T")]
    pub trade_time: u64,
    #[serde(rename = "s")]
    pub symbol: SymbolStr,
    #[serde(rename = "t")]
    pub trade_id: u64,
    #[serde(rename = "p", with = "string_or_float")]
    pub price: f64,
    #[serde(rename = "q", with = "string_or_float")]
    pub qty: f64,
    #[serde(rename = "X")]
    pub order_type: String,
    #[serde(rename = "m")]
    pub is_buyer_maker: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TradeRoot {
    pub stream: String,
    pub data: TradeEvent,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpotTradeEvent {
    #[serde(rename = "e")]
    pub event_type: SymbolStr,
    #[serde(rename = "E")]
    pub event_time: u64,
    #[serde(rename = "s")]
    pub symbol: SymbolStr,
    #[serde(rename = "t")]
    pub trade_id: u64,
    #[serde(rename = "p", with = "string_or_float")]
    pub price: f64,
    #[serde(rename = "q", with = "string_or_float")]
    pub qty: f64,
    #[serde(rename = "T")]
    pub trade_time: u64,
    #[serde(rename = "m")]
    pub is_buyer_maker: bool,
    #[serde(rename = "M")]
    pub ignore: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpotTradeRoot {
    pub stream: String,
    pub data: SpotTradeEvent,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffBookDepthEvent {
    #[serde(rename = "e")]
    pub event_type: SymbolStr,
    #[serde(rename = "E")]
    pub event_time: u64,
    #[serde(rename = "s")]
    pub symbol: SymbolStr,
    /// U
    #[serde(rename = "U")]
    pub first_update_id: u64,
    /// u
    #[serde(rename = "u")]
    pub final_update_id: u64,
    /// pu
    #[serde(rename = "pu")]
    pub last_update_id: u64,
    #[serde(rename = "b")]
    pub bids: Vec<Level>,
    #[serde(rename = "a")]
    pub asks: Vec<Level>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffBookDepthRoot {
    pub stream: String,
    pub data: DiffBookDepthEvent,
}

#[derive(Default, Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderBookPartialResponse {
    /// pu
    pub last_update_id: u64,
    // Undocumented
    #[serde(rename = "E")]
    pub event_time: u64,
    // Undocumented
    #[serde(rename = "T")]
    pub transaction_time: u64,
    pub bids: Vec<Level>,
    pub asks: Vec<Level>,
}
