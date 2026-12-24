//! FlashLauncher core library: pure, testable logic plus the GPUI desktop UI.
//! Keeping the core in a library crate lets integration tests exercise the same
//! code paths as the shipped binary.

pub mod calc;
pub mod cli;
pub mod config;
pub mod hotkey;
pub mod icon_cache;
pub mod launcher;
pub mod layout;
pub mod platform;
pub mod scanner;
pub mod search;
pub mod ui;
pub mod usage;
