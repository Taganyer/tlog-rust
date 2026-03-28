//! Error types for tlog-rust.
//!
//! This module defines the error type used throughout the library.

use std::io;
use std::net::AddrParseError;
use std::time::SystemTimeError;
use thiserror::Error;

/// Error type for tlog-rust operations.
#[derive(Error, Debug)]
pub enum Error {
    /// IO error occurred during file operations or network communication.
    #[error("IO error: {0}")]
    Io(#[from] io::Error),

    /// Configuration parsing error.
    #[error("Configuration parse error: {0}")]
    ConfigParse(String),

    /// Network error occurred during TCP communication.
    #[error("Network error: {0}")]
    Network(String),

    /// Invalid log format error.
    #[error("Invalid log format: {0}")]
    InvalidFormat(String),

    /// Invalid log level error.
    #[error("Invalid log level: {0}")]
    InvalidLevel(String),

    /// Address parsing error.
    #[error("Invalid address: {0}")]
    AddrParse(#[from] AddrParseError),

    /// System time error.
    #[error("System time error: {0}")]
    SystemTime(#[from] SystemTimeError),

    /// Bincode serialization error.
    #[error("Bincode error: {0}")]
    Bincode(String),
}

/// Result type for tlog-rust operations.
pub type Result<T> = std::result::Result<T, Error>;
