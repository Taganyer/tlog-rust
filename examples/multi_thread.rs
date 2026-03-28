//! tlog-rust 多线程日志示例
//! 展示多线程环境下日志输出并发安全性

use tlog_rust::*;
use std::thread;
use std::time::Duration;

fn main() -> Result<()> {
    println!("=== 多线程日志测试 ===");
    println!("启动多个线程同时输出日志，验证线程安全");
    println!();
    
    // 创建配置：控制台输出，使用TTCC布局显示线程信息
    let mut config = Config::default();
    
    let appender_config = AppenderConfig {
        name: "console".to_string(),
        kind: "console".to_string(),
        threshold: LogLevel::All,
        layout: "ttcc".to_string(),
        layout_pattern: None,
        file_path: None,
        max_file_size: None,
        max_backup_index: None,
        remote_addr: None,
        buffer_size: Some(4096),
        extras: Default::default(),
    };
    
    config.appenders.insert("console".to_string(), appender_config);
    config.root.appenders.push("console".to_string());
    config.root.level = Some(LogLevel::Debug);
    
    // 初始化
    LogManager::init(config)?;
    
    // 获取各个模块的logger
    let logger1 = LogManager::get_logger("thread.alpha");
    let logger2 = LogManager::get_logger("thread.beta");
    let logger3 = LogManager::get_logger("thread.gamma");
    let logger4 = LogManager::get_logger("thread.delta");
    
    // 线程句柄集合
    let mut handles = Vec::new();
    
    // 线程1
    let h1 = thread::spawn(move || {
        for i in 0..10 {
            let _ = logger1.info(format!("线程alpha输出第{}条日志", i));
            thread::sleep(Duration::from_millis(50));
        }
    });
    handles.push(h1);
    
    // 线程2
    let h2 = thread::spawn(move || {
        for i in 0..10 {
            let _ = logger2.debug(format!("线程beta输出第{}条日志", i));
            thread::sleep(Duration::from_millis(70));
        }
    });
    handles.push(h2);
    
    // 线程3
    let h3 = thread::spawn(move || {
        for i in 0..10 {
            let _ = logger3.warn(format!("线程gamma输出第{}条日志", i));
            thread::sleep(Duration::from_millis(30));
        }
    });
    handles.push(h3);
    
    // 线程4
    let h4 = thread::spawn(move || {
        for i in 0..10 {
            let _ = logger4.error(format!("线程delta输出第{}条日志", i));
            thread::sleep(Duration::from_millis(100));
        }
    });
    handles.push(h4);
    
    // 等待所有线程完成
    for handle in handles {
        handle.join().unwrap();
    }
    
    println!();
    println!("✓ 所有线程完成输出");
    println!("日志中可以看到各个线程交错输出，但是每条日志完整不会被分割");
    
    // 关闭
    LogManager::shutdown_sync();
    
    Ok(())
}
