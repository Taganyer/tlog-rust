//! TTCCLayout implementation.
//!
//! This layout provides full featured format:
//! `YYYY-MM-DD HH:MM:SS,mmm [tid] LEVEL name - message`

use crate::LogRecord;
use crate::layout::Layout;

/// TTCC layout that includes time, thread, level, logger name and message.
///
/// Format: `YYYY-MM-DD HH:MM:SS,mmm [tid] LEVEL name - message`
///
/// # Example
/// ```text
/// 2024-01-01 12:00:00,123 [12345] DEBUG root - Hello, tlog
/// ```
#[derive(Debug, Clone, Default)]
pub struct TTCCLayout;

impl TTCCLayout {
    /// Creates a new TTCCLayout.
    pub fn new() -> Self {
        Self
    }
}

impl Layout for TTCCLayout {
    fn format(&self, record: &LogRecord) -> String {
        let timestamp = record.timestamp();
        // Format with millisecond precision
        let time_part = timestamp.format("%Y-%m-%d %H:%M:%S").to_string();
        let millis = timestamp.timestamp_millis() % 1000;
        format!(
            "{},{:03} [{}] {} {} - {}",
            time_part,
            millis,
            record.tid(),
            record.level(),
            record.logger_name(),
            record.message()
        )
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
    fn test_ttcc_format() {
        let layout = TTCCLayout::new();
        let record = LogRecord::new(
            LogLevel::Debug,
            "root".to_string(),
            "Hello, tlog".to_string(),
        );

        let output = layout.format(&record);
        // Verify the pattern matches expected structure
        let re = Regex::new(
            r"^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2},\d{3} \[\d+\] \w+ \w+ - Hello, tlog$",
        )
        .unwrap();
        assert!(re.is_match(&output));

        // Verify that tid matches the record's tid
        assert!(output.contains(&format!("[{}]", record.tid())));
    }

    #[test]
    fn test_send_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<TTCCLayout>();
    }
}
