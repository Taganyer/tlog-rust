//! tlog-rust CallbackAppender 使用示例
//! 展示如何通过回调函数处理日志，方便集成到自定义系统
//! 
//! 新的无侵入式API使用方式：
//! 1. 先通过配置初始化LogManager
//! 2. 直接通过appender名称注册回调函数，无需获取appender实例

use std::sync::{Arc, Mutex};
use tlog_rust::appender::LogCallback;
use tlog_rust::*;

// 自定义回调结构，通过闭包捕获更简单，这里只是展示如何使用自定义结构体
struct SharedState {
    count: Mutex<usize>,
}

fn main() -> Result<()> {
    println!("=== CallbackAppender 示例 ===");
    println!("此示例展示如何通过自定义回调接收日志事件");
    println!("使用新的无侵入式API：init -> register_callback -> log");
    println!();

    // 共享状态
    let state = Arc::new(SharedState {
        count: Mutex::new(0),
    });
    let state_clone = Arc::clone(&state);

    // 创建自定义回调闭包
    let callback: LogCallback = Box::new(move |record| {
        // 自定义处理逻辑：这里只是简单计数并打印
        let mut count = state_clone.count.lock().unwrap();
        *count += 1;

        println!(
            "[自定义回调] 收到日志: [{}] {} - {}",
            record.level(),
            record.logger_name(),
            record.message()
        );
    });

    // 创建配置
    let mut config = Config::default();

    // 在配置中声明callback appender
    config.appenders.insert(
        "callback".to_string(),
        AppenderConfig {
            name: "callback".to_string(),
            kind: "callback".to_string(),
            threshold: LogLevel::Debug,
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

    // 添加到根logger
    config.root.appenders.push("callback".to_string());
    config.root.level = Some(LogLevel::All);

    // 1. 初始化LogManager
    LogManager::init(config)?;

    // 2. 直接通过名称注册回调，无需手动获取appender实例！
    LogManager::register_callback("callback", callback)?;

    println!("✓ 成功设置自定义回调处理器");
    println!();

    // 3. 测试输出不同级别的日志
    // 方式一：通过logger实例
    let root = LogManager::root_logger();
    let _ = root.debug("这是一条DEBUG日志".to_string());
    let _ = root.info("这是一条INFO日志".to_string());

    // 方式二：通过LogManager静态方法
    LogManager::warn("example.callback", "这是一条WARN日志".to_string());
    LogManager::error("example.callback", "这是一条ERROR日志".to_string());

    // 方式三：通过日志宏（最简洁，支持格式化参数）
    debug!("example.callback", "这是一条DEBUG日志通过宏");
    info!("example.callback", "这是一条INFO日志通过宏，有格式参数: {}", 42);

    println!();
    let count = state.count.lock().unwrap();
    println!("回调一共处理了 {} 条日志", *count);
    println!("所有日志都通过自定义回调处理了");

    // 关闭
    LogManager::shutdown_sync();

    Ok(())
}
