//! 配置文件解析器
//!
//! 本模块实现了对原C版本tlog风格properties配置文件的完整解析，
//! 支持所有原配置语法，生成配置结构供LogManager初始化组件。

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use crate::config::{AppenderConfig, Config, LoggerConfig, TcpServerConfig};
use crate::error::{Error, Result};
use crate::level::LogLevel;

// Type alias for logger builder entry: (level, appender_names, additivity)
type LoggerBuilderEntry = (Option<LogLevel>, Vec<String>, Option<bool>);

/// 配置解析器，负责从文件或字符串解析tlog配置
#[derive(Debug, Default)]
pub struct ConfigParser {
    /// 解析过程中收集的警告信息
    warnings: Vec<String>,
}

impl ConfigParser {
    /// 创建新的配置解析器
    pub fn new() -> Self {
        Self {
            warnings: Vec::new(),
        }
    }

    /// 获取解析过程中产生的所有警告
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// 清空警告列表
    pub fn clear_warnings(&mut self) {
        self.warnings.clear();
    }

    /// 从文件解析配置
    ///
    /// # 参数
    /// * `path` - 配置文件路径
    ///
    /// # 返回
    /// 解析成功返回配置结构，失败返回错误
    pub fn parse_file<P: AsRef<Path>>(&mut self, path: P) -> Result<Config> {
        let file = File::open(path)?;
        let reader = BufReader::new(file);
        self.parse_reader(reader)
    }

    /// 从字符串解析配置
    ///
    /// # 参数
    /// * `content` - 配置文件内容字符串
    ///
    /// # 返回
    /// 解析成功返回配置结构，失败返回错误
    pub fn parse_str(&mut self, content: &str) -> Result<Config> {
        let reader = BufReader::new(content.as_bytes());
        self.parse_reader(reader)
    }

    /// 从读取器解析配置
    fn parse_reader<R: BufRead>(&mut self, reader: R) -> Result<Config> {
        let mut config = Config::default();
        let mut appender_builder: HashMap<String, (String, HashMap<String, String>)> =
            HashMap::new();
        let mut logger_builder: HashMap<String, LoggerBuilderEntry> = HashMap::new();
        let mut server_builder: HashMap<String, (String, HashMap<String, String>)> = HashMap::new();

        let mut line_num = 0;
        for line in reader.lines() {
            line_num += 1;
            let line = match line {
                Ok(l) => l,
                Err(e) => {
                    return Err(Error::ConfigParse(format!(
                        "读取配置文件第{}行失败: {}",
                        line_num, e
                    )));
                }
            };

            let line = line.trim();
            // 忽略空行和注释
            if line.is_empty() || line.starts_with('#') {
                continue;
            }

            if let Err(e) = self.parse_line(
                line,
                line_num,
                &mut config,
                &mut appender_builder,
                &mut logger_builder,
                &mut server_builder,
            ) {
                return Err(Error::ConfigParse(format!("第{}行: {}", line_num, e)));
            }
        }

        // 构建logger配置
        for (name, (level, appenders, additivity)) in logger_builder {
            let mut logger_config = LoggerConfig::new(name.clone());
            logger_config.level = level;
            logger_config.appenders = appenders;
            logger_config.additivity = additivity;
            config.loggers.insert(name, logger_config);
        }

        // 构建appender配置
        for (name, (kind, params)) in appender_builder {
            let kind = normalize_type(&kind);
            let mut appender_config = AppenderConfig::new(name.clone(), kind);

            for (key, value) in params {
                self.apply_appender_param(&mut appender_config, &key, &value);
            }

            config.appenders.insert(name, appender_config);
        }

        // 构建tcp server配置
        for (name, (appender_name, params)) in server_builder {
            let mut server_config = TcpServerConfig {
                name: name.clone(),
                appender_name: appender_name.clone(),
                ..Default::default()
            };

            for (key, value) in params {
                match key.as_str() {
                    "local" | "Local" | "local_addr" => {
                        server_config.local_addr = value.clone();
                    }
                    "FixedBufferSize" | "fixedBufferSize" | "fixed_buffer_size" => {
                        if let Ok(size) = parse_size(&value) {
                            server_config.buffer_size = size as usize;
                        } else {
                            self.add_warning(
                                0,
                                format!(
                                    "TcpServer '{}' FixedBufferSize '{}' 无效，使用默认值",
                                    name, value
                                ),
                            );
                        }
                    }
                    _ => {
                        self.add_warning(
                            0,
                            format!("TcpServer '{}' 未知参数 '{}' 忽略", name, key),
                        );
                    }
                }
            }

            config.tcp_servers.insert(name, server_config);
        }

        // 验证配置
        config.validate()?;

        Ok(config)
    }

    /// 解析单行配置
    fn parse_line(
        &mut self,
        line: &str,
        line_num: usize,
        config: &mut Config,
        appender_builder: &mut HashMap<String, (String, HashMap<String, String>)>,
        logger_builder: &mut HashMap<String, LoggerBuilderEntry>,
        server_builder: &mut HashMap<String, (String, HashMap<String, String>)>,
    ) -> Result<()> {
        // 分割key和value
        let Some((key, value)) = split_key_value(line) else {
            self.add_warning(line_num, "找不到=符号，跳过此行");
            return Ok(());
        };

        let key_parts: Vec<&str> = key.split('.').collect();
        if key_parts[0] != "tlog" {
            self.add_warning(line_num, format!("key不以tlog开头，忽略: {}", key));
            return Ok(());
        }

        match key_parts.get(1) {
            Some(&"rootLogger") => {
                self.parse_root_logger(value, config);
                Ok(())
            }
            Some(&"logger") => {
                if key_parts.len() < 3 {
                    self.add_warning(line_num, "logger配置缺少名称，忽略");
                    return Ok(());
                }
                let logger_name = key_parts[2..].join(".");
                self.parse_logger(&logger_name, value, logger_builder);
                Ok(())
            }
            Some(&"additivity") => {
                if key_parts.len() < 3 {
                    self.add_warning(line_num, "additivity配置缺少名称，忽略");
                    return Ok(());
                }
                let logger_name = key_parts[2..].join(".");
                let additivity = parse_bool(value);
                self.update_logger_additivity(&logger_name, additivity, logger_builder);
                Ok(())
            }
            Some(&"appender") => {
                if key_parts.len() < 3 {
                    self.add_warning(line_num, "appender配置缺少名称，忽略");
                    return Ok(());
                }
                let appender_name = key_parts[2].to_string();
                if key_parts.len() == 3 {
                    // tlog.appender.NAME=type [args]
                    let parts: Vec<&str> = value.split_whitespace().collect();
                    if parts.is_empty() {
                        self.add_warning(
                            line_num,
                            format!("appender {}类型为空，忽略", appender_name),
                        );
                        return Ok(());
                    }
                    let type_name = parts[0].to_string();
                    appender_builder
                        .entry(appender_name)
                        .or_insert((type_name, HashMap::new()));
                } else {
                    // tlog.appender.NAME.KEY=value
                    let sub_key = key_parts[3..].join(".");
                    let entry = appender_builder.entry(appender_name).or_insert_with(|| {
                        self.add_warning(
                            line_num,
                            format!("appender {}尚未定义类型，已使用默认类型", key_parts[2]),
                        );
                        ("unknown".to_string(), HashMap::new())
                    });
                    entry.1.insert(sub_key, value.to_string());
                }
                Ok(())
            }
            Some(&"thread") => {
                if key_parts.get(2) == Some(&"flush_time") {
                    let flush_time = parse_time(value);
                    config.flush_interval_ms = flush_time;
                } else {
                    self.add_warning(line_num, format!("未知的thread配置: {}", key));
                }
                Ok(())
            }
            Some(&"server") => {
                if key_parts.len() < 3 {
                    self.add_warning(line_num, "server配置缺少名称，忽略");
                    return Ok(());
                }
                let server_name = key_parts[2].to_string();
                if key_parts.len() == 3 {
                    // tlog.server.NAME=tlog::TcpServer appender_name
                    let parts: Vec<&str> = value.split_whitespace().collect();
                    if parts.len() < 2 {
                        self.add_warning(
                            line_num,
                            format!("TcpServer {}缺少appender名称，忽略", server_name),
                        );
                        return Ok(());
                    }
                    // parts[0] is "tlog::TcpServer", parts[1] is appender name
                    let appender_name = parts[1].to_string();
                    server_builder
                        .entry(server_name.clone())
                        .or_insert((appender_name, HashMap::new()));
                } else {
                    // tlog.server.NAME.KEY=value
                    let sub_key = key_parts[3..].join(".");
                    let entry = server_builder
                        .entry(server_name.clone())
                        .or_insert_with(|| {
                            self.add_warning(
                                line_num,
                                format!("TcpServer {}尚未定义，已使用默认配置", server_name),
                            );
                            (String::new(), HashMap::new())
                        });
                    entry.1.insert(sub_key, value.to_string());
                }
                Ok(())
            }
            _ => {
                self.add_warning(line_num, format!("未知的配置key: {}", key));
                Ok(())
            }
        }
    }

    /// 解析根日志器配置
    fn parse_root_logger(&mut self, value: &str, config: &mut Config) {
        let parts = split_list(value);
        if parts.is_empty() {
            self.add_warning(0, "rootLogger配置为空，使用默认配置");
            return;
        }

        // 第一个部分是级别
        if let Ok(level) = parts[0].parse::<LogLevel>() {
            config.root.level = Some(level);
        } else {
            self.add_warning(0, format!("rootLogger级别'{}'无效，忽略", parts[0]));
        }

        // 剩余部分是appender名称
        config.root.appenders.clear();
        for appender in parts.iter().skip(1) {
            if !appender.is_empty() {
                config.root.appenders.push(appender.to_string());
            }
        }
    }

    /// 解析命名日志器配置
    fn parse_logger(
        &mut self,
        logger_name: &str,
        value: &str,
        logger_builder: &mut HashMap<String, LoggerBuilderEntry>,
    ) {
        let parts = split_list(value);
        let mut level = None;
        let mut appenders = Vec::new();

        if !parts.is_empty() {
            // 第一个部分是级别
            if let Ok(parsed_level) = parts[0].parse::<LogLevel>() {
                level = Some(parsed_level);
            } else if !parts[0].is_empty() {
                self.add_warning(
                    0,
                    format!("logger'{}'级别'{}'无效，忽略", logger_name, parts[0]),
                );
            }

            // 剩余部分是appender名称
            for appender in parts.iter().skip(1) {
                if !appender.is_empty() {
                    appenders.push(appender.to_string());
                }
            }
        }

        // 更新或插入logger配置
        let entry =
            logger_builder
                .entry(logger_name.to_string())
                .or_insert((None, Vec::new(), None));
        if level.is_some() {
            entry.0 = level;
        }
        if !appenders.is_empty() {
            entry.1 = appenders;
        }
    }

    /// 更新日志器additivity配置
    fn update_logger_additivity(
        &mut self,
        logger_name: &str,
        additivity: bool,
        logger_builder: &mut HashMap<String, LoggerBuilderEntry>,
    ) {
        let entry =
            logger_builder
                .entry(logger_name.to_string())
                .or_insert((None, Vec::new(), None));
        entry.2 = Some(additivity);
    }

    /// 将参数应用到appender配置
    fn apply_appender_param(&mut self, appender: &mut AppenderConfig, key: &str, value: &str) {
        match key {
            "Threshold" | "threshold" => {
                if let Ok(level) = value.parse::<LogLevel>() {
                    appender.threshold = level;
                } else {
                    self.add_warning(
                        0,
                        format!(
                            "appender '{}' threshold '{}' 无效，使用默认值",
                            appender.name, value
                        ),
                    );
                }
            }
            "FixedBufferSize" | "fixedBufferSize" | "fixed_buffer_size" => {
                if let Ok(size) = parse_size(value) {
                    appender.buffer_size = Some(size as usize);
                } else {
                    self.add_warning(
                        0,
                        format!(
                            "appender '{}' FixedBufferSize '{}' 无效，使用默认值",
                            appender.name, value
                        ),
                    );
                }
            }
            "layout" => {
                appender.layout = normalize_layout(value);
            }
            "layout.ConversionPattern"
            | "layout.conversionPattern"
            | "layout.conversion_pattern" => {
                appender.layout_pattern = Some(value.to_string());
            }
            "File" | "file" => {
                appender.file_path = Some(value.to_string());
            }
            "MaxFileSize" | "maxFileSize" | "max_file_size" => {
                if let Ok(size) = parse_size(value) {
                    appender.max_file_size = Some(size);
                } else {
                    self.add_warning(
                        0,
                        format!(
                            "appender '{}' MaxFileSize '{}' 无效，使用默认值",
                            appender.name, value
                        ),
                    );
                }
            }
            "MaxBackupIndex" | "maxBackupIndex" | "max_backup_index" => {
                if let Ok(index) = value.parse::<u32>() {
                    appender.max_backup_index = Some(index);
                } else {
                    self.add_warning(
                        0,
                        format!(
                            "appender '{}' MaxBackupIndex '{}' 无效，使用默认值",
                            appender.name, value
                        ),
                    );
                }
            }
            "RemoteAddr" | "remoteAddr" | "remote_addr" | "addr" | "remote" => {
                appender.remote_addr = Some(value.to_string());
            }
            _ => {
                // 保存到额外参数
                appender.extras.insert(key.to_string(), value.to_string());
            }
        }
    }

    /// 添加警告信息
    fn add_warning(&mut self, line_num: usize, message: impl Into<String>) {
        let msg = if line_num > 0 {
            format!("第{}行: {}", line_num, message.into())
        } else {
            message.into()
        };
        self.warnings.push(msg);
    }
}

/// 分割key和value
fn split_key_value(line: &str) -> Option<(&str, &str)> {
    let eq_pos = line.find('=')?;
    let key = line[..eq_pos].trim();
    let value = line[eq_pos + 1..].trim();
    Some((key, value))
}

/// 分割列表（逗号或空格分割）
fn split_list(value: &str) -> Vec<String> {
    value
        .split([',', ' '])
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .collect()
}

/// 解析大小（支持K/M/G单位）
///
/// 返回字节数，解析失败返回None
fn parse_size(s: &str) -> Result<u64> {
    let s = s.trim();
    if s.is_empty() {
        return Err(Error::ConfigParse("大小值为空".to_string()));
    }

    // Check for multi-character suffix (MB, KB, etc.)
    let s_lower = s.to_ascii_lowercase();
    if s_lower.ends_with("kb") {
        let num_part = &s[0..s.len() - 2];
        let num: u64 = num_part
            .parse()
            .map_err(|_| Error::ConfigParse(format!("无效大小数值: {}", num_part)))?;
        return Ok(num * 1024);
    } else if s_lower.ends_with("mb") {
        let num_part = &s[0..s.len() - 2];
        let num: u64 = num_part
            .parse()
            .map_err(|_| Error::ConfigParse(format!("无效大小数值: {}", num_part)))?;
        return Ok(num * 1024 * 1024);
    } else if s_lower.ends_with("gb") {
        let num_part = &s[0..s.len() - 2];
        let num: u64 = num_part
            .parse()
            .map_err(|_| Error::ConfigParse(format!("无效大小数值: {}", num_part)))?;
        return Ok(num * 1024 * 1024 * 1024);
    }

    let last_char = s.chars().last().unwrap();
    match last_char.to_ascii_lowercase() {
        'k' | 'm' | 'g' => {
            let num_part = &s[0..s.len() - 1];
            let num: u64 = num_part
                .parse()
                .map_err(|_| Error::ConfigParse(format!("无效大小数值: {}", num_part)))?;
            let multiplier = match last_char.to_ascii_lowercase() {
                'k' => 1024,
                'm' => 1024 * 1024,
                'g' => 1024 * 1024 * 1024,
                _ => unreachable!(),
            };
            Ok(num * multiplier)
        }
        _ => {
            // 无单位，直接解析
            let num: u64 = s
                .parse()
                .map_err(|_| Error::ConfigParse(format!("无效大小数值: {}", s)))?;
            Ok(num)
        }
    }
}

/// 解析时间（支持ms/s单位），返回毫秒数
fn parse_time(s: &str) -> u64 {
    let s = s.trim();
    if s.is_empty() {
        return 500; // 默认500ms
    }

    // 检查是否有单位后缀
    if s.ends_with("ms") {
        let num_part = &s[0..s.len() - 2];
        if let Ok(num) = num_part.parse::<u64>() {
            return num;
        }
    } else if s.ends_with('s') || s.ends_with("sec") {
        let len = if s.ends_with("sec") { 3 } else { 1 };
        let num_part = &s[0..s.len() - len];
        if let Ok(num) = num_part.parse::<u64>() {
            return num * 1000;
        }
    }

    // 无单位尝试直接解析为毫秒
    s.parse::<u64>().unwrap_or(500)
}

/// 解析布尔值
fn parse_bool(s: &str) -> bool {
    matches!(s.to_lowercase().as_str(), "true" | "yes" | "on" | "1")
}

/// 规范化类型名称，提取短名称
fn normalize_type(full_type: &str) -> String {
    // 如果是tlog::XxxAppender格式，提取XxxAppender转为小写
    if let Some((_, name)) = full_type.rsplit_once("::") {
        name.to_lowercase()
            .replace("appender", "")
            .trim()
            .to_string()
    } else {
        // 已经是短名称，直接转为小写处理
        full_type
            .to_lowercase()
            .replace("appender", "")
            .trim()
            .to_string()
    }
}

/// 规范化布局类型名称
fn normalize_layout(layout_type: &str) -> String {
    // 如果是tlog::XxxLayout格式，提取XxxLayout转为小写
    if let Some((_, name)) = layout_type.rsplit_once("::") {
        name.to_lowercase().replace("layout", "").trim().to_string()
    } else {
        // 已经是短名称，直接处理
        layout_type
            .to_lowercase()
            .replace("layout", "")
            .trim()
            .to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level::LogLevel;

    #[test]
    fn test_parse_size() {
        // 无单位
        assert_eq!(parse_size("10000").unwrap(), 10000);
        // K单位
        assert_eq!(parse_size("4K").unwrap(), 4 * 1024);
        assert_eq!(parse_size("4k").unwrap(), 4 * 1024);
        // M单位
        assert_eq!(parse_size("1M").unwrap(), 1024 * 1024);
        assert_eq!(parse_size("1m").unwrap(), 1024 * 1024);
        // G单位
        assert_eq!(parse_size("2G").unwrap(), 2 * 1024 * 1024 * 1024);
        // 错误情况
        assert!(parse_size("").is_err());
        assert!(parse_size("abc").is_err());
        assert!(parse_size("10X").is_err());
    }

    #[test]
    fn test_parse_time() {
        // ms单位
        assert_eq!(parse_time("500ms"), 500);
        // s单位
        assert_eq!(parse_time("1s"), 1000);
        assert_eq!(parse_time("1sec"), 1000);
        // 无单位
        assert_eq!(parse_time("500"), 500);
        // 错误情况返回默认
        assert_eq!(parse_time("abc"), 500);
        assert_eq!(parse_time(""), 500);
    }

    #[test]
    fn test_parse_bool() {
        assert!(parse_bool("true"));
        assert!(parse_bool("True"));
        assert!(parse_bool("yes"));
        assert!(parse_bool("1"));
        assert!(!parse_bool("false"));
        assert!(!parse_bool("no"));
        assert!(!parse_bool("0"));
    }

    #[test]
    fn test_split_key_value() {
        assert_eq!(split_key_value("key=value"), Some(("key", "value")));
        assert_eq!(split_key_value("  key  =  value  "), Some(("key", "value")));
        assert_eq!(split_key_value("key"), None);
    }

    #[test]
    fn test_split_list() {
        assert_eq!(
            split_list("ALL, STDOUT, FILE"),
            vec!["ALL", "STDOUT", "FILE"]
        );
        assert_eq!(split_list("ALL STDOUT FILE"), vec!["ALL", "STDOUT", "FILE"]);
        assert_eq!(split_list("ALL,STDOUT,FILE"), vec!["ALL", "STDOUT", "FILE"]);
        assert!(split_list("").is_empty());
    }

    #[test]
    fn test_parse_comments_and_empty_lines() {
        let mut parser = ConfigParser::new();
        let content = r#"
# This is a comment
# Another comment

tlog.rootLogger=DEBUG, STDOUT
"#;
        let config = parser.parse_str(content).unwrap();
        assert_eq!(config.root.level, Some(LogLevel::Debug));
        assert_eq!(parser.warnings().len(), 0);
    }

    #[test]
    fn test_parse_root_logger() {
        let mut parser = ConfigParser::new();
        let content = "tlog.rootLogger=ALL, STDOUT, FILE";
        let config = parser.parse_str(content).unwrap();
        assert_eq!(config.root.level, Some(LogLevel::All));
        assert_eq!(config.root.appenders, vec!["STDOUT", "FILE"]);
    }

    #[test]
    fn test_parse_named_loggers() {
        let mut parser = ConfigParser::new();
        let content = r#"
tlog.rootLogger=INFO, STDOUT
tlog.logger.module1=DEBUG, NET
tlog.additivity.module1=false
tlog.logger.module1.sub=WARN
"#;
        let config = parser.parse_str(content).unwrap();
        assert_eq!(config.root.level, Some(LogLevel::Info));

        let module1 = config.loggers.get("module1").unwrap();
        assert_eq!(module1.level, Some(LogLevel::Debug));
        assert_eq!(module1.appenders, vec!["NET"]);
        assert_eq!(module1.additivity, Some(false));

        let module1_sub = config.loggers.get("module1.sub").unwrap();
        assert_eq!(module1_sub.level, Some(LogLevel::Warn));
    }

    #[test]
    fn test_parse_appender() {
        let mut parser = ConfigParser::new();
        let content = r#"
tlog.appender.STDOUT=tlog::ConsoleAppender
tlog.appender.STDOUT.Threshold=DEBUG
tlog.appender.FILE=tlog::RollingFileAppender
tlog.appender.FILE.File=test.log
tlog.appender.FILE.MaxFileSize=3M
tlog.appender.FILE.MaxBackupIndex=2
tlog.appender.FILE.FixedBufferSize=4K
"#;
        let config = parser.parse_str(content).unwrap();

        let stdout = config.appenders.get("STDOUT").unwrap();
        assert_eq!(stdout.kind, "console");
        assert_eq!(stdout.threshold, LogLevel::Debug);

        let file = config.appenders.get("FILE").unwrap();
        assert_eq!(file.kind, "rollingfile");
        assert_eq!(file.file_path, Some("test.log".to_string()));
        assert_eq!(file.max_file_size, Some(3 * 1024 * 1024));
        assert_eq!(file.max_backup_index, Some(2));
        assert_eq!(file.buffer_size, Some(4 * 1024));
    }

    #[test]
    fn test_parse_global_config() {
        let mut parser = ConfigParser::new();
        let content = "tlog.thread.flush_time=500ms";
        let config = parser.parse_str(content).unwrap();
        assert_eq!(config.flush_interval_ms, 500);

        let mut parser = ConfigParser::new();
        let content = "tlog.thread.flush_time=1s";
        let config = parser.parse_str(content).unwrap();
        assert_eq!(config.flush_interval_ms, 1000);
    }

    #[test]
    fn test_unknown_keys_are_ignored() {
        let mut parser = ConfigParser::new();
        let content = r#"
unknown.key=value
tlog.unknown=value
tlog.rootLogger=INFO
"#;
        let config = parser.parse_str(content).unwrap();
        assert_eq!(config.root.level, Some(LogLevel::Info));
        assert_eq!(parser.warnings().len(), 2); // 两个警告
    }

    #[test]
    fn test_invalid_level_gives_warning() {
        let mut parser = ConfigParser::new();
        let content = "tlog.rootLogger=INVALID, STDOUT";
        let config = parser.parse_str(content).unwrap();
        // 级别无效，保持默认（Info），appenders应该仍然被解析
        assert_eq!(config.root.level, Some(LogLevel::Info));
        assert_eq!(config.root.appenders, vec!["STDOUT"]);
        assert!(!parser.warnings().is_empty());
    }

    #[test]
    fn test_normalize_type() {
        assert_eq!(normalize_type("tlog::ConsoleAppender"), "console");
        assert_eq!(normalize_type("tlog::RollingFileAppender"), "rollingfile");
        assert_eq!(normalize_type("tlog::TcpAppender"), "tcp");
        assert_eq!(normalize_type("console"), "console");
    }

    #[test]
    fn test_parse_layout() {
        let mut parser = ConfigParser::new();
        let content = r#"
tlog.appender.STDOUT=tlog::ConsoleAppender
tlog.appender.STDOUT.layout=tlog::PatternLayout
tlog.appender.STDOUT.layout.ConversionPattern=%d %m%n
"#;
        let config = parser.parse_str(content).unwrap();
        let stdout = config.appenders.get("STDOUT").unwrap();
        assert_eq!(stdout.layout, "pattern");
        assert_eq!(stdout.layout_pattern, Some("%d %m%n".to_string()));
    }
}
