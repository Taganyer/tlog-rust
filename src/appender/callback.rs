//! Callback appender for tlog-rust.
//!
//! This module provides [`CallbackAppender`] which allows users to process
//! log messages through a custom callback function.

use crate::appender::Appender;
use crate::error::Result;
use crate::{LogLevel, LogRecord};

/// Log message callback type.
///
/// This callback is called when a log record is ready to be processed.
/// It must be thread-safe (`Send + Sync`) since it can be called from
/// multiple threads simultaneously.
///
/// The callback is executed synchronously directly in the logging thread,
/// so if the callback is slow it will block the caller. Users who need
/// asynchronous processing should handle that themselves inside the callback
/// (e.g., by enqueuing to an async channel).
pub type LogCallback = Box<dyn Fn(&LogRecord) + Send + Sync + 'static>;

/// An appender that calls a user-provided callback function for each log record.
///
/// # Features
///
/// - Synchronous direct execution (no internal buffering)
/// - Thread-safe, requires the callback to be `Send + Sync`
/// - Supports replacing the callback after creation
/// - Supports level filtering
///
/// # Thread Safety
///
/// `CallbackAppender` uses a `Mutex` to protect the callback for safe
/// replacement after creation.
///
/// # Example
///
/// ```
/// use tlog_rust::appender::{CallbackAppender, LogCallback};
/// use tlog_rust::{LogLevel, LogRecord};
///
/// let callback: LogCallback = Box::new(|record: &LogRecord| {
///     println!("Level: {:?}, Message: {}", record.level(), record.message());
/// });
///
/// let appender = CallbackAppender::new(callback);
/// ```
pub struct CallbackAppender {
    /// User-provided callback function, protected by Mutex for interior mutability
    callback: parking_lot::Mutex<LogCallback>,
    /// Threshold level for filtering
    threshold: std::sync::atomic::AtomicU8,
}

impl std::fmt::Debug for CallbackAppender {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CallbackAppender")
            .field("callback", &format_args!("<LogCallback>"))
            .field("threshold", &self.threshold)
            .finish()
    }
}

impl CallbackAppender {
    /// Creates a new `CallbackAppender` with the given callback.
    ///
    /// The default threshold is `LogLevel::All`, which means all levels
    /// are logged.
    ///
    /// # Arguments
    ///
    /// * `callback` - The callback function to invoke for each log record
    pub fn new(callback: LogCallback) -> Self {
        Self {
            callback: parking_lot::Mutex::new(callback),
            threshold: std::sync::atomic::AtomicU8::new(LogLevel::All as u8),
        }
    }

    /// Creates a new `CallbackAppender` with the given callback and threshold level.
    ///
    /// # Arguments
    ///
    /// * `callback` - The callback function to invoke for each log record
    /// * `threshold` - The minimum log level to process
    pub fn with_threshold(callback: LogCallback, threshold: LogLevel) -> Self {
        let appender = Self::new(callback);
        appender.set_threshold(threshold);
        appender
    }

    /// Replaces the current callback with a new one.
    ///
    /// This method is thread-safe and can be called at any time.
    ///
    /// # Arguments
    ///
    /// * `callback` - The new callback function to use
    pub fn set_callback(&self, callback: LogCallback) {
        *self.callback.lock() = callback;
    }
}

impl Appender for CallbackAppender {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn append(&self, record: &LogRecord) -> Result<()> {
        if self.should_log(record) {
            let callback = self.callback.lock();
            (callback)(record);
        }
        Ok(())
    }

    fn flush(&self) -> Result<()> {
        // No buffering, nothing to flush
        Ok(())
    }

    fn threshold(&self) -> LogLevel {
        let val = self.threshold.load(std::sync::atomic::Ordering::Relaxed);
        match val {
            0 => LogLevel::All,
            1 => LogLevel::Debug,
            2 => LogLevel::Info,
            3 => LogLevel::Warn,
            4 => LogLevel::Error,
            5 => LogLevel::Fatal,
            6 => LogLevel::Off,
            _ => unreachable!("Invalid log level discriminant: {}", val),
        }
    }

    fn set_threshold(&self, level: LogLevel) {
        self.threshold
            .store(level as u8, std::sync::atomic::Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LogLevel;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn test_callback_called_for_each_log() {
        let counter = std::sync::Arc::new(AtomicUsize::new(0));
        let counter_clone = std::sync::Arc::clone(&counter);
        let callback: LogCallback = Box::new(move |_| {
            counter_clone.fetch_add(1, Ordering::SeqCst);
        });

        let appender = CallbackAppender::new(callback);

        // Write 100 log messages
        for i in 0..100 {
            let record =
                LogRecord::new(LogLevel::Info, "test".to_string(), format!("message {}", i));
            appender.append(&record).unwrap();
        }

        // All 100 should have been processed
        assert_eq!(counter.load(Ordering::SeqCst), 100);
    }

    #[test]
    fn test_callback_receives_correct_record() {
        let received_level = std::sync::Arc::new(std::sync::Mutex::new(None));
        let received_message = std::sync::Arc::new(std::sync::Mutex::new(None));
        let received_level_clone = std::sync::Arc::clone(&received_level);
        let received_message_clone = std::sync::Arc::clone(&received_message);

        let callback: LogCallback = Box::new(move |record| {
            *received_level_clone.lock().unwrap() = Some(record.level());
            *received_message_clone.lock().unwrap() = Some(record.message().to_string());
        });

        let appender = CallbackAppender::new(callback);

        let expected_level = LogLevel::Error;
        let expected_message = "test error message";

        let record = LogRecord::new(
            expected_level,
            "test_logger".to_string(),
            expected_message.to_string(),
        );

        appender.append(&record).unwrap();

        assert_eq!(*received_level.lock().unwrap(), Some(expected_level));
        assert_eq!(
            *received_message.lock().unwrap(),
            Some(expected_message.to_string())
        );
    }

    #[test]
    fn test_level_filtering() {
        let counter = std::sync::Arc::new(AtomicUsize::new(0));
        let counter_clone = std::sync::Arc::clone(&counter);
        let callback: LogCallback = Box::new(move |_| {
            counter_clone.fetch_add(1, Ordering::SeqCst);
        });

        // Threshold at Info: Debug should be filtered out
        let appender = CallbackAppender::with_threshold(callback, LogLevel::Info);

        let records = vec![
            LogRecord::new(LogLevel::Debug, "test".into(), "debug".into()),
            LogRecord::new(LogLevel::Info, "test".into(), "info".into()),
            LogRecord::new(LogLevel::Warn, "test".into(), "warn".into()),
            LogRecord::new(LogLevel::Error, "test".into(), "error".into()),
            LogRecord::new(LogLevel::Fatal, "test".into(), "fatal".into()),
        ];

        for record in &records {
            appender.append(record).unwrap();
        }

        // Should have 3 calls: Debug is filtered out (threshold = Info)
        // Info, Warn, Error, Fatal are all >= Info, that's 4 actually
        // Wait let me count: Debug (filtered) + Info + Warn + Error + Fatal = 4 valid
        assert_eq!(counter.load(Ordering::SeqCst), 4);
    }

    #[test]
    fn test_change_threshold() {
        let counter = std::sync::Arc::new(AtomicUsize::new(0));
        let counter_clone = std::sync::Arc::clone(&counter);
        let callback: LogCallback = Box::new(move |_| {
            counter_clone.fetch_add(1, Ordering::SeqCst);
        });

        let appender = CallbackAppender::new(callback);
        assert_eq!(appender.threshold(), LogLevel::All);

        // With All, everything goes through
        let record_debug = LogRecord::new(LogLevel::Debug, "test".into(), "debug".into());
        appender.append(&record_debug).unwrap();
        assert_eq!(counter.load(Ordering::SeqCst), 1);

        // Change threshold to Error
        appender.set_threshold(LogLevel::Error);
        assert_eq!(appender.threshold(), LogLevel::Error);

        // Debug shouldn't go through now
        appender.append(&record_debug).unwrap();
        assert_eq!(counter.load(Ordering::SeqCst), 1);

        // Error should go through
        let record_error = LogRecord::new(LogLevel::Error, "test".into(), "error".into());
        appender.append(&record_error).unwrap();
        assert_eq!(counter.load(Ordering::SeqCst), 2);

        // Change to Off, nothing goes through
        appender.set_threshold(LogLevel::Off);
        appender.append(&record_error).unwrap();
        assert_eq!(counter.load(Ordering::SeqCst), 2); // still 2
    }

    #[test]
    fn test_flush_does_nothing() {
        let callback: LogCallback = Box::new(|_| {});
        let appender = CallbackAppender::new(callback);
        // Flush should succeed even though there's nothing to flush
        assert!(appender.flush().is_ok());
    }
}
