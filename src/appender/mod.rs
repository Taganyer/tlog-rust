//! Appender module for tlog-rust.
//!
//! This module provides the [`Appender`] trait and various implementations
//! for outputting log messages to different destinations.
//!
//! # Available Appenders
//!
//! - [`ConsoleAppender`] - Outputs log messages to the console (stdout/stderr)

use crate::error::Result;
use crate::{LogLevel, LogRecord};
use std::any::Any;

/// The Appender trait defines the interface for outputting log messages.
///
/// All appenders must be `Send + Sync` to support multi-threaded logging.
pub trait Appender: Any + Send + Sync {
    /// Convert to Any reference for downcasting.
    ///
    /// This is required for type checking when downcasting to concrete types.
    fn as_any(&self) -> &dyn Any;
    /// Process a log record.
    ///
    /// - In synchronous mode: directly writes to the output
    /// - In asynchronous mode: writes to an internal ring buffer,
    ///   which will be flushed by the scheduler later.
    fn append(&self, record: &LogRecord) -> Result<()>;

    /// Flush buffered logs to the output.
    ///
    /// This is called by the scheduler for asynchronous appenders.
    /// Synchronous appenders don't need buffering, so the default
    /// implementation does nothing.
    fn flush(&self) -> Result<()>;

    /// Get the current threshold level.
    ///
    /// Logs below this level will be filtered out.
    fn threshold(&self) -> LogLevel;

    /// Set a new threshold level.
    ///
    /// This supports hot modification at runtime, and is thread-safe.
    fn set_threshold(&self, level: LogLevel);

    /// Check if this log record should be logged based on the current threshold.
    fn should_log(&self, record: &LogRecord) -> bool {
        record.level() >= self.threshold()
    }
}

mod callback;
mod console;
mod rolling_file;
mod tcp;

pub use callback::{CallbackAppender, LogCallback};
pub use console::{ConsoleAppender, ConsoleTarget};
pub use rolling_file::{
    RollingFile, RollingFileAppender, RollingFileAppenderBuilder, RollingFilePool,
    RollingFileScheduler,
};
pub use tcp::{TcpAppender, TcpAppenderScheduler};
