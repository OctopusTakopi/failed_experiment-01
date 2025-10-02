#![allow(dead_code)]
use crate::utils::string_or_float;
use serde::Deserialize;
use std::cmp::Ordering;
use std::fmt::Display;

#[derive(Debug, Deserialize, Clone, Copy)]
pub struct Level {
    #[serde(with = "string_or_float")]
    pub price: f64,
    #[serde(with = "string_or_float")]
    pub qty: f64,
}

impl Level {
    pub fn new(price: f64, qty: f64) -> Self {
        Self { price, qty }
    }

    pub fn minimum() -> Self {
        Self {
            price: f64::MIN,
            qty: 0.0,
        }
    }

    pub fn maximum() -> Self {
        Self {
            price: f64::MAX,
            qty: 0.0,
        }
    }

    pub fn price_ticks(&self, tick_size: f64) -> u64 {
        (self.price * tick_size) as u64
    }
}

#[allow(clippy::non_canonical_partial_ord_impl)]
impl PartialOrd for Level {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        match self.price.partial_cmp(&other.price) {
            Some(Ordering::Equal) => self.qty.partial_cmp(&other.qty),
            other_order => other_order,
        }
    }
}

impl Ord for Level {
    fn cmp(&self, other: &Self) -> Ordering {
        self.partial_cmp(other).unwrap()
    }
}

impl PartialEq for Level {
    fn eq(&self, other: &Self) -> bool {
        self.price == other.price && self.qty == other.qty
    }
}

impl Eq for Level {}

impl Display for Level {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "({} : {})", self.price, self.qty)
    }
}

mod tests {
    #[allow(unused_imports)]
    use super::*;

    #[test]
    fn display_level() {
        let level = Level::new(1.1, 2.1);

        assert_eq!(format!("{}", level), "(1.1 : 2.1)")
    }
}
