//! Log record definition for tlog-rust.
//!
//! This module defines the [`LogRecord`] struct which contains
//! all information about a log message.

use chrono::{DateTime, Local};
use crate::LogLevel;

/// A log record containing all information about a log message.
#[derive(Debug, Clone)]
pub struct LogRecord {
    /// The log level of this message.
    level: LogLevel,
    /// Name of the logger that created this record.
    logger_name: String,
    /// The actual log message content.
    message: String,
    /// Timestamp when this log record was created.
    timestamp: DateTime<Local>,
    /// Process ID of the process that created this record.
    pid: u32,
    /// Thread ID of the thread that created this record.
    tid: u64,
}

impl LogRecord {
    /// Creates a new log record with the given information.
    ///
    /// Automatically sets the current timestamp, process ID, and thread ID.
    pub fn new(level: LogLevel, logger_name: String, message: String) -> Self {
        let pid = std::process::id();
        let tid = get_thread_id();
        let timestamp = Local::now();

        Self {
            level,
            logger_name,
            message,
            timestamp,
            pid,
            tid,
        }
    }

    /// Creates a new log record from fully customized information.
    ///
    /// This constructor is mainly used by the TCP server when reconstructing
    /// records received from the network.
    pub fn new_full(
        level: LogLevel,
        logger_name: String,
        message: String,
        timestamp: DateTime<Local>,
        pid: u32,
        tid: u64,
    ) -> Self {
        Self {
            level,
            logger_name,
            message,
            timestamp,
            pid,
            tid,
        }
    }

    /// Returns the log level of this record.
    pub fn level(&self) -> LogLevel {
        self.level
    }

    /// Returns a reference to the logger name.
    pub fn logger_name(&self) -> &str {
        &self.logger_name
    }

    /// Returns a reference to the log message.
    pub fn message(&self) -> &str {
        &self.message
    }

    /// Returns the timestamp when this record was created.
    pub fn timestamp(&self) -> DateTime<Local> {
        self.timestamp
    }

    /// Returns the process ID.
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Returns the thread ID.
    pub fn tid(&self) -> u64 {
        self.tid
    }
}

/// Gets the current thread ID in a platform-independent way without unsafe code.
fn get_thread_id() -> u64 {
    // As of Rust 1.60+, we can use std::thread::current().id()
    // It returns a ThreadId, which we can get as u64 using debug formatting
    // This is safe and portable across all platforms
    let thread_id = std::thread::current().id();
    format!("{:?}", thread_id)
        .strip_prefix("ThreadId(")
        .and_then(|s| s.strip_suffix(')'))
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LogLevel;

    #[test]
    fn test_create_record() {
        let level = LogLevel::Info;
        let logger_name = "test_logger".to_string();
        let message = "test message".to_string();

        let record = LogRecord::new(level, logger_name.clone(), message.clone());

        assert_eq!(record.level(), level);
        assert_eq!(record.logger_name(), logger_name);
        assert_eq!(record.message(), message);
        assert!(record.pid() > 0);
        assert!(record.tid() > 0);
    }
}
