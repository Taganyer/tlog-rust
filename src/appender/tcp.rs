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
    /// send_mutex protects send operations and reconnection from scheduler thread
    send_mutex: Mutex<()>,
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
                Some(socket)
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
            send_mutex: Mutex::new(()),
        }
    }

    /// Append serialized data to the buffer.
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
                *socket_guard = Some(socket);
                return Ok(true);
            }
            Err(_) => {
                return Ok(false);
            }
        }
    }

    /// Handle a disconnection - clean up and clear buffer.
    fn handle_disconnect(&self) {
        // 关闭socket，清空缓冲区
        let mut socket_guard = self.socket.lock();
        if let Some(socket) = socket_guard.take() {
            let _ = socket.shutdown(Shutdown::Both);
        }
        // Clear the consumer
        let mut consumer_guard = self.consumer.lock();
        consumer_guard.clear();
    }

    /// Send all available data from the ring buffer to the socket.
    ///
    /// Must be called while holding `send_mutex`.
    fn send_buf(&self) -> io::Result<()> {
        let _send_guard = self.send_mutex.lock();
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
                        self.handle_disconnect();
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
                        self.handle_disconnect();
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
                        self.handle_disconnect();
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
                        self.handle_disconnect();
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
        let _send_guard = self.send_mutex.lock();
        let mut socket_guard = self.socket.lock();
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
                        self.handle_disconnect();
                        break;
                    }
                    pos += sent;
                }
                Err(e) => {
                    if e.kind() != io::ErrorKind::WouldBlock {
                        self.handle_disconnect();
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
