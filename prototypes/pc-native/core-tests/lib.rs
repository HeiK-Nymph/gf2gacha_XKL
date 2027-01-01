#![cfg(test)]
#![allow(dead_code)]
use catalog::catalog;
use records::delete_record;
use serde_json::{json, Value};
use std::fs;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
mod version {
    pub const VERSION: &str = env!("CARGO_PKG_VERSION");
}
#[path = "../src/catalog.rs"]
mod catalog;
#[path = "../src/diagnostics.rs"]
mod diagnostics;
#[path = "../src/exchange.rs"]
mod exchange;
#[path = "../src/merge.rs"]
mod merge;
#[path = "../src/public.rs"]
mod public;
#[path = "../src/record_tests.rs"]
mod record_tests;
#[path = "../src/records.rs"]
mod records;
#[path = "../src/update_state.rs"]
mod update_state;
