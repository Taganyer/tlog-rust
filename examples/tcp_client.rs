//! tlog-rust TCP客户端示例
//! 展示如何通过TcpAppender将日志发送到远程服务器

use tlog_rust::*;

fn main() -> Result<()> {
    println!("=== TcpAppender 客户端示例 ===");
    println!("此示例将日志发送到远程TCP日志服务器");
    println!("注意：请确保远程服务器已启动并监听对应地址");
    println!("你可以使用 examples/server_parse.rs 启动一个测试服务器");
    println!();
    
    // 配置远程服务器地址
    let remote_addr = "127.0.0.1:9999";
    
    // 创建配置
    let mut config = Config::default();
    
    // 创建tcp appender
    let appender_config = AppenderConfig {
        name: "tcp".to_string(),
        kind: "tcp".to_string(),
        threshold: LogLevel::Debug,
        layout: "pattern".to_string(),
        layout_pattern: Some("%d{YYYY-MM-DD HH:mm:ss} [%p] %c - %m%n".to_string()),
        file_path: None,
        max_file_size: None,
        max_backup_index: None,
        remote_addr: Some(remote_addr.to_string()),
        buffer_size: Some(1024),
        extras: Default::default(),
    };
    
    // 同时在控制台输出
    let console_config = AppenderConfig {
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
        extras: Default::default(),
    };
    
    config.appenders.insert("tcp".to_string(), appender_config);
    config.appenders.insert("console".to_string(), console_config);
    
    // 添加到根logger
    config.root.appenders.push("console".to_string());
    config.root.appenders.push("tcp".to_string());
    config.root.level = Some(LogLevel::All);
    
    // 初始化，需要tokio runtime支持TCP
    // 这里我们使用tokio的runtime
    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(async {
        // 初始化LogManager并启动服务器（如果有配置）
        LogManager::init(config)?;
        
        println!("✓ TcpAppender已初始化，连接到 {}", remote_addr);
        println!();
        
        let root = LogManager::root_logger();
        
        // 发送测试日志
        let _ = root.debug("这是一条DEBUG测试日志".to_string());
        let _ = root.info("这是一条INFO测试日志".to_string());
        let _ = root.warn("这是一条WARN测试日志".to_string());
        let _ = root.error("这是一条ERROR测试日志".to_string());
        
        let app_logger = LogManager::get_logger("example.app");
        let _ = app_logger.info("应用程序启动完成".to_string());
        let _ = app_logger.info("处理请求...".to_string());
        let _ = app_logger.info("请求处理完成".to_string());
        
        println!();
        println!("日志已发送到远程服务器 {}", remote_addr);
        
        // 给一点时间让发送完成
        tokio::time::sleep(tokio::time::Duration::from_millis(500)).await;
        
        // 关闭
        LogManager::shutdown_sync();
        
        Ok(())
    })
}
