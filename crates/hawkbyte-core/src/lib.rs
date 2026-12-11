//! Hawkbyte core: storage, rollups and pure logic. No `unsafe`, no Windows dependencies.
#![forbid(unsafe_code)]

pub mod db;
pub mod error;
pub mod model;
pub mod timeutil;

pub use error::{CoreError, Result};
