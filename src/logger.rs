//! Logger implementation for tlog-rust.
//!
//! This module defines the [`Logger`] struct which is the main entry point
//! for logging messages. Loggers support hierarchical configuration, level
//! filtering, and appender inheritance.

use crate::appender::Appender;
use crate::error::Result;
use crate::{LogLevel, LogRecord};
use std::sync::Arc;

/// The Logger struct is the main entry point for logging messages.
///
/// Loggers are organized in a hierarchical structure based on their names
/// (using dots as separators). Each logger can have its own level filter
/// and appenders, and can inherit appenders from its parent loggers.
pub struct Logger {
    /// Name of this logger.
    name: String,
    /// Log level threshold for this logger.
    /// Messages below this level will be filtered out.
    level: LogLevel,
    /// Whether to additively include appenders from parent loggers.
    /// If true, parent appenders will be called after this logger's appenders.
    /// If false, only this logger's appenders are called.
    additivity: bool,
    /// List of appenders attached to this logger.
    appenders: Vec<Arc<dyn Appender>>,
    /// Parent logger in the hierarchy, if any.
    parent: Option<Arc<Logger>>,
}

impl Logger {
    /// Creates a new root logger with the specified name.
    ///
    /// # Arguments
    ///
    /// * `name` - Name of the logger
    /// * `level` - Log level threshold
    /// * `additivity` - Whether to inherit appenders from parent
    pub fn new(name: String, level: LogLevel, additivity: bool) -> Self {
        Logger {
            name,
            level,
            additivity,
            appenders: Vec::new(),
            parent: None,
        }
    }

    /// Creates a new child logger with the given parent.
    ///
    /// # Arguments
    ///
    /// * `name` - Name of the logger
    /// * `level` - Log level threshold
    /// * `additivity` - Whether to inherit appenders from parent
    /// * `parent` - Parent logger
    pub fn new_child(
        name: String,
        level: LogLevel,
        additivity: bool,
        parent: Arc<Logger>,
    ) -> Arc<Self> {
        let mut logger = Self::new(name, level, additivity);
        logger.parent = Some(parent);
        Arc::new(logger)
    }

    /// Returns the name of this logger.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the current log level threshold.
    pub fn level(&self) -> LogLevel {
        self.level
    }

    /// Sets a new log level threshold.
    ///
    /// This can be changed at runtime and is thread-safe.
    pub fn set_level(&mut self, level: LogLevel) {
        self.level = level;
    }

    /// Returns whether additivity is enabled.
    pub fn additivity(&self) -> bool {
        self.additivity
    }

    /// Sets whether additivity is enabled.
    pub fn set_additivity(&mut self, additivity: bool) {
        self.additivity = additivity;
    }

    /// Adds an appender to this logger.
    pub fn add_appender(&mut self, appender: Arc<dyn Appender>) {
        self.appenders.push(appender);
    }

    /// Removes all appenders from this logger.
    pub fn clear_appenders(&mut self) {
        self.appenders.clear();
    }

    /// Returns the number of appenders in this logger.
    pub fn appender_count(&self) -> usize {
        self.appenders.len()
    }

    /// Returns the parent logger, if any.
    pub fn parent(&self) -> Option<&Arc<Logger>> {
        self.parent.as_ref()
    }

    /// Sets the parent logger.
    pub fn set_parent(&mut self, parent: Arc<Logger>) {
        self.parent = Some(parent);
    }

    /// Checks if a message with the given level should be logged.
    pub fn should_log(&self, level: LogLevel) -> bool {
        level >= self.level
    }

    /// Logs a message with the given level.
    ///
    /// This is the main method for logging messages. It:
    /// 1. Checks if the level passes the filter
    /// 2. Creates a new LogRecord
    /// 3. Dispatches to all appenders in this logger
    /// 4. If additivity is true, recursively dispatches to parent loggers
    pub fn log(&self, level: LogLevel, message: String) -> Result<()> {
        if !self.should_log(level) {
            return Ok(());
        }

        let record = LogRecord::new(level, self.name.clone(), message);
        self.dispatch(&record)
    }

    /// Dispatches a pre-created log record to appenders.
    ///
    /// This is for internal use and follows the same dispatch rules
    /// as log(): dispatches to this logger's appenders, then recursively
    /// to parent loggers if additivity is enabled.
    fn dispatch(&self, record: &LogRecord) -> Result<()> {
        // Dispatch to our own appenders
        for appender in &self.appenders {
            if appender.should_log(record) {
                appender.append(record)?;
            }
        }

        // If additivity is enabled and we have a parent, dispatch there too
        if self.additivity
            && let Some(parent) = &self.parent
        {
            parent.dispatch(record)?;
        }

        Ok(())
    }

    /// Flush all appenders in this logger and all parent loggers (if additivity is on).
    pub fn flush(&self) -> Result<()> {
        for appender in &self.appenders {
            appender.flush()?;
        }

        if self.additivity
            && let Some(parent) = &self.parent
        {
            parent.flush()?;
        }

        Ok(())
    }

    /// Convenience method for logging at DEBUG level.
    pub fn debug(&self, message: String) -> Result<()> {
        self.log(LogLevel::Debug, message)
    }

    /// Convenience method for logging at INFO level.
    pub fn info(&self, message: String) -> Result<()> {
        self.log(LogLevel::Info, message)
    }

    /// Convenience method for logging at WARN level.
    pub fn warn(&self, message: String) -> Result<()> {
        self.log(LogLevel::Warn, message)
    }

    /// Convenience method for logging at ERROR level.
    pub fn error(&self, message: String) -> Result<()> {
        self.log(LogLevel::Error, message)
    }

    /// Convenience method for logging at FATAL level.
    pub fn fatal(&self, message: String) -> Result<()> {
        self.log(LogLevel::Fatal, message)
    }
}

/// Find the parent logger name from a given logger name.
///
/// Returns None if this is already the root level (no dots).
/// The parent is found by taking everything before the last dot.
pub fn find_parent_name(name: &str) -> Option<&str> {
    let last_dot = name.rfind('.')?;
    if last_dot == 0 {
        None
    } else {
        Some(&name[0..last_dot])
    }
}

// Logger is automatically Send + Sync because all fields are Send + Sync
// Name: String -> Send + Sync
// Level: LogLevel -> Copy -> Send + Sync
// Additivity: bool -> Send + Sync
// Appenders: Vec<Arc<dyn Appender + Send + Sync>> -> Arc is Send + Sync, dyn Appender is already Send + Sync
// Parent: Option<Arc<Logger>> -> Arc<Logger> is Send + Sync
// So no need for unsafe impl Send/Sync, it's automatically implemented

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LogLevel;
    use crate::appender::{CallbackAppender, LogCallback};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;

    #[test]
    fn test_level_filtering() {
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();

        let callback: LogCallback = Box::new(move |_| {
            counter_clone.fetch_add(1, Ordering::SeqCst);
        });
        let appender = Arc::new(CallbackAppender::new(callback));
        appender.set_threshold(LogLevel::All);

        let mut logger = Logger::new("test".to_string(), LogLevel::Error, true);
        logger.add_appender(appender);
        let logger = Arc::new(logger);

        logger.debug("debug".to_string()).unwrap();
        logger.info("info".to_string()).unwrap();
        logger.warn("warn".to_string()).unwrap();
        // These two should be logged
        logger.error("error".to_string()).unwrap();
        logger.fatal("fatal".to_string()).unwrap();

        assert_eq!(counter.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn test_multiple_appenders() {
        let counter1 = Arc::new(AtomicUsize::new(0));
        let counter2 = Arc::new(AtomicUsize::new(0));

        let counter1_clone = counter1.clone();
        let counter2_clone = counter2.clone();

        let callback1: LogCallback = Box::new(move |_| {
            counter1_clone.fetch_add(1, Ordering::SeqCst);
        });
        let appender1 = Arc::new(CallbackAppender::new(callback1));
        appender1.set_threshold(LogLevel::All);

        let callback2: LogCallback = Box::new(move |_| {
            counter2_clone.fetch_add(1, Ordering::SeqCst);
        });
        let appender2 = Arc::new(CallbackAppender::new(callback2));
        appender2.set_threshold(LogLevel::All);

        let mut logger = Logger::new("test".to_string(), LogLevel::All, true);
        logger.add_appender(appender1);
        logger.add_appender(appender2);
        let logger = Arc::new(logger);

        logger.info("test".to_string()).unwrap();

        assert_eq!(counter1.load(Ordering::SeqCst), 1);
        assert_eq!(counter2.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn test_parent_inheritance() {
        let counter_root = Arc::new(AtomicUsize::new(0));
        let counter_child = Arc::new(AtomicUsize::new(0));

        let counter_root_clone = counter_root.clone();
        let counter_child_clone = counter_child.clone();

        let callback_root: LogCallback = Box::new(move |_| {
            counter_root_clone.fetch_add(1, Ordering::SeqCst);
        });
        let appender_root = Arc::new(CallbackAppender::new(callback_root));
        appender_root.set_threshold(LogLevel::All);

        let callback_child: LogCallback = Box::new(move |_| {
            counter_child_clone.fetch_add(1, Ordering::SeqCst);
        });
        let appender_child = Arc::new(CallbackAppender::new(callback_child));
        appender_child.set_threshold(LogLevel::All);

        let mut root_logger = Logger::new("".to_string(), LogLevel::All, true);
        root_logger.add_appender(appender_root);
        let root_logger = Arc::new(root_logger);

        let mut child_logger = Logger::new("com.example".to_string(), LogLevel::All, true);
        child_logger.set_parent(Arc::clone(&root_logger));
        child_logger.add_appender(appender_child);
        let child_logger = Arc::new(child_logger);

        child_logger.info("test".to_string()).unwrap();

        assert_eq!(counter_root.load(Ordering::SeqCst), 1);
        assert_eq!(counter_child.load(Ordering::SeqCst), 1);
        // Total 2 calls
        assert_eq!(
            counter_root.load(Ordering::SeqCst) + counter_child.load(Ordering::SeqCst),
            2
        );
    }

    #[test]
    fn test_additivity_false() {
        let counter_root = Arc::new(AtomicUsize::new(0));
        let counter_child = Arc::new(AtomicUsize::new(0));

        let counter_root_clone = counter_root.clone();
        let counter_child_clone = counter_child.clone();

        let callback_root: LogCallback = Box::new(move |_| {
            counter_root_clone.fetch_add(1, Ordering::SeqCst);
        });
        let appender_root = Arc::new(CallbackAppender::new(callback_root));
        appender_root.set_threshold(LogLevel::All);

        let callback_child: LogCallback = Box::new(move |_| {
            counter_child_clone.fetch_add(1, Ordering::SeqCst);
        });
        let appender_child = Arc::new(CallbackAppender::new(callback_child));
        appender_child.set_threshold(LogLevel::All);

        let mut root_logger = Logger::new("".to_string(), LogLevel::All, true);
        root_logger.add_appender(appender_root);
        let root_logger = Arc::new(root_logger);

        let mut child_logger = Logger::new(
            "com.example".to_string(),
            LogLevel::All,
            false, // additivity = false
        );
        child_logger.set_parent(Arc::clone(&root_logger));
        child_logger.add_appender(appender_child);
        let child_logger = Arc::new(child_logger);

        child_logger.info("test".to_string()).unwrap();

        assert_eq!(counter_root.load(Ordering::SeqCst), 0);
        assert_eq!(counter_child.load(Ordering::SeqCst), 1);
        // Total 1 call
        assert_eq!(
            counter_root.load(Ordering::SeqCst) + counter_child.load(Ordering::SeqCst),
            1
        );
    }

    #[test]
    fn test_find_parent_name() {
        assert_eq!(find_parent_name("com.example.module"), Some("com.example"));
        assert_eq!(find_parent_name("com.example"), Some("com"));
        assert_eq!(find_parent_name("com"), None);
        assert_eq!(find_parent_name(""), None);
        assert_eq!(find_parent_name(".start"), None);
    }

    #[test]
    fn test_concurrent_logging() {
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();

        let callback: LogCallback = Box::new(move |_| {
            counter_clone.fetch_add(1, Ordering::SeqCst);
        });
        let appender = Arc::new(CallbackAppender::new(callback));
        appender.set_threshold(LogLevel::All);

        let mut logger = Logger::new("test".to_string(), LogLevel::All, true);
        logger.add_appender(appender);
        let logger = Arc::new(logger);

        let mut handles = Vec::with_capacity(10);
        for _ in 0..10 {
            let logger_clone = Arc::clone(&logger);
            let handle = thread::spawn(move || {
                for i in 0..1000 {
                    logger_clone.info(format!("message {}", i)).unwrap();
                }
            });
            handles.push(handle);
        }

        for handle in handles {
            handle.join().unwrap();
        }

        assert_eq!(counter.load(Ordering::SeqCst), 10000);
    }

    #[test]
    fn test_empty_appender_list() {
        let logger = Logger::new("test".to_string(), LogLevel::All, false);
        // Should not panic
        let result = logger.info("test".to_string());
        assert!(result.is_ok());
    }

    #[test]
    fn test_convenience_methods() {
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();

        let callback: LogCallback = Box::new(move |_| {
            counter_clone.fetch_add(1, Ordering::SeqCst);
        });
        let appender = Arc::new(CallbackAppender::new(callback));
        appender.set_threshold(LogLevel::All);

        let mut logger = Logger::new("test".to_string(), LogLevel::All, true);
        logger.add_appender(appender);
        let logger = Arc::new(logger);

        logger.debug("debug".to_string()).unwrap();
        logger.info("info".to_string()).unwrap();
        logger.warn("warn".to_string()).unwrap();
        logger.error("error".to_string()).unwrap();
        logger.fatal("fatal".to_string()).unwrap();

        assert_eq!(counter.load(Ordering::SeqCst), 5);
    }

    #[test]
    fn test_set_level_runtime() {
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();

        let callback: LogCallback = Box::new(move |_| {
            counter_clone.fetch_add(1, Ordering::SeqCst);
        });
        let appender = Arc::new(CallbackAppender::new(callback));
        appender.set_threshold(LogLevel::All);

        let mut logger = Logger::new("test".to_string(), LogLevel::Error, true);
        logger.add_appender(appender);

        logger.info("test".to_string()).unwrap();
        assert_eq!(counter.load(Ordering::SeqCst), 0);

        // Change level at runtime
        logger.set_level(LogLevel::Info);
        logger.info("test".to_string()).unwrap();
        assert_eq!(counter.load(Ordering::SeqCst), 1);
    }
}
