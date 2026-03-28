//! TcpAppender for sending logs to a remote TCP server.
//!
//! This module provides [`TcpAppender`] that sends serialized log records
//! to a remote TCP server with automatic reconnection and async buffering.
//!
//! # Features
//!
//! - Asynchronous logging with ring buffer
//! - Automatic reconnection on disconnect
//! - Minimum reconnect interval to prevent connection storms
//! - Drops logs during disconnect to avoid memory accumulation
//! - Two-lock design for low contention
//! - Sends binary serialized LogRecord directly without Layout

use parking_lot::Mutex;
use ringbuf::{Consumer, HeapRb, Producer};
use serde::{Deserialize, Serialize};
use std::io::{self, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, SystemTime};

use crate::{
    LogLevel, LogRecord,
    appender::Appender,
    error::{self, Result},
    scheduler::{GlobalScheduler, Scheduler},
};

/// Default minimum reconnect interval in milliseconds (5 seconds).
const DEFAULT_MIN_RECONNECT_INTERVAL: u64 = 5000;
/// Default ring buffer size in bytes (64KB).
const DEFAULT_BUFFER_SIZE: usize = 64 * 1024;

/// Serialization format for LogRecord over the wire.
///
/// We use bincode serialization for compact binary format.
#[derive(Serialize, Deserialize)]
struct WireRecord {
    level: u8,
    logger_name: String,
    message: String,
    timestamp: i64,
    pid: u32,
    tid: u64,
}

impl From<&LogRecord> for WireRecord {
    fn from(record: &LogRecord) -> Self {
        WireRecord {
            level: record.level() as u8,
            logger_name: record.logger_name().to_string(),
            message: record.message().to_string(),
            timestamp: record.timestamp().timestamp_millis(),
            pid: record.pid(),
            tid: record.tid(),
        }
    }
}

/// Scheduler for TcpAppender that handles periodic flushing and reconnection.
///
/// This struct owns the TCP connection and the ring buffer, and implements
/// the [`Scheduler`] trait to be called periodically by the global scheduler.
///
/// # Design Notes
///
/// - Two locks: `write_mutex` protects writes from user threads,
///   `send_mutex` protects sends and reconnections from the scheduler thread.
/// - Only when buffer free space drops below 1/4 capacity, the user thread
///   will acquire `send_mutex` to trigger a flush, otherwise they can proceed
///   concurrently with sending.
/// - When disconnected, new logs are immediately dropped to avoid memory
///   accumulation. Automatic reconnection happens in the scheduler flush.
/// - Non-blocking connect is used for reconnection to avoid blocking the
///   scheduler thread for too long.
/// - After connection is established, we shutdown the read side immediately
///   since we only send and never receive.
pub struct TcpAppenderScheduler {
    /// Active connected socket, after shutdown read.
    socket: Mutex<Option<TcpStream>>,
    /// Remote server address to connect to.
    server_addr: SocketAddr,
    /// Ring buffer for buffering outgoing data - producer is held by the struct.
    producer: Mutex<Producer<u8, Arc<HeapRb<u8>>>>,
    /// Consumer for reading from the ring buffer - used by the scheduler to send.
    consumer: Mutex<Consumer<u8, Arc<HeapRb<u8>>>>,
    /// Timestamp of last reconnection attempt (milliseconds since epoch).
    last_reconnect_time: Mutex<u64>,
    /// Minimum interval between reconnection attempts (milliseconds).
    min_reconnect_interval: u64,
}

impl TcpAppenderScheduler {
    /// Create a new TcpAppenderScheduler with the given server address.
    ///
    /// Uses default buffer size (64KB) and default minimum reconnect interval (5 seconds).
    pub fn new(server_addr: SocketAddr) -> Self {
        Self::with_options(
            server_addr,
            DEFAULT_BUFFER_SIZE,
            DEFAULT_MIN_RECONNECT_INTERVAL,
        )
    }

    /// Create a new TcpAppenderScheduler with custom buffer size and reconnect interval.
    ///
    /// # Arguments
    ///
    /// * `server_addr` - Remote server address to connect to
    /// * `buffer_size` - Size of the ring buffer in bytes
    /// * `min_reconnect_interval_ms` - Minimum interval between reconnect attempts in milliseconds
    pub fn with_options(
        server_addr: SocketAddr,
        buffer_size: usize,
        min_reconnect_interval_ms: u64,
    ) -> Self {
        let rb = HeapRb::new(buffer_size);
        let (producer, consumer) = rb.split();

        let socket = match TcpStream::connect_timeout(&server_addr, Duration::from_millis(500)) {
            Ok(socket) => {
                eprintln!("Connected to {} successfully", server_addr);
                if socket.shutdown(Shutdown::Read).is_err() {
                    eprintln!("Failed to shutdown read side of socket");
                    None
                } else {
                    Some(socket)
                }
            }
            Err(_) => None,
        };

        TcpAppenderScheduler {
            socket: Mutex::new(socket),
            server_addr,
            producer: Mutex::new(producer),
            consumer: Mutex::new(consumer),
            last_reconnect_time: Mutex::new(0),
            min_reconnect_interval: min_reconnect_interval_ms,
        }
    }

    /// Append serialized data to the buffer.
    ///
    /// This is called by the user thread from [`TcpAppender::append`].
    /// If we're not connected, the data is dropped immediately.
    pub fn append(&self, data: &[u8]) {
        let mut producer_guard = self.producer.lock();

        // 未连接直接丢弃，按照原设计要求
        let socket_guard = self.socket.lock();
        if socket_guard.is_none() {
            drop(socket_guard);
            return;
        }
        drop(socket_guard);

        // 如果消息大小超过剩余可用空间，先flush发送腾出空间
        if data.len() >= producer_guard.capacity() {
            let _ = self.send_buf();
            // 如果整个消息比缓冲区还大，直接发送不经过缓冲区
            let _ = self.send_directly(data);
            return;
        }

        // 使用 producer push_slice, 不需要 unsafe
        let mut remaining = data;
        while !remaining.is_empty() {
            if producer_guard.free_len() == 0 {
                let _ = self.send_buf();
            }
            let written = producer_guard.push_slice(remaining);
            remaining = &remaining[written..];
        }

        // 剩余可写空间 <= 1/4 总容量，主动触发发送
        if producer_guard.free_len() <= producer_guard.capacity() / 4 {
            let _ = self.send_buf();
        }
    }

    /// Try to connect or reconnect to the server.
    ///
    /// Returns `Ok(true)` if connected successfully, `Ok(false)` if still
    /// connecting or not ready to connect yet, `Err` for errors.
    ///
    /// Must be called while holding `send_mutex`.
    fn try_connect(&self) -> Result<bool> {
        // 已经连接直接返回成功
        let mut socket_guard = self.socket.lock();
        if socket_guard.is_some() {
            drop(socket_guard);
            return Ok(true);
        }

        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_err(error::Error::SystemTime)?
            .as_millis() as u64;

        let mut last_reconnect_guard = self.last_reconnect_time.lock();

        if now - *last_reconnect_guard < self.min_reconnect_interval {
            return Ok(false);
        }

        // 更新最后重连时间戳
        *last_reconnect_guard = now;

        // 创建TCP socket并连接
        match TcpStream::connect_timeout(&self.server_addr, Duration::from_millis(500)) {
            Ok(socket) => {
                eprintln!("Connected to {} successfully", self.server_addr);
                if socket.shutdown(Shutdown::Read).is_err() {
                    eprintln!("Failed to shutdown read side of socket");
                    Ok(false)
                } else {
                    *socket_guard = Some(socket);
                    Ok(true)
                }
            }
            Err(_) => Ok(false),
        }
    }

    /// Handle a disconnection - clean up and clear buffer.
    fn handle_disconnect(
        socket: &mut Option<TcpStream>,
        consumer: &mut Consumer<u8, Arc<HeapRb<u8>>>,
    ) {
        // 关闭socket，清空缓冲区
        let _ = socket.as_mut().unwrap().shutdown(Shutdown::Both);
        *socket = None;
        // Clear the consumer
        consumer.clear();
    }

    /// Send all available data from the ring buffer to the socket.
    ///
    /// Must be called while holding `send_mutex`.
    fn send_buf(&self) -> io::Result<()> {
        let mut socket_guard = self.socket.lock();
        let mut consumer_guard = self.consumer.lock();

        // 没有连接 或 没有数据，直接返回
        if socket_guard.is_none() || consumer_guard.is_empty() {
            return Ok(());
        }

        let socket = socket_guard.as_mut().unwrap();

        loop {
            // 获取环形缓冲区的两段连续内存（环形结构特性）
            let (slice1, slice2) = consumer_guard.as_slices();

            let mut sent_total = 0;
            let mut need_break = false;

            // 发送第一段
            if !slice1.is_empty() {
                match socket.write(slice1) {
                    Ok(0) => {
                        // 连接被对端关闭
                        Self::handle_disconnect(&mut socket_guard, &mut consumer_guard);
                        return Ok(());
                    }
                    Ok(sent) => {
                        sent_total += sent;
                        // 没发完，退出循环
                        if sent < slice1.len() {
                            need_break = true;
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        // 不可写，退出
                        break;
                    }
                    Err(e) => {
                        // 真正的断开
                        Self::handle_disconnect(&mut socket_guard, &mut consumer_guard);
                        return Err(e);
                    }
                }
            }

            // 第一段没发完，停止
            if need_break {
                break;
            }

            // 发送第二段
            if !slice2.is_empty() {
                match socket.write(slice2) {
                    Ok(0) => {
                        Self::handle_disconnect(&mut socket_guard, &mut consumer_guard);
                        return Ok(());
                    }
                    Ok(sent) => {
                        sent_total += sent;
                        if sent < slice2.len() {
                            need_break = true;
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        break;
                    }
                    Err(e) => {
                        Self::handle_disconnect(&mut socket_guard, &mut consumer_guard);
                        return Err(e);
                    }
                }
            }

            // 跳过已发送字节
            if sent_total > 0 {
                consumer_guard.skip(sent_total);
            }

            // 没发完 或 没有数据了
            if need_break || consumer_guard.is_empty() {
                break;
            }
        }

        Ok(())
    }

    /// Send data directly without going through the buffer.
    ///
    /// Used for messages larger than the entire buffer capacity.
    fn send_directly(&self, data: &[u8]) -> Result<()> {
        let mut socket_guard = self.socket.lock();
        let mut consumer_guard = self.consumer.lock();

        let socket = socket_guard.as_mut();
        if socket.is_none() {
            return Ok(());
        }

        let socket = socket.unwrap();
        let mut pos = 0;
        while pos < data.len() {
            match socket.write(&data[pos..]) {
                Ok(sent) => {
                    if sent == 0 {
                        Self::handle_disconnect(&mut socket_guard, &mut consumer_guard);
                        *socket_guard = None;
                        break;
                    }
                    pos += sent;
                }
                Err(e) => {
                    if e.kind() != io::ErrorKind::WouldBlock {
                        Self::handle_disconnect(&mut socket_guard, &mut consumer_guard);
                        return Err(e.into());
                    }
                    break;
                }
            }
        }

        Ok(())
    }
}

impl Scheduler for TcpAppenderScheduler {
    /// Called periodically by the global scheduler to flush buffered data.
    ///
    /// If not connected, this will try to reconnect according to the
    /// minimum reconnect interval.
    fn flush(&self) -> Result<()> {
        let socket_guard = self.socket.lock();
        if socket_guard.is_none() {
            drop(socket_guard);
            // 未连接，尝试重连
            let _ = self.try_connect();
        } else {
            drop(socket_guard);
            // 已连接，发送缓冲区数据
            let _ = self.send_buf();
        }

        Ok(())
    }

    /// Called during shutdown to finalize sending.
    fn shutdown(&self) -> Result<()> {
        let _ = self.send_buf();

        // Close the socket
        let mut socket_guard = self.socket.lock();
        if let Some(socket) = socket_guard.take() {
            let _ = socket.shutdown(Shutdown::Both);
        }

        Ok(())
    }
}

/// TcpAppender sends log records to a remote TCP server.
///
/// This appender is asynchronous by design - it uses a ring buffer
/// and relies on the global scheduler to periodically flush buffered
/// logs to the network.
///
/// When the network connection drops, new logs are dropped immediately
/// to avoid accumulating memory. Automatic reconnection happens in
/// the background according to the minimum reconnect interval.
///
/// Log records are sent as binary serialized data, no layout involved.
pub struct TcpAppender {
    scheduler: std::sync::Arc<TcpAppenderScheduler>,
    threshold: AtomicU8,
}

impl Clone for TcpAppender {
    fn clone(&self) -> Self {
        TcpAppender {
            scheduler: self.scheduler.clone(),
            threshold: AtomicU8::new(self.threshold.load(Ordering::Relaxed)),
        }
    }
}

impl TcpAppender {
    /// Create a new TcpAppender connecting to the given address.
    ///
    /// This automatically registers the scheduler with the global scheduler.
    ///
    /// # Arguments
    ///
    /// * `addr` - Server address in host:port format
    /// * `global_scheduler` - The global scheduler to register with
    pub fn new(addr: &str, global_scheduler: &GlobalScheduler) -> Result<Self> {
        let server_addr: SocketAddr = addr.parse().map_err(error::Error::AddrParse)?;
        Self::with_options(
            server_addr,
            DEFAULT_BUFFER_SIZE,
            DEFAULT_MIN_RECONNECT_INTERVAL,
            LogLevel::All,
            global_scheduler,
        )
    }

    /// Create a new TcpAppender with all custom options.
    ///
    /// # Arguments
    ///
    /// * `server_addr` - Parsed server socket address
    /// * `buffer_size` - Ring buffer size in bytes
    /// * `min_reconnect_interval_ms` - Minimum reconnect interval in milliseconds
    /// * `threshold` - Minimum log level to send
    /// * `global_scheduler` - Global scheduler to register with
    pub fn with_options(
        server_addr: SocketAddr,
        buffer_size: usize,
        min_reconnect_interval_ms: u64,
        threshold: LogLevel,
        global_scheduler: &GlobalScheduler,
    ) -> Result<Self> {
        let scheduler = std::sync::Arc::new(TcpAppenderScheduler::with_options(
            server_addr,
            buffer_size,
            min_reconnect_interval_ms,
        ));

        let weak = std::sync::Arc::downgrade(&scheduler);
        global_scheduler.register(weak);

        Ok(TcpAppender {
            scheduler,
            threshold: AtomicU8::new(threshold as u8),
        })
    }
}

impl Appender for TcpAppender {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    /// Append a log record to the TCP appender.
    ///
    /// If the connection is down, the record is dropped immediately.
    /// Otherwise, it's serialized, buffered, and eventually sent by
    /// the global scheduler.
    fn append(&self, record: &LogRecord) -> Result<()> {
        if !self.should_log(record) {
            return Ok(());
        }

        // Serialize the record to binary
        let wire_record = WireRecord::from(record);
        let encoded =
            bincode::serialize(&wire_record).map_err(|e| error::Error::Bincode(e.to_string()))?;

        // Append to the scheduler buffer
        self.scheduler.append(&encoded);

        Ok(())
    }

    /// Flush any buffered logs immediately.
    ///
    /// This delegates to the scheduler's flush method.
    fn flush(&self) -> Result<()> {
        self.scheduler.flush()
    }

    /// Get the current threshold level.
    fn threshold(&self) -> LogLevel {
        let level = self.threshold.load(Ordering::Relaxed);
        match level {
            0 => LogLevel::All,
            1 => LogLevel::Debug,
            2 => LogLevel::Info,
            3 => LogLevel::Warn,
            4 => LogLevel::Error,
            5 => LogLevel::Fatal,
            6 => LogLevel::Off,
            _ => LogLevel::All,
        }
    }

    /// Set a new threshold level.
    fn set_threshold(&self, level: LogLevel) {
        self.threshold.store(level as u8, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LogLevel, LogRecord, scheduler::GlobalScheduler};
    use std::io::Read;
    use std::net::TcpListener;
    use std::thread;
    use std::time::Duration;

    /// Helper to create a test server that accepts one connection and reads data
    fn start_test_echo_server(port: u16) -> thread::JoinHandle<Vec<u8>> {
        let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();

        thread::spawn(move || {
            let mut buffer = Vec::new();
            if let Ok((mut stream, _)) = listener.accept() {
                stream
                    .set_read_timeout(Some(Duration::from_millis(500)))
                    .ok();
                let _ = stream.read_to_end(&mut buffer);
            }
            drop(listener);
            buffer
        })
    }

    #[test]
    fn test_basic_send() {
        let scheduler = GlobalScheduler::new(100);
        let port = 19999;
        let server_handle = start_test_echo_server(port);

        thread::sleep(Duration::from_millis(100));

        let appender = TcpAppender::new(&format!("127.0.0.1:{}", port), &scheduler).unwrap();

        let record1 = LogRecord::new(
            LogLevel::Info,
            "test_logger".to_string(),
            "Hello world from test".to_string(),
        );
        let record2 = LogRecord::new(
            LogLevel::Error,
            "test_logger".to_string(),
            "Another error message".to_string(),
        );

        appender.append(&record1).unwrap();
        appender.append(&record2).unwrap();

        appender.flush().unwrap();

        // Wait for all data to be sent
        thread::sleep(Duration::from_millis(200));

        // Join server thread and get the data
        let received_data = server_handle.join().unwrap();

        assert!(!received_data.is_empty());

        // Deserialize and check
        let mut cursor = std::io::Cursor::new(received_data);
        let mut received_messages = Vec::new();
        while let Ok(record) = bincode::deserialize_from::<_, WireRecord>(&mut cursor) {
            received_messages.push(record);
        }

        assert_eq!(received_messages.len(), 2);
        assert_eq!(received_messages[0].message, "Hello world from test");
        assert_eq!(received_messages[1].message, "Another error message");
    }

    #[test]
    fn test_level_filtering() {
        let scheduler = GlobalScheduler::new(100);
        let port = 20000;
        let server_handle = start_test_echo_server(port);

        thread::sleep(Duration::from_millis(100));

        let appender = TcpAppender::new(&format!("127.0.0.1:{}", port), &scheduler).unwrap();
        appender.set_threshold(LogLevel::Error);

        let records: Vec<_> = [
            LogLevel::Debug,
            LogLevel::Info,
            LogLevel::Warn,
            LogLevel::Error,
            LogLevel::Fatal,
        ]
        .into_iter()
        .map(|level| LogRecord::new(level, "test".to_string(), format!("message_{level:?}")))
        .collect();

        for record in &records {
            let _ = appender.append(record);
        }

        appender.flush().unwrap();
        thread::sleep(Duration::from_millis(200));

        let received_data = server_handle.join().unwrap();
        let mut cursor = std::io::Cursor::new(received_data);
        let mut received_messages = Vec::new();
        while let Ok(record) = bincode::deserialize_from::<_, WireRecord>(&mut cursor) {
            received_messages.push(record);
        }

        // Only Error and Fatal should pass
        assert_eq!(received_messages.len(), 2);
        assert!(
            received_messages
                .iter()
                .any(|r| r.message.contains("Error"))
        );
        assert!(
            received_messages
                .iter()
                .any(|r| r.message.contains("Fatal"))
        );
    }

    #[test]
    fn test_disconnect_drops_logs() {
        let scheduler = GlobalScheduler::new(100);
        let port = 20001;

        // Start server, accept connection then close immediately
        let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
        let server_handle = thread::spawn(move || {
            if let Ok((stream, _)) = listener.accept() {
                // Close immediately after accept to drop connection
                drop(stream);
            }
            // Drop listener to close the port
            drop(listener);
        });

        thread::sleep(Duration::from_millis(100));

        let appender = TcpAppender::new(&format!("127.0.0.1:{port}"), &scheduler).unwrap();

        // Wait for connection to drop
        thread::sleep(Duration::from_millis(200));
        server_handle.join().unwrap();

        // Now connection is closed, send 100 messages - all should be dropped
        for i in 0..1000 {
            let record = LogRecord::new(LogLevel::Info, "test".to_string(), format!("dropped_{i}"));
            let _ = appender.append(&record);
        }

        appender.flush().unwrap();

        // Check that no logs accumulated - just verify no panic
        // Now restart server and check reconnection works
        let server_handle2 = start_test_echo_server(port);
        thread::sleep(Duration::from_millis(1000)); // Enough for reconnect interval

        // Flush triggers reconnect
        appender.flush().unwrap();

        // Send new message
        let record = LogRecord::new(
            LogLevel::Info,
            "test".to_string(),
            "after_reconnect".to_string(),
        );
        appender.append(&record).unwrap();

        thread::sleep(Duration::from_millis(200));
        appender.flush().unwrap();

        let received_data = server_handle2.join().unwrap();
        assert!(!received_data.is_empty());

        let mut cursor = std::io::Cursor::new(received_data);
        if let Ok(record) = bincode::deserialize_from::<_, WireRecord>(&mut cursor) {
            assert_eq!(record.message, "after_reconnect");
        } else {
            panic!("Expected to receive the message after reconnect");
        }
    }

    #[test]
    fn test_min_reconnect_interval() {
        let scheduler = GlobalScheduler::new(100);
        let _port = 20002;
        // No server is listening on this port

        let appender = TcpAppender::with_options(
            "127.0.0.1:20002".parse().unwrap(),
            1024,
            1000, // 1 second min interval
            LogLevel::All,
            &scheduler,
        )
        .unwrap();

        // Connection fails on creation
        // Try flushing multiple times quickly
        // This test just verifies no panics and that the interval is respected
        // We can't easily count attempts in user space, but just verify it doesn't
        // panic or crash
        let start = std::time::Instant::now();
        while start.elapsed() < Duration::from_millis(1500) {
            appender.flush().unwrap();
            thread::sleep(Duration::from_millis(100));
        }

        // Test passes as long as we don't panic
    }

    #[test]
    fn test_buffer_full_trigger_flush() {
        let scheduler = GlobalScheduler::new(100);
        let port = 20003;
        let server_handle = start_test_echo_server(port);

        thread::sleep(Duration::from_millis(100));

        // Use small buffer to quickly fill it
        let appender = TcpAppender::with_options(
            "127.0.0.1:20003".parse().unwrap(),
            512, // 512 byte small buffer
            5000,
            LogLevel::All,
            &scheduler,
        )
        .unwrap();

        // Send many small messages to fill the buffer, should trigger flush automatically
        let mut expected_messages = Vec::new();
        for i in 0..100 {
            let msg = format!("test_message_{i}");
            expected_messages.push(msg.clone());
            let record = LogRecord::new(LogLevel::Info, "test".to_string(), msg);
            appender.append(&record).unwrap();
        }

        appender.flush().unwrap();
        thread::sleep(Duration::from_millis(300));

        let received_data = server_handle.join().unwrap();
        let mut cursor = std::io::Cursor::new(received_data);
        let mut received = Vec::new();
        while let Ok(record) = bincode::deserialize_from::<_, WireRecord>(&mut cursor) {
            received.push(record.message);
        }

        // All 100 messages should be received
        assert_eq!(received.len(), 100);
        for (expected, actual) in expected_messages.iter().zip(received.iter()) {
            assert_eq!(expected, actual);
        }
    }

    #[test]
    fn test_flush_residual_data() {
        let scheduler = GlobalScheduler::new(100);
        let port = 20004;
        let server_handle = start_test_echo_server(port);

        thread::sleep(Duration::from_millis(100));

        // Large buffer, write a small amount of data that doesn't trigger auto-flush
        let appender = TcpAppender::with_options(
            "127.0.0.1:20004".parse().unwrap(),
            65536, // 64KB buffer
            5000,
            LogLevel::All,
            &scheduler,
        )
        .unwrap();

        let record = LogRecord::new(
            LogLevel::Info,
            "test".to_string(),
            "small_residual_message".to_string(),
        );
        appender.append(&record).unwrap();

        // Data should still be in buffer until flush
        appender.flush().unwrap();

        thread::sleep(Duration::from_millis(200));
        let received_data = server_handle.join().unwrap();
        assert!(!received_data.is_empty());

        let mut cursor = std::io::Cursor::new(received_data);
        let record = bincode::deserialize_from::<_, WireRecord>(&mut cursor).unwrap();
        assert_eq!(record.message, "small_residual_message");
    }

    #[test]
    fn test_large_message_above_free_space() {
        let scheduler = GlobalScheduler::new(100);
        let port = 20005;
        let server_handle = start_test_echo_server(port);

        thread::sleep(Duration::from_millis(100));

        // Buffer is 1000 bytes, large message is 500 bytes with some data already in buffer
        let appender = TcpAppender::with_options(
            "127.0.0.1:20005".parse().unwrap(),
            1000,
            5000,
            LogLevel::All,
            &scheduler,
        )
        .unwrap();

        // Fill most of buffer first, leaving only ~200 bytes free
        let small_msg = "x".repeat(100);
        for _ in 0..8 {
            let record = LogRecord::new(LogLevel::Info, "test".to_string(), small_msg.clone());
            appender.append(&record).unwrap();
        }

        // Now send a large message that won't fit in remaining space
        let large_msg = "y".repeat(500);
        let record = LogRecord::new(LogLevel::Info, "test".to_string(), large_msg.clone());
        appender.append(&record).unwrap();

        appender.flush().unwrap();
        thread::sleep(Duration::from_millis(300));

        let received_data = server_handle.join().unwrap();
        let mut cursor = std::io::Cursor::new(received_data);
        let mut count = 0;
        let mut found_large = false;
        while let Ok(record) = bincode::deserialize_from::<_, WireRecord>(&mut cursor) {
            count += 1;
            if record.message == large_msg {
                found_large = true;
            }
        }

        assert_eq!(count, 9); // 8 small + 1 large
        assert!(found_large, "Large message should be completely sent");
    }

    #[test]
    fn test_larger_than_buffer_direct_send() {
        let scheduler = GlobalScheduler::new(100);
        let port = 20006;
        let server_handle = start_test_echo_server(port);

        thread::sleep(Duration::from_millis(100));

        // Buffer is 1000 bytes, message is 2000 bytes - should go direct send
        let appender = TcpAppender::with_options(
            "127.0.0.1:20006".parse().unwrap(),
            1000,
            5000,
            LogLevel::All,
            &scheduler,
        )
        .unwrap();

        // Create a large message bigger than the entire buffer
        let large_msg = "z".repeat(2000);
        let record = LogRecord::new(LogLevel::Info, "test".to_string(), large_msg.clone());
        appender.append(&record).unwrap();

        appender.flush().unwrap();
        thread::sleep(Duration::from_millis(500));

        let received_data = server_handle.join().unwrap();
        assert!(!received_data.is_empty());

        let mut cursor = std::io::Cursor::new(received_data);
        let record = bincode::deserialize_from::<_, WireRecord>(&mut cursor).unwrap();
        assert_eq!(record.message.len(), 2000);
        assert_eq!(record.message, large_msg);
    }

    #[test]
    fn test_tcp_appender_is_send_and_sync() {
        // Verify TcpAppender is Send + Sync which is required by the trait
        fn check_send_sync<T: Send + Sync>() {}
        check_send_sync::<TcpAppender>();
    }
}
