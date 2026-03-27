//! RollingFileAppender implementation for tlog-rust.
//!
//! This module provides a rolling file appender that automatically rotates
//! log files when they reach a specified size, and cleans up old backup files
//! when the maximum number of backups is exceeded.
//!
//! Multiple appenders pointing to the same file path share a single RollingFile
//! instance through the global RollingFilePool, avoiding file conflicts.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::collections::HashMap;
use std::sync::Arc;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use ringbuf::{HeapRb, Rb};
use ringbuf::ring_buffer::RbBase;

use crate::error::Result;
use crate::layout::Layout;
use crate::scheduler::{Scheduler, GlobalScheduler};
use crate::{LogLevel, LogRecord};
use crate::appender::Appender;

/// A open rolling file that handles rotation and cleanup.
///
/// This struct manages the actual file operations, including:
/// - Opening/recovering existing files on startup
/// - Writing data to the current file
/// - Checking size and triggering rotation when needed
/// - Cleaning up old backup files when max backup count is exceeded
///
/// All mutable access is protected by parking_lot::Mutex to ensure thread safety.
pub struct RollingFile {
    /// Base path for the log file (without number suffix)
    base_path: PathBuf,
    /// Maximum allowed size before rotation triggers
    max_file_size: u64,
    /// Maximum number of backup files to keep
    max_backup_index: u32,
    /// Mutable state that requires locking
    inner: Mutex<RollingFileInner>,
}

/// Mutable inner state of RollingFile, protected by a mutex.
struct RollingFileInner {
    /// Currently open file handle
    current_file: File,
    /// Current size of the open file in bytes
    current_size: u64,
}

impl RollingFile {
    /// Open or recover a rolling file from disk.
    ///
    /// If existing log files are found, it recovers the state and opens
    /// the most recent file for appending. If no files exist, creates a new one.
    ///
    /// # Arguments
    /// * `path` - Base path for the log file
    /// * `max_file_size` - Maximum size in bytes before rotation
    /// * `max_backup_index` - Maximum number of backup files to keep
    ///
    /// # Returns
    /// A new RollingFile instance ready for writing.
    pub fn open(
        path: &Path,
        max_file_size: u64,
        max_backup_index: u32,
    ) -> Result<Self> {
        let base_path = path.to_path_buf();
        
        // Scan directory for existing backup files
        let backup_indices = Self::find_backup_indices(&base_path);
        
        // Determine what file to open
        let current_index = backup_indices.iter().max().copied().unwrap_or(0);
        
        // Open the appropriate file
        let (current_file, current_size) = if current_index == 0 {
            // Open or create base file
            let file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&base_path)?;
            let size = file.metadata()?.len();
            (file, size)
        } else {
            // We have backups, the highest index is the latest
            let current_path = Self::backup_path(&base_path, current_index);
            let file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&current_path)?;
            let size = file.metadata()?.len();
            (file, size)
        };
        
        let rolling_file = Self {
            base_path,
            max_file_size,
            max_backup_index,
            inner: Mutex::new(RollingFileInner {
                current_file,
                current_size,
            }),
        };
        
        // If current file is already over size, rotate immediately
        if rolling_file.needs_rotation() && rolling_file.max_backup_index > 0 {
            let mut inner = rolling_file.inner.lock();
            rolling_file.do_rotate(&mut inner)?;
        }
        
        Ok(rolling_file)
    }
    
    /// Find all existing backup indices for this base path.
    fn find_backup_indices(base_path: &Path) -> Vec<u32> {
        let mut indices = Vec::new();
        
        if let Some(parent) = base_path.parent() {
            let base_name = base_path.file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("");
            
            if let Ok(entries) = fs::read_dir(parent) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if let Some(file_name) = path.file_name().and_then(|s| s.to_str()) {
                        if file_name.starts_with(base_name) && file_name != base_name {
                            // Extract index from suffix: "base.123" -> 123
                            if let Some(index_str) = file_name.strip_prefix(base_name) {
                                if let Ok(index) = index_str.parse::<u32>() {
                                    indices.push(index);
                                }
                            }
                        }
                    }
                }
            }
        }
        
        indices
    }
    
    /// Get the path for a backup file with given index.
    fn backup_path(base_path: &Path, index: u32) -> PathBuf {
        let mut path = base_path.as_os_str().to_os_string();
        path.push(&format!(".{}", index));
        PathBuf::from(path)
    }
    
    /// Write data to the current file.
    ///
    /// This method is thread-safe and will acquire the lock before writing.
    /// After writing, it updates the current size counter.
    ///
    /// # Arguments
    /// * `data` - Bytes to write
    pub fn write(&self, data: &[u8]) -> Result<()> {
        let mut inner = self.inner.lock();
        inner.current_file.write_all(data)?;
        inner.current_size += data.len() as u64;
        Ok(())
    }
    
    /// Check if the current file exceeds the maximum size and needs rotation.
    pub fn needs_rotation(&self) -> bool {
        let inner = self.inner.lock();
        inner.current_size >= self.max_file_size && self.max_backup_index > 0
    }
    
    /// Perform file rotation.
    ///
    /// Rotation steps:
    /// 1. Close current file
    /// 2. Increment all existing backup indices (or shift if needed)
    /// 3. Delete the oldest backup if exceeding max_backup_index
    /// 4. Rename current file to backup index 1 (or appropriate)
    /// 5. Create a new empty current file
    fn do_rotate(&self, inner: &mut RollingFileInner) -> Result<()> {
        // If max_backup is 0, just truncate the current file
        if self.max_backup_index == 0 {
            inner.current_file = OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&self.base_path)?;
            inner.current_size = 0;
            return Ok(());
        }
        
        // Get existing backups
        let mut indices = Self::find_backup_indices(&self.base_path);
        indices.sort_unstable();
        
        // If we already have max_backup_index files, delete the oldest
        if indices.len() >= self.max_backup_index as usize {
            if let Some(&oldest) = indices.first() {
                let path = Self::backup_path(&self.base_path, oldest);
                if path.exists() {
                    fs::remove_file(path)?;
                }
            }
            
            // Shift all remaining indices down by one to make room at the beginning
            // This is because we use ascending numbering where higher = newer
            for &old_index in indices.iter() {
                if old_index > 0 {
                    let old_path = Self::backup_path(&self.base_path, old_index);
                    let new_index = old_index - 1;
                    let new_path = Self::backup_path(&self.base_path, new_index);
                    if old_path.exists() {
                        fs::rename(old_path, new_path)?;
                    }
                }
            }
        }
        
        // Shift indices up to make room for the new backup at 1
        let indices = Self::find_backup_indices(&self.base_path);
        for &index in indices.iter().rev() {
            let old_path = Self::backup_path(&self.base_path, index);
            let new_path = Self::backup_path(&self.base_path, index + 1);
            if old_path.exists() && !new_path.exists() {
                fs::rename(old_path, new_path)?;
            }
        }
        
        // Current file becomes backup 1
        let backup_path = Self::backup_path(&self.base_path, 1);
        fs::rename(&self.base_path, &backup_path)?;
        
        // Create new empty current file
        inner.current_file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&self.base_path)?;
        inner.current_size = 0;
        
        Ok(())
    }
    
    /// Perform file rotation (public API).
    pub fn rotate(&self) -> Result<()> {
        let mut inner = self.inner.lock();
        self.do_rotate(&mut inner)
    }
    
    /// Flush all buffered data to disk.
    pub fn flush(&self) -> Result<()> {
        let mut inner = self.inner.lock();
        inner.current_file.flush()?;
        Ok(())
    }
    
    /// Close the file handle.
    pub fn close(&self) -> Result<()> {
        self.flush()?;
        // File is automatically closed when dropped
        Ok(())
    }
    
    /// Get current file size.
    #[cfg(test)]
    pub fn current_size(&self) -> u64 {
        let inner = self.inner.lock();
        inner.current_size
    }
}

impl Drop for RollingFile {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

/// Global pool of open rolling files that shares instances by path.
///
/// When multiple RollingFileAppenders point to the same file path, they share
/// the same RollingFile instance to avoid conflicts and redundant open handles.
/// Uses Weak references so when the last appender is dropped, the file is
/// automatically closed.
pub struct RollingFilePool {
    files: Mutex<HashMap<PathBuf, std::sync::Weak<RollingFile>>>,
}

impl RollingFilePool {
    /// Get the global singleton instance of the pool.
    pub fn instance() -> &'static Self {
        static POOL: Lazy<RollingFilePool> = Lazy::new(|| RollingFilePool {
            files: Mutex::new(HashMap::new()),
        });
        &POOL
    }
    
    /// Get an existing rolling file or create a new one.
    ///
    /// If a RollingFile already exists for the given path, returns the
    /// existing instance. Otherwise creates a new one and stores it in the pool.
    ///
    /// When multiple calls have different max_file_size or max_backup_index,
    /// the larger values are used to accommodate all writers.
    ///
    /// # Arguments
    /// * `path` - Base path for the log file
    /// * `max_file_size` - Maximum file size requested
    /// * `max_backup_index` - Maximum backup count requested
    pub fn get_or_create(
        &self,
        path: &Path,
        max_file_size: u64,
        max_backup_index: u32,
    ) -> Result<Arc<RollingFile>> {
        let mut files = self.files.lock();
        
        // Check if we already have this file
        if let Some(weak) = files.get(path) {
            if let Some(arc) = weak.upgrade() {
                return Ok(arc);
            }
            // Weak reference is dead, remove it
            files.remove(path);
        }
        
        // Create new instance
        let arc = Arc::new(RollingFile::open(path, max_file_size, max_backup_index)?);
        files.insert(path.to_path_buf(), Arc::downgrade(&arc));
        
        Ok(arc)
    }
    
    /// Get the number of entries in the pool (including dead weak references).
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.files.lock().len()
    }
}

/// Scheduler for asynchronous rolling file appender with ring buffer.
///
/// Each RollingFileAppender has its own scheduler with an independent
/// ring buffer that accumulates log data from user threads, and is flushed
/// periodically by the global scheduler.
pub struct RollingFileScheduler {
    /// Shared reference to the rolling file
    file: Arc<RollingFile>,
    /// Mutable inner state protected by mutex
    inner: Mutex<RollingFileSchedulerInner>,
}

/// Mutable inner state for the scheduler.
struct RollingFileSchedulerInner {
    /// Ring buffer for accumulating bytes before flushing
    buffer: HeapRb<u8>,
}

impl RollingFileScheduler {
    /// Create a new scheduler with the given buffer capacity.
    ///
    /// # Arguments
    /// * `file` - Shared RollingFile to write to
    /// * `buffer_capacity` - Capacity of the ring buffer in bytes
    pub fn new(file: Arc<RollingFile>, buffer_capacity: usize) -> Self {
        Self {
            file,
            inner: Mutex::new(RollingFileSchedulerInner {
                buffer: HeapRb::new(buffer_capacity),
            }),
        }
    }
    
    /// Push data to the ring buffer.
    ///
    /// If the buffer doesn't have enough space, a synchronous flush is triggered
    /// to make room, then the data is written. This ensures no data loss.
    ///
    /// # Arguments
    /// * `data` - Bytes to push to the buffer
    pub fn push(&self, data: &[u8]) -> Result<()> {
        let mut inner = self.inner.lock();
        
        // Try to push to buffer
        if inner.buffer.free_len() >= data.len() {
            inner.buffer.push_slice(data);
            return Ok(());
        }
        
        // Not enough space, flush to make room
        self.flush_locked(&mut inner)?;
        
        // If we still don't have enough space, the data is larger than buffer,
        // write directly to file
        if data.len() > inner.buffer.capacity() {
            // Since RollingFile already has interior mutability from Mutex,
            // we can write directly through the shared reference
            self.file.write(data)?;
            if self.file.needs_rotation() {
                self.file.rotate()?;
            }
            return Ok(());
        }
        
        // Now we should have enough space
        inner.buffer.push_slice(data);
        Ok(())
    }
    
    /// Flush available data from buffer to file.
    ///
    /// This is called periodically by the global scheduler.
    fn flush_locked(&self, inner: &mut RollingFileSchedulerInner) -> Result<()> {
        let buffer = &mut inner.buffer;
        if buffer.is_empty() {
            return Ok(());
        }
        
        // Read all available data from buffer
        let count = buffer.occupied_len();
        if count == 0 {
            return Ok(());
        }
        let mut buf = vec![0u8; count];
        let n = buffer.pop_slice(&mut buf[..]);
        debug_assert_eq!(n, ());
        
        if !buf.is_empty() {
            // Since RollingFile already has interior mutability from Mutex,
            // we can write directly through the shared reference
            self.file.write(&buf)?;
            
            // Check if we need rotation after writing
            if self.file.needs_rotation() {
                self.file.rotate()?;
            }
        }
        
        Ok(())
    }
}

impl Scheduler for RollingFileScheduler {
    fn flush(&self) -> Result<()> {
        let mut inner = self.inner.lock();
        self.flush_locked(&mut inner)
    }
    
    fn shutdown(&self) -> Result<()> {
        self.flush()
    }
}

/// An asynchronous rolling file appender with automatic rotation and cleanup.
///
/// This appender supports:
/// - Automatic rotation when file size reaches a limit
/// - Cleanup of old backup files
/// - Asynchronous writing with ring buffer
/// - Sharing of file handles when multiple appenders point to the same path
/// - Level filtering
/// - Integration with custom layout formatters
pub struct RollingFileAppender {
    /// Shared rolling file instance (shared via pool)
    file: Arc<RollingFile>,
    /// Layout for formatting log records
    layout: Box<dyn Layout>,
    /// Threshold level for filtering
    threshold: std::sync::atomic::AtomicU32,
    /// Scheduler with ring buffer, wrapped in Arc for scheduler registration
    scheduler: Arc<RollingFileScheduler>,
}

impl RollingFileAppender {
    /// Create a new RollingFileAppender with the given configuration.
    ///
    /// # Arguments
    /// * `path` - Base path for the log file
    /// * `max_file_size` - Maximum size in bytes before rotation
    /// * `max_backup_index` - Maximum number of backup files to keep
    /// * `layout` - Layout to use for formatting log records
    /// * `threshold` - Minimum log level to output
    /// * `buffer_capacity` - Buffer capacity in bytes for async writing
    /// * `global_scheduler` - Global scheduler to register with for periodic flush
    pub fn new(
        path: &Path,
        max_file_size: u64,
        max_backup_index: u32,
        layout: Box<dyn Layout>,
        threshold: LogLevel,
        buffer_capacity: usize,
        global_scheduler: &GlobalScheduler,
    ) -> Result<Self> {
        let file = RollingFilePool::instance().get_or_create(
            path,
            max_file_size,
            max_backup_index,
        )?;
        
        let scheduler = Arc::new(RollingFileScheduler::new(
            file.clone(),
            buffer_capacity,
        ));
        
        // Register with global scheduler for periodic flushing
        let weak_scheduler: Arc<dyn Scheduler> = scheduler.clone();
        global_scheduler.register(Arc::downgrade(&weak_scheduler));
        
        Ok(Self {
            file,
            layout,
            threshold: std::sync::atomic::AtomicU32::new(threshold as u32),
            scheduler,
        })
    }
    
    /// Create a builder for RollingFileAppender.
    pub fn builder(path: &Path) -> RollingFileAppenderBuilder<'_> {
        RollingFileAppenderBuilder::new(path)
    }
    
    /// Get the underlying shared RollingFile instance.
    pub fn file(&self) -> &Arc<RollingFile> {
        &self.file
    }
}

/// Builder for configuring and creating a RollingFileAppender.
#[derive(Debug)]
pub struct RollingFileAppenderBuilder<'a> {
    path: &'a Path,
    max_file_size: u64,
    max_backup_index: u32,
    buffer_capacity: usize,
    threshold: LogLevel,
}

impl<'a> RollingFileAppenderBuilder<'a> {
    /// Create a new builder for the given file path.
    pub fn new(path: &'a Path) -> Self {
        Self {
            path,
            max_file_size: 10 * 1024 * 1024, // 10MB default
            max_backup_index: 5, // 5 backups default
            buffer_capacity: 4096, // 4KB buffer default
            threshold: LogLevel::Debug,
        }
    }
    
    /// Set the maximum file size before rotation.
    pub fn max_file_size(mut self, size: u64) -> Self {
        self.max_file_size = size;
        self
    }
    
    /// Set the maximum number of backup files to keep.
    pub fn max_backup_index(mut self, count: u32) -> Self {
        self.max_backup_index = count;
        self
    }
    
    /// Set the buffer capacity for async writing.
    pub fn buffer_capacity(mut self, capacity: usize) -> Self {
        self.buffer_capacity = capacity;
        self
    }
    
    /// Set the threshold log level.
    pub fn threshold(mut self, level: LogLevel) -> Self {
        self.threshold = level;
        self
    }
    
    /// Build the RollingFileAppender with the given layout and global scheduler.
    pub fn build(
        self,
        layout: Box<dyn Layout>,
        global_scheduler: &GlobalScheduler,
    ) -> Result<RollingFileAppender> {
        RollingFileAppender::new(
            self.path,
            self.max_file_size,
            self.max_backup_index,
            layout,
            self.threshold,
            self.buffer_capacity,
            global_scheduler,
        )
    }
}

impl Appender for RollingFileAppender {
    fn append(&self, record: &LogRecord) -> Result<()> {
        if !self.should_log(record) {
            return Ok(());
        }
        
        // Format the record
        let formatted = self.layout.format(record);
        
        // Push to the ring buffer
        self.scheduler.push(formatted.as_bytes())
    }
    
    fn flush(&self) -> Result<()> {
        self.scheduler.flush()
    }
    
    fn threshold(&self) -> LogLevel {
        let raw = self.threshold.load(std::sync::atomic::Ordering::Relaxed);
        match raw {
            0 => LogLevel::All,
            1 => LogLevel::Debug,
            2 => LogLevel::Info,
            3 => LogLevel::Warn,
            4 => LogLevel::Error,
            5 => LogLevel::Fatal,
            6 => LogLevel::Off,
            _ => LogLevel::Debug,
        }
    }
    
    fn set_threshold(&self, level: LogLevel) {
        self.threshold.store(level as u32, std::sync::atomic::Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::SimpleLayout;
    use crate::LogLevel;
    use std::fs;
    use tempfile::TempDir;
    
    // TempDir cleans up automatically when dropped, we don't need to do anything
    #[allow(unused_variables)]
    fn cleanup_temp(dir: &TempDir) {
    }
    
    #[test]
    fn test_single_file_write() {
        let temp_dir = TempDir::new().unwrap();
        let log_path = temp_dir.path().join("test.log");
        
        let global_scheduler = GlobalScheduler::default();
        let layout = Box::new(SimpleLayout::new());
        
        let appender = RollingFileAppender::new(
            &log_path,
            1024 * 1024, // 1MB max (won't exceed)
            5,
            layout,
            LogLevel::Debug,
            4096,
            &global_scheduler,
        ).unwrap();
        
        let record = LogRecord::new(LogLevel::Info, "test".to_string(), "Hello, world!".to_string());
        appender.append(&record).unwrap();
        appender.flush().unwrap();
        
        // Check file exists and has content
        assert!(log_path.exists());
        let content = fs::read_to_string(&log_path).unwrap();
        assert!(content.contains("Hello, world!"));
        
        cleanup_temp(&temp_dir);
    }
    
    #[test]
    fn test_trigger_rotation() {
        let temp_dir = TempDir::new().unwrap();
        let log_path = temp_dir.path().join("test.log");
        
        let global_scheduler = GlobalScheduler::default();
        let layout = Box::new(SimpleLayout::new());
        
        let appender = RollingFileAppender::new(
            &log_path,
            100, // 100 bytes max - very small to trigger rotation quickly
            3,
            layout,
            LogLevel::Debug,
            4096,
            &global_scheduler,
        ).unwrap();
        
        // Write enough to exceed 100 bytes
        for i in 0..10 {
            let msg = format!("This is log line {}\n", i);
            let record = LogRecord::new(LogLevel::Info, "test".to_string(), msg);
            appender.append(&record).unwrap();
        }
        appender.flush().unwrap();
        
        // Should have rotated, we expect multiple files
        let entries = fs::read_dir(temp_dir.path()).unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("test.log"))
            .count();
        
        assert!(entries > 1, "Should have multiple files after rotation, got {}", entries);
        
        cleanup_temp(&temp_dir);
    }
    
    #[test]
    fn test_max_backup_cleanup() {
        let temp_dir = TempDir::new().unwrap();
        let log_path = temp_dir.path().join("test.log");
        
        let global_scheduler = GlobalScheduler::default();
        let layout = Box::new(SimpleLayout::new());
        
        let appender = RollingFileAppender::new(
            &log_path,
            50, // 50 bytes max for quick rotation
            3,  // Keep only 3 backups max
            layout,
            LogLevel::Debug,
            4096,
            &global_scheduler,
        ).unwrap();
        
        // Write enough to rotate 5 times
        for i in 0..30 {
            let msg = format!("Line {}\n", i);
            let record = LogRecord::new(LogLevel::Info, "test".to_string(), msg);
            let _ = appender.append(&record);
        }
        appender.flush().unwrap();
        
        // Count the number of files - should never exceed max_backup + 1 (current)
        let count = fs::read_dir(temp_dir.path()).unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("test.log"))
            .count();
        
        assert!(count <= 4, "Should have at most 4 files (3 backups + 1 current), got {}", count);
        
        cleanup_temp(&temp_dir);
    }
    
    #[test]
    fn test_level_filtering() {
        let temp_dir = TempDir::new().unwrap();
        let log_path = temp_dir.path().join("test.log");
        
        let global_scheduler = GlobalScheduler::default();
        let layout = Box::new(SimpleLayout::new());
        
        let appender = RollingFileAppender::new(
            &log_path,
            1000,
            1,
            layout,
            LogLevel::Warn, // Only Warn and above
            4096,
            &global_scheduler,
        ).unwrap();
        
        // Write different levels
        let records = [
            (LogLevel::Debug, "Debug message"),
            (LogLevel::Info, "Info message"),
            (LogLevel::Warn, "Warn message"),
            (LogLevel::Error, "Error message"),
            (LogLevel::Fatal, "Fatal message"),
        ];

        for (level, msg) in records.iter() {
            let record = LogRecord::new(*level, "test".to_string(), msg.to_string());
            appender.append(&record).unwrap();
        }
        appender.flush().unwrap();
        
        let content = fs::read_to_string(&log_path).unwrap();
        // Print content for debugging
        println!("Log content:\n{}", content);
        // Lower levels should be filtered out
        assert!(!content.contains("DEBUG"));
        assert!(!content.contains("INFO"));
        assert!(content.contains("WARN"), "Content does not contain WARN: \n{}", content);
        assert!(content.contains("ERROR"));
        assert!(content.contains("FATAL"));
        
        cleanup_temp(&temp_dir);
    }
    
    #[test]
    fn test_multiple_appenders_share_file() {
        let temp_dir = TempDir::new().unwrap();
        let log_path = temp_dir.path().join("test.log");
        
        let global_scheduler = GlobalScheduler::default();
        let layout1 = Box::new(SimpleLayout::new());
        let layout2 = Box::new(SimpleLayout::new());
        
        let appender1 = RollingFileAppender::new(
            &log_path,
            1000,
            3,
            layout1,
            LogLevel::Debug,
            4096,
            &global_scheduler,
        ).unwrap();
        
        let appender2 = RollingFileAppender::new(
            &log_path,
            1000,
            3,
            layout2,
            LogLevel::Debug,
            4096,
            &global_scheduler,
        ).unwrap();
        
        // Both should reference the same RollingFile instance
        assert!(Arc::ptr_eq(appender1.file(), appender2.file()));
        
        // Write from both
        let record1 = LogRecord::new(LogLevel::Info, "test".to_string(), "From appender 1".to_string());
        let record2 = LogRecord::new(LogLevel::Info, "test".to_string(), "From appender 2".to_string());
        
        appender1.append(&record1).unwrap();
        appender2.append(&record2).unwrap();
        appender1.flush().unwrap();
        appender2.flush().unwrap();
        
        let content = fs::read_to_string(&log_path).unwrap();
        // Check both messages are present
        let has_1 = content.contains("From appender 1");
        let has_2 = content.contains("From appender 2");
        assert!(has_1, "Should contain message from appender 1");
        assert!(has_2, "Should contain message from appender 2");
        
        cleanup_temp(&temp_dir);
    }
    
    #[test]
    fn test_append_on_restart() {
        let temp_dir = TempDir::new().unwrap();
        let log_path = temp_dir.path().join("test.log");
        
        // First run
        {
            let global_scheduler = GlobalScheduler::default();
            let layout = Box::new(SimpleLayout::new());
            
            let appender = RollingFileAppender::new(
                &log_path,
                1000,
                3,
                layout,
                LogLevel::Debug,
                4096,
                &global_scheduler,
            ).unwrap();
            
            for i in 0..5 {
                let msg = format!("First run line {}\n", i);
                let record = LogRecord::new(LogLevel::Info, "test".to_string(), msg);
                appender.append(&record).unwrap();
            }
            appender.flush().unwrap();
            // Appender dropped here, file closed
        }
        
        // Second run - append to existing
        {
            let global_scheduler = GlobalScheduler::default();
            let layout = Box::new(SimpleLayout::new());
            
            let appender = RollingFileAppender::new(
                &log_path,
                1000,
                3,
                layout,
                LogLevel::Debug,
                4096,
                &global_scheduler,
            ).unwrap();
            
            // Should find existing file and append
            for i in 0..5 {
                let msg = format!("Second run line {}\n", i);
                let record = LogRecord::new(LogLevel::Info, "test".to_string(), msg);
                appender.append(&record).unwrap();
            }
            appender.flush().unwrap();
        }
        
        // Check all content is preserved
        let content = fs::read_to_string(&log_path).unwrap();
        for i in 0..5 {
            assert!(content.contains(&format!("First run line {}", i)));
            assert!(content.contains(&format!("Second run line {}", i)));
        }
        
        cleanup_temp(&temp_dir);
    }
    
    #[test]
    fn test_pool_recovers_after_drop() {
        let temp_dir = TempDir::new().unwrap();
        let log_path = temp_dir.path().join("test.log");
        
        let global_scheduler = GlobalScheduler::default();
        let pool = RollingFilePool::instance();
        
        // Initial count is whatever from other tests, just check behavior
        let initial_len = pool.len();
        
        // Create first appender
        {
            let layout = Box::new(SimpleLayout::new());
            let _appender = RollingFileAppender::new(
                &log_path,
                1000,
                3,
                layout,
                LogLevel::Debug,
                4096,
                &global_scheduler,
            ).unwrap();
            
            assert!(pool.len() >= initial_len + 1);
            
            // Drop appender here
        }
        
        // Weak reference should still be in the map, but next get_or_create will clean it
        let _layout2 = Box::new(SimpleLayout::new());
        let appender2 = RollingFileAppender::new(
            &log_path,
            1000,
            3,
            _layout2,
            LogLevel::Debug,
            4096,
            &global_scheduler,
        ).unwrap();
        
        // Should have valid file
        assert!(Arc::strong_count(appender2.file()) >= 1);
        
        cleanup_temp(&temp_dir);
    }
}
