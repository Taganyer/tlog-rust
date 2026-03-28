//! tlog-rust 配置结构定义
//!
//! 本模块定义了日志系统使用的配置结构，包括日志器配置、Appender配置
//! 以及整体配置结构，同时实现了日志级别过滤逻辑

use std::collections::HashMap;

use crate::{LogLevel, LogRecord, Result, Error};

/// 单个日志器的配置
#[derive(Debug, Clone, PartialEq)]
pub struct LoggerConfig {
    /// 日志器名称
    pub name: String,
    /// 此日志器允许的最小日志级别，如果为None则继承父日志器级别
    pub level: Option<LogLevel>,
    /// 关联到此日志器的Appender名称列表
    pub appenders: Vec<String>,
    /// 是否继承父日志器的Appender，如果为None则继承父日志器设置
    pub additivity: Option<bool>,
}

impl Default for LoggerConfig {
    fn default() -> Self {
        Self {
            name: String::new(),
            level: None,
            appenders: Vec::new(),
            additivity: None,
        }
    }
}

impl LoggerConfig {
    /// 使用给定名称创建新的日志器配置
    ///
    /// 其他字段使用默认值（不覆盖父级）
    pub fn new(name: String) -> Self {
        Self {
            name,
            ..Default::default()
        }
    }

    /// 检查日志记录是否通过此日志器的级别过滤
    ///
    /// 当日志记录级别 >= 日志器级别时返回 `true`
    pub fn is_enabled(&self, record: &LogRecord) -> bool {
        // 调用此方法时必须已经解析了有效配置，所以level一定是Some
        record.level() >= self.level.unwrap()
    }
}

/// Appender 的配置
#[derive(Debug, Clone, PartialEq)]
pub struct AppenderConfig {
    /// Appender 名称
    pub name: String,
    /// Appender 类型 (console/rolling_file/tcp/callback)
    pub kind: String,
    /// Appender 的最小日志级别阈值
    pub threshold: LogLevel,
    /// Appender 使用的布局类型
    pub layout: String,
    /// 模式布局的可选模式字符串
    pub layout_pattern: Option<String>,
    /// rolling_file appender 的文件路径
    pub file_path: Option<String>,
    /// 单个文件滚动前的最大大小
    pub max_file_size: Option<u64>,
    /// 保留的最大备份文件数量
    pub max_backup_index: Option<u32>,
    /// tcp appender 的远程地址
    pub remote_addr: Option<String>,
    /// 缓冲 Appender 的缓冲区大小
    pub buffer_size: Option<usize>,
    /// 额外的自定义参数
    pub extras: HashMap<String, String>,
}

impl AppenderConfig {
    /// 使用给定名称和类型创建新的 Appender 配置
    ///
    /// 其他字段使用默认值
    pub fn new(name: String, kind: String) -> Self {
        Self {
            name,
            kind,
            threshold: LogLevel::All,
            layout: "ttcc".to_string(),
            layout_pattern: None,
            file_path: None,
            max_file_size: Some(100 * 1024 * 1024), // 100MB
            max_backup_index: Some(5),
            remote_addr: None,
            buffer_size: Some(4096), // 4KB
            extras: HashMap::new(),
        }
    }

    /// 检查日志记录是否通过此 Appender 的阈值过滤
    ///
    /// 当日志记录级别 >= Appender 阈值时返回 `true`
    pub fn is_enabled(&self, record: &LogRecord) -> bool {
        record.level() >= self.threshold
    }

    /// 验证 Appender 配置
    ///
    /// 根据 Appender 类型检查必填字段是否存在
    pub fn validate(&self) -> Result<()> {
        match self.kind.as_str() {
            "rolling_file" => {
                if self.file_path.is_none() {
                    return Err(Error::ConfigParse(
                        "rolling_file appender 需要 'file_path' 字段".to_string()
                    ));
                }
            }
            "tcp" => {
                if self.remote_addr.is_none() {
                    return Err(Error::ConfigParse(
                        "tcp appender 需要 'remote_addr' 字段".to_string()
                    ));
                }
            }
            _ => {}
        }
        Ok(())
    }
}

/// TCP服务器配置
#[derive(Debug, Clone, PartialEq)]
pub struct TcpServerConfig {
    /// 服务器名称
    pub name: String,
    /// 转发到的Appender名称
    pub appender_name: String,
    /// 绑定的本地地址
    pub local_addr: String,
    /// 接收缓冲区大小
    pub buffer_size: usize,
}

impl Default for TcpServerConfig {
    fn default() -> Self {
        Self {
            name: String::new(),
            appender_name: String::new(),
            local_addr: String::new(),
            buffer_size: 1024 * 1024, // 1MB default
        }
    }
}

/// 日志系统的整体配置
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// 根日志器配置
    pub root: LoggerConfig,
    /// 命名日志器配置的映射表
    pub loggers: HashMap<String, LoggerConfig>,
    /// Appender 配置的映射表
    pub appenders: HashMap<String, AppenderConfig>,
    /// TCP服务器配置的映射表
    pub tcp_servers: HashMap<String, TcpServerConfig>,
    /// 自动刷新间隔，单位毫秒
    pub flush_interval_ms: u64,
}

impl Default for Config {
    fn default() -> Self {
        let mut appenders = HashMap::new();
        // Add a default console appender
        appenders.insert("console".to_string(), AppenderConfig {
            name: "console".to_string(),
            kind: "console".to_string(),
            threshold: LogLevel::All,
            layout: "simple".to_string(),
            layout_pattern: None,
            file_path: None,
            max_file_size: None,
            max_backup_index: None,
            remote_addr: None,
            buffer_size: None,
            extras: HashMap::new(),
        });
        
        let root = LoggerConfig {
            name: "".to_string(),
            level: Some(LogLevel::Info),
            appenders: vec!["console".to_string()],
            additivity: Some(true),
        };
        
        Config {
            root,
            loggers: HashMap::new(),
            appenders,
            tcp_servers: HashMap::new(),
            flush_interval_ms: 5000,
        }
    }
}

impl Config {
    /// 创建新的默认配置
    pub fn new() -> Self {
        Self::default()
    }

    /// 根据名称获取日志器的有效配置
    ///
    /// 通过遍历日志器名称层级结构解析配置继承，返回最具体的配置
    /// 如果子日志器没有指定，则从父日志器继承级别和 Appender
    pub fn get_logger_config(&self, name: &str) -> LoggerConfig {
        let mut result = self.root.clone();

        if name.is_empty() || name == "root" {
            result.name = name.to_string();
            return result;
        }

        // 分割为组件并逐步构建路径
        let components: Vec<&str> = name.split('.').collect();
        let mut current_path = String::new();

        for (i, &component) in components.iter().enumerate() {
            if i > 0 {
                current_path.push('.');
            }
            current_path.push_str(component);

            if let Some(config) = self.loggers.get(&current_path) {
                // 如果此配置设置了级别，则覆盖 - 子配置覆盖父配置
                if let Some(level) = config.level {
                    result.level = Some(level);
                }

                // 如果设置了additivity，更新它
                if let Some(additivity) = config.additivity {
                    result.additivity = Some(additivity);
                }

                // 如果 additivity 为 false，则清空父类的 appenders
                if !result.additivity.unwrap_or(true) {
                    result.appenders.clear();
                }

                // 添加此配置的 appenders
                if !config.appenders.is_empty() {
                    result.appenders.extend(config.appenders.clone());
                }
            }
        }

        result.name = name.to_string();
        result
    }

    /// 根据日志器配置检查是否应该记录此日志
    ///
    /// 仅检查日志器级别过滤，不检查 Appender 阈值
    pub fn is_logger_enabled(&self, logger_name: &str, record: &LogRecord) -> bool {
        let config = self.get_logger_config(logger_name);
        config.is_enabled(record)
    }

    /// 检查日志记录是否同时通过日志器和 Appender 两级过滤
    ///
    /// 只有同时通过日志器级别过滤和 Appender 阈值过滤才返回 `true`
    pub fn is_enabled(&self, logger_name: &str, appender_name: &str, record: &LogRecord) -> bool {
        let logger_config = self.get_logger_config(logger_name);
        if !logger_config.is_enabled(record) {
            return false;
        }

        if let Some(appender_config) = self.appenders.get(appender_name) {
            appender_config.is_enabled(record)
        } else {
            // 如果 Appender 不存在，不记录
            false
        }
    }

    /// 验证整个配置
    ///
    /// 检查所有 Appender 的必填字段都存在
    pub fn validate(&self) -> Result<()> {
        for (name, appender) in &self.appenders {
            if let Err(e) = appender.validate() {
                return Err(Error::ConfigParse(format!(
                    "Appender '{}' 配置无效: {}",
                    name, e
                )));
            }
        }

        for (name, server) in &self.tcp_servers {
            if server.appender_name.is_empty() {
                return Err(Error::ConfigParse(format!(
                    "TcpServer '{}' 未指定Appender名称",
                    name
                )));
            }
            if server.local_addr.is_empty() {
                return Err(Error::ConfigParse(format!(
                    "TcpServer '{}' 未指定local地址",
                    name
                )));
            }
            if !self.appenders.contains_key(&server.appender_name) {
                return Err(Error::ConfigParse(format!(
                    "TcpServer '{}' 指定的Appender '{}' 不存在",
                    name, server.appender_name
                )));
            }
        }

        Ok(())
    }
}

// 所有类型自动实现 Send + Sync，因为所有字段都是 Send + Sync
// HashMap<String, ...> 是 Send + Sync，Vec<String> 是 Send + Sync，LogLevel 是 Copy & 'static
// 不需要显式的 unsafe 实现

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LogLevel;

    #[test]
    fn test_logger_level_filtering() {
        // Error level: only Error, Fatal, Off should pass
        let mut config = LoggerConfig::new("test".to_string());
        config.level = Some(LogLevel::Error);

        let _all_record = LogRecord::new(LogLevel::All, "test".into(), "test".into());
        let debug_record = LogRecord::new(LogLevel::Debug, "test".into(), "test".into());
        let info_record = LogRecord::new(LogLevel::Info, "test".into(), "test".into());
        let warn_record = LogRecord::new(LogLevel::Warn, "test".into(), "test".into());
        let error_record = LogRecord::new(LogLevel::Error, "test".into(), "test".into());
        let fatal_record = LogRecord::new(LogLevel::Fatal, "test".into(), "test".into());
        let off_record = LogRecord::new(LogLevel::Off, "test".into(), "test".into());

        assert!(!config.is_enabled(&debug_record));
        assert!(!config.is_enabled(&info_record));
        assert!(!config.is_enabled(&warn_record));
        assert!(config.is_enabled(&error_record));
        assert!(config.is_enabled(&fatal_record));
        assert!(config.is_enabled(&off_record));

        // Warn level: Warn, Error, Fatal, Off should pass
        config.level = Some(LogLevel::Warn);
        assert!(!config.is_enabled(&debug_record));
        assert!(!config.is_enabled(&info_record));
        assert!(config.is_enabled(&warn_record));
        assert!(config.is_enabled(&error_record));
        assert!(config.is_enabled(&fatal_record));
        assert!(config.is_enabled(&off_record));
    }

    #[test]
    fn test_appender_threshold_filtering() {
        let mut config = AppenderConfig::new("test".to_string(), "console".to_string());
        config.threshold = LogLevel::Info;

        let debug_record = LogRecord::new(LogLevel::Debug, "test".into(), "test".into());
        let info_record = LogRecord::new(LogLevel::Info, "test".into(), "test".into());
        let error_record = LogRecord::new(LogLevel::Error, "test".into(), "test".into());

        assert!(!config.is_enabled(&debug_record));
        assert!(config.is_enabled(&info_record));
        assert!(config.is_enabled(&error_record));
    }

    #[test]
    fn test_combined_filtering() {
        let mut config = Config::new();

        // Logger level is Info
        config.root.level = Some(LogLevel::Info);

        // Appender threshold is Error
        let mut appender = AppenderConfig::new("console".to_string(), "console".to_string());
        appender.threshold = LogLevel::Error;
        config.appenders.insert("console".to_string(), appender);
        config.root.appenders.push("console".to_string());

        let info_record = LogRecord::new(LogLevel::Info, "root".into(), "test".into());
        let warn_record = LogRecord::new(LogLevel::Warn, "root".into(), "test".into());
        let error_record = LogRecord::new(LogLevel::Error, "root".into(), "test".into());
        let fatal_record = LogRecord::new(LogLevel::Fatal, "root".into(), "test".into());

        assert!(!config.is_enabled("root", "console", &info_record));
        assert!(!config.is_enabled("root", "console", &warn_record));
        assert!(config.is_enabled("root", "console", &error_record));
        assert!(config.is_enabled("root", "console", &fatal_record));
    }

    #[test]
    fn test_default_config() {
        let config = Config::default();

        assert_eq!(config.root.level, Some(LogLevel::Info));
        assert_eq!(config.flush_interval_ms, 5000);
        assert!(config.loggers.is_empty());
        assert!(!config.appenders.is_empty());
        assert!(config.appenders.contains_key("console"));
    }

    #[test]
    fn test_logger_inheritance() {
        let mut config = Config::new();
        // 清空默认的根日志器appenders以便测试纯净继承
        config.root.appenders.clear();

        let mut parent = LoggerConfig::new("com".to_string());
        parent.level = Some(LogLevel::Debug);
        parent.appenders.push("parent".to_string());
        config.loggers.insert("com".to_string(), parent);

        let mut child = LoggerConfig::new("com.example".to_string());
        child.level = Some(LogLevel::Error);
        config.loggers.insert("com.example".to_string(), child);

        let mut grandchild = LoggerConfig::new("com.example.app".to_string());
        grandchild.appenders.push("grandchild".to_string());
        grandchild.additivity = Some(true);
        config.loggers.insert("com.example.app".to_string(), grandchild);

        // 获取孙子的配置
        let effective = config.get_logger_config("com.example.app");

        // 应该继承 child 的级别 (Error)，而不是 parent 的 (Debug)
        assert_eq!(effective.level.unwrap(), LogLevel::Error);
        // 因为 additivity 为 true，应该包含父级和当前的 appenders
        assert_eq!(effective.appenders, vec!["parent".to_string(), "grandchild".to_string()]);

        // 测试 additivity 为 false
        config.loggers.get_mut("com.example.app").unwrap().additivity = Some(false);
        let effective = config.get_logger_config("com.example.app");
        // 应该只包含孙子自己的 appenders，不包含父级的
        assert_eq!(effective.appenders, vec!["grandchild".to_string()]);
    }

    #[test]
    fn test_validate_appender() {
        // Rolling file without file path should fail
        let appender = AppenderConfig::new("file".to_string(), "rolling_file".to_string());
        assert!(appender.validate().is_err());

        // Rolling file with file path should pass
        let mut appender = AppenderConfig::new("file".to_string(), "rolling_file".to_string());
        appender.file_path = Some("/var/log/test.log".to_string());
        assert!(appender.validate().is_ok());

        // TCP without remote address should fail
        let appender = AppenderConfig::new("tcp".to_string(), "tcp".to_string());
        assert!(appender.validate().is_err());

        // TCP with remote address should pass
        let mut appender = AppenderConfig::new("tcp".to_string(), "tcp".to_string());
        appender.remote_addr = Some("127.0.0.1:1234".to_string());
        assert!(appender.validate().is_ok());

        // Console doesn't require any extra fields
        let appender = AppenderConfig::new("console".to_string(), "console".to_string());
        assert!(appender.validate().is_ok());
    }

    #[test]
    fn test_default_values() {
        let mut logger = LoggerConfig::new("test".to_string());
        logger.level = Some(LogLevel::Info);
        assert_eq!(logger.level, Some(LogLevel::Info));
        assert!(logger.appenders.is_empty());
        assert!(logger.additivity.is_none());

        let appender = AppenderConfig::new("test".to_string(), "console".to_string());
        assert_eq!(appender.threshold, LogLevel::All);
        assert_eq!(appender.layout, "ttcc");
        assert!(appender.layout_pattern.is_none());
        assert_eq!(appender.max_file_size, Some(100 * 1024 * 1024));
        assert_eq!(appender.max_backup_index, Some(5));
        assert_eq!(appender.buffer_size, Some(4096));

        let config = Config::new();
        assert_eq!(config.root.level, Some(LogLevel::Info));
        assert_eq!(config.flush_interval_ms, 5000);
    }

    #[test]
    fn test_send_sync() {
        fn assert_send<T: Send>() {}
        fn assert_sync<T: Sync>() {}

        assert_send::<LoggerConfig>();
        assert_sync::<LoggerConfig>();
        assert_send::<AppenderConfig>();
        assert_sync::<AppenderConfig>();
        assert_send::<Config>();
        assert_sync::<Config>();
    }
}
