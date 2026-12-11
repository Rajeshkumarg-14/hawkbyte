//! Windows-only FFI for Hawkbyte. This is the only crate that may contain `unsafe`.
#![cfg(windows)]

pub mod error;
pub mod etw;
pub mod payload;
pub mod process;
pub mod registry;
pub mod single_instance;

pub use error::WinError;
