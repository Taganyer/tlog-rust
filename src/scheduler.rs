//! Global scheduler for periodic flushing of buffered appenders.
//!
//! This module provides a global scheduler that uses tokio for定时 scheduling
//! of asynchronous appenders, ensuring buffered logs are flushed periodically
//! even when no new logs are coming in.

use std::sync::{Weak, Arc};
use parking_lot::Mutex;
#[cfg(feature = "tokio-scheduler")]
use tokio::time::{Duration, interval};

use crate::error::{Result};

/// Trait for schedulable tasks that need periodic flushing.
///
/// Appenders that buffer log messages should implement this trait
/// to be scheduled by the global scheduler for periodic flushing.
pub trait Scheduler: Send + Sync {
    /// Invoked by GlobalScheduler to flush buffered logs.
    ///
    /// This method is called periodically to write any buffered
    /// log messages to the output destination.
    fn flush(&self) -> Result<()>;

    /// Called during shutdown to force flush all remaining data.
    ///
    /// The default implementation just calls `flush()`.
    fn shutdown(&self) -> Result<()> {
        self.flush()
    }
}

/// Global scheduler for scheduling asynchronous appenders with tokio.
///
/// This scheduler maintains a list of registered appender schedulers
/// and periodically flushes all of them. It uses Weak references so
/// that when an appender is dropped, it's automatically removed from
/// the scheduler during the next flush cycle.
pub struct GlobalScheduler {
    schedulers: Arc<Mutex<Vec<Weak<dyn Scheduler>>>>,
    flush_interval_ms: u64,
    #[cfg(feature = "tokio-scheduler")]
    handle: Option<tokio::task::JoinHandle<()>>,
    #[cfg(feature = "tokio-scheduler")]
    shutdown_tx: Option<tokio::sync::mpsc::Sender<()>>,
}

impl GlobalScheduler {
    /// Create a new GlobalScheduler with the given flush interval in milliseconds.
    ///
    /// The scheduler won't start automatically until `start()` is called
    /// when the tokio feature is enabled.
    pub fn new(flush_interval_ms: u64) -> Self {
        GlobalScheduler {
            schedulers: Arc::new(Mutex::new(Vec::new())),
            flush_interval_ms,
            #[cfg(feature = "tokio-scheduler")]
            handle: None,
            #[cfg(feature = "tokio-scheduler")]
            shutdown_tx: None,
        }
    }

    /// Register a scheduler to be periodically flushed.
    ///
    /// The scheduler holds a Weak reference, so when the scheduler
    /// is dropped, it will be automatically cleaned up.
    pub fn register(&self, scheduler: Weak<dyn Scheduler>) {
        let mut schedulers = self.schedulers.lock();
        schedulers.push(scheduler);
    }

    /// Remove a registered scheduler.
    ///
    /// Returns true if the scheduler was found and removed.
    pub fn unregister(&self, scheduler: &Weak<dyn Scheduler>) -> bool {
        let mut schedulers = self.schedulers.lock();
        let ptr_sched = scheduler.as_ptr();
        let original_len = schedulers.len();
        
        schedulers.retain(|s| !std::ptr::addr_eq(s.as_ptr(), ptr_sched));
        
        schedulers.len() < original_len
    }

    /// Flush all registered schedulers that are still alive.
    ///
    /// This method automatically cleans up dead weak references
    /// and flushes all remaining schedulers.
    pub fn flush_all(&self) -> Result<()> {
        let mut schedulers = self.schedulers.lock();
        let mut i = 0;
        
        while i < schedulers.len() {
            match schedulers[i].upgrade() {
                Some(sched) => {
                    let _ = sched.flush();
                    i += 1;
                }
                None => {
                    schedulers.remove(i);
                }
            }
        }
        
        Ok(())
    }

    /// Shutdown the scheduler and flush all remaining data.
    ///
    /// When tokio feature is enabled, this stops the background
    /// scheduling task and flushes all remaining schedulers.
    pub async fn shutdown(&mut self) -> Result<()> {
        #[cfg(feature = "tokio-scheduler")]
        {
            // Send shutdown signal
            if let Some(tx) = self.shutdown_tx.take() {
                let _ = tx.send(()).await;
            }

            // Wait for the background task to finish
            if let Some(handle) = self.handle.take() {
                let _ = handle.await;
            }
        }

        // Force flush all remaining schedulers
        let mut schedulers = self.schedulers.lock();
        for sched in schedulers.iter() {
            if let Some(sched) = sched.upgrade() {
                let _ = sched.shutdown();
            }
        }

        // Clear all schedulers
        schedulers.clear();

        Ok(())
    }

    /// Manually trigger a flush operation immediately.
    ///
    /// This can be used to wake up the scheduler and flush
    /// all buffers outside the normal periodic schedule.
    pub fn wake(&self) {
        self.flush_all().ok();
    }

    /// Start the background periodic scheduling task.
    ///
    /// This method only does something when the tokio feature
    /// is enabled. It spawns a background task that periodically
    /// flushes all registered schedulers.
    #[cfg(feature = "tokio-scheduler")]
    pub fn start(&mut self) {
        if self.handle.is_some() {
            // Already started
            return;
        }

        let (shutdown_tx, mut shutdown_rx) = tokio::sync::mpsc::channel(1);
        self.shutdown_tx = Some(shutdown_tx);

        let interval_ms = self.flush_interval_ms;
        let schedulers = self.schedulers.clone();

        let handle = tokio::spawn(async move {
            let mut interval = interval(Duration::from_millis(interval_ms));

            loop {
                tokio::select! {
                    _ = interval.tick() => {
                        // Clean up and flush all alive schedulers
                        let mut scheds = schedulers.lock();
                        let mut i = 0;
                        while i < scheds.len() {
                            match scheds[i].upgrade() {
                                Some(sched) => {
                                    let _ = sched.flush();
                                    i += 1;
                                }
                                None => {
                                    scheds.remove(i);
                                }
                            }
                        }
                        drop(scheds);
                    }
                    _ = shutdown_rx.recv() => {
                        // Received shutdown signal, exit
                        break;
                    }
                }
            }
        });

        self.handle = Some(handle);
    }

    /// Get the number of currently registered (including dead) schedulers.
    ///
    /// This is mainly used for testing purposes.
    pub fn len(&self) -> usize {
        self.schedulers.lock().len()
    }

    /// Check if the scheduler is empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Clone for GlobalScheduler {
    fn clone(&self) -> Self {
        GlobalScheduler {
            schedulers: self.schedulers.clone(),
            flush_interval_ms: self.flush_interval_ms,
            #[cfg(feature = "tokio-scheduler")]
            handle: None, // Clones don't get the background handle
            #[cfg(feature = "tokio-scheduler")]
            shutdown_tx: self.shutdown_tx.clone(),
        }
    }
}

impl Default for GlobalScheduler {
    /// Create a GlobalScheduler with default 100ms flush interval.
    fn default() -> Self {
        Self::new(100)
    }
}

// GlobalScheduler is inherently Send and Sync
// All shared state is protected by parking_lot::Mutex which is Send+Sync
// Weak references are immutable
// So no need for unsafe impl, Rust infers it automatically

#[cfg(test)]
#[cfg(feature = "tokio-scheduler")]
mod tests {
    use super::*;
    use std::sync::Arc;
    use tokio::time::sleep;

    #[tokio::test]
    async fn test_register_unregister() {
        let scheduler = Arc::new(GlobalScheduler::new(100));
        assert!(scheduler.is_empty());

        struct MockScheduler {
            flushed: std::sync::atomic::AtomicBool,
        }

        impl Scheduler for MockScheduler {
            fn flush(&self) -> Result<()> {
                self.flushed.store(true, std::sync::atomic::Ordering::SeqCst);
                Ok(())
            }
        }

        let mock_inner = Arc::new(MockScheduler {
            flushed: std::sync::atomic::AtomicBool::new(false),
        });
        let mock: Arc<dyn Scheduler> = mock_inner.clone();
        let weak = Arc::downgrade(&mock);
        scheduler.register(weak.clone());
        assert_eq!(scheduler.len(), 1);

        assert!(scheduler.unregister(&weak));
        assert!(scheduler.is_empty());
    }

    #[tokio::test]
    async fn test_auto_cleanup() {
        let scheduler = Arc::new(GlobalScheduler::new(100));
        
        struct MockScheduler;

        impl Scheduler for MockScheduler {
            fn flush(&self) -> Result<()> {
                Ok(())
            }
        }

        let mock: Arc<dyn Scheduler> = Arc::new(MockScheduler);
        let weak = Arc::downgrade(&mock);
        scheduler.register(weak);
        assert_eq!(scheduler.len(), 1);

        drop(mock);
        scheduler.flush_all().unwrap();
        assert!(scheduler.is_empty());
    }

    #[tokio::test]
    async fn test_periodic_flush() {
        let scheduler = Arc::new(GlobalScheduler::new(50));
        
        #[derive(Default)]
        struct MockScheduler {
            count: std::sync::atomic::AtomicUsize,
        }

        impl Scheduler for MockScheduler {
            fn flush(&self) -> Result<()> {
                self.count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Ok(())
            }
        }

        let mock_inner = Arc::new(MockScheduler::default());
        let mock: Arc<dyn Scheduler> = mock_inner.clone();
        scheduler.register(Arc::downgrade(&mock));

        let mut scheduler = Arc::into_inner(scheduler).unwrap();
        scheduler.start();

        // Wait for ~3 intervals
        sleep(Duration::from_millis(180)).await;

        scheduler.shutdown().await.unwrap();

        // Should have been flushed at least 2-3 times
        let count = mock_inner.count.load(std::sync::atomic::Ordering::SeqCst);
        assert!(count >= 2, "Expected at least 2 flushes, got {}", count);
    }

    #[tokio::test]
    async fn test_manual_wake() {
        let scheduler = GlobalScheduler::new(1000);
        
        struct MockScheduler {
            flushed: std::sync::atomic::AtomicBool,
        }

        impl Scheduler for MockScheduler {
            fn flush(&self) -> Result<()> {
                self.flushed.store(true, std::sync::atomic::Ordering::SeqCst);
                Ok(())
            }
        }

        let mock_inner = Arc::new(MockScheduler {
            flushed: std::sync::atomic::AtomicBool::new(false),
        });
        let mock: Arc<dyn Scheduler> = mock_inner.clone();
        scheduler.register(Arc::downgrade(&mock));

        scheduler.wake();

        assert!(mock_inner.flushed.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[tokio::test]
    async fn test_concurrent_register() {
        let scheduler = Arc::new(GlobalScheduler::new(100));
        const NUM_THREADS: usize = 10;
        const NUM_PER_THREAD: usize = 100;

        let mut handles = Vec::with_capacity(NUM_THREADS);

        for _ in 0..NUM_THREADS {
            let scheduler_clone = scheduler.clone();
            let handle = tokio::spawn(async move {
                for _ in 0..NUM_PER_THREAD {
                    struct Mock;
                    impl Scheduler for Mock {
                        fn flush(&self) -> Result<()> { Ok(()) }
                    }
                    let mock: Arc<dyn Scheduler> = Arc::new(Mock);
                    scheduler_clone.register(Arc::downgrade(&mock));
                }
            });
            handles.push(handle);
        }

        for handle in handles {
            handle.await.unwrap();
        }

        assert_eq!(scheduler.len(), NUM_THREADS * NUM_PER_THREAD);
    }

    #[tokio::test]
    async fn test_shutdown_flushes_all() {
        let mut scheduler = GlobalScheduler::new(1000);
        
        #[derive(Default)]
        struct MockScheduler {
            shutdown_called: std::sync::atomic::AtomicBool,
        }

        impl Scheduler for MockScheduler {
            fn flush(&self) -> Result<()> {
                Ok(())
            }

            fn shutdown(&self) -> Result<()> {
                self.shutdown_called.store(true, std::sync::atomic::Ordering::SeqCst);
                Ok(())
            }
        }

        let mock_inner = Arc::new(MockScheduler::default());
        let mock: Arc<dyn Scheduler> = mock_inner.clone();
        scheduler.register(Arc::downgrade(&mock));
        scheduler.start();
        scheduler.shutdown().await.unwrap();

        assert!(mock_inner.shutdown_called.load(std::sync::atomic::Ordering::SeqCst));
        assert!(scheduler.is_empty());
    }
}

#[cfg(test)]
#[cfg(not(feature = "tokio-scheduler"))]
mod tests_no_tokio {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn test_no_tokio_compiles() {
        let scheduler = GlobalScheduler::new(100);
        assert!(scheduler.is_empty());

        struct Mock;
        impl Scheduler for Mock {
            fn flush(&self) -> Result<()> { Ok(()) }
        }

        let mock: Arc<dyn Scheduler> = Arc::new(Mock);
        scheduler.register(Arc::downgrade(&mock));
        assert_eq!(scheduler.len(), 1);
        scheduler.flush_all().unwrap();
    }
}
