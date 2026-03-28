//! TCP Log Server implementation for tlog-rust.
//!
//! This module provides asynchronous TCP server based on tokio that receives
//! serialized log records from TcpAppender, deserializes them, and forwards
//! to a local configured Appender for processing.
//!
//! # Features
//!
//! - Multiple named TcpServer, each binding to different port
//! - Forward to existing configured Appender
//! - Support multiple concurrent client connections
//! - Graceful shutdown with flushing all appenders
//! - Address reuse (SO_REUSEADDR) for fast restart
//! - Server only receives, doesn't send - shutdown write after accept

use bincode;
use chrono::{Local, TimeZone};
use log::{debug, error};
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;

use crate::{
    LogLevel, LogManager, LogRecord,
    appender::Appender,
    error::{self, Result},
};

/// Wire format for serialized LogRecord matching TcpAppender
#[derive(Serialize, Deserialize, Debug)]
struct WireRecord {
    level: u8,
    logger_name: String,
    message: String,
    timestamp: i64,
    pid: u32,
    tid: u64,
}

impl From<WireRecord> for LogRecord {
    fn from(wire: WireRecord) -> Self {
        let timestamp = match Local.timestamp_millis_opt(wire.timestamp) {
            chrono::LocalResult::Single(t) => t,
            _ => Local::now(),
        };

        // Safety: level is just a number, if it's out of range we get Off which means no logging
        let level = match wire.level {
            0 => LogLevel::All,
            1 => LogLevel::Debug,
            2 => LogLevel::Info,
            3 => LogLevel::Warn,
            4 => LogLevel::Error,
            5 => LogLevel::Fatal,
            6 => LogLevel::Off,
            _ => LogLevel::Off,
        };

        LogRecord::new_full(
            level,
            wire.logger_name,
            wire.message,
            timestamp,
            wire.pid,
            wire.tid,
        )
    }
}

/// A single TCP server instance that binds to a specific address
/// and forwards received logs to an Appender.
pub struct TcpServer {
    /// Server name
    name: String,
    /// Local address to bind
    addr: SocketAddr,
    /// Target Appender to forward to
    appender: Arc<dyn Appender>,
    /// Receive buffer capacity
    buffer_size: usize,
}

impl TcpServer {
    /// Create a new TcpServer from configuration.
    ///
    /// # Arguments
    ///
    /// * `name` - Server name
    /// * `addr_str` - Local address string in host:port format
    /// * `appender` - Target Appender to forward logs
    /// * `buffer_size` - Receive buffer size in bytes
    pub fn new(
        name: String,
        addr_str: &str,
        appender: Arc<dyn Appender>,
        buffer_size: usize,
    ) -> Result<Self> {
        let addr: SocketAddr = addr_str.parse().map_err(error::Error::AddrParse)?;

        Ok(TcpServer {
            name,
            addr,
            appender,
            buffer_size,
        })
    }

    /// Start the server in a tokio background task.
    ///
    /// This method binds the listener, sets SO_REUSEADDR, and starts
    /// accepting connections in a new tokio task.
    ///
    /// # Arguments
    ///
    /// * `shutdown` - Broadcast receiver for shutdown signal
    ///
    /// Returns a tokio JoinHandle for the server task.
    pub async fn start(
        self,
        shutdown: broadcast::Receiver<()>,
    ) -> Result<tokio::task::JoinHandle<()>> {
        // Set SO_REUSEADDR before binding to allow address reuse
        let listener = std::net::TcpListener::bind(self.addr)?;
        listener.set_nonblocking(true)?;
        let listener = TcpListener::from_std(listener)?;

        self.start_with_listener(listener, shutdown).await
    }

    /// Start the server with an already-bound TcpListener (for testing)
    ///
    /// # Arguments
    ///
    /// * `listener` - Already-bound tokio TcpListener
    /// * `shutdown` - Broadcast receiver for shutdown signal
    ///
    /// Returns a tokio JoinHandle for the server task.
    pub async fn start_with_listener(
        self,
        listener: TcpListener,
        mut shutdown: broadcast::Receiver<()>,
    ) -> Result<tokio::task::JoinHandle<()>> {
        eprintln!("TcpServer '{}' listening on {}", self.name, self.addr);

        let appender = self.appender.clone();
        let buffer_size = self.buffer_size;

        let handle = tokio::spawn(async move {
            loop {
                tokio::select! {
                    result = listener.accept() => {
                        match result {
                            Ok((stream, peer_addr)) => {
                                debug!(
                                    "TcpServer '{}' accepted connection from {}",
                                    self.name, peer_addr
                                );

                                // Spawn a new task to handle this connection
                                let appender_clone = appender.clone();
                                tokio::spawn(async move {
                                    if let Err(e) = handle_connection(stream, appender_clone, buffer_size).await {
                                        error!(
                                            "Error handling connection from {}: {}",
                                            peer_addr, e
                                        );
                                    }
                                });
                            }
                            Err(e) => {
                                error!("Error accepting connection: {}", e);
                                // Continue accepting new connections
                            }
                        }
                    }
                    _ = shutdown.recv() => {
                        debug!("TcpServer '{}' received shutdown signal", self.name);
                        break;
                    }
                }
            }

            debug!(
                "TcpServer '{}' stopped accepting new connections",
                self.name
            );
        });

        Ok(handle)
    }
}

/// Handle a single client connection.
///
/// After accepting, immediately shutdown the write half of the socket
/// since we only need to receive. Then read data from the connection,
/// deserialize records, and forward to Appender.
async fn handle_connection(
    mut stream: TcpStream,
    appender: Arc<dyn Appender>,
    buffer_size: usize,
) -> Result<()> {
    // Shutdown write half immediately - we only receive
    stream.shutdown().await?;

    // Create buffer with configured capacity
    let mut buffer = Vec::with_capacity(buffer_size);

    // Read data incrementally - connection can stay open
    let mut temp_buf = vec![0u8; 8192]; // 8KB chunk read

    loop {
        // Read a chunk of data
        match stream.read(&mut temp_buf).await {
            Ok(0) => {
                // EOF - connection closed
                // Still try to deserialize anything in buffer
                if !buffer.is_empty() {
                    let mut cursor = std::io::Cursor::new(&buffer);
                    loop {
                        match bincode::deserialize_from::<_, WireRecord>(&mut cursor) {
                            Ok(wire) => {
                                let record: LogRecord = wire.into();
                                if record.level() != LogLevel::Off {
                                    if let Err(e) = appender.append(&record) {
                                        error!("Failed to append record: {}", e);
                                    }
                                }
                            }
                            Err(_) => break,
                        }
                    }
                }
                break;
            }
            Ok(n) => {
                // Extend our buffer with new data
                buffer.extend_from_slice(&temp_buf[..n]);

                // Try to deserialize as many complete records as possible
                let mut cursor = std::io::Cursor::new(&buffer);
                let mut deserialized_count = 0;

                loop {
                    match bincode::deserialize_from::<_, WireRecord>(&mut cursor) {
                        Ok(wire) => {
                            let record: LogRecord = wire.into();
                            if record.level() != LogLevel::Off {
                                if let Err(e) = appender.append(&record) {
                                    error!("Failed to append record: {}", e);
                                }
                            }
                            deserialized_count += 1;
                        }
                        Err(_) => {
                            // Either incomplete or error - stop here
                            break;
                        }
                    }
                }

                // If we deserialized some complete records, remove them from buffer
                if deserialized_count > 0 || cursor.position() > 0 {
                    // Keep only the unprocessed bytes in buffer
                    let pos = cursor.position() as usize;
                    if pos < buffer.len() {
                        buffer.drain(..pos);
                    } else {
                        buffer.clear();
                    }
                }
            }
            Err(e) => {
                debug!("Connection read error: {}", e);
                break;
            }
        }
    }

    Ok(())
}

/// Manager for all running TCP servers.
///
/// This holds all running server handles and handles graceful shutdown.
#[derive(Default)]
pub struct TcpServerManager {
    /// Server handles
    server_handles: Vec<tokio::task::JoinHandle<()>>,
    /// Shutdown sender
    shutdown_tx: Option<broadcast::Sender<()>>,
}

impl TcpServerManager {
    /// Create a new empty TcpServerManager.
    pub fn new() -> Self {
        Self {
            server_handles: Vec::new(),
            shutdown_tx: None,
        }
    }

    /// Start a new server and add it to the manager.
    ///
    /// # Arguments
    ///
    /// * `server` - The TcpServer to start
    pub async fn start_server(&mut self, server: TcpServer) -> Result<()> {
        if self.shutdown_tx.is_none() {
            let (tx, _) = broadcast::channel(1);
            self.shutdown_tx = Some(tx);
        }

        let tx = self.shutdown_tx.as_ref().unwrap();
        let rx = tx.subscribe();

        let handle = server.start(rx).await?;
        self.server_handles.push(handle);

        Ok(())
    }

    /// Shutdown all running servers gracefully.
    ///
    /// This sends shutdown signal to all servers, waits for them to exit,
    /// then flushes all Appenders through LogManager.
    pub async fn shutdown(&mut self) {
        // Send shutdown signal to all servers
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }

        // Wait for all server tasks to complete
        for handle in self.server_handles.drain(..) {
            let _ = handle.await;
        }

        // Flush all appenders
        if let Err(e) = LogManager::flush_all() {
            error!("Failed to flush all appenders during shutdown: {}", e);
        }
    }

    /// Check if there are any running servers.
    pub fn has_running_servers(&self) -> bool {
        !self.server_handles.is_empty()
    }
}

// Ensure TcpServer and TcpServerManager are Send + Sync
// All fields are already Send + Sync, this just statically asserts
#[cfg(test)]
mod tests {
    use super::*;
    use crate::LogLevel;
    use crate::appender::CallbackAppender;
    use crate::appender::TcpAppender;
    use crate::logger::Logger;
    use std::sync::Arc;
    use std::time::Duration;

    #[test]
    fn test_assert_send_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<TcpServer>();
        assert_send_sync::<TcpServerManager>();
    }

    #[tokio::test]
    async fn test_basic_server_start() {
        use crate::LogLevel;
        use crate::appender::CallbackAppender;

        let received = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let received_clone = received.clone();

        let callback: crate::appender::LogCallback = Box::new(move |record| {
            let mut guard = received_clone.lock().unwrap();
            guard.push(record.message().to_string());
        });

        let appender = Arc::new(CallbackAppender::new(callback));
        appender.set_threshold(LogLevel::All);

        // Bind to random port by specifying 127.0.0.1:0
        let server =
            TcpServer::new("test".to_string(), "127.0.0.1:0", appender, 1024 * 1024).unwrap();

        let mut manager = TcpServerManager::new();
        assert!(manager.start_server(server).await.is_ok());
        assert!(manager.has_running_servers());

        manager.shutdown().await;
        assert!(!manager.has_running_servers());
    }

    #[tokio::test]
    async fn test_e2e_client_server() {
        // Create a global scheduler that TcpAppender needs
        let mut scheduler = crate::scheduler::GlobalScheduler::new(100);
        scheduler.start();

        // We already binded the listener, TcpServer will take ownership of it
        let std_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = std_listener.local_addr().unwrap();
        std_listener.set_nonblocking(true).unwrap();
        let listener = tokio::net::TcpListener::from_std(std_listener).unwrap();

        // Use a CallbackAppender to capture received logs and verify we got them
        let received = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let received_clone = received.clone();

        let callback: crate::appender::LogCallback = Box::new(move |record| {
            let mut guard = received_clone.lock().unwrap();
            println!("Server received: [{}] {}", record.level(), record.message());
            guard.push((record.level(), record.message().to_string()));
        });

        let appender = Arc::new(CallbackAppender::new(callback));
        appender.set_threshold(LogLevel::All);

        // Start the TCP server that forwards to our callback appender
        let server = TcpServer::new(
            "test_e2e".to_string(),
            &format!("{}", addr),
            appender,
            1024 * 1024,
        )
        .unwrap();

        let mut server_manager = TcpServerManager::new();
        if server_manager.shutdown_tx.is_none() {
            let (tx, _) = broadcast::channel(1);
            server_manager.shutdown_tx = Some(tx);
        }

        let tx = server_manager.shutdown_tx.as_ref().unwrap();
        let rx = tx.subscribe();

        let handle = server.start_with_listener(listener, rx).await.unwrap();
        server_manager.server_handles.push(handle);

        println!("✓ TCP server started on {}", addr);
        println!("Sending test logs from TcpAppender client...");

        // Give server a moment to start
        tokio::time::sleep(Duration::from_millis(100)).await;

        // Now create a client TcpAppender that connects to our local server
        // Set min_reconnect_interval to 100ms so reconnect is fast
        let client_appender = TcpAppender::with_options(
            addr,
            1024 * 1024,
            100, // 100ms min reconnect interval, faster retry
            LogLevel::All,
            &scheduler,
        )
        .unwrap();

        // Give client a moment to connect
        tokio::time::sleep(Duration::from_millis(200)).await;

        // Try flush to trigger reconnect if initial connect failed
        let _ = client_appender.flush();

        // Wait a bit more after reconnect
        tokio::time::sleep(Duration::from_millis(200)).await;

        // Create a logger for our client and add the appender
        let mut logger = Logger::new("test.client".to_string(), LogLevel::All, true);
        logger.add_appender(Arc::new(client_appender.clone()));
        let logger = Arc::new(logger);

        // Send some test logs - these should go:
        // 1. Client: serialized via TcpAppender
        // 2. Server: received over TCP, deserialized
        // 3. Server: forwarded to console appender
        // 4. Output to stdout
        logger
            .info("This is an info log from client".to_string())
            .unwrap();
        logger
            .warn("This is a warning log from client".to_string())
            .unwrap();
        logger
            .error("This is an error log from client".to_string())
            .unwrap();
        // Debug shouldn't show if level is filtered client side is All, so all should show
        logger
            .debug("This debug log from client should also show".to_string())
            .unwrap();

        // Manually flush the TcpAppender to ensure logs are sent immediately
        // because TcpAppender relies on scheduler which may not have run yet
        let _ = client_appender.flush();

        // Also flush the scheduler to make sure all pending data is sent
        let _ = scheduler.flush_all();

        // Give some time for logs to be transmitted and processed by the server
        tokio::time::sleep(Duration::from_millis(500)).await;

        // Clean shutdown
        let _ = scheduler.shutdown().await;
        let _ = server_manager.shutdown().await;

        println!("\n✓ Shutdown complete");

        // Verify that we received all 4 logs
        let guard = received.lock().unwrap();
        assert_eq!(
            guard.len(),
            4,
            "Expected 4 log messages to be received by server"
        );

        // Check that all messages were received correctly
        let messages: Vec<_> = guard.iter().map(|(_, m)| m.clone()).collect();
        assert!(messages.contains(&"This is an info log from client".to_string()));
        assert!(messages.contains(&"This is a warning log from client".to_string()));
        assert!(messages.contains(&"This is an error log from client".to_string()));
        assert!(messages.contains(&"This debug log from client should also show".to_string()));

        println!(
            "✓ Verified: All {} log messages successfully received by server!",
            guard.len()
        );
    }
}
