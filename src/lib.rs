//! tlog-rust - A high-performance, thread-safe logging library for Rust.
//!
//! This is a complete Rust rewrite of the original C++ tlog library,
//! following Rust best practices with no unsafe code and full thread safety.
//!
//! # Core Types
//!
//! - [`LogLevel`] - Log level enumeration for filtering messages
//! - [`LogRecord`] - Contains all information about a log message
//! - [`Error`] - Error type for tlog operations
//! - [`Result`] - Result type alias for tlog operations

#![deny(unsafe_code)]
#![deny(missing_docs)]

pub mod appender;
pub mod config;
pub mod config_parser;
pub mod error;
pub mod layout;
pub mod level;
pub mod logger;
pub mod manager;
pub mod record;
pub mod scheduler;
#[cfg(feature = "tcp-server")]
pub mod server;

pub use appender::{
    Appender, CallbackAppender, ConsoleAppender, ConsoleTarget, LogCallback, RollingFile,
    RollingFileAppender, RollingFileAppenderBuilder, RollingFilePool, TcpAppender,
    TcpAppenderScheduler,
};
pub use config::{AppenderConfig, Config, LoggerConfig, TcpServerConfig};
pub use config_parser::ConfigParser;
pub use error::{Error, Result};
pub use layout::{ISO8601TimeLayout, Layout, PatternLayout, SimpleLayout, TTCCLayout};
pub use level::LogLevel;
pub use logger::{Logger, find_parent_name};
pub use manager::LogManager;
pub use record::LogRecord;
pub use scheduler::{GlobalScheduler, Scheduler};
#[cfg(feature = "tcp-server")]
pub use server::{TcpServer, TcpServerManager};

/// Convenience logging macros for trace level.
#[macro_export]
macro_rules! trace {
    ($logger_name:expr, $($arg:tt)*) => {
        $crate::LogManager::trace($logger_name, format!($($arg)*));
    };
}

/// Convenience logging macro for debug level.
#[macro_export]
macro_rules! debug {
    ($logger_name:expr, $($arg:tt)*) => {
        $crate::LogManager::debug($logger_name, format!($($arg)*));
    };
}

/// Convenience logging macro for info level.
#[macro_export]
macro_rules! info {
    ($logger_name:expr, $($arg:tt)*) => {
        $crate::LogManager::info($logger_name, format!($($arg)*));
    };
}

/// Convenience logging macro for warn level.
#[macro_export]
macro_rules! warn {
    ($logger_name:expr, $($arg:tt)*) => {
        $crate::LogManager::warn($logger_name, format!($($arg)*));
    };
}

/// Convenience logging macro for error level.
#[macro_export]
macro_rules! error {
    ($logger_name:expr, $($arg:tt)*) => {
        $crate::LogManager::error($logger_name, format!($($arg)*));
    };
}

/// Convenience logging macro for fatal level.
#[macro_export]
macro_rules! fatal {
    ($logger_name:expr, $($arg:tt)*) => {
        $crate::LogManager::fatal($logger_name, format!($($arg)*));
    };
}

// Verify all types are Send + Sync
#[allow(dead_code)]
fn assert_send_sync() {
    fn assert_send<T: Send>() {}
    fn assert_sync<T: Sync>() {}

    assert_send::<LogLevel>();
    assert_sync::<LogLevel>();
    assert_send::<LogRecord>();
    assert_sync::<LogRecord>();
    assert_send::<Error>();
    assert_sync::<Error>();
    assert_send::<LoggerConfig>();
    assert_sync::<LoggerConfig>();
    assert_send::<AppenderConfig>();
    assert_sync::<AppenderConfig>();
    assert_send::<Config>();
    assert_sync::<Config>();
}
