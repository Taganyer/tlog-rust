//! Layout module for tlog-rust.
//!
//! This module defines the [`Layout`] trait and various concrete implementations
//! for formatting log records into strings.

use crate::LogRecord;

/// Trait implemented by all layout types that can format log records.
///
/// All layout implementations must be thread-safe (`Send + Sync`).
pub trait Layout: Send + Sync {
    /// Formats a log record into a string.
    ///
    /// # Arguments
    /// * `record` - The log record to format.
    ///
    /// # Returns
    /// The formatted log string.
    fn format(&self, record: &LogRecord) -> String;

    /// Clone this layout into a boxed trait object.
    fn clone_box(&self) -> Box<dyn Layout>;
}

/// Implement Clone for `Box<dyn Layout>`.
impl Clone for Box<dyn Layout> {
    fn clone(&self) -> Self {
        self.clone_box()
    }
}

mod iso8601;
mod pattern;
mod simple;
mod ttcc;

pub use iso8601::ISO8601TimeLayout;
pub use pattern::PatternLayout;
pub use simple::SimpleLayout;
pub use ttcc::TTCCLayout;
