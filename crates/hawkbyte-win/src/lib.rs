//! Windows-only FFI for Hawkbyte. This is the only crate that may contain `unsafe`.
#![cfg(windows)]

pub mod etw;
pub mod payload;
pub mod process;
