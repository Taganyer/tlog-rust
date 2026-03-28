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

pub mod config;
pub mod config_parser;
pub mod error;
pub mod level;
pub mod layout;
pub mod logger;
pub mod manager;
pub mod record;
pub mod scheduler;
pub mod appender;
#[cfg(feature = "tcp-server")]
pub mod server;

pub use config::{AppenderConfig, Config, TcpServerConfig, LoggerConfig};
pub use config_parser::ConfigParser;
pub use error::{Error, Result};
pub use level::LogLevel;
pub use layout::{Layout, SimpleLayout, ISO8601TimeLayout, TTCCLayout, PatternLayout};
pub use logger::{Logger, find_parent_name};
pub use record::LogRecord;
pub use scheduler::{GlobalScheduler, Scheduler};
pub use appender::{
    Appender, 
    ConsoleAppender, 
    ConsoleTarget,
    RollingFile,
    RollingFilePool, 
    RollingFileAppender,
    RollingFileAppenderBuilder,
    TcpAppender,
    TcpAppenderScheduler,
};
pub use manager::LogManager;
#[cfg(feature = "tcp-server")]
pub use server::{TcpServer, TcpServerManager};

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
