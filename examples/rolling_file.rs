//! tlog-rust 滚动文件Appender使用示例
//! 展示RollingFileAppender的使用方法和滚动功能

use tlog_rust::*;

fn main() -> Result<()> {
    // 创建配置
    let mut config = Config::default();

    // 添加滚动文件appender配置
    config.appenders.insert(
        "rolling".to_string(),
        AppenderConfig {
            name: "rolling".to_string(),
            kind: "rolling_file".to_string(),
            threshold: LogLevel::All,
            layout: "pattern".to_string(),
            layout_pattern: Some("%d{YYYY-MM-DD HH:mm:ss.SSS} [%p] %c - %m%n".to_string()),
            file_path: Some("logs/rolling_example.log".to_string()),
            max_file_size: Some(10 * 1024), // 10KB for testing
            max_backup_index: Some(5),
            remote_addr: None,
            buffer_size: Some(4096),
            extras: Default::default(),
        },
    );

    // 添加到根logger
    config.root.appenders.push("rolling".to_string());
    config.root.level = Some(LogLevel::All);

    // 确保目录存在
    let log_path = std::path::Path::new("logs/rolling_example.log");
    if let Some(parent) = log_path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    // 初始化LogManager
    LogManager::init(config)?;

    let logger = LogManager::get_logger("rolling.test");

    println!("=== 滚动文件测试 ===");
    println!("日志将写入 logs/rolling_example.log");
    println!("当文件超过10KB时会自动滚动，保留最多5个备份文件");
    println!();

    // 写入足够多的日志来触发滚动
    for i in 0..1000 {
        let _ = logger.info(format!(
            "这是第{}条日志消息，用来测试滚动文件功能，这条消息有一定长度来快速消耗空间",
            i
        ));
    }

    println!("已写入1000条日志，请查看logs目录查看生成的文件");
    println!("你应该看到类似这样的文件:");
    println!("  - rolling_example.log");
    println!("  - rolling_example.log.1");
    println!("  - rolling_example.log.2");
    println!("  ...");

    // 关闭调度器确保所有日志都写入
    LogManager::shutdown_sync();

    Ok(())
}
