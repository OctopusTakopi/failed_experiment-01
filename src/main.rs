#![feature(atomic_from_mut)]
#![allow(dead_code)]
mod config;
mod data_loader;
mod features;
mod kline;
mod local_orderbook;
mod model;
mod utils;

use crate::model::TradeEvent;
use anyhow::Result;
use chrono::NaiveDate;
use data_loader::*;
use kline::*;
use model::*;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use crate::features::bookticker::{
    AskBidAge, AskBidPriceRange, AskBidPriceRank, AvgSpread, BookTickerImbalance, BookTickerSpread,
    CenterDeriTwo, OrderFlowImbalance, PriceIdxmax, Quasi, RollingReturn,
};
use crate::features::depth::{
    AskWithdraws, AvDivideTn, AvgDepthQuantity, AvgDistanceDiff, BidWithdraws, BvDivideTn,
    DepthImbalance, DepthPriceSkewAndKurt, LiquidityCost, NotionalDepthImbalance, PriceImpact,
    WeightedPriceToMid,
};
use crate::features::kline::KlineImbalance;
use features::trade::TradeImbalance;

use crate::features::trade::{
    AbsVolumeKurt, AbsVolumeSkew, ArriveRate, BuyIncreasing, InfRatio, LastRange, PriceKurt,
    PriceSkew, SellIncreasing, VPIN, VolumeKurt, VolumeSkew,
};
use indicatif::{ProgressBar, ProgressStyle};
use lightgbm3::{Booster, Dataset};
use ndarray::{Array1, Array2, Axis, s};
use ndarray_linalg::{SVD, Solve};
use serde_json::json;
use std::iter::zip;

const NANO_IN_MILLI: u64 = 1_000_000;

macro_rules! check_and_push {
    ($feature_row:expr, $value:expr, $name:expr) => {
        if $value.is_nan() || $value.is_infinite() {
            println!(
                "Warning: Invalid value for feature '{}': {:?}",
                $name, $value
            );
        } else {
            $feature_row.push($value);
        }
    };
}

fn main() -> Result<(), anyhow::Error> {
    let start_date = NaiveDate::from_ymd_opt(2025, 7, 28).unwrap();
    let end_date = NaiveDate::from_ymd_opt(2025, 8, 2).unwrap();
    let base_path = "/home/takopi/data";
    let spot_base_path = "/home/takopi/spotdata";
    let prefix = "dogeusdt_";
    let file_paths = generate_file_paths(base_path, prefix, start_date, end_date);
    let spot_file_paths = generate_file_paths(spot_base_path, prefix, start_date, end_date);
    let reader = MultiFileReader::new(file_paths);
    let spot_reader = MultiFileReader::new(spot_file_paths);
    let tick_size = 0.00001;

    let mut lob = local_orderbook::LocalOrderbook::new(tick_size);
    let mut trade_buf = VecDeque::<TradeEvent>::with_capacity(16384);

    let (tx, rx) = kanal::unbounded::<String>();
    let s_tx = tx.clone();
    let init_ts = start_date
        .and_hms_opt(9, 0, 0)
        .and_then(|ts| Some(ts.and_utc().timestamp_millis()))
        .unwrap() as u64;
    let clock = Arc::new(AtomicU64::new(init_ts));
    let _future_handle = thread::spawn({
        let clock = Arc::clone(&clock);
        move || {
            for line in reader {
                let line = line.unwrap();
                let (ts, _event) = line.split_at(line.find(' ').unwrap());
                let ts = ts.parse::<u64>().unwrap() / NANO_IN_MILLI;

                while clock.load(Ordering::SeqCst) < ts {
                    clock.fetch_add(1, Ordering::SeqCst);
                }

                tx.send(line).unwrap();
                thread::sleep(Duration::from_nanos(10));
            }
            clock.store(u64::MAX, Ordering::SeqCst);
        }
    });

    // Spot handle
    let _spot_handle = thread::spawn({
        let clock = Arc::clone(&clock);
        move || {
            for line in spot_reader {
                let line = line.unwrap();
                let (ts, _event) = line.split_at(line.find(' ').unwrap());
                let ts = ts.parse::<u64>().unwrap() / NANO_IN_MILLI;

                let mut t = clock.load(Ordering::SeqCst);
                while t < ts {
                    if t >= ts || t == u64::MAX {
                        break;
                    }
                    t = clock.load(Ordering::SeqCst);
                    thread::sleep(Duration::from_nanos(10));
                }
                s_tx.send(line).unwrap();
            }
        }
    });

    let mut f_kline_manager = KlineManager::<TradeEvent>::new(500);
    let mut s_kline_manager = KlineManager::<SpotTradeEvent>::new(500);
    let mut f_k_imbalance = KlineImbalance::new(500, 10, 5);
    let mut s_k_imbalance = KlineImbalance::new(500, 10, 5);
    let mut f_trade_imbalance = TradeImbalance::<TradeEvent>::new(500, 10, 5);
    let mut s_trade_imbalance = TradeImbalance::<SpotTradeEvent>::new(500, 10, 5);
    let mut f_bt_imbalance = BookTickerImbalance::<BookTickerEvent>::new(500, 10, 5);
    let mut s_bt_imbalance = BookTickerImbalance::<SpotBookTickerEvent>::new(500, 10, 5);
    let mut f_bt_spread = BookTickerSpread::<BookTickerEvent>::new(500, tick_size, 10, 5);
    let mut f_d_imbalance = DepthImbalance::new(vec![5, 10, 20, 40, 80, 160], 10, 5);
    let mut f_d_nimbalance = NotionalDepthImbalance::new(vec![5, 10, 20, 40, 80, 160], 10, 5);
    let mut f_d_l_cost = LiquidityCost::new(
        vec![10000.0, 20000.0, 40000.0, 80000.0, 100000.0, 160000.0],
        10,
        5,
    );
    let mut f_t_vpin = VPIN::<TradeEvent>::new(500000.0, 50);
    let mut s_t_vpin = VPIN::<SpotTradeEvent>::new(50000.0, 50);
    let mut f_infratio = InfRatio::<TradeEvent>::new(100, 10, 5);
    let mut s_infratio = InfRatio::<SpotTradeEvent>::new(100, 10, 5);
    let mut f_bt_askbidpricerange = AskBidPriceRange::<BookTickerEvent>::new(100, 10, 5);
    let mut f_bt_askbidage = AskBidAge::<BookTickerEvent>::new(100, 10, 5);
    let mut s_bt_askbidpricerange = AskBidPriceRange::<SpotBookTickerEvent>::new(100, 10, 5);
    let mut s_bt_askbidage = AskBidAge::<SpotBookTickerEvent>::new(100, 10, 5);
    let mut f_bt_cofi = OrderFlowImbalance::<BookTickerEvent>::new(10, 5);
    let mut s_bt_cofi = OrderFlowImbalance::<SpotBookTickerEvent>::new(10, 5);
    let mut f_bt_askbidpricerank = AskBidPriceRank::<BookTickerEvent>::new(100, 10, 5);
    let mut s_bt_askbidpricerank = AskBidPriceRank::<SpotBookTickerEvent>::new(100, 10, 5);
    let mut f_d_priceimpact10 = PriceImpact::new(10, 10, 5);
    let mut f_d_priceimpact20 = PriceImpact::new(20, 10, 5);
    let mut f_d_priceimpact40 = PriceImpact::new(40, 10, 5);
    let mut f_d_depthpriceskewandkurt = DepthPriceSkewAndKurt::new(10, 5);
    let mut f_bt_rollingreturn100 = RollingReturn::<BookTickerEvent>::new(100, 10, 5);
    let mut s_bt_rollingreturn100 = RollingReturn::<SpotBookTickerEvent>::new(100, 10, 5);
    let mut f_bt_rollingreturn200 = RollingReturn::<BookTickerEvent>::new(200, 10, 5);
    let mut s_bt_rollingreturn200 = RollingReturn::<SpotBookTickerEvent>::new(200, 10, 5);
    let mut f_t_buyinc = BuyIncreasing::<TradeEvent>::new(100, 10, 5);
    let mut f_t_sellinc = SellIncreasing::<TradeEvent>::new(100, 10, 5);
    let mut s_t_buyinc = BuyIncreasing::<SpotTradeEvent>::new(100, 10, 5);
    let mut s_t_sellinc = SellIncreasing::<SpotTradeEvent>::new(100, 10, 5);
    let mut f_t_arriverate100 = ArriveRate::<TradeEvent>::new(100, 10, 5);
    let mut s_t_arriverate100 = ArriveRate::<SpotTradeEvent>::new(100, 10, 5);
    let mut f_t_arriverate300 = ArriveRate::<TradeEvent>::new(300, 10, 5);
    let mut s_t_arriverate300 = ArriveRate::<SpotTradeEvent>::new(300, 10, 5);
    let mut f_bt_priceidxmax = PriceIdxmax::<BookTickerEvent>::new(50, 10, 5);
    let mut s_bt_priceidxmax = PriceIdxmax::<SpotBookTickerEvent>::new(50, 10, 5);
    let mut f_bt_centerderitwo = CenterDeriTwo::<BookTickerEvent>::new(50, 10, 5);
    let mut s_bt_centerderitwo = CenterDeriTwo::<SpotBookTickerEvent>::new(50, 10, 5);
    let mut f_d_avgdepthq = AvgDepthQuantity::new(500, 10, 5);
    let mut f_bt_quasi = Quasi::<BookTickerEvent>::new(100, 10, 5);
    let mut s_bt_quasi = Quasi::<SpotBookTickerEvent>::new(100, 10, 5);
    let mut f_bt_avgspread = AvgSpread::<BookTickerEvent>::new(200, 10, 5);
    let mut s_bt_avgspread = AvgSpread::<SpotBookTickerEvent>::new(200, 10, 5);
    let mut f_t_lastrange = LastRange::<TradeEvent>::new(100, 10, 5);
    let mut f_t_absvolkurt = AbsVolumeKurt::<TradeEvent>::new(500, 10, 5);
    let mut f_t_absvolskew = AbsVolumeSkew::<TradeEvent>::new(500, 10, 5);
    let mut f_t_volumekurt = VolumeKurt::<TradeEvent>::new(500, 10, 5);
    let mut f_t_volumeskew = VolumeSkew::<TradeEvent>::new(500, 10, 5);
    let mut f_t_pricekurt = PriceKurt::<TradeEvent>::new(500, 10, 5);
    let mut f_t_priceskew = PriceSkew::<TradeEvent>::new(500, 10, 5);
    let mut s_t_lastrange = LastRange::<SpotTradeEvent>::new(100, 10, 5);
    let mut s_t_absvolkurt = AbsVolumeKurt::<SpotTradeEvent>::new(500, 10, 5);
    let mut s_t_absvolskew = AbsVolumeSkew::<SpotTradeEvent>::new(500, 10, 5);
    let mut s_t_volumekurt = VolumeKurt::<SpotTradeEvent>::new(500, 10, 5);
    let mut s_t_volumeskew = VolumeSkew::<SpotTradeEvent>::new(500, 10, 5);
    let mut s_t_pricekurt = PriceKurt::<SpotTradeEvent>::new(500, 10, 5);
    let mut s_t_priceskew = PriceSkew::<SpotTradeEvent>::new(500, 10, 5);
    let mut f_dnt_bvdivtn = BvDivideTn::new(10, 10, 5);
    let mut f_dnt_avdivtn = AvDivideTn::new(10, 10, 5);
    let mut f_d_wptomid = WeightedPriceToMid::new(10, 1.0, 10, 5);
    let mut f_d_askwithdraws = AskWithdraws::new(10, 5);
    let mut f_d_bidwithdraws = BidWithdraws::new(10, 5);
    let mut f_d_avgdistancediff = AvgDistanceDiff::new(10, 5);

    let mut features: Vec<Vec<f64>> = Vec::with_capacity(8388608);
    let mut mid_prices: Vec<f64> = Vec::with_capacity(8388608);
    let mut last_spot_w_mid: f64 = 0.0;

    let start_ts = start_date
        .and_hms_opt(15, 51, 0)
        .unwrap()
        .and_utc()
        .timestamp_millis() as u64; // start timestamp in ms
    let end_ts = end_date
        .and_hms_opt(23, 59, 59)
        .unwrap()
        .and_utc()
        .timestamp_millis() as u64; // end timestamp in ms
    let total_ticks = end_ts - start_ts;
    let pb = ProgressBar::new(total_ticks as u64);
    pb.set_style(
        ProgressStyle::default_bar()
            .template("[{elapsed_precise}] [{bar:40}] {pos:>7}/{len:7} {msg}")?
            .progress_chars("=>-"),
    );
    let start_time = minstant::Instant::now();
    // let mut last_ts = start_ts;
    while let Ok(line) = rx.recv() {
        let (ts, event) = line.split_at(line.find(' ').unwrap());
        let ts = ts.parse::<u64>().unwrap() / NANO_IN_MILLI;
        let progress = (ts - start_ts) as f64 / (total_ticks as f64);
        let elapsed_time = start_time.elapsed().as_secs_f64();
        let estimated_remaining_time = (elapsed_time / progress) - elapsed_time; // Estimate remaining time
        // Update the progress bar (progress * total_ticks gives the progress as a position)
        pb.set_position((progress * total_ticks as f64).round() as u64);
        // Optionally, display the current timestamp (ts) or do your processing here
        pb.set_message(format!("Processing timestamp: {}", ts));
        let eta_sec = estimated_remaining_time.max(0.0).round() as u64;
        let eta_str = format!("{:02}:{:02}", eta_sec / 60, eta_sec % 60); // Convert ETA to MM:SS format
        pb.set_message(format!("ETA: {}", eta_str));

        let de = serde_json::from_str::<Event>(event)?;
        // let now = minstant::Instant::now();
        match de {
            Event::OrderBookPartial(partial_ob) => {
                lob.process_partial_book_depth(partial_ob);
            }
            Event::DiffBookDepth(diff_ob) => {
                // println!("time pass: {:#?}", ts - last_ts);
                // last_ts = ts;
                if lob.is_synced && diff_ob.data.last_update_id == lob.final_update_id {
                    lob.process_diff_book_depth(diff_ob.data);
                } else {
                    lob.is_synced = false;

                    if diff_ob.data.first_update_id <= lob.last_update_id
                        && diff_ob.data.final_update_id >= lob.last_update_id
                    {
                        lob.process_diff_book_depth(diff_ob.data);
                    }
                }
                let top_ask = lob.best_ask;
                let top_bid = lob.best_bid;
                let asks = lob.top_asks(160);
                let bids = lob.top_bids(160);
                f_d_imbalance.on_depth_level(&asks, &bids);
                f_d_nimbalance.on_depth_level(&asks, &bids);
                let f_d_imb = f_d_imbalance.get_imbalance();
                let f_d_nimb = f_d_nimbalance.get_imbalance();
                // println!("ts: {ts} - Perp Depth Imbalance: {:?}", f_d_imb);
                // println!("ts: {ts} - Perp Notional Depth Imbalance: {:?}", f_d_nimb);
                f_d_l_cost.on_depth_level(&asks, &bids);
                let f_d_buy_slippage = f_d_l_cost.get_buy_slippage();
                let f_d_buy_slippage_ema = f_d_l_cost.buy_slippage_ema_of_ema();
                let f_d_buy_slippage_slope = f_d_l_cost.buy_slippage_slope(10);
                let f_d_sell_slippage = f_d_l_cost.get_sell_slippage();
                let f_d_sell_slippage_ema = f_d_l_cost.sell_slippage_ema_of_ema();
                let f_d_sell_slippage_slope = f_d_l_cost.sell_slippage_slope(10);
                f_d_priceimpact10.on_depth_level(&asks, &bids);
                f_d_priceimpact20.on_depth_level(&asks, &bids);
                f_d_priceimpact40.on_depth_level(&asks, &bids);
                f_d_depthpriceskewandkurt.on_depth_level(&asks, &bids);
                f_d_avgdepthq.on_depth_level(&asks, &bids);
                f_dnt_bvdivtn.on_depth_level(&bids);
                f_dnt_avdivtn.on_depth_level(&asks);
                f_d_wptomid.on_depth_level(&asks, &bids);
                f_d_askwithdraws.on_depth_level(&asks);
                f_d_bidwithdraws.on_depth_level(&bids);
                f_d_avgdistancediff.on_depth_level(&asks, &bids);
                // println!(
                //     "ts: {ts} - Perp Buy Slippage: {:?} BS_EMA: {:?} BS_SLOPE: {:?}",
                //     f_d_buy_slippage, f_d_buy_slippage_ema, f_d_buy_slippage_slope
                // );
                // println!(
                //     "ts: {ts} - Perp Sell Slippage: {:?} SS_EMA: {:?} SS_SLOPE: {:?}",
                //     f_d_sell_slippage, f_d_sell_slippage_ema, f_d_sell_slippage_slope
                // );

                // Collect features here
                if !top_ask.is_none() && !top_bid.is_none() {
                    let top_ask = lob.best_ask.unwrap();
                    let top_bid = lob.best_bid.unwrap();
                    let ap = top_ask.price;
                    let bp = top_bid.price;
                    let aq = top_ask.qty;
                    let bq = top_bid.qty;
                    let w_mid = (bp * aq + ap * bq) / (bq + aq);
                    mid_prices.push(w_mid);

                    let mut feature_row: Vec<f64> = Vec::new();
                    feature_row.extend(f_d_imb);
                    feature_row.extend(f_d_nimb);
                    feature_row.extend(f_d_buy_slippage);
                    feature_row.extend(f_d_buy_slippage_ema);
                    feature_row.extend(f_d_buy_slippage_slope);
                    feature_row.extend(f_d_sell_slippage);
                    feature_row.extend(f_d_sell_slippage_ema);
                    feature_row.extend(f_d_sell_slippage_slope);
                    feature_row.push(f_trade_imbalance.get_imbalance());
                    feature_row.push(f_trade_imbalance.ema_of_ema());
                    feature_row.push(f_trade_imbalance.slope(10));
                    feature_row.push(f_k_imbalance.get_imbalance());
                    feature_row.push(f_k_imbalance.ema_of_ema());
                    feature_row.push(f_k_imbalance.slope(10));
                    feature_row.push(f_bt_imbalance.get_imbalance());
                    feature_row.push(f_bt_imbalance.ema_of_ema());
                    feature_row.push(f_bt_imbalance.slope(10));
                    feature_row.push(f_bt_spread.get_spread());
                    feature_row.push(f_bt_spread.ema_of_ema());
                    feature_row.push(f_bt_spread.slope(10));
                    feature_row.push(s_trade_imbalance.get_imbalance());
                    feature_row.push(s_trade_imbalance.ema_of_ema());
                    feature_row.push(s_trade_imbalance.slope(10));
                    feature_row.push(s_k_imbalance.get_imbalance());
                    feature_row.push(s_k_imbalance.ema_of_ema());
                    feature_row.push(s_k_imbalance.slope(10));
                    feature_row.push(s_bt_imbalance.get_imbalance());
                    feature_row.push(s_bt_imbalance.ema_of_ema());
                    feature_row.push(s_bt_imbalance.slope(10));
                    feature_row.push(w_mid);
                    feature_row.push(last_spot_w_mid);
                    feature_row.push(f_t_vpin.get_vpin());
                    feature_row.push(s_t_vpin.get_vpin());
                    feature_row.push(f_infratio.get_inf_ratio());
                    feature_row.push(f_infratio.ema_of_ema());
                    feature_row.push(f_infratio.slope(10));
                    feature_row.push(s_infratio.get_inf_ratio());
                    feature_row.push(s_infratio.ema_of_ema());
                    feature_row.push(s_infratio.slope(10));
                    feature_row.push(f_bt_askbidpricerange.get_ask_price_range());
                    feature_row.push(f_bt_askbidpricerange.ask_ema_of_ema());
                    feature_row.push(f_bt_askbidpricerange.ask_slope(10));
                    feature_row.push(f_bt_askbidpricerange.get_bid_price_range());
                    feature_row.push(f_bt_askbidpricerange.bid_ema_of_ema());
                    feature_row.push(f_bt_askbidpricerange.bid_slope(10));
                    feature_row.push(f_bt_askbidage.get_ask_age());
                    feature_row.push(f_bt_askbidage.ask_ema_of_ema());
                    feature_row.push(f_bt_askbidage.ask_slope(10));
                    feature_row.push(f_bt_askbidage.get_bid_age());
                    feature_row.push(f_bt_askbidage.bid_ema_of_ema());
                    feature_row.push(f_bt_askbidage.bid_slope(10));
                    feature_row.push(s_bt_askbidpricerange.get_ask_price_range());
                    feature_row.push(s_bt_askbidpricerange.ask_ema_of_ema());
                    feature_row.push(s_bt_askbidpricerange.ask_slope(10));
                    feature_row.push(s_bt_askbidpricerange.get_bid_price_range());
                    feature_row.push(s_bt_askbidpricerange.bid_ema_of_ema());
                    feature_row.push(s_bt_askbidpricerange.bid_slope(10));
                    feature_row.push(s_bt_askbidage.get_ask_age());
                    feature_row.push(s_bt_askbidage.ask_ema_of_ema());
                    feature_row.push(s_bt_askbidage.ask_slope(10));
                    feature_row.push(s_bt_askbidage.get_bid_age());
                    feature_row.push(s_bt_askbidage.bid_ema_of_ema());
                    feature_row.push(s_bt_askbidage.bid_slope(10));
                    feature_row.push(f_bt_cofi.get_ofi());
                    feature_row.push(f_bt_cofi.ema_of_ema());
                    feature_row.push(f_bt_cofi.slope(10));
                    feature_row.push(s_bt_cofi.get_ofi());
                    feature_row.push(s_bt_cofi.ema_of_ema());
                    feature_row.push(s_bt_cofi.slope(10));
                    feature_row.push(f_bt_askbidpricerank.get_ask_rank());
                    feature_row.push(f_bt_askbidpricerank.get_bid_rank());
                    feature_row.push(f_bt_askbidpricerank.ask_ema_of_ema());
                    feature_row.push(f_bt_askbidpricerank.bid_ema_of_ema());
                    feature_row.push(f_bt_askbidpricerank.ask_slope(10));
                    feature_row.push(f_bt_askbidpricerank.bid_slope(10));
                    feature_row.push(s_bt_askbidpricerank.get_ask_rank());
                    feature_row.push(s_bt_askbidpricerank.get_bid_rank());
                    feature_row.push(s_bt_askbidpricerank.ask_ema_of_ema());
                    feature_row.push(s_bt_askbidpricerank.bid_ema_of_ema());
                    feature_row.push(s_bt_askbidpricerank.ask_slope(10));
                    feature_row.push(s_bt_askbidpricerank.bid_slope(10));
                    feature_row.push(f_d_priceimpact10.get_price_impact());
                    feature_row.push(f_d_priceimpact10.ema_of_ema());
                    feature_row.push(f_d_priceimpact10.slope(10));
                    feature_row.push(f_d_depthpriceskewandkurt.get_skew());
                    feature_row.push(f_d_depthpriceskewandkurt.get_kurt());
                    feature_row.push(f_d_depthpriceskewandkurt.skew_ema_of_ema());
                    feature_row.push(f_d_depthpriceskewandkurt.skew_slope(10));
                    feature_row.push(f_d_depthpriceskewandkurt.kurt_ema_of_ema());
                    feature_row.push(f_d_depthpriceskewandkurt.kurt_slope(10));
                    feature_row.push(f_bt_rollingreturn100.get_rolling_return());
                    feature_row.push(f_bt_rollingreturn100.ema_of_ema());
                    feature_row.push(f_bt_rollingreturn100.slope(10));
                    feature_row.push(s_bt_rollingreturn100.get_rolling_return());
                    feature_row.push(s_bt_rollingreturn100.ema_of_ema());
                    feature_row.push(s_bt_rollingreturn100.slope(10));
                    feature_row.push(f_bt_rollingreturn200.get_rolling_return());
                    feature_row.push(f_bt_rollingreturn200.ema_of_ema());
                    feature_row.push(f_bt_rollingreturn200.slope(10));
                    feature_row.push(s_bt_rollingreturn200.get_rolling_return());
                    feature_row.push(s_bt_rollingreturn200.ema_of_ema());
                    feature_row.push(s_bt_rollingreturn200.slope(10));
                    feature_row.push(f_t_buyinc.get_increasing());
                    feature_row.push(f_t_buyinc.ema_of_ema());
                    feature_row.push(f_t_buyinc.slope(10));
                    feature_row.push(f_t_sellinc.get_increasing());
                    feature_row.push(f_t_sellinc.ema_of_ema());
                    feature_row.push(f_t_sellinc.slope(10));
                    feature_row.push(s_t_buyinc.get_increasing());
                    feature_row.push(s_t_buyinc.ema_of_ema());
                    feature_row.push(s_t_buyinc.slope(10));
                    feature_row.push(s_t_sellinc.get_increasing());
                    feature_row.push(s_t_sellinc.ema_of_ema());
                    feature_row.push(s_t_sellinc.slope(10));
                    feature_row.push(f_t_arriverate100.get_rate());
                    feature_row.push(f_t_arriverate100.ema_of_ema());
                    feature_row.push(f_t_arriverate100.slope(10));
                    feature_row.push(s_t_arriverate100.get_rate());
                    feature_row.push(s_t_arriverate100.ema_of_ema());
                    feature_row.push(s_t_arriverate100.slope(10));
                    feature_row.push(f_t_arriverate300.get_rate());
                    feature_row.push(f_t_arriverate300.ema_of_ema());
                    feature_row.push(f_t_arriverate300.slope(10));
                    feature_row.push(s_t_arriverate300.get_rate());
                    feature_row.push(s_t_arriverate300.ema_of_ema());
                    feature_row.push(s_t_arriverate300.slope(10));
                    feature_row.push(f_bt_priceidxmax.get_idxmax());
                    feature_row.push(f_bt_priceidxmax.ema_of_ema());
                    feature_row.push(f_bt_priceidxmax.slope(10));
                    feature_row.push(s_bt_priceidxmax.get_idxmax());
                    feature_row.push(s_bt_priceidxmax.ema_of_ema());
                    feature_row.push(s_bt_priceidxmax.slope(10));
                    feature_row.push(f_bt_centerderitwo.get_deri());
                    feature_row.push(f_bt_centerderitwo.ema_of_ema());
                    feature_row.push(f_bt_centerderitwo.slope(10));
                    feature_row.push(s_bt_centerderitwo.get_deri());
                    feature_row.push(s_bt_centerderitwo.ema_of_ema());
                    feature_row.push(s_bt_centerderitwo.slope(10));
                    feature_row.push(f_d_avgdepthq.get_avg());
                    feature_row.push(f_d_avgdepthq.ema_of_ema());
                    feature_row.push(f_d_avgdepthq.slope(10));
                    feature_row.push(f_bt_quasi.get_quasi());
                    feature_row.push(f_bt_quasi.ema_of_ema());
                    feature_row.push(f_bt_quasi.slope(10));
                    feature_row.push(s_bt_quasi.get_quasi());
                    feature_row.push(s_bt_quasi.ema_of_ema());
                    feature_row.push(s_bt_quasi.slope(10));
                    feature_row.push(f_bt_avgspread.get_avg());
                    feature_row.push(f_bt_avgspread.ema_of_ema());
                    feature_row.push(f_bt_avgspread.slope(10));
                    feature_row.push(s_bt_avgspread.get_avg());
                    feature_row.push(s_bt_avgspread.ema_of_ema());
                    feature_row.push(s_bt_avgspread.slope(10));
                    feature_row.push(f_t_lastrange.get_range());
                    feature_row.push(f_t_lastrange.ema_of_ema());
                    feature_row.push(f_t_lastrange.slope(10));
                    feature_row.push(f_t_absvolkurt.get_kurt());
                    feature_row.push(f_t_absvolkurt.ema_of_ema());
                    feature_row.push(f_t_absvolkurt.slope(10));
                    feature_row.push(f_t_absvolskew.get_skew());
                    feature_row.push(f_t_absvolskew.ema_of_ema());
                    feature_row.push(f_t_absvolskew.slope(10));
                    feature_row.push(f_t_volumekurt.get_kurt());
                    feature_row.push(f_t_volumekurt.ema_of_ema());
                    feature_row.push(f_t_volumekurt.slope(10));
                    feature_row.push(f_t_volumeskew.get_skew());
                    feature_row.push(f_t_volumeskew.ema_of_ema());
                    feature_row.push(f_t_volumeskew.slope(10));
                    feature_row.push(f_t_pricekurt.get_kurt());
                    feature_row.push(f_t_pricekurt.ema_of_ema());
                    feature_row.push(f_t_pricekurt.slope(10));
                    feature_row.push(f_t_priceskew.get_skew());
                    feature_row.push(f_t_priceskew.ema_of_ema());
                    feature_row.push(f_t_priceskew.slope(10));
                    feature_row.push(s_t_lastrange.get_range());
                    feature_row.push(s_t_lastrange.ema_of_ema());
                    feature_row.push(s_t_lastrange.slope(10));
                    feature_row.push(s_t_absvolkurt.get_kurt());
                    feature_row.push(s_t_absvolkurt.ema_of_ema());
                    feature_row.push(s_t_absvolkurt.slope(10));
                    feature_row.push(s_t_absvolskew.get_skew());
                    feature_row.push(s_t_absvolskew.ema_of_ema());
                    feature_row.push(s_t_absvolskew.slope(10));
                    feature_row.push(s_t_volumekurt.get_kurt());
                    feature_row.push(s_t_volumekurt.ema_of_ema());
                    feature_row.push(s_t_volumekurt.slope(10));
                    feature_row.push(s_t_volumeskew.get_skew());
                    feature_row.push(s_t_volumeskew.ema_of_ema());
                    feature_row.push(s_t_volumeskew.slope(10));
                    feature_row.push(s_t_pricekurt.get_kurt());
                    feature_row.push(s_t_pricekurt.ema_of_ema());
                    feature_row.push(s_t_pricekurt.slope(10));
                    feature_row.push(s_t_priceskew.get_skew());
                    feature_row.push(s_t_priceskew.ema_of_ema());
                    feature_row.push(s_t_priceskew.slope(10));
                    feature_row.push(f_dnt_bvdivtn.get_ratio());
                    feature_row.push(f_dnt_bvdivtn.ema_of_ema());
                    feature_row.push(f_dnt_bvdivtn.slope(10));
                    feature_row.push(f_dnt_avdivtn.get_ratio());
                    feature_row.push(f_dnt_avdivtn.ema_of_ema());
                    feature_row.push(f_dnt_avdivtn.slope(10));
                    feature_row.push(f_d_wptomid.get_wmid());
                    feature_row.push(f_d_wptomid.ema_of_ema());
                    feature_row.push(f_d_wptomid.slope(10));
                    feature_row.push(f_d_askwithdraws.get_withdraws());
                    feature_row.push(f_d_askwithdraws.ema_of_ema());
                    feature_row.push(f_d_askwithdraws.slope(10));
                    feature_row.push(f_d_bidwithdraws.get_withdraws());
                    feature_row.push(f_d_bidwithdraws.ema_of_ema());
                    feature_row.push(f_d_bidwithdraws.slope(10));
                    feature_row.push(f_d_avgdistancediff.get_diff());
                    feature_row.push(f_d_avgdistancediff.ema_of_ema());
                    feature_row.push(f_d_avgdistancediff.slope(10));

                    features.push(feature_row);
                }
            }
            Event::Trade(trade) => {
                // trade_buf.push_back(&trade.data);
                // if trade_buf.len() > 16384 {
                //     trade_buf.pop_front();
                // }
                f_kline_manager.on_trade(&trade.data);
                f_trade_imbalance.on_trade(&trade.data);
                if f_kline_manager.check_new_kline() {
                    if let Some(k) = f_kline_manager.get_newest_kline() {
                        f_k_imbalance.on_kline(k);
                        // println!(
                        //     "ts: {ts} - Perp Kline Imbalance: {:?} TI_EMA: {:?} TI_SLOPE: {:?}",
                        //     kti, kti_ema, kti_slope
                        // );
                    }
                }
                f_t_vpin.on_trade(&trade.data);
                f_infratio.on_trade(&trade.data);
                f_t_buyinc.on_trade(&trade.data);
                f_t_sellinc.on_trade(&trade.data);
                f_t_arriverate100.on_trade(&trade.data);
                f_t_arriverate300.on_trade(&trade.data);
                f_t_lastrange.on_trade(&trade.data);
                f_t_absvolkurt.on_trade(&trade.data);
                f_t_absvolskew.on_trade(&trade.data);
                f_t_volumekurt.on_trade(&trade.data);
                f_t_volumeskew.on_trade(&trade.data);
                f_t_pricekurt.on_trade(&trade.data);
                f_t_priceskew.on_trade(&trade.data);
                if trade.data.is_buyer_maker() {
                    f_dnt_bvdivtn.on_trade(trade.data.quantity());
                } else {
                    f_dnt_avdivtn.on_trade(trade.data.quantity());
                }
            }
            Event::SpotTrade(st) => {
                s_kline_manager.on_trade(&st.data);
                s_trade_imbalance.on_trade(&st.data);
                if s_kline_manager.check_new_kline() {
                    if let Some(k) = s_kline_manager.get_newest_kline() {
                        s_k_imbalance.on_kline(k);
                        // println!(
                        //     "ts: {ts} - Spot Kline Imbalance: {:?} TI_EMA: {:?} TI_SLOPE: {:?}",
                        //     kti, kti_ema, kti_slope
                        // );
                    }
                }
                s_t_vpin.on_trade(&st.data);
                s_infratio.on_trade(&st.data);
                s_t_buyinc.on_trade(&st.data);
                s_t_sellinc.on_trade(&st.data);
                s_t_arriverate100.on_trade(&st.data);
                s_t_arriverate300.on_trade(&st.data);
                s_t_lastrange.on_trade(&st.data);
                s_t_absvolkurt.on_trade(&st.data);
                s_t_absvolskew.on_trade(&st.data);
                s_t_volumekurt.on_trade(&st.data);
                s_t_volumeskew.on_trade(&st.data);
                s_t_pricekurt.on_trade(&st.data);
                s_t_priceskew.on_trade(&st.data);
            }
            Event::BookTicker(book_ticker) => {
                let ap = book_ticker.data.best_ask;
                let bp = book_ticker.data.best_bid;
                let aq = book_ticker.data.best_ask_qty;
                let bq = book_ticker.data.best_bid_qty;
                let _mid_price = (ap + bp) / 2.0;
                let _w_mid_price = (bp * aq + ap * bq) / (bq + aq);
                f_bt_imbalance.on_book_ticker(book_ticker.data.clone());
                f_bt_spread.on_book_ticker(book_ticker.data);
                f_bt_askbidpricerange.on_book_ticker(ap, bp);
                f_bt_askbidage.on_book_ticker(ap, bp);
                f_bt_cofi.on_book_ticker(ap, aq, bp, bq);
                f_bt_askbidpricerank.on_book_ticker(ap, bp);
                f_bt_rollingreturn100.on_book_ticker(ap, bp);
                f_bt_rollingreturn200.on_book_ticker(ap, bp);
                f_bt_priceidxmax.on_book_ticker(ap);
                f_bt_centerderitwo.on_book_ticker(ap);
                f_bt_quasi.on_book_ticker(ap);
                f_bt_avgspread.on_book_ticker(ap, bp);
            }
            Event::SpotBookTicker(book_ticker) => {
                let ap = book_ticker.data.best_ask;
                let bp = book_ticker.data.best_bid;
                let aq = book_ticker.data.best_ask_qty;
                let bq = book_ticker.data.best_bid_qty;
                let _mid_price = (ap + bp) / 2.0;
                let w_mid_price = (bp * aq + ap * bq) / (bq + aq);
                last_spot_w_mid = w_mid_price;
                // println!("ts: {ts} - s_w_mid_price: {w_mid_price}");
                s_bt_imbalance.on_book_ticker(book_ticker.data);
                s_bt_askbidpricerange.on_book_ticker(ap, bp);
                s_bt_askbidage.on_book_ticker(ap, bp);
                s_bt_cofi.on_book_ticker(ap, aq, bp, bq);
                s_bt_askbidpricerank.on_book_ticker(ap, bp);
                s_bt_rollingreturn100.on_book_ticker(ap, bp);
                s_bt_rollingreturn200.on_book_ticker(ap, bp);
                s_bt_priceidxmax.on_book_ticker(ap);
                s_bt_centerderitwo.on_book_ticker(ap);
                s_bt_quasi.on_book_ticker(ap);
                s_bt_avgspread.on_book_ticker(ap, bp);
            }
            Event::Others(_) => {}
        }

        // println!("time cost: {:?}", now.elapsed());
    }

    if features.len() < 2 {
        return Ok(());
    }

    let horizons = vec![10, 20, 40, 80, 160, 200];
    let n_features = features[0].len() as usize;
    let n_row = features.len();
    println!("features_shape: ({n_row}, {n_features})");

    let mut xs: Vec<f64> = Vec::with_capacity(features.len() * n_features);
    for feature_row in &features {
        xs.extend_from_slice(feature_row);
    }

    for &h in &horizons {
        if mid_prices.len() <= h {
            println!("Skipping horizon {} due to insufficient data", h);
            continue;
        }

        let num_samples_h = mid_prices.len() - h;
        let xs_h = xs[0..num_samples_h * n_features].to_vec();

        let mut labels_h: Vec<f64> = Vec::with_capacity(num_samples_h);
        for i in 0..num_samples_h {
            let change = (mid_prices[i + h] - mid_prices[i]) / mid_prices[i] * 10000.0;
            labels_h.push(change);
        }

        let split_idx = (num_samples_h as f64 * 0.8) as usize;
        let train_n = split_idx;
        let test_n = num_samples_h - split_idx;

        let train_xs = xs_h[0..train_n * n_features].to_vec();
        let train_ys = labels_h[0..train_n].to_vec();
        let test_xs = xs_h[train_n * n_features..].to_vec();
        let test_ys = labels_h[train_n..].to_vec();

        // LightGBM
        let train_ys_f32: Vec<f32> = train_ys.iter().map(|&y| y as f32).collect();
        let train_dataset =
            Dataset::from_slice(&train_xs, &train_ys_f32, n_features as i32, true).unwrap();

        let params = json! {
            {
                "force_col_wise": true,
                "num_iterations": 100,
                "lambda_l1": 0.1,
                "lambda_l2": 0.1,
                "linear_lambda": 1.0,
                "learning_rate": 0.15,
                "objective": "regression",
                "metric": "l2"
            }
        };

        // Train a model
        let booster = Booster::train(train_dataset, &params).unwrap();

        // Train predictions
        let y_pred_train_lgb = booster.predict(&train_xs, n_features as i32, true).unwrap();
        // Test predictions
        let y_pred_test_lgb = booster.predict(&test_xs, n_features as i32, true).unwrap();

        // For train
        let mean_train = train_ys.iter().sum::<f64>() / train_ys.len() as f64;
        let var_train = train_ys
            .iter()
            .map(|&y| (y - mean_train).powf(2.0))
            .sum::<f64>()
            / train_ys.len() as f64;
        let var_model_train_lgb = zip(&train_ys, &y_pred_train_lgb)
            .map(|(&y, &y_pred)| (y - y_pred).powf(2.0))
            .sum::<f64>()
            / train_ys.len() as f64;
        let r2_train_lgb = 1.0f64 - var_model_train_lgb / var_train;

        // For test
        let mean_test = test_ys.iter().sum::<f64>() / test_ys.len() as f64;
        let var_test = test_ys
            .iter()
            .map(|&y| (y - mean_test).powf(2.0))
            .sum::<f64>()
            / test_ys.len() as f64;
        let var_model_test_lgb = zip(&test_ys, &y_pred_test_lgb)
            .map(|(&y, &y_pred)| (y - y_pred).powf(2.0))
            .sum::<f64>()
            / test_ys.len() as f64;
        let r2_test_lgb = 1.0f64 - var_model_test_lgb / var_test;
        println!(
            "Horizon {}: LightGBM train mse = {:.3}",
            h, var_model_train_lgb
        );
        println!("Horizon {}: LightGBM train r^2 = {:.3}", h, r2_train_lgb);
        println!(
            "Horizon {}: LightGBM test mse = {:.3}",
            h, var_model_test_lgb
        );
        println!("Horizon {}: LightGBM test r^2 = {:.3}", h, r2_test_lgb);

        // Ridge Regression with standardization
        let x_train = Array2::from_shape_vec((train_n, n_features), train_xs.clone()).unwrap();
        let x_test = Array2::from_shape_vec((test_n, n_features), test_xs.clone()).unwrap();
        let y_train = Array1::from_vec(train_ys.clone());

        // Calculate and print ICs
        let ics = calculate_ic(&x_train, &y_train);
        let feature_names = get_feature_names();

        println!(
            "Horizon {}: Mean IC = {:.4}",
            h,
            ics.iter().sum::<f64>() / ics.len() as f64
        );

        println!("Feature IC Report for Horizon {}:", h);
        println!("{:<50} | {:<10}", "Feature Name", "IC");
        println!("{:-<50}-|-{:-<10}", "", "");
        for (name, ic) in feature_names.iter().zip(ics.iter()) {
            println!("{:<50} | {:.4}", name, ic);
        }
        println!();

        let mean_train_x = x_train.mean_axis(Axis(0)).unwrap();
        let std_train_x = x_train
            .std_axis(Axis(0), 0.0)
            .mapv(|s| if s > 0.0 { s } else { 1.0 });
        let x_train_std = (&x_train - &mean_train_x) / &std_train_x;
        let x_test_std = (&x_test - &mean_train_x) / &std_train_x;

        let alpha = 10.0;
        let beta = ridge_regression(&x_train_std, &y_train, alpha);

        // Train predictions
        let y_pred_train_ridge_arr = x_train_std.dot(&beta);
        let y_pred_train_ridge = y_pred_train_ridge_arr.to_vec();
        // Test predictions
        let y_pred_test_ridge_arr = x_test_std.dot(&beta);
        let y_pred_test_ridge = y_pred_test_ridge_arr.to_vec();

        // For train
        let var_model_train_ridge = zip(&train_ys, &y_pred_train_ridge)
            .map(|(&y, &y_pred)| (y - y_pred).powf(2.0))
            .sum::<f64>()
            / train_ys.len() as f64;
        let r2_train_ridge = 1.0f64 - var_model_train_ridge / var_train;

        // For test
        let var_model_test_ridge = zip(&test_ys, &y_pred_test_ridge)
            .map(|(&y, &y_pred)| (y - y_pred).powf(2.0))
            .sum::<f64>()
            / test_ys.len() as f64;
        let r2_test_ridge = 1.0f64 - var_model_test_ridge / var_test;
        println!(
            "Horizon {}: Ridge train mse = {:.3}",
            h, var_model_train_ridge
        );
        println!("Horizon {}: Ridge train r^2 = {:.3}", h, r2_train_ridge);
        println!(
            "Horizon {}: Ridge test mse = {:.3}",
            h, var_model_test_ridge
        );
        println!("Horizon {}: Ridge test r^2 = {:.3}", h, r2_test_ridge);

        // PCA for Ridge
        // Compute SVD on x_train_std
        println!("x_train_std shape: {:?}", x_train_std.shape());
        let (_u, s, vt) = x_train_std.svd(false, true)?;
        let vt = match vt {
            Some(vt_matrix) => vt_matrix,
            None => {
                panic!("Failed to compute VT matrix.");
            }
        };
        // Variances = s^2 / (train_n - 1)
        let variances = s.mapv(|v| v.powi(2) / (train_n as f64 - 1.0));

        let total_var = variances.sum();

        let mut cum_var = 0.0;
        let mut k = 0;
        for &var in variances.iter() {
            cum_var += var;
            k += 1;
            if cum_var / total_var >= 0.95 {
                break;
            }
        }
        println!("Horizon {}: PCA components selected: {}", h, k);

        // PC matrix = V[:, :k] (vt.t() is V, slice first k columns)
        let pc_matrix = vt.t().slice(s![.., ..k]).to_owned();

        let x_train_pca = x_train_std.dot(&pc_matrix);
        let x_test_pca = x_test_std.dot(&pc_matrix);

        let beta_pca = ridge_regression(&x_train_pca, &y_train, alpha);

        // Train predictions
        let y_pred_train_pca_arr = x_train_pca.dot(&beta_pca);
        let y_pred_train_pca = y_pred_train_pca_arr.to_vec();
        // Test predictions
        let y_pred_test_pca_arr = x_test_pca.dot(&beta_pca);
        let y_pred_test_pca = y_pred_test_pca_arr.to_vec();

        // For train
        let var_model_train_pca = zip(&train_ys, &y_pred_train_pca)
            .map(|(&y, &y_pred)| (y - y_pred).powf(2.0))
            .sum::<f64>()
            / train_ys.len() as f64;
        let r2_train_pca = 1.0f64 - var_model_train_pca / var_train;

        // For test
        let var_model_test_pca = zip(&test_ys, &y_pred_test_pca)
            .map(|(&y, &y_pred)| (y - y_pred).powf(2.0))
            .sum::<f64>()
            / test_ys.len() as f64;
        let r2_test_pca = 1.0f64 - var_model_test_pca / var_test;
        println!(
            "Horizon {}: PCA Ridge train mse = {:.3}",
            h, var_model_train_pca
        );
        println!("Horizon {}: PCA Ridge train r^2 = {:.3}", h, r2_train_pca);
        println!(
            "Horizon {}: PCA Ridge test mse = {:.3}",
            h, var_model_test_pca
        );
        println!("Horizon {}: PCA Ridge test r^2 = {:.3}", h, r2_test_pca);
    }

    Ok(())
}

fn ridge_regression(x: &Array2<f64>, y: &Array1<f64>, alpha: f64) -> Array1<f64> {
    let n = x.shape()[1];
    let mut xtx = x.t().dot(x);
    for i in 0..n {
        xtx[[i, i]] += alpha;
    }
    let xty = x.t().dot(y);
    let res = xtx.solve_into(xty).unwrap();
    res
}

fn calculate_ic(features: &Array2<f64>, targets: &Array1<f64>) -> Vec<f64> {
    let n_features = features.shape()[1];
    let mut ics = Vec::with_capacity(n_features);

    let y_mean = targets.mean().unwrap();
    let y_std = targets.std(0.0);

    if y_std == 0.0 {
        return vec![0.0; n_features];
    }

    for i in 0..n_features {
        let feature_col = features.column(i);
        let x_mean = feature_col.mean().unwrap();
        let x_std = feature_col.std(0.0);

        if x_std == 0.0 {
            ics.push(0.0);
        } else {
            let covariance =
                (&feature_col - x_mean).dot(&(targets - y_mean)) / features.shape()[0] as f64;
            let ic = covariance / (x_std * y_std);
            ics.push(ic);
        }
    }
    ics
}

fn get_feature_names() -> Vec<String> {
    let mut names = Vec::new();
    let depths = vec![5, 10, 20, 40, 80, 160];
    let notionals = vec![10000.0, 20000.0, 40000.0, 80000.0, 100000.0, 160000.0];

    // f_d_imb
    for d in &depths {
        names.push(format!("depth_imb_{}", d));
    }
    // f_d_nimb
    for d in &depths {
        names.push(format!("notional_depth_imb_{}", d));
    }

    // f_d_buy_slippage + ema + slope
    for n in &notionals {
        names.push(format!("buy_slippage_{}", n));
    }
    for n in &notionals {
        names.push(format!("buy_slippage_ema_{}", n));
    }
    for n in &notionals {
        names.push(format!("buy_slippage_slope_{}", n));
    }

    // f_d_sell_slippage + ema + slope
    for n in &notionals {
        names.push(format!("sell_slippage_{}", n));
    }
    for n in &notionals {
        names.push(format!("sell_slippage_ema_{}", n));
    }
    for n in &notionals {
        names.push(format!("sell_slippage_slope_{}", n));
    }

    // f_trade_imbalance
    names.push("trade_imb".to_string());
    names.push("trade_imb_ema".to_string());
    names.push("trade_imb_slope".to_string());

    // f_k_imbalance
    names.push("kline_imb".to_string());
    names.push("kline_imb_ema".to_string());
    names.push("kline_imb_slope".to_string());

    // f_bt_imbalance
    names.push("bt_imb".to_string());
    names.push("bt_imb_ema".to_string());
    names.push("bt_imb_slope".to_string());

    // f_bt_spread
    names.push("bt_spread".to_string());
    names.push("bt_spread_ema".to_string());
    names.push("bt_spread_slope".to_string());

    // s_trade_imbalance
    names.push("spot_trade_imb".to_string());
    names.push("spot_trade_imb_ema".to_string());
    names.push("spot_trade_imb_slope".to_string());

    // s_k_imbalance
    names.push("spot_kline_imb".to_string());
    names.push("spot_kline_imb_ema".to_string());
    names.push("spot_kline_imb_slope".to_string());

    // s_bt_imbalance
    names.push("spot_bt_imb".to_string());
    names.push("spot_bt_imb_ema".to_string());
    names.push("spot_bt_imb_slope".to_string());

    // w_mid, last_spot_w_mid
    names.push("w_mid".to_string());
    names.push("last_spot_w_mid".to_string());

    // vpin
    names.push("trade_vpin".to_string());
    names.push("spot_trade_vpin".to_string());

    // infratio
    names.push("inf_ratio".to_string());
    names.push("inf_ratio_ema".to_string());
    names.push("inf_ratio_slope".to_string());
    names.push("spot_inf_ratio".to_string());
    names.push("spot_inf_ratio_ema".to_string());
    names.push("spot_inf_ratio_slope".to_string());

    // f_bt_askbidpricerange
    names.push("ask_price_range".to_string());
    names.push("ask_price_range_ema".to_string());
    names.push("ask_price_range_slope".to_string());
    names.push("bid_price_range".to_string());
    names.push("bid_price_range_ema".to_string());
    names.push("bid_price_range_slope".to_string());

    // f_bt_askbidage
    names.push("ask_age".to_string());
    names.push("ask_age_ema".to_string());
    names.push("ask_age_slope".to_string());
    names.push("bid_age".to_string());
    names.push("bid_age_ema".to_string());
    names.push("bid_age_slope".to_string());

    // s_bt_askbidpricerange
    names.push("spot_ask_price_range".to_string());
    names.push("spot_ask_price_range_ema".to_string());
    names.push("spot_ask_price_range_slope".to_string());
    names.push("spot_bid_price_range".to_string());
    names.push("spot_bid_price_range_ema".to_string());
    names.push("spot_bid_price_range_slope".to_string());

    // s_bt_askbidage
    names.push("spot_ask_age".to_string());
    names.push("spot_ask_age_ema".to_string());
    names.push("spot_ask_age_slope".to_string());
    names.push("spot_bid_age".to_string());
    names.push("spot_bid_age_ema".to_string());
    names.push("spot_bid_age_slope".to_string());

    // f_bt_cofi
    names.push("ofi".to_string());
    names.push("ofi_ema".to_string());
    names.push("ofi_slope".to_string());

    // s_bt_cofi
    names.push("spot_ofi".to_string());
    names.push("spot_ofi_ema".to_string());
    names.push("spot_ofi_slope".to_string());

    // f_bt_askbidpricerank
    names.push("ask_price_rank".to_string());
    names.push("bid_price_rank".to_string());
    names.push("ask_price_rank_ema".to_string());
    names.push("bid_price_rank_ema".to_string());
    names.push("ask_price_rank_slope".to_string());
    names.push("bid_price_rank_slope".to_string());

    // s_bt_askbidpricerank
    names.push("spot_ask_price_rank".to_string());
    names.push("spot_bid_price_rank".to_string());
    names.push("spot_ask_price_rank_ema".to_string());
    names.push("spot_bid_price_rank_ema".to_string());
    names.push("spot_ask_price_rank_slope".to_string());
    names.push("spot_bid_price_rank_slope".to_string());

    // f_d_priceimpact10
    names.push("price_impact_10".to_string());
    names.push("price_impact_10_ema".to_string());
    names.push("price_impact_10_slope".to_string());

    // f_d_depthpriceskewandkurt
    names.push("depth_skew".to_string());
    names.push("depth_kurt".to_string());
    names.push("depth_skew_ema".to_string());
    names.push("depth_skew_slope".to_string());
    names.push("depth_kurt_ema".to_string());
    names.push("depth_kurt_slope".to_string());

    // f_bt_rollingreturn100
    names.push("rolling_return_100".to_string());
    names.push("rolling_return_100_ema".to_string());
    names.push("rolling_return_100_slope".to_string());

    // s_bt_rollingreturn100
    names.push("spot_rolling_return_100".to_string());
    names.push("spot_rolling_return_100_ema".to_string());
    names.push("spot_rolling_return_100_slope".to_string());

    // f_bt_rollingreturn200
    names.push("rolling_return_200".to_string());
    names.push("rolling_return_200_ema".to_string());
    names.push("rolling_return_200_slope".to_string());

    // s_bt_rollingreturn200
    names.push("spot_rolling_return_200".to_string());
    names.push("spot_rolling_return_200_ema".to_string());
    names.push("spot_rolling_return_200_slope".to_string());

    // f_t_buyinc
    names.push("buy_increasing".to_string());
    names.push("buy_increasing_ema".to_string());
    names.push("buy_increasing_slope".to_string());

    // f_t_sellinc
    names.push("sell_increasing".to_string());
    names.push("sell_increasing_ema".to_string());
    names.push("sell_increasing_slope".to_string());

    // s_t_buyinc
    names.push("spot_buy_increasing".to_string());
    names.push("spot_buy_increasing_ema".to_string());
    names.push("spot_buy_increasing_slope".to_string());

    // s_t_sellinc
    names.push("spot_sell_increasing".to_string());
    names.push("spot_sell_increasing_ema".to_string());
    names.push("spot_sell_increasing_slope".to_string());

    // f_t_arriverate100
    names.push("arrive_rate_100".to_string());
    names.push("arrive_rate_100_ema".to_string());
    names.push("arrive_rate_100_slope".to_string());

    // s_t_arriverate100
    names.push("spot_arrive_rate_100".to_string());
    names.push("spot_arrive_rate_100_ema".to_string());
    names.push("spot_arrive_rate_100_slope".to_string());

    // f_t_arriverate300
    names.push("arrive_rate_300".to_string());
    names.push("arrive_rate_300_ema".to_string());
    names.push("arrive_rate_300_slope".to_string());

    // s_t_arriverate300
    names.push("spot_arrive_rate_300".to_string());
    names.push("spot_arrive_rate_300_ema".to_string());
    names.push("spot_arrive_rate_300_slope".to_string());

    // f_bt_priceidxmax
    names.push("price_idxmax".to_string());
    names.push("price_idxmax_ema".to_string());
    names.push("price_idxmax_slope".to_string());

    // s_bt_priceidxmax
    names.push("spot_price_idxmax".to_string());
    names.push("spot_price_idxmax_ema".to_string());
    names.push("spot_price_idxmax_slope".to_string());

    // f_bt_centerderitwo
    names.push("center_deri_two".to_string());
    names.push("center_deri_two_ema".to_string());
    names.push("center_deri_two_slope".to_string());

    // s_bt_centerderitwo
    names.push("spot_center_deri_two".to_string());
    names.push("spot_center_deri_two_ema".to_string());
    names.push("spot_center_deri_two_slope".to_string());

    // f_d_avgdepthq
    names.push("avg_depth_qty".to_string());
    names.push("avg_depth_qty_ema".to_string());
    names.push("avg_depth_qty_slope".to_string());

    // f_bt_quasi
    names.push("quasi".to_string());
    names.push("quasi_ema".to_string());
    names.push("quasi_slope".to_string());

    // s_bt_quasi
    names.push("spot_quasi".to_string());
    names.push("spot_quasi_ema".to_string());
    names.push("spot_quasi_slope".to_string());

    // f_bt_avgspread
    names.push("avg_spread".to_string());
    names.push("avg_spread_ema".to_string());
    names.push("avg_spread_slope".to_string());

    // s_bt_avgspread
    names.push("spot_avg_spread".to_string());
    names.push("spot_avg_spread_ema".to_string());
    names.push("spot_avg_spread_slope".to_string());

    // f_t_lastrange
    names.push("last_range".to_string());
    names.push("last_range_ema".to_string());
    names.push("last_range_slope".to_string());

    // f_t_absvolkurt
    names.push("abs_vol_kurt".to_string());
    names.push("abs_vol_kurt_ema".to_string());
    names.push("abs_vol_kurt_slope".to_string());

    // f_t_absvolskew
    names.push("abs_vol_skew".to_string());
    names.push("abs_vol_skew_ema".to_string());
    names.push("abs_vol_skew_slope".to_string());

    // f_t_volumekurt
    names.push("vol_kurt".to_string());
    names.push("vol_kurt_ema".to_string());
    names.push("vol_kurt_slope".to_string());

    // f_t_volumeskew
    names.push("vol_skew".to_string());
    names.push("vol_skew_ema".to_string());
    names.push("vol_skew_slope".to_string());

    // f_t_pricekurt
    names.push("price_kurt".to_string());
    names.push("price_kurt_ema".to_string());
    names.push("price_kurt_slope".to_string());

    // f_t_priceskew
    names.push("price_skew".to_string());
    names.push("price_skew_ema".to_string());
    names.push("price_skew_slope".to_string());

    // s_t_lastrange
    names.push("spot_last_range".to_string());
    names.push("spot_last_range_ema".to_string());
    names.push("spot_last_range_slope".to_string());

    // s_t_absvolkurt
    names.push("spot_abs_vol_kurt".to_string());
    names.push("spot_abs_vol_kurt_ema".to_string());
    names.push("spot_abs_vol_kurt_slope".to_string());

    // s_t_absvolskew
    names.push("spot_abs_vol_skew".to_string());
    names.push("spot_abs_vol_skew_ema".to_string());
    names.push("spot_abs_vol_skew_slope".to_string());

    // s_t_volumekurt
    names.push("spot_vol_kurt".to_string());
    names.push("spot_vol_kurt_ema".to_string());
    names.push("spot_vol_kurt_slope".to_string());

    // s_t_volumeskew
    names.push("spot_vol_skew".to_string());
    names.push("spot_vol_skew_ema".to_string());
    names.push("spot_vol_skew_slope".to_string());

    // s_t_pricekurt
    names.push("spot_price_kurt".to_string());
    names.push("spot_price_kurt_ema".to_string());
    names.push("spot_price_kurt_slope".to_string());

    // s_t_priceskew
    names.push("spot_price_skew".to_string());
    names.push("spot_price_skew_ema".to_string());
    names.push("spot_price_skew_slope".to_string());

    // f_dnt_bvdivtn
    names.push("bv_div_tn".to_string());
    names.push("bv_div_tn_ema".to_string());
    names.push("bv_div_tn_slope".to_string());

    // f_dnt_avdivtn
    names.push("av_div_tn".to_string());
    names.push("av_div_tn_ema".to_string());
    names.push("av_div_tn_slope".to_string());

    // f_d_wptomid
    names.push("wp_to_mid".to_string());
    names.push("wp_to_mid_ema".to_string());
    names.push("wp_to_mid_slope".to_string());

    // f_d_askwithdraws
    names.push("ask_withdraws".to_string());
    names.push("ask_withdraws_ema".to_string());
    names.push("ask_withdraws_slope".to_string());

    // f_d_bidwithdraws
    names.push("bid_withdraws".to_string());
    names.push("bid_withdraws_ema".to_string());
    names.push("bid_withdraws_slope".to_string());

    // f_d_avgdistancediff
    names.push("avg_distance_diff".to_string());
    names.push("avg_distance_diff_ema".to_string());
    names.push("avg_distance_diff_slope".to_string());

    names
}
