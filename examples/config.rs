//! tlog-rust 配置文件使用示例
//! 从properties配置文件初始化日志系统，展示完整配置用法

use tlog_rust::*;
use std::env;

fn main() -> Result<()> {
    // 获取配置文件路径，默认使用 examples/config.properties
    let config_path = env::args()
        .nth(1)
        .unwrap_or_else(|| "examples/config.properties".to_string());
    
    println!("Loading configuration from: {}", config_path);
    
    // 解析配置文件并初始化日志系统
    let mut parser = ConfigParser::new();
    let config = parser.parse_file(&config_path)?;
    LogManager::init(config)?;
    
    println!("Configuration loaded successfully!");
    println!();
    
    // 测试不同日志器的级别过滤
    let root = LogManager::root_logger();
    let com_example = LogManager::get_logger("com.example");
    let com_example_myapp = LogManager::get_logger("com.example.myapp");
    let org_springframework = LogManager::get_logger("org.springframework");
    
    println!("=== 测试日志级别继承和过滤 ===");
    // 打印级别信息需要通过Arc获取
    // 这里我们直接输出日志看过滤效果，不需要获取级别
    println!();
    
    // 每个日志器输出各种级别，验证过滤生效
    println!("=== 实际输出测试 ===");
    println!(">>> 根日志器 (ALL):");
    let _ = root.debug("根日志器DEBUG".to_string());
    let _ = root.info("根日志器INFO".to_string());
    let _ = root.warn("根日志器WARN".to_string());
    
    println!("\n>>> com.example (DEBUG):");
    let _ = com_example.debug("com.example DEBUG应该显示".to_string());
    let _ = com_example.info("com.example INFO应该显示".to_string());
    
    println!("\n>>> com.example.myapp (INFO):");
    let _ = com_example_myapp.debug("com.example.myapp DEBUG不应该显示".to_string());
    let _ = com_example_myapp.info("com.example.myapp INFO应该显示".to_string());
    
    println!("\n>>> org.springframework (WARN):");
    let _ = org_springframework.info("org.springframework INFO不应该显示".to_string());
    let _ = org_springframework.warn("org.springframework WARN应该显示".to_string());
    let _ = org_springframework.error("org.springframework ERROR应该显示".to_string());
    
    // 关闭调度器
    LogManager::shutdown_sync();
    
    Ok(())
}
