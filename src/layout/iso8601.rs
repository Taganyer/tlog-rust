//! ISO8601TimeLayout implementation.
//!
//! This layout formats output with ISO8601 timestamp:
//! `YYYY-MM-DDTHH:MM:SS message`

use crate::LogRecord;
use crate::layout::Layout;

/// ISO8601 time layout that formats output as: `YYYY-MM-DDTHH:MM:SS message`.
///
/// # Example
/// ```text
/// 2024-01-01T12:00:00 Hello, tlog
/// ```
#[derive(Debug, Clone, Default)]
pub struct ISO8601TimeLayout;

impl ISO8601TimeLayout {
    /// Creates a new ISO8601TimeLayout.
    pub fn new() -> Self {
        Self
    }
}

impl Layout for ISO8601TimeLayout {
    fn format(&self, record: &LogRecord) -> String {
        let timestamp = record.timestamp();
        let formatted_time = timestamp.format("%Y-%m-%dT%H:%M:%S").to_string();
        format!("{} {}", formatted_time, record.message())
    }

    fn clone_box(&self) -> Box<dyn Layout> {
        Box::new(self.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LogLevel, LogRecord};
    use regex::Regex;

    #[test]
    fn test_iso8601_format() {
        let layout = ISO8601TimeLayout::new();
        let record = LogRecord::new(
            LogLevel::Info,
            "test".to_string(),
            "Hello, tlog".to_string(),
        );

        let output = layout.format(&record);
        // Check that output matches the expected pattern
        let re = Regex::new(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2} Hello, tlog$").unwrap();
        assert!(re.is_match(&output));
    }

    #[test]
    fn test_send_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<ISO8601TimeLayout>();
    }
}
