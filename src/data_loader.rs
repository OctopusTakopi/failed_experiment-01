#![allow(dead_code)]
use chrono::{Duration, NaiveDate};
use flate2::read::GzDecoder;
use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Lines};

/// Chains multiple BufReader<GzDecoder<File>> instances to read lines across files.
pub struct MultiFileReader {
    files: VecDeque<String>, // List of file paths
    current_reader: Option<Lines<BufReader<GzDecoder<File>>>>, // Current file's line iterator
}

impl MultiFileReader {
    /// Creates a new MultiFileReader for a list of file paths.
    pub fn new(file_paths: Vec<String>) -> Self {
        Self {
            files: file_paths.into_iter().collect(),
            current_reader: None,
        }
    }

    /// Opens the next file and returns its line iterator.
    pub fn next_reader(&mut self) -> io::Result<Option<Lines<BufReader<GzDecoder<File>>>>> {
        if let Some(file_path) = self.files.pop_front() {
            let file = File::open(&file_path)?;
            let decoder = GzDecoder::new(file);
            let reader = BufReader::new(decoder);
            Ok(Some(reader.lines()))
        } else {
            Ok(None)
        }
    }
}

impl Iterator for MultiFileReader {
    type Item = io::Result<String>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            // If there's no current reader, try to open the next file
            if let Some(reader) = &mut self.current_reader {
                if let Some(line_result) = reader.next() {
                    return Some(line_result); // Got a line, return immediately.
                }
            }

            // If we're here, it's because we have no reader or the current one is exhausted.
            // Try to open the next file.
            match self.next_reader() {
                Ok(Some(new_reader)) => {
                    self.current_reader = Some(new_reader);
                    // The loop will now restart and read from the new reader.
                }
                Ok(None) => return None,       // No more files, we're done.
                Err(e) => return Some(Err(e)), // Error opening a file.
            }
        }
    }
}

/// Generates a list of file paths for a date range.
pub fn generate_file_paths(
    base_path: &str,
    prefix: &str,
    start_date: NaiveDate,
    end_date: NaiveDate,
) -> Vec<String> {
    let mut file_paths = Vec::new();
    let mut current_date = start_date;
    while current_date <= end_date {
        let file_name = format!(
            "{}/{}{}.gz",
            base_path,
            prefix,
            current_date.format("%Y%m%d")
        );
        file_paths.push(file_name);
        current_date += Duration::days(1);
    }
    file_paths
}
