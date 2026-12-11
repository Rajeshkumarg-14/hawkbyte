//! Windows-only FFI for Hawkbyte. This is the only crate that may contain `unsafe`.
#![cfg(windows)]

pub mod dialog;
pub mod elevate;
pub mod error;
pub mod etw;
pub mod net;
pub mod payload;
pub mod pipe;
pub mod process;
pub mod registry;
pub mod signal;
pub mod single_instance;
pub mod tz;

pub use error::WinError;
