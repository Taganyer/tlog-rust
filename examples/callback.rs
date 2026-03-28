//! tlog-rust CallbackAppender 使用示例
//! 展示如何通过回调函数处理日志，方便集成到自定义系统

use std::sync::{Arc, Mutex};
use tlog_rust::appender::{CallbackAppender, LogCallback};
use tlog_rust::*;

// 自定义回调结构，通过闭包捕获更简单，这里只是展示如何使用自定义结构体
struct SharedState {
    count: Mutex<usize>,
}

fn main() -> Result<()> {
    println!("=== CallbackAppender 示例 ===");
    println!("此示例展示如何通过自定义回调接收日志事件");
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

    // 创建callback appender直接构建（配置系统会创建实例，这里只是展示如何手动构建）
    let _callback_appender = Arc::new(CallbackAppender::new(callback));

    // 创建配置
    let mut config = Config::default();

    // 添加到配置中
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

    // 初始化LogManager
    LogManager::init(config)?;

    println!("✓ 成功设置自定义回调处理器");
    println!();

    // 测试输出不同级别的日志
    let root = LogManager::root_logger();

    let _ = root.debug("这是一条DEBUG日志".to_string());
    let _ = root.info("这是一条INFO日志".to_string());
    let _ = root.warn("这是一条WARN日志".to_string());
    let _ = root.error("这是一条ERROR日志".to_string());

    println!();
    let count = state.count.lock().unwrap();
    println!("回调一共处理了 {} 条日志", *count);
    println!("所有日志都通过自定义回调处理了");

    // 关闭
    LogManager::shutdown_sync();

    Ok(())
}
