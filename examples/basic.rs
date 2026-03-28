//! tlog-rust 基础使用示例
//! 通过配置对象初始化，展示标准使用流程

use tlog_rust::*;

fn main() -> Result<()> {
    // 创建一个配置
    let mut config = Config::default();
    
    // 配置根logger级别为All
    config.root.level = Some(LogLevel::All);
    
    // 初始化LogManager（必须调用一次）
    LogManager::init(config)?;
    
    println!("=== tlog-rust基础示例 ===");
    println!("默认配置已经包含一个ConsoleAppender输出到控制台");
    println!();
    
    // 直接获取根logger使用
    let root = LogManager::root_logger();
    
    // 输出不同级别的日志
    println!("=== 测试不同日志级别 ===");
    let _ = root.debug("这是DEBUG级别日志".to_string());
    let _ = root.info("这是INFO级别日志".to_string());
    let _ = root.warn("这是WARN级别日志".to_string());
    let _ = root.error("这是ERROR级别日志".to_string());
    let _ = root.fatal("这是FATAL级别日志".to_string());
    
    println!("\n=== 命名日志器测试 ===");
    // 获取一个命名日志器，自动继承根logger配置
    let app_logger = LogManager::get_logger("com.example.myapp");
    let _ = app_logger.debug("应用启动完成".to_string());
    let _ = app_logger.info("处理请求中...".to_string());
    let _ = app_logger.warn("内存使用超过80%".to_string());
    let _ = app_logger.error("处理请求时发生错误".to_string());
    
    // 格式化输出
    println!("\n=== 格式化输出测试 ===");
    let _ = app_logger.info(format!("用户 {} 登录成功，IP地址: {}", "alice", "192.168.1.100"));
    
    // 关闭确保所有日志都输出完成
    LogManager::shutdown_sync();
    
    Ok(())
}
