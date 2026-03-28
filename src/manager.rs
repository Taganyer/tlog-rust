//! LogManager - 全局日志管理器
//!
//! 本模块实现了全局单例LogManager，负责管理所有Logger、Appender、Layout实例，
//! 提供统一的入口API，支持从配置文件初始化、惰性创建Logger、配置热重载等功能。

use once_cell::sync::Lazy;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use std::time::SystemTime;

use tokio::sync::mpsc;
use tokio::time::Duration as TokioDuration;

use crate::appender::{
    Appender, CallbackAppender, ConsoleAppender, LogCallback, RollingFileAppender, TcpAppender,
};
use crate::config::{AppenderConfig, Config, LoggerConfig};
use crate::config_parser::ConfigParser;
use crate::error::{Error, Result};
use crate::layout::{ISO8601TimeLayout, Layout, PatternLayout, SimpleLayout, TTCCLayout};
use crate::logger::Logger;
use crate::scheduler::GlobalScheduler;

#[cfg(feature = "tcp-server")]
use crate::server::{TcpServer, TcpServerManager};

/// 全局LogManager单例
static LOG_MANAGER: Lazy<Mutex<Option<LogManager>>> = Lazy::new(|| Mutex::new(None));

/// 全局日志管理器
///
/// LogManager是tlog-rust的全局入口，提供：
/// - 从配置文件或Config结构初始化整个日志系统
/// - 获取/创建命名Logger，支持层级继承
/// - 获取根Logger
/// - 统一关闭和刷新所有日志
/// - 配置文件热重载支持
///
/// # 示例
///
/// ```
/// use tlog_rust::{LogManager, Config};
/// use tlog_rust::error::Result;
///
/// # fn main() -> Result<()> {
/// // 初始化
/// let config = Config::default();
/// LogManager::init(config)?;
///
/// // 获取logger
/// let root = LogManager::root_logger();
/// let logger = LogManager::get_logger("com.example");
///
/// // 关闭
/// LogManager::shutdown_sync();
/// # Ok(())
/// # }
/// ```
pub struct LogManager {
    /// 配置
    config: Config,
    /// 已创建的logger缓存，按名称存储
    loggers: HashMap<String, Arc<Logger>>,
    /// 已创建的appender实例，按名称存储
    appenders: HashMap<String, Arc<dyn Appender>>,
    /// 已创建的layout实例，按类型配置存储
    /// 实际上layout创建后不需要修改，所以可以复用
    layouts: HashMap<String, Arc<dyn Layout>>,
    /// 全局调度器，用于异步appender定时刷新
    scheduler: GlobalScheduler,
    /// 配置文件路径（如果从文件初始化）
    config_path: Option<String>,
    /// 配置文件最后修改时间
    last_modified: Option<SystemTime>,
    /// 配置热重载后台任务句柄（tokio feature启用）
    reload_handle: Option<tokio::task::JoinHandle<()>>,
    /// 热重载关闭通道
    reload_shutdown_tx: Option<mpsc::Sender<()>>,
    /// TCP servers manager (tcp-server feature enabled)
    #[cfg(feature = "tcp-server")]
    tcp_server_manager: Option<TcpServerManager>,
    /// 是否已关闭
    shutdown: bool,
}

impl LogManager {
    /// 初始化LogManager从Config
    ///
    /// 这是全局初始化，必须在使用任何日志之前调用。
    /// 如果已经初始化过，会返回错误。
    ///
    /// # 参数
    /// * `config` - 完整的配置结构
    ///
    /// # 返回
    /// 成功返回Ok(()), 已初始化返回错误
    pub fn init(config: Config) -> Result<()> {
        let mut guard = LOG_MANAGER.lock();
        if guard.is_some() {
            return Err(Error::ConfigParse("LogManager已经初始化过了".to_string()));
        }

        let mut manager = LogManager {
            config: config.clone(),
            loggers: HashMap::new(),
            appenders: HashMap::new(),
            layouts: HashMap::new(),
            scheduler: GlobalScheduler::new(config.flush_interval_ms),
            config_path: None,
            last_modified: None,
            reload_handle: None,
            reload_shutdown_tx: None,
            #[cfg(feature = "tcp-server")]
            tcp_server_manager: None,
            shutdown: false,
        };

        // 预创建所有appender
        for (name, appender_config) in &config.appenders {
            let appender = manager.create_appender(appender_config)?;
            manager.appenders.insert(name.clone(), appender);
        }

        // 创建根logger
        let root_config = config.get_logger_config("");
        let root = manager.create_logger(&root_config)?;
        manager.loggers.insert("".to_string(), root);

        // 预创建所有已配置的logger
        for name in config.loggers.keys() {
            // create_logger会自动处理层级关系
            let _ = manager.get_or_create_logger(name);
        }

        // 启动调度器
        if let Ok(_handle) = tokio::runtime::Handle::try_current() {
            manager.scheduler.start();

            // 启动所有配置的TCP服务器
            #[cfg(feature = "tcp-server")]
            {
                let mut server_manager = TcpServerManager::new();
                for server_config in config.tcp_servers.values() {
                    if let Some(appender) = manager.appenders.get(&server_config.appender_name) {
                        let appender = appender.clone();
                        let server = match TcpServer::new(
                            server_config.name.clone(),
                            &server_config.local_addr,
                            appender,
                            server_config.buffer_size,
                        ) {
                            Ok(s) => s,
                            Err(e) => {
                                eprintln!(
                                    "tlog: 启动TcpServer '{}' 失败: {}",
                                    server_config.name, e
                                );
                                continue;
                            }
                        };
                        let rt = tokio::runtime::Handle::current();
                        rt.block_on(async {
                            if let Err(e) = server_manager.start_server(server).await {
                                eprintln!(
                                    "tlog: 启动TcpServer '{}' 失败: {}",
                                    server_config.name, e
                                );
                            }
                        });
                    }
                }
                manager.tcp_server_manager = Some(server_manager);
            }
        } else {
            eprintln!(
                "tlog: warning: No tokio runtime running, global scheduler not started. Automatic periodic flushing won't work."
            );
            #[cfg(feature = "tcp-server")]
            {
                eprintln!("tlog: warning: No tokio runtime running, TCP servers won't be started.");
            }
        }

        *guard = Some(manager);
        Ok(())
    }

    /// 从配置文件初始化LogManager
    ///
    /// 解析properties格式配置文件并初始化整个日志系统。
    ///
    /// # 参数
    /// * `path` - 配置文件路径
    ///
    /// # 返回
    /// 成功返回Ok(())
    pub fn init_from_file<P: AsRef<Path>>(path: P) -> Result<()> {
        let path = path.as_ref().to_string_lossy().to_string();
        let mut parser = ConfigParser::new();
        let config = parser.parse_file(&path)?;

        // 打印警告
        if !parser.warnings().is_empty() {
            eprintln!("tlog: 配置解析警告:");
            for warning in parser.warnings() {
                eprintln!("  {}", warning);
            }
        }

        // 验证配置
        config.validate()?;

        // 调用init
        Self::init(config)?;

        // 记录配置文件路径和修改时间
        let mut guard = LOG_MANAGER.lock();
        let manager = guard.as_mut().unwrap();
        manager.config_path = Some(path.clone());

        // 获取最后修改时间
        if let Ok(metadata) = fs::metadata(&path)
            && let Ok(modified) = metadata.modified()
        {
            manager.last_modified = Some(modified);
        }

        Ok(())
    }

    /// 获取根logger
    ///
    /// 根logger是所有logger的祖先，总是存在。
    ///
    /// # 返回
    /// 返回根logger的Arc引用
    pub fn root_logger() -> Arc<Logger> {
        let mut guard = LOG_MANAGER.lock();
        let manager = guard.as_mut().expect("LogManager not initialized");
        manager
            .loggers
            .get("")
            .expect("Root logger not found")
            .clone()
    }

    /// 获取指定名称的logger
    ///
    /// 如果logger不存在，会惰性创建，自动找到最近的父logger继承配置。
    ///
    /// # 参数
    /// * `name` - logger名称，使用点分隔层级
    ///
    /// # 返回
    /// 返回logger的Arc引用
    pub fn get_logger(name: &str) -> Arc<Logger> {
        let mut guard = LOG_MANAGER.lock();
        let manager = guard.as_mut().expect("LogManager not initialized");
        manager
            .get_or_create_logger(name)
            .expect("Failed to create logger")
    }

    /// Log a message with debug level through a named logger.
    ///
    /// If the logger doesn't exist, it will be created lazily automatically.
    ///
    /// # Arguments
    /// * `name` - Logger name
    /// * `message` - Message to log
    pub fn debug(name: &str, message: String) {
        let logger = Self::get_logger(name);
        let _ = logger.debug(message);
    }

    /// Log a message with info level through a named logger.
    ///
    /// If the logger doesn't exist, it will be created lazily automatically.
    ///
    /// # Arguments
    /// * `name` - Logger name
    /// * `message` - Message to log
    pub fn info(name: &str, message: String) {
        let logger = Self::get_logger(name);
        let _ = logger.info(message);
    }

    /// Log a message with warn level through a named logger.
    ///
    /// If the logger doesn't exist, it will be created lazily automatically.
    ///
    /// # Arguments
    /// * `name` - Logger name
    /// * `message` - Message to log
    pub fn warn(name: &str, message: String) {
        let logger = Self::get_logger(name);
        let _ = logger.warn(message);
    }

    /// Log a message with error level through a named logger.
    ///
    /// If the logger doesn't exist, it will be created lazily automatically.
    ///
    /// # Arguments
    /// * `name` - Logger name
    /// * `message` - Message to log
    pub fn error(name: &str, message: String) {
        let logger = Self::get_logger(name);
        let _ = logger.error(message);
    }

    /// Log a message with fatal level through a named logger.
    ///
    /// If the logger doesn't exist, it will be created lazily automatically.
    ///
    /// # Arguments
    /// * `name` - Logger name
    /// * `message` - Message to log
    pub fn fatal(name: &str, message: String) {
        let logger = Self::get_logger(name);
        let _ = logger.fatal(message);
    }

    /// 刷新所有appender中的缓冲日志
    ///
    /// 这个方法会调用所有appender的flush方法，确保所有缓冲的日志都写入输出。
    pub fn flush_all() -> Result<()> {
        let mut guard = Self::get_manager()?;
        let manager = guard.as_mut().unwrap();

        // 先刷新调度器中的所有调度任务
        manager.scheduler.flush_all()?;

        // 再刷新所有logger中的所有appender
        for logger in manager.loggers.values() {
            logger.flush()?;
        }

        Ok(())
    }

    /// 关闭整个日志系统
    ///
    /// 关闭过程：
    /// 1. 先取出热重载任务句柄，这样在释放锁之后再等待它完成
    ///    避免在持有锁时等待导致死锁
    ///
    /// 关闭后仍然可以获取logger，但写入日志不会panic，只是不会输出。
    pub async fn shutdown() {
        // Step 1: Get reload handle out of the lock first
        let reload_handle = {
            let mut guard = LOG_MANAGER.lock();
            match guard.as_mut() {
                Some(m) if !m.shutdown => m.reload_handle.take(),
                _ => None,
            }
        };

        // Wait outside of lock - fixes await_holding_lock
        if let Some(handle) = reload_handle {
            let _ = handle.await;
        }

        // Step 2: Do all other work with proper lock handling
        // Take ownership of the entire LogManager out of the lock
        // This works because we're going to drop it anyway
        let mut manager = match LOG_MANAGER.lock().take() {
            Some(m) if !m.shutdown => {
                // Flush while we still have it
                let _ = m.scheduler.flush_all();
                for logger in m.loggers.values() {
                    let _ = logger.flush();
                }
                m
            }
            Some(_) | None => return,
        };

        // Mark as shutdown now that we own it
        manager.shutdown = true;

        // Close scheduler outside the lock - safe, we own it
        let _ = manager.scheduler.shutdown().await;

        // Close TCP servers outside the lock
        #[cfg(feature = "tcp-server")]
        if let Some(mut server_manager) = manager.tcp_server_manager.take() {
            let rt = tokio::runtime::Handle::current();
            rt.block_on(server_manager.shutdown());
        }

        // Just drop it - everything is already cleaned up
        drop(manager);
    }

    /// 关闭整个日志系统（同步版本）
    pub fn shutdown_sync() {
        let mut guard = LOG_MANAGER.lock();
        let manager = match guard.as_mut() {
            Some(m) => m,
            None => return,
        };

        if manager.shutdown {
            return;
        }

        // 先刷新所有调度器中的任务
        let _ = manager.scheduler.flush_all();

        // 再刷新所有logger中的所有appender
        for logger in manager.loggers.values() {
            let _ = logger.flush();
        }

        // 标记为已关闭
        manager.shutdown = true;

        // 清空所有引用
        manager.loggers.clear();
        manager.appenders.clear();

        *guard = None;
    }

    /// 手动检查并重载配置
    ///
    /// 只有当配置文件被修改后才会重新加载，仅更新：
    /// - 已存在logger的日志级别
    /// - 已存在appender的threshold级别
    ///
    /// 不会添加新的appender、logger或修改其他配置。
    ///
    /// 如果重新解析出错，当前配置保持不变。
    ///
    /// # 返回
    /// 成功返回Ok(()), 出错返回错误信息
    pub fn reload_config() -> Result<()> {
        let mut guard = Self::get_manager()?;
        let manager = guard.as_mut().unwrap();

        // 如果没有配置文件路径，无法重载
        let config_path = match &manager.config_path {
            Some(path) => path,
            None => {
                return Err(Error::ConfigParse(
                    "不是从文件初始化，无法重载配置".to_string(),
                ));
            }
        };

        // 获取当前文件修改时间
        let metadata = fs::metadata(config_path)?;
        let modified = metadata.modified()?;

        // 如果没有修改，不需要重载
        if let Some(last_modified) = manager.last_modified
            && modified <= last_modified
        {
            return Ok(());
        }

        // 更新最后修改时间
        manager.last_modified = Some(modified);

        // 重新解析配置
        let mut parser = ConfigParser::new();
        let new_config = match parser.parse_file(config_path) {
            Ok(c) => c,
            Err(e) => {
                // 解析错误，保持当前配置不变
                return Err(Error::ConfigParse(format!(
                    "配置重载解析失败: {}, 保持原配置不变",
                    e
                )));
            }
        };

        // 验证配置
        if let Err(e) = new_config.validate() {
            return Err(Error::ConfigParse(format!(
                "配置验证失败: {}, 保持原配置不变",
                e
            )));
        }

        // 应用配置更改
        manager.apply_config_reload(new_config)?;

        Ok(())
    }

    /// 启动定时配置热重载
    ///
    /// 启动一个后台tokio任务，每隔指定间隔检查配置文件是否被修改，
    /// 如果修改了自动重载。
    ///
    /// # 参数
    /// * `interval` - 检查间隔
    pub fn start_config_reload(interval: Duration) {
        let mut guard = match LOG_MANAGER.lock() {
            guard if guard.is_some() => guard,
            _ => return,
        };
        let manager = guard.as_mut().unwrap();

        let (shutdown_tx, mut shutdown_rx) = mpsc::channel(1);
        manager.reload_shutdown_tx = Some(shutdown_tx);

        let interval_tokio = TokioDuration::from_millis(interval.as_millis() as u64);
        let handle = tokio::spawn(async move {
            let mut ticker = tokio::time::interval(interval_tokio);

            loop {
                tokio::select! {
                    _ = ticker.tick() => {
                        // 调用reload_config，忽略错误（错误已经记录处理）
                        let _ = Self::reload_config();
                    }
                    _ = shutdown_rx.recv() => {
                        break;
                    }
                }
            }
        });

        manager.reload_handle = Some(handle);
    }

    /// 停止配置热重载定时检查
    pub async fn stop_config_reload() {
        // 先取出句柄，在锁外等待避免死锁
        let reload_handle = {
            let mut guard = LOG_MANAGER.lock();
            let manager = match guard.as_mut() {
                Some(m) => m,
                None => return,
            };

            let _ = manager.reload_shutdown_tx.take();
            manager.reload_handle.take()
        };

        if let Some(handle) = reload_handle {
            let _ = handle.await;
        }
    }

    // ========= 内部方法 ==========

    /// 获取全局LogManager的锁
    ///
    /// 如果未初始化，返回错误
    fn get_manager() -> Result<parking_lot::MutexGuard<'static, Option<LogManager>>> {
        let guard = LOG_MANAGER.lock();
        if guard.is_none() {
            Err(Error::ConfigParse(
                "LogManager尚未初始化，请先调用init()或init_from_file()".to_string(),
            ))
        } else {
            Ok(guard)
        }
    }

    /// 根据配置创建Layout实例
    fn create_layout(&mut self, config: &AppenderConfig) -> Result<Arc<dyn Layout>> {
        let layout_type = config.layout.as_str();

        // 检查是否已经创建过相同配置的layout，可以复用
        let cache_key = format!("{}_{:?}", layout_type, config.layout_pattern);
        if let Some(cached) = self.layouts.get(&cache_key) {
            return Ok(cached.clone());
        }

        let layout: Arc<dyn Layout> = match layout_type {
            "simple" => Arc::new(SimpleLayout::new()),
            "iso8601" | "iso" => Arc::new(ISO8601TimeLayout::new()),
            "ttcc" => Arc::new(TTCCLayout::new()),
            "pattern" => {
                let pattern = config.layout_pattern.as_ref().ok_or_else(|| {
                    Error::ConfigParse("PatternLayout需要配置conversionPattern".to_string())
                })?;
                let pattern_layout = PatternLayout::new(pattern)
                    .map_err(|e| Error::ConfigParse(format!("Pattern parse error: {}", e)))?;
                Arc::new(pattern_layout)
            }
            _ => {
                // 未知类型默认使用TTCCLayout
                eprintln!("tlog: 未知layout类型 '{}', 使用默认TTCCLayout", layout_type);
                Arc::new(TTCCLayout::new())
            }
        };

        self.layouts.insert(cache_key, layout.clone());
        Ok(layout)
    }

    /// 根据配置创建Appender实例
    fn create_appender(&mut self, config: &AppenderConfig) -> Result<Arc<dyn Appender>> {
        // 先检查是否已经存在
        if let Some(existing) = self.appenders.get(&config.name) {
            return Ok(existing.clone());
        }

        // 创建layout
        let layout = self.create_layout(config)?;

        // 根据类型创建appender
        let appender: Arc<dyn Appender> = match config.kind.as_str() {
            "console" => {
                // ConsoleAppender uses get_or_create with singleton pattern
                // Default to stdout, async false with 4096 buffer
                let threshold = config.threshold;
                let appender = ConsoleAppender::get_or_create(
                    crate::appender::ConsoleTarget::Stdout,
                    threshold,
                    false,
                    4096,
                    &self.scheduler,
                );
                Arc::new(appender.clone())
            }
            "rollingfile" | "rolling_file" => {
                let file_path = config.file_path.as_ref().ok_or_else(|| {
                    Error::ConfigParse("RollingFileAppender需要File路径".to_string())
                })?;
                let max_size = config.max_file_size.unwrap_or(100 * 1024 * 1024);
                let max_backup = config.max_backup_index.unwrap_or(5);
                let buffer_size = config.buffer_size.unwrap_or(4096);
                let threshold = config.threshold;

                // Convert Arc<dyn Layout> to Box<dyn Layout> by cloning
                // Use the clone_box method to get a new boxed clone
                let layout_box = layout.clone_box();

                let appender = RollingFileAppender::new(
                    file_path.as_ref(),
                    max_size,
                    max_backup,
                    layout_box,
                    threshold,
                    buffer_size,
                    &self.scheduler,
                )?;
                Arc::new(appender)
            }
            "tcp" => {
                let addr = config
                    .remote_addr
                    .as_ref()
                    .ok_or_else(|| Error::ConfigParse("TcpAppender需要RemoteAddr".to_string()))?;
                let buffer_size = config.buffer_size.unwrap_or(64 * 1024);
                let threshold = config.threshold;

                let server_addr: std::net::SocketAddr =
                    addr.parse().map_err(crate::error::Error::AddrParse)?;
                let appender = TcpAppender::with_options(
                    server_addr,
                    buffer_size,
                    5000, // 5s min reconnect interval
                    threshold,
                    &self.scheduler,
                )?;
                Arc::new(appender)
            }
            "callback" => {
                // Callback需要用户提供回调函数，这里默认创建一个空回调
                // 用户应该替换它，或者用builder API创建
                let callback: crate::appender::LogCallback = Box::new(|_| {});
                let appender = CallbackAppender::new(callback);
                appender.set_threshold(config.threshold);
                Arc::new(appender)
            }
            _ => {
                eprintln!(
                    "tlog: 未知appender类型 '{}', 使用ConsoleAppender代替",
                    config.kind
                );
                let threshold = config.threshold;
                let appender = ConsoleAppender::get_or_create(
                    crate::appender::ConsoleTarget::Stdout,
                    threshold,
                    false,
                    4096,
                    &self.scheduler,
                );
                Arc::new(appender.clone())
            }
        };

        self.appenders.insert(config.name.clone(), appender.clone());
        Ok(appender)
    }

    /// 根据配置创建Logger实例
    fn create_logger(&mut self, config: &LoggerConfig) -> Result<Arc<Logger>> {
        // 收集所有appender引用
        let mut appender_refs = Vec::new();
        for appender_name in &config.appenders {
            if let Some(appender) = self.appenders.get(appender_name) {
                appender_refs.push(appender.clone());
            } else {
                eprintln!(
                    "tlog: logger '{}' 引用了不存在的appender '{}', 忽略",
                    config.name, appender_name
                );
            }
        }

        let mut logger = Logger::new(
            config.name.clone(),
            config.level.unwrap(),
            config.additivity.unwrap_or(true),
        );

        for appender in appender_refs {
            logger.add_appender(appender);
        }

        Ok(Arc::new(logger))
    }

    /// 获取或创建logger
    fn get_or_create_logger(&mut self, name: &str) -> Result<Arc<Logger>> {
        // 检查缓存
        if let Some(exists) = self.loggers.get(name) {
            return Ok(exists.clone());
        }

        // 从配置获取有效配置
        let effective_config = self.config.get_logger_config(name);
        let logger = self.create_logger(&effective_config)?;
        self.loggers.insert(name.to_string(), logger.clone());

        Ok(logger)
    }

    /// Register a callback for a callback appender by name.
    ///
    /// This method finds the callback appender with the given name and replaces
    /// its callback with the provided one. This allows users to initialize from
    /// a config file and then register custom callbacks without having to manually
    /// get the appender instance.
    ///
    /// # Arguments
    /// * `appender_name` - Name of the callback appender in configuration
    /// * `callback` - The callback function to register
    ///
    /// # Returns
    /// * `Ok(())` - Callback registered successfully
    /// * `Err(Error)` - Appender not found or not a callback appender
    pub fn register_callback(appender_name: &str, callback: LogCallback) -> Result<()> {
        let mut guard = Self::get_manager()?;
        let manager = guard.as_mut().unwrap();

        // Find the appender by name
        let appender = manager.appenders.get(appender_name)
            .ok_or_else(|| Error::ConfigParse(format!(
                "Appender '{}' not found, cannot register callback",
                appender_name
            )))?;

        // Use as_any to get &dyn Any and downcast reference
        let appender_any = appender.as_any();
        if let Some(callback_appender) = appender_any.downcast_ref::<CallbackAppender>() {
            // We have it - set the new callback
            callback_appender.set_callback(callback);
            Ok(())
        } else {
            Err(Error::ConfigParse(format!(
                "Appender '{}' is not a callback appender, cannot register callback",
                appender_name
            )))
        }
    }

    /// 应用配置重载
    fn apply_config_reload(&mut self, new_config: Config) -> Result<()> {
        // 更新已存在logger的日志级别
        // 更新已存在appender的threshold级别
        // 不添加新appender、logger或修改其他配置
        for (name, new_logger_config) in &new_config.loggers {
            if let Some(exists_logger) = self.loggers.get(name)
                && let Some(new_level) = new_logger_config.level
            {
                // Arc::try_unwrap 只有当前我们是唯一持有者时才能成功，现在我们持有全局锁，所以肯定成功
                if let Ok(mut exists_logger) = Arc::try_unwrap(exists_logger.clone()) {
                    exists_logger.set_level(new_level);
                    let arc = Arc::new(exists_logger);
                    self.loggers.insert(name.clone(), arc);
                }
            }
        }

        // 更新根logger级别
        if let Some(new_level) = new_config.root.level
            && let Some(root) = self.loggers.get("")
            && let Ok(mut root_owned) = Arc::try_unwrap(root.clone())
        {
            root_owned.set_level(new_level);
            let arc = Arc::new(root_owned);
            self.loggers.insert("".to_string(), arc);
        }

        // 更新已存在appender的threshold级别
        for (name, new_appender_config) in &new_config.appenders {
            if let Some(exists_appender) = self.appenders.get(name) {
                // 每个appender都支持set_threshold方法
                exists_appender.set_threshold(new_appender_config.threshold);
            }
        }

        Ok(())
    }
}

// 确保所有trait对象都是Send + Sync
// LogManager本身也应该是Send + Sync，因为所有内部状态都被Mutex保护
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LogLevel, config::Config};

    #[test]
    fn test_send_sync() {
        fn assert_send<T: Send + Sync>() {}
        assert_send::<LogManager>();
        assert_send::<Arc<Logger>>();
        assert_send::<Arc<dyn Appender>>();
        assert_send::<Arc<dyn Layout>>();
        // 清理全局状态以便其他测试
        let mut guard = LOG_MANAGER.lock();
        *guard = None;
    }

    #[test]
    fn test_init_default() {
        // 清空可能残留的全局状态
        {
            let mut guard = LOG_MANAGER.lock();
            *guard = None;
        }

        let config = Config::default();
        assert!(LogManager::init(config).is_ok());

        let root = LogManager::root_logger();
        assert_eq!(root.name(), "");
        assert_eq!(root.level(), LogLevel::Info);

        let logger = LogManager::get_logger("test");
        assert_eq!(logger.level(), LogLevel::Info);

        LogManager::shutdown_sync();
        // 确保清空
        {
            let mut guard = LOG_MANAGER.lock();
            *guard = None;
        }
    }

    #[test]
    fn test_lazy_creation() {
        // 清空可能残留的全局状态
        {
            let mut guard = LOG_MANAGER.lock();
            *guard = None;
        }

        let config = Config::default();
        LogManager::init(config).unwrap();

        // 惰性创建不存在的logger
        let _logger = LogManager::get_logger("com.example.app");
        // 应该已经创建并缓存
        {
            let mut guard = LOG_MANAGER.lock();
            let manager = guard.as_mut().unwrap();
            assert!(manager.loggers.contains_key("com.example.app"));
        }

        LogManager::shutdown_sync();
    }

    #[test]
    fn test_double_init_fails() {
        // 清空可能残留的全局状态
        {
            let mut guard = LOG_MANAGER.lock();
            *guard = None;
        }

        let config1 = Config::default();
        assert!(LogManager::init(config1).is_ok());

        let config2 = Config::default();
        assert!(LogManager::init(config2).is_err());

        LogManager::shutdown_sync();
        // 确保清空
        {
            let mut guard = LOG_MANAGER.lock();
            *guard = None;
        }
    }

    #[test]
    fn test_flush_all() {
        // 清空可能残留的全局状态
        {
            let mut guard = LOG_MANAGER.lock();
            *guard = None;
        }

        let config = Config::default();
        assert!(LogManager::init(config).is_ok());
        assert!(LogManager::flush_all().is_ok());
        LogManager::shutdown_sync();
        // 确保清空
        {
            let mut guard = LOG_MANAGER.lock();
            *guard = None;
        }
    }

    #[test]
    fn test_register_callback_success() {
        // 清空可能残留的全局状态
        {
            let mut guard = LOG_MANAGER.lock();
            *guard = None;
        }

        use crate::appender::LogCallback;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let counter = std::sync::Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();

        // Create config with a callback appender
        let mut config = Config::default();
        config.appenders.insert(
            "my_callback".to_string(),
            AppenderConfig {
                name: "my_callback".to_string(),
                kind: "callback".to_string(),
                threshold: LogLevel::All,
                layout: "simple".to_string(),
                layout_pattern: None,
                file_path: None,
                max_file_size: None,
                max_backup_index: None,
                remote_addr: None,
                buffer_size: None,
                extras: Default::default(),
            },
        );
        config.root.appenders.push("my_callback".to_string());
        config.root.level = Some(LogLevel::All);

        // Initialize
        assert!(LogManager::init(config).is_ok());

        // Register callback after init
        let callback: LogCallback = Box::new(move |_| {
            counter_clone.fetch_add(1, Ordering::SeqCst);
        });

        // Should succeed
        assert!(LogManager::register_callback("my_callback", callback).is_ok());

        // Log something
        let root = LogManager::root_logger();
        let _ = root.info("test message".to_string());

        // Counter should be incremented
        assert_eq!(counter.load(Ordering::SeqCst), 1);

        LogManager::shutdown_sync();
        // 清空以便下一个测试
        {
            let mut guard = LOG_MANAGER.lock();
            *guard = None;
        }
    }

    #[test]
    fn test_register_callback_not_found() {
        // 清空可能残留的全局状态
        {
            let mut guard = LOG_MANAGER.lock();
            *guard = None;
        }

        use crate::appender::LogCallback;

        let callback: LogCallback = Box::new(|_| {});
        let config = Config::default();
        assert!(LogManager::init(config).is_ok());

        // Appender doesn't exist - should return error
        assert!(LogManager::register_callback("non_existent", callback).is_err());

        LogManager::shutdown_sync();
        // 清空以便下一个测试
        {
            let mut guard = LOG_MANAGER.lock();
            *guard = None;
        }
    }

    #[test]
    fn test_register_callback_not_callback_appender() {
        // 清空可能残留的全局状态
        {
            let mut guard = LOG_MANAGER.lock();
            *guard = None;
        }

        use crate::appender::LogCallback;

        let callback: LogCallback = Box::new(|_| {});
        let mut config = Config::default();
        config.appenders.insert(
            "my_console".to_string(),
            AppenderConfig {
                name: "my_console".to_string(),
                kind: "console".to_string(),
                threshold: LogLevel::All,
                layout: "simple".to_string(),
                layout_pattern: None,
                file_path: None,
                max_file_size: None,
                max_backup_index: None,
                remote_addr: None,
                buffer_size: None,
                extras: Default::default(),
            },
        );

        assert!(LogManager::init(config).is_ok());

        // appender exists but is not a callback appender - should return error
        assert!(LogManager::register_callback("my_console", callback).is_err());

        LogManager::shutdown_sync();
        // 清空以便下一个测试
        {
            let mut guard = LOG_MANAGER.lock();
            *guard = None;
        }
    }

    #[test]
    fn test_static_logging_methods() {
        // 清空可能残留的全局状态
        {
            let mut guard = LOG_MANAGER.lock();
            *guard = None;
        }

        use crate::appender::LogCallback;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let counter = std::sync::Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();

        // Create config with callback appender
        let mut config = Config::default();
        config.appenders.insert(
            "callback".to_string(),
            AppenderConfig {
                name: "callback".to_string(),
                kind: "callback".to_string(),
                threshold: LogLevel::All,
                layout: "simple".to_string(),
                layout_pattern: None,
                file_path: None,
                max_file_size: None,
                max_backup_index: None,
                remote_addr: None,
                buffer_size: None,
                extras: Default::default(),
            },
        );
        config.root.appenders.push("callback".to_string());
        config.root.level = Some(LogLevel::All);

        // Initialize
        assert!(LogManager::init(config).is_ok());

        // Register callback that counts calls
        let callback: LogCallback = Box::new(move |_| {
            counter_clone.fetch_add(1, Ordering::SeqCst);
        });
        assert!(LogManager::register_callback("callback", callback).is_ok());

        // Test static methods with existing and non-existing loggers
        // Lazy creation should handle non-existing automatically
        LogManager::debug("com.example", "debug".to_string());
        LogManager::info("com.example.app", "info".to_string());
        LogManager::warn("com.example.app.module", "warn".to_string());
        LogManager::error("non.existent.logger", "error".to_string());
        LogManager::fatal("another.one", "fatal".to_string());

        // All 5 messages should be logged
        assert_eq!(counter.load(Ordering::SeqCst), 5);

        // Verify all loggers were created in cache
        {
            let mut guard = LOG_MANAGER.lock();
            let manager = guard.as_mut().unwrap();
            assert!(manager.loggers.contains_key(""));
            assert!(manager.loggers.contains_key("com.example"));
            assert!(manager.loggers.contains_key("com.example.app"));
            assert!(manager.loggers.contains_key("com.example.app.module"));
            assert!(manager.loggers.contains_key("non.existent.logger"));
            assert!(manager.loggers.contains_key("another.one"));
        }

        LogManager::shutdown_sync();
        // 清空以便下一个测试
        {
            let mut guard = LOG_MANAGER.lock();
            *guard = None;
        }
    }

    #[tokio::test]
    async fn test_set_callback_multiple_times() {
        // 清空可能残留的全局状态
        {
            let mut guard = LOG_MANAGER.lock();
            *guard = None;
        }

        use crate::appender::LogCallback;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let counter1 = std::sync::Arc::new(AtomicUsize::new(0));
        let counter1_clone = counter1.clone();
        let callback1: LogCallback = Box::new(move |_| {
            counter1_clone.fetch_add(1, Ordering::SeqCst);
        });

        let counter2 = std::sync::Arc::new(AtomicUsize::new(0));
        let counter2_clone = counter2.clone();

        let mut config = Config::default();
        config.appenders.insert(
            "cb".to_string(),
            AppenderConfig {
                name: "cb".to_string(),
                kind: "callback".to_string(),
                threshold: LogLevel::All,
                layout: "simple".to_string(),
                layout_pattern: None,
                file_path: None,
                max_file_size: None,
                max_backup_index: None,
                remote_addr: None,
                buffer_size: None,
                extras: Default::default(),
            },
        );
        config.root.appenders.push("cb".to_string());
        config.root.level = Some(LogLevel::All);

        assert!(LogManager::init(config).is_ok());

        // Register first callback
        assert!(LogManager::register_callback("cb", callback1).is_ok());
        LogManager::info("test", "msg1".to_string());
        assert_eq!(counter1.load(Ordering::SeqCst), 1);
        assert_eq!(counter2.load(Ordering::SeqCst), 0);

        // Register second callback replacing the first
        let callback2: LogCallback = Box::new(move |_| {
            counter2_clone.fetch_add(1, Ordering::SeqCst);
        });
        assert!(LogManager::register_callback("cb", callback2).is_ok());
        LogManager::info("test", "msg2".to_string());
        assert_eq!(counter1.load(Ordering::SeqCst), 1); // still 1
        assert_eq!(counter2.load(Ordering::SeqCst), 1); // now incremented

        LogManager::shutdown_sync();
        // 清空以便下一个测试
        {
            let mut guard = LOG_MANAGER.lock();
            *guard = None;
        }
    }
}
