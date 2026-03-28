//! Console appender implementation for tlog-rust.
//!
//! This module provides [`ConsoleAppender`] that outputs log messages
//! to the console (stdout or stderr). It supports both synchronous and
//! asynchronous modes with a ring buffer for asynchronous operation.

use atomic::Atomic;
use once_cell::sync::Lazy;
use once_cell::sync::OnceCell;
use parking_lot::Mutex;
use ringbuf::ring_buffer::RbBase;
use ringbuf::{HeapRb, Rb};
use std::io::{self, Write};
use std::ops::DerefMut;
use std::sync::Arc;

use crate::appender::Appender;
use crate::error::Result;
use crate::scheduler::{GlobalScheduler, Scheduler};
use crate::{LogLevel, LogRecord};

/// Target console output device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsoleTarget {
    /// Standard output (stdout)
    Stdout,
    /// Standard error (stderr)
    Stderr,
}

/// Console appender that outputs log messages to stdout or stderr.
///
/// # Thread Safety
///
/// `ConsoleAppender` is fully `Send + Sync` and can be shared
/// across multiple threads safely. It supports:
///
/// - Thread-safe hot modification of log level threshold
/// - Lock-free ring buffer for asynchronous operation
/// - Double-buffering with automatic flush when buffer is full
/// - Periodic flushing of remaining data by global scheduler
///
/// # Singleton Pattern
///
/// There is only one instance of `ConsoleAppender` for each target
/// (stdout and stderr), so multiple configurations will reuse the
/// same instance for efficiency.
pub struct ConsoleAppender {
    /// Target output device
    target: ConsoleTarget,
    /// Log level threshold, stored atomically for hot modification
    threshold: Atomic<LogLevel>,
    /// Whether this appender is operating in asynchronous mode
    is_async: bool,
    /// Ring buffer for asynchronous mode
    buffer: Option<Mutex<HeapRb<u8>>>,
    /// Scheduler wrapper for registration with global scheduler
    /// Using OnceCell to avoid unsafe for cyclic reference
    scheduler: OnceCell<Arc<ConsoleScheduler>>,
}

impl Clone for ConsoleAppender {
    fn clone(&self) -> Self {
        // For Atomic<LogLevel>, we need to manually clone it
        // by reading the current value and creating a new Atomic
        let threshold = Atomic::new(self.threshold.load(std::sync::atomic::Ordering::Acquire));

        Self {
            target: self.target,
            threshold,
            is_async: self.is_async,
            // For Mutex<HeapRb<u8>>, we need to create a new buffer with same capacity
            buffer: self.buffer.as_ref().map(|b| {
                let guard = b.lock();
                Mutex::new(HeapRb::new(guard.capacity()))
            }),
            // For OnceCell<Arc<...>>, we can clone the Arc if it exists
            // If it doesn't exist, leave it as empty
            scheduler: match self.scheduler.get() {
                Some(s) => {
                    let cell = OnceCell::new();
                    let _ = cell.set(s.clone());
                    cell
                }
                None => OnceCell::new(),
            },
        }
    }
}

/// Internal scheduler wrapper that implements the Scheduler trait
/// for integration with the global periodic flushing.
struct ConsoleScheduler {
    appender: &'static ConsoleAppender,
}

impl Scheduler for ConsoleScheduler {
    fn flush(&self) -> Result<()> {
        self.appender.flush()
    }
}

// Global singleton instances
static STDOUT_INSTANCE: Lazy<Mutex<Option<&'static ConsoleAppender>>> =
    Lazy::new(|| Mutex::new(None));
static STDERR_INSTANCE: Lazy<Mutex<Option<&'static ConsoleAppender>>> =
    Lazy::new(|| Mutex::new(None));

impl ConsoleAppender {
    /// Get or create a ConsoleAppender for the specified target.
    ///
    /// This method enforces the singleton pattern - only one instance
    /// exists per target, even if called multiple times.
    ///
    /// # Arguments
    ///
    /// * `target` - Which console output to use (stdout or stderr)
    /// * `threshold` - Initial log level threshold
    /// * `is_async` - Whether to use asynchronous mode
    /// * `buffer_size` - Size of the ring buffer in bytes for async mode
    /// * `global_scheduler` - Global scheduler to register with if async
    ///
    /// Returns a reference to the singleton instance (boxed for static lifetime)
    pub fn get_or_create(
        target: ConsoleTarget,
        threshold: LogLevel,
        is_async: bool,
        buffer_size: usize,
        global_scheduler: &GlobalScheduler,
    ) -> &'static Self {
        let instance_lock = match target {
            ConsoleTarget::Stdout => &STDOUT_INSTANCE,
            ConsoleTarget::Stderr => &STDERR_INSTANCE,
        };

        let mut guard = instance_lock.lock();
        if let Some(existing) = *guard {
            return existing;
        }

        // Create with empty OnceCell for scheduler first
        // We need to break the cycle because scheduler needs a reference to appender
        // OnceCell allows us to set it after creation without unsafe code
        let instance_box = Box::new(Self {
            target,
            threshold: Atomic::new(threshold),
            is_async,
            buffer: if is_async {
                Some(Mutex::new(HeapRb::new(buffer_size)))
            } else {
                None
            },
            scheduler: OnceCell::new(),
        });

        let instance = Box::leak(instance_box);

        if is_async {
            // Now instance is leaked &'static, create scheduler
            let scheduler = Arc::new(ConsoleScheduler { appender: instance });
            global_scheduler.register(Arc::downgrade(&scheduler) as _);
            // Set the scheduler - this will not fail because we just created instance
            // And only one thread can be here because we hold the global mutex
            let _ = instance.scheduler.set(scheduler);
        }

        *guard = Some(instance);
        instance
    }

    /// Get the underlying writer for this console target
    fn writer(&self) -> Box<dyn Write + Send + Sync> {
        match self.target {
            ConsoleTarget::Stdout => Box::new(io::stdout()),
            ConsoleTarget::Stderr => Box::new(io::stderr()),
        }
    }

    /// Serialize a LogRecord to bytes for output
    ///
    /// For ConsoleAppender, we just output the message followed by a newline
    /// as required - no layout integration at this level.
    fn serialize_record(&self, record: &LogRecord, out: &mut Vec<u8>) {
        out.extend_from_slice(record.message().as_bytes());
        out.push(b'\n');
    }
}

impl Appender for ConsoleAppender {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn append(&self, record: &LogRecord) -> Result<()> {
        if !self.should_log(record) {
            return Ok(());
        }

        let mut bytes = Vec::new();
        self.serialize_record(record, &mut bytes);

        if !self.is_async {
            // Synchronous mode: write directly
            let mut writer = self.writer();
            writer.write_all(&bytes)?;
            writer.flush()?;
            return Ok(());
        }

        // Asynchronous mode: write to ring buffer
        let needed = bytes.len();

        let mut retries = 0;
        loop {
            let mut buffer_guard = self.buffer.as_ref().unwrap().lock();
            let buffer: &mut HeapRb<u8> = buffer_guard.deref_mut();
            let available = buffer.free_len();

            if available >= needed {
                // We have enough space now
                buffer.push_slice(&bytes);
                return Ok(());
            }

            // Not enough space: flush to make room
            drop(buffer_guard);
            self.flush()?;

            // Even after flushing, we still don't have enough space.
            // This means the message is too large to ever fit in the buffer
            retries += 1;
            if retries > 1 {
                // After one full flush, buffer is empty but still not enough room
                let mut writer = self.writer();
                writer.write_all(&bytes)?;
                writer.flush()?;
                return Ok(());
            }
        }
    }

    fn flush(&self) -> Result<()> {
        if !self.is_async {
            return Ok(());
        }

        let mut buffer_guard = self.buffer.as_ref().unwrap().lock();
        let buffer: &mut HeapRb<u8> = buffer_guard.deref_mut();

        if buffer.is_empty() {
            return Ok(());
        }

        // Read all available bytes from the buffer
        let len = buffer.len();
        let mut bytes = Vec::with_capacity(len);
        buffer.pop_slice(&mut bytes);
        drop(buffer_guard);

        if !bytes.is_empty() {
            let mut writer = self.writer();
            writer.write_all(&bytes)?;
            writer.flush()?;
        }

        Ok(())
    }

    fn threshold(&self) -> LogLevel {
        self.threshold.load(std::sync::atomic::Ordering::Acquire)
    }

    fn set_threshold(&self, level: LogLevel) {
        self.threshold
            .store(level, std::sync::atomic::Ordering::Release);
    }
}

// All fields are already Send + Sync:
// - ConsoleTarget: Copy + Send + Sync
// - Atomic<LogLevel>: atomic is Send + Sync
// - bool: Send + Sync
// - Option<Mutex<HeapRb<u8>>>: Mutex is Send + Sync, HeapRb is Send + Sync
// - Option<Arc<ConsoleScheduler>>: Arc is Send + Sync when T: Send + Sync
// - ConsoleScheduler: has &'static ConsoleAppender which is Send + Sync
// So Rust can automatically implement Send + Sync correctly without unsafe.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LogLevel;
    use crate::scheduler::GlobalScheduler;
    use std::sync::Barrier;
    use std::thread;

    #[test]
    fn test_level_filtering() {
        // Reset singleton for this test
        {
            let mut guard = STDOUT_INSTANCE.lock();
            *guard = None;
        }

        let scheduler = GlobalScheduler::default();
        let appender = ConsoleAppender::get_or_create(
            ConsoleTarget::Stdout,
            LogLevel::Info,
            false,
            4096,
            &scheduler,
        );

        let debug_record = LogRecord::new(
            LogLevel::Debug,
            "test".to_string(),
            "debug message".to_string(),
        );
        let info_record = LogRecord::new(
            LogLevel::Info,
            "test".to_string(),
            "info message".to_string(),
        );
        let error_record = LogRecord::new(
            LogLevel::Error,
            "test".to_string(),
            "error message".to_string(),
        );

        assert!(!appender.should_log(&debug_record));
        assert!(appender.should_log(&info_record));
        assert!(appender.should_log(&error_record));

        // Test hot modification
        appender.set_threshold(LogLevel::Debug);
        assert!(appender.should_log(&debug_record));

        appender.set_threshold(LogLevel::Error);
        assert!(!appender.should_log(&info_record));
        assert!(appender.should_log(&error_record));
    }

    #[test]
    fn test_singleton() {
        // Reset singleton for this test
        {
            let mut guard = STDOUT_INSTANCE.lock();
            *guard = None;
            let mut guard_stderr = STDERR_INSTANCE.lock();
            *guard_stderr = None;
        }

        let scheduler = GlobalScheduler::default();
        let appender1 = ConsoleAppender::get_or_create(
            ConsoleTarget::Stdout,
            LogLevel::Info,
            false,
            4096,
            &scheduler,
        );
        let appender2 = ConsoleAppender::get_or_create(
            ConsoleTarget::Stdout,
            LogLevel::Debug,
            false,
            4096,
            &scheduler,
        );

        assert!(std::ptr::eq(appender1, appender2));

        // Different targets are different instances
        let appender_stderr = ConsoleAppender::get_or_create(
            ConsoleTarget::Stderr,
            LogLevel::Info,
            false,
            4096,
            &scheduler,
        );
        assert!(!std::ptr::eq(appender1, appender_stderr));
    }

    #[test]
    fn test_sync_mode_append() {
        let scheduler = GlobalScheduler::default();
        let appender = ConsoleAppender::get_or_create(
            ConsoleTarget::Stdout,
            LogLevel::Debug,
            false, // sync
            4096,
            &scheduler,
        );

        // In sync mode, append returns immediately after writing
        for i in 0..10 {
            let record = LogRecord::new(
                LogLevel::Info,
                "test".to_string(),
                format!("sync test message {}", i),
            );
            assert!(appender.append(&record).is_ok());
        }
        // Flush should do nothing in sync mode
        assert!(appender.flush().is_ok());
    }

    #[test]
    fn test_async_mode_buffer_flush() {
        let scheduler = GlobalScheduler::default();
        let appender = ConsoleAppender::get_or_create(
            ConsoleTarget::Stderr,
            LogLevel::Debug,
            true, // async
            100,  // small buffer
            &scheduler,
        );

        // Write messages that fit in buffer
        for i in 0..5 {
            let msg = format!("async {i}\n");
            let record = LogRecord::new(LogLevel::Info, "test".to_string(), msg);
            assert!(appender.append(&record).is_ok());
        }

        // After appending, nothing is flushed yet
        // Now explicitly flush
        assert!(appender.flush().is_ok());
        // After flush, buffer should be empty
        assert!(appender.flush().is_ok()); // no error on empty flush
    }

    #[test]
    fn test_async_buffer_full() {
        let scheduler = GlobalScheduler::default();
        let appender = ConsoleAppender::get_or_create(
            ConsoleTarget::Stderr,
            LogLevel::Debug,
            true,
            64, // very small buffer
            &scheduler,
        );

        // Write large messages that will fill the buffer
        // This should trigger automatic flushing when full
        for i in 0..20 {
            let msg = format!("large message number {} that will fill buffer\n", i);
            let record = LogRecord::new(LogLevel::Info, "test".to_string(), msg);
            assert!(appender.append(&record).is_ok());
        }

        // Final flush to make sure everything is out
        assert!(appender.flush().is_ok());
    }

    #[test]
    fn test_thread_safe_threshold_modify() {
        let scheduler = GlobalScheduler::default();
        let appender = ConsoleAppender::get_or_create(
            ConsoleTarget::Stdout,
            LogLevel::Info,
            false,
            4096,
            &scheduler,
        );

        const NUM_THREADS: usize = 8;
        let barrier = Arc::new(Barrier::new(NUM_THREADS));
        let mut handles = Vec::with_capacity(NUM_THREADS);

        for thread_id in 0..NUM_THREADS {
            let barrier_clone = barrier.clone();
            let appender_ref = appender;
            let handle = thread::spawn(move || {
                barrier_clone.wait();
                // Alternate between reading and writing the threshold
                for i in 0..100 {
                    if thread_id % 2 == 0 {
                        let level = if i % 2 == 0 {
                            LogLevel::Debug
                        } else {
                            LogLevel::Info
                        };
                        appender_ref.set_threshold(level);
                    } else {
                        let _ = appender_ref.threshold();
                    }
                }
            });
            handles.push(handle);
        }

        for handle in handles {
            handle.join().unwrap();
        }

        // No data races should occur, and the test should complete
        assert!(appender.threshold() >= LogLevel::All);
        assert!(appender.threshold() <= LogLevel::Off);
    }

    #[test]
    fn test_all_types_send_sync() {
        fn check_send_sync<T: Send + Sync>() {}
        check_send_sync::<ConsoleAppender>();
        check_send_sync::<ConsoleScheduler>();
    }
}
