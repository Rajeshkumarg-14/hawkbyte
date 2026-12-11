//! Hawkbyte core: storage, rollups and pure logic. No `unsafe`, no Windows dependencies.
#![forbid(unsafe_code)]

pub mod anomaly;
pub mod budget;
pub mod db;
pub mod error;
pub mod export;
pub mod iprange;
pub mod model;
pub mod timeutil;
pub mod wire;

pub use error::{CoreError, Result};
