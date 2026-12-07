//! The Kounter collector: the only part of Kounter that reads `/proc`, `/sys` and NVML.
//! It samples on a timer, keeps an hour of history, and serves it all on the session bus.

pub mod config;
pub mod files;
pub mod gpu;
pub mod history;
pub mod hwmon;
pub mod parse;
pub mod sampler;
pub mod service;
