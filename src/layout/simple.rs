//! SimpleLayout implementation.
//!
//! This is the simplest layout that formats output as:
//! `LEVEL - message`

use crate::LogRecord;
use crate::layout::Layout;

/// Simple layout that formats output as: `LEVEL - message`.
///
/// # Example
/// ```text
/// DEBUG - Hello, tlog
/// ```
#[derive(Debug, Clone, Default)]
pub struct SimpleLayout;

impl SimpleLayout {
    /// Creates a new SimpleLayout.
    pub fn new() -> Self {
        Self
    }
}

impl Layout for SimpleLayout {
    fn format(&self, record: &LogRecord) -> String {
        format!("{} - {}", record.level(), record.message())
    }

    fn clone_box(&self) -> Box<dyn Layout> {
        Box::new(self.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LogLevel, LogRecord};

    #[test]
    fn test_simple_layout() {
        let layout = SimpleLayout::new();
        let record = LogRecord::new(
            LogLevel::Debug,
            "test".to_string(),
            "Hello, tlog".to_string(),
        );

        let output = layout.format(&record);
        assert_eq!(output, "DEBUG - Hello, tlog");
    }

    #[test]
    fn test_send_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<SimpleLayout>();
    }
}
