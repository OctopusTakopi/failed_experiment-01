#![allow(dead_code)]
pub type SymbolStr = smallstr::SmallString<[u8; 16]>;

pub(crate) mod string_or_float {
    use serde::{Deserialize, Deserializer, Serializer, de};
    use std::fmt;

    /// Custom serializer for types that can either be a string or a float.
    pub fn serialize<T, S>(value: &T, serializer: S) -> Result<S::Ok, S::Error>
    where
        T: fmt::Display,
        S: Serializer,
    {
        serializer.collect_str(value)
    }

    /// Custom deserializer for types that can either be a string or a float.
    pub fn deserialize<'de, D>(deserializer: D) -> Result<f64, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum StringOrFloat {
            String(String),
            Float(f64),
        }

        let value = StringOrFloat::deserialize(deserializer)?;

        match value {
            StringOrFloat::String(s) => {
                if s == "INF" {
                    Ok(f64::INFINITY)
                } else {
                    s.parse::<f64>()
                        .map_err(|_| de::Error::custom(format!("Invalid float string: {}", s)))
                }
            }
            StringOrFloat::Float(i) => Ok(i),
        }
    }
}

pub(crate) mod utc_to_u64 {
    use chrono::{NaiveDateTime, TimeZone, Utc};
    use serde::{Deserialize, Deserializer, de};

    const FORMAT: &str = "%Y-%m-%d %H:%M:%S";

    /// Custom deserializer for converting a UTC timestamp string to a u64.
    pub fn deserialize<'de, D>(deserializer: D) -> Result<u64, D::Error>
    where
        D: Deserializer<'de>,
    {
        let s = String::deserialize(deserializer)?;

        // Try parsing the string into a NaiveDateTime.
        let dt = NaiveDateTime::parse_from_str(&s, FORMAT)
            .map_err(|e| de::Error::custom(format!("Failed to parse date: {}. Error: {}", s, e)))?;

        // Convert the naive datetime to a UTC datetime and return timestamp in milliseconds.
        let dt_utc = Utc.from_utc_datetime(&dt);
        Ok(dt_utc.timestamp_millis() as u64)
    }
}
