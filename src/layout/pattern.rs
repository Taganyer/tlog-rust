//! PatternLayout implementation.
//!
//! This layout allows custom formatting with pattern conversion characters.
//!
//! Supported conversion characters:
//! - `%%` - Output a literal `%`
//! - `%c` - Logger name
//! - `%d{format}` - Date/time with custom format
//! - `%m` - Log message content
//! - `%n` - Platform-specific newline
//! - `%p` - Log level
//! - `%P` - Process ID
//! - `%T` - Thread ID

use crate::layout::Layout;
use crate::LogRecord;

/// Format modifier that controls width and truncation.
#[derive(Debug, Clone, Copy)]
struct FormatModifier {
    /// Minimum width, left pad with spaces if content shorter.
    /// If negative, right pad with spaces.
    min_width: Option<i32>,
    /// Maximum width, truncate if content longer.
    max_width: Option<usize>,
}

impl Default for FormatModifier {
    fn default() -> Self {
        Self {
            min_width: None,
            max_width: None,
        }
    }
}

impl FormatModifier {
    /// Apply modifier to the content string.
    fn apply(&self, content: &str) -> String {
        let mut result = content.to_string();

        // Truncate if needed
        if let Some(max) = self.max_width {
            if result.chars().count() > max {
                result = result.chars().take(max).collect();
            }
        }

        // Pad if needed
        if let Some(min) = self.min_width {
            let char_count = result.chars().count();
            if char_count < min.abs() as usize {
                let pad = " ".repeat((min.abs() as usize) - char_count);
                if min >= 0 {
                    // Left pad: %10c -> left pad to 10 chars, pad goes on the left
                    // So:  pad + content
                    result = format!("{}{}", pad, result);
                } else {
                    // %-10c -> right pad to 10 chars, pad goes on the right
                    // So: content + pad
                    result = format!("{}{}", result, pad);
                }
            }
        }

        result
    }
}

/// A single parsed pattern element.
#[derive(Debug, Clone)]
enum PatternElement {
    /// Literal text.
    Literal(String),
    /// Percent sign literal.
    Percent,
    /// Logger name (%c).
    LoggerName(FormatModifier),
    /// Date/time with format (%d{...}).
    DateTime(String),
    /// Message content (%m).
    Message(FormatModifier),
    /// Newline (%n).
    Newline,
    /// Log level (%p).
    Level(FormatModifier),
    /// Process ID (%P).
    ProcessId(FormatModifier),
    /// Thread ID (%T).
    ThreadId(FormatModifier),
}

/// Pattern layout with custom formatting.
///
/// # Example
/// ```
/// use tlog_rust::layout::PatternLayout;
/// // Format: 2024-01-01 12:00:00 [12345] DEBUG root - Hello, tlog\n
/// let pattern = PatternLayout::new("%d{%Y-%m-%d %H:%M:%S} [%T] %p %c - %m%n").unwrap();
/// ```
#[derive(Debug, Clone)]
pub struct PatternLayout {
    pattern: String,
    elements: Vec<PatternElement>,
}

/// Error type for pattern parsing.
#[derive(Debug, thiserror::Error)]
pub enum PatternParseError {
    /// Unexpected end of pattern while parsing.
    #[error("Unexpected end of pattern at position {0}")]
    UnexpectedEnd(usize),
    /// Invalid conversion character.
    #[error("Invalid conversion character '{0}' at position {1}")]
    InvalidConversion(char, usize),
    /// Unclosed date format brace.
    #[error("Unclosed '{{' in date format starting at position {0}")]
    UnclosedBrace(usize),
}

impl PatternLayout {
    /// Creates a new PatternLayout with the given pattern string.
    ///
    /// # Arguments
    /// * `pattern` - The pattern string to parse.
    ///
    /// # Errors
    /// Returns `PatternParseError` if the pattern is invalid.
    pub fn new(pattern: &str) -> Result<Self, PatternParseError> {
        let elements = Self::parse_pattern(pattern)?;
        Ok(Self {
            pattern: pattern.to_string(),
            elements,
        })
    }

    /// Returns the original pattern string.
    pub fn pattern(&self) -> &str {
        &self.pattern
    }

    /// Parse the pattern string into elements.
    fn parse_pattern(pattern: &str) -> Result<Vec<PatternElement>, PatternParseError> {
        let mut chars = pattern.chars().enumerate().peekable();
        let mut elements = Vec::new();
        let mut literal_buf = String::new();

        while let Some((pos, c)) = chars.next() {
            if c != '%' {
                literal_buf.push(c);
                continue;
            }

            // Flush any accumulated literal before processing the %
            if !literal_buf.is_empty() {
                elements.push(PatternElement::Literal(literal_buf));
                literal_buf = String::new();
            }

            // We saw a %, get next character
            let Some((current_pos, mut current_c)) = chars.next() else {
                return Err(PatternParseError::UnexpectedEnd(pos));
            };

            if current_c == '%' {
                elements.push(PatternElement::Percent);
                continue;
            }

            let modifier = Self::parse_modifier(&mut chars, &mut current_c, current_pos);

            match current_c {
                'c' => elements.push(PatternElement::LoggerName(modifier)),
                'd' => {
                    // Check if there's a {format} next
                    let format = if let Some((_, '{')) = chars.peek() {
                        chars.next(); // consume '{'
                        Self::parse_date_format(&mut chars, pos)?
                    } else {
                        // Default format if none specified
                        "%Y-%m-%d %H:%M:%S".to_string()
                    };
                    elements.push(PatternElement::DateTime(format));
                }
                'm' => elements.push(PatternElement::Message(modifier)),
                'n' => elements.push(PatternElement::Newline),
                'p' => elements.push(PatternElement::Level(modifier)),
                'P' => elements.push(PatternElement::ProcessId(modifier)),
                'T' => elements.push(PatternElement::ThreadId(modifier)),
                _ => return Err(PatternParseError::InvalidConversion(current_c, current_pos)),
            }
        }

        if !literal_buf.is_empty() {
            elements.push(PatternElement::Literal(literal_buf));
        }

        Ok(elements)
    }

    /// Parse format modifier.
    fn parse_modifier<I: Iterator<Item = (usize, char)>>(
        chars: &mut I,
        current_c: &mut char,
        _current_pos: usize,
    ) -> FormatModifier {
        let mut modifier = FormatModifier::default();
        let mut num_buf = String::new();
        let mut negative = false;

        // Check for minus sign
        if *current_c == '-' {
            negative = true;
            if let Some((_, next_c)) = chars.next() {
                *current_c = next_c;
            } else {
                // End of input, return default modifier
                return modifier;
            }
        }

        // Parse digits for min width
        while current_c.is_ascii_digit() {
            num_buf.push(*current_c);
            if let Some((_, next_c)) = chars.next() {
                *current_c = next_c;
            } else {
                break;
            }
        }

        if !num_buf.is_empty() {
            let num: i32 = num_buf.parse().unwrap_or(0);
            modifier.min_width = Some(if negative { -num } else { num });
            num_buf.clear();
        }

        // Check if we have a dot for max width
        if *current_c == '.' {
            if let Some((_, next_c)) = chars.next() {
                *current_c = next_c;
            } else {
                // No digits after dot, just return with max_width None
                return modifier;
            }

            while current_c.is_ascii_digit() {
                num_buf.push(*current_c);
                if let Some((_, next_c)) = chars.next() {
                    *current_c = next_c;
                } else {
                    break;
                }
            }

            if !num_buf.is_empty() {
                let num: usize = num_buf.parse().unwrap_or(0);
                modifier.max_width = Some(num);
            }
        }

        modifier
    }

    /// Parse date format inside braces.
    fn parse_date_format<I: Iterator<Item = (usize, char)>>(
        chars: &mut I,
        start_pos: usize,
    ) -> Result<String, PatternParseError> {
        let mut format = String::new();
        while let Some((_, c)) = chars.next() {
            if c == '}' {
                return Ok(format);
            }
            format.push(c);
        }
        Err(PatternParseError::UnclosedBrace(start_pos))
    }

    /// Format a single element.
    fn format_element(&self, element: &PatternElement, record: &LogRecord, output: &mut String) {
        match element {
            PatternElement::Literal(s) => output.push_str(s),
            PatternElement::Percent => output.push('%'),
            PatternElement::LoggerName(modifier) => {
                let content = modifier.apply(record.logger_name());
                output.push_str(&content);
            }
            PatternElement::DateTime(format) => {
                let ts = record.timestamp();
                let formatted = ts.format(format).to_string();
                output.push_str(&formatted);
            }
            PatternElement::Message(modifier) => {
                let content = modifier.apply(record.message());
                output.push_str(&content);
            }
            PatternElement::Newline => output.push('\n'),
            PatternElement::Level(modifier) => {
                let content = modifier.apply(&record.level().to_string());
                output.push_str(&content);
            }
            PatternElement::ProcessId(modifier) => {
                let s = record.pid().to_string();
                let content = modifier.apply(&s);
                output.push_str(&content);
            }
            PatternElement::ThreadId(modifier) => {
                let s = record.tid().to_string();
                let content = modifier.apply(&s);
                output.push_str(&content);
            }
        }
    }
}

impl Layout for PatternLayout {
    fn format(&self, record: &LogRecord) -> String {
        let mut output = String::with_capacity(128);
        for element in &self.elements {
            self.format_element(element, record, &mut output);
        }
        output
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
    fn test_percent() {
        let layout = PatternLayout::new("%%").unwrap();
        let record = LogRecord::new(LogLevel::Info, "test".into(), "msg".into());
        assert_eq!(layout.format(&record), "%");
    }

    #[test]
    fn test_logger_name() {
        let layout = PatternLayout::new("%c").unwrap();
        let record = LogRecord::new(LogLevel::Info, "test_logger".into(), "msg".into());
        assert_eq!(layout.format(&record), "test_logger");
    }

    #[test]
    fn test_message() {
        let layout = PatternLayout::new("%m").unwrap();
        let record = LogRecord::new(LogLevel::Info, "test".into(), "Hello World".into());
        assert_eq!(layout.format(&record), "Hello World");
    }

    #[test]
    fn test_level() {
        let layout = PatternLayout::new("%p").unwrap();
        let record = LogRecord::new(LogLevel::Debug, "test".into(), "msg".into());
        assert_eq!(layout.format(&record), "DEBUG");
    }

    #[test]
    fn test_process_id() {
        let layout = PatternLayout::new("%P").unwrap();
        let record = LogRecord::new(LogLevel::Info, "test".into(), "msg".into());
        let pid = std::process::id();
        assert_eq!(layout.format(&record), pid.to_string());
    }

    #[test]
    fn test_thread_id() {
        let layout = PatternLayout::new("%T").unwrap();
        let record = LogRecord::new(LogLevel::Info, "test".into(), "msg".into());
        assert_eq!(layout.format(&record), record.tid().to_string());
    }

    #[test]
    fn test_newline() {
        let layout = PatternLayout::new("%n").unwrap();
        let record = LogRecord::new(LogLevel::Info, "test".into(), "msg".into());
        assert_eq!(layout.format(&record), "\n");
    }

    #[test]
    fn test_date_format() {
        let layout = PatternLayout::new("%d{%Y-%m-%d}").unwrap();
        let record = LogRecord::new(LogLevel::Info, "test".into(), "msg".into());
        let output = layout.format(&record);
        // Should output something like "2026-03-27"
        assert!(regex::Regex::new(r"^\d{4}-\d{2}-\d{2}$").unwrap().is_match(&output));
    }

    #[test]
    fn test_left_pad() {
        let layout = PatternLayout::new("%10c").unwrap();
        let record = LogRecord::new(LogLevel::Info, "test".into(), "msg".into());
        let output = layout.format(&record);
        assert_eq!(output, "      test"); // 6 spaces + 4 chars = 10
        assert_eq!(output.chars().count(), 10);
    }

    #[test]
    fn test_right_pad() {
        let layout = PatternLayout::new("%-10c").unwrap();
        let record = LogRecord::new(LogLevel::Info, "test".into(), "msg".into());
        let output = layout.format(&record);
        assert_eq!(output, "test      "); // 4 chars + 6 spaces = 10
        assert_eq!(output.chars().count(), 10);
    }

    #[test]
    fn test_truncate() {
        let layout = PatternLayout::new("%.5c").unwrap();
        let record = LogRecord::new(LogLevel::Info, "abcdefgh".into(), "msg".into());
        let output = layout.format(&record);
        assert_eq!(output, "abcde");
        assert_eq!(output.chars().count(), 5);
    }

    #[test]
    fn test_combined_modifier() {
        let layout = PatternLayout::new("%-10.5c").unwrap();
        let record = LogRecord::new(LogLevel::Info, "abcdefgh".into(), "msg".into());
        let output = layout.format(&record);
        assert_eq!(output, "abcde     "); // 5 chars + 5 spaces = 10
        assert_eq!(output.chars().count(), 10);
    }

    #[test]
    fn test_full_pattern() {
        let layout = PatternLayout::new("%d{%Y-%m-%d %H:%M:%S} [%T] %p %c - %m%n").unwrap();
        let record = LogRecord::new(
            LogLevel::Debug,
            "root".into(),
            "Hello, tlog".into(),
        );
        let output = layout.format(&record);

        // Check that the output contains all expected parts
        assert!(output.contains("root"));
        assert!(output.contains("DEBUG"));
        assert!(output.contains("Hello, tlog"));
        assert!(output.contains(&record.tid().to_string()));
        assert!(output.ends_with('\n'));

        // Check the format matches
        let re = regex::Regex::new(
            r"^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2} \[\d+\] DEBUG root - Hello, tlog\n$"
        ).unwrap();
        assert!(re.is_match(&output));
    }

    #[test]
    fn test_send_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<PatternLayout>();
    }

    #[test]
    fn test_millisecond_microsecond() {
        let layout = PatternLayout::new("%d{%Y-%m-%d %H:%M:%S.%3f}").unwrap();
        let record = LogRecord::new(LogLevel::Info, "test".into(), "msg".into());
        let output = layout.format(&record);
        // Should have 3 digits for milliseconds after the dot
        assert!(regex::Regex::new(r"^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}\.\d{3}$").unwrap().is_match(&output));
    }
}
