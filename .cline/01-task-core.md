# Task 01: 项目初始化与核心定义

## 任务目标
初始化Cargo项目结构，定义日志级别、日志记录、错误类型等核心基础类型。

## 约束与验收标准

### 必须完成：
1. ✅ 更新 `Cargo.toml`，添加必要依赖：
   - `properties` - properties配置解析
   - `chrono` - 时间处理
   - `serde` - 序列化（支持yaml）
   - `serde_yaml` - yaml配置解析
   - `parking_lot` - 线程同步
   - `tokio` - 异步TCP服务器（可选feature）
2. ✅ 创建基础模块结构
3. ✅ 定义 `LogLevel` 枚举（7个级别：All/Debug/Info/Warn/Error/Fatal/Off）
4. ✅ 定义 `LogRecord` 结构体，包含完整日志信息
5. ✅ 定义 `Error` 类型和 `Result` 别名
6. ✅ 所有类型都是 `Send + Sync`
7. ✅ 无unsafe代码
8. ✅ 编译通过

### 测试用例与测试方法：
- [x] **LogLevel比较排序测试**
  - 测试方法：断言 `All < Debug < Info < Warn < Error < Fatal < Off`
  - 测试每个级别和其他级别的大小关系，确保顺序正确
  ```rust
  assert!(LogLevel::Debug < LogLevel::Info);
  assert!(LogLevel::Error < LogLevel::Fatal);
  assert!(LogLevel::Fatal < LogLevel::Off);
  ```
- [x] **LogLevel字符串解析测试**
  - 测试方法：从字符串解析各个级别，验证大小写不敏感解析正确
  - 测试 "all" → All, "debug" → Debug, "info" → Info, "warn" → Warn, "error" → Error, "fatal" → Fatal, "off" → Off
  - 测试无效字符串返回解析错误
- [x] **LogLevel格式化输出测试**
  - 测试方法：调用 `to_string()` 验证输出正确的级别名称
- [x] **LogRecord创建测试**
  - 测试方法：手动构造LogRecord，验证所有字段正确设置
  - 验证timestamp正确获取当前时间
  - 验证pid和tid获取正确
- [x] **Error正确实现std::error::Error**
  - 测试方法：验证Error可以被`std::error::Error` trait对象接收
  - 验证Display格式化输出错误信息

## 核心类型定义要求

### LogLevel 枚举
```rust
pub enum LogLevel {
    All,
    Debug,
    Info,
    Warn,
    Error,
    Fatal,
    Off,
}
```
排序顺序：`All < Debug < Info < Warn < Error < Fatal < Off`
需要实现：
- `Ord` / `PartialOrd` - 支持级别比较
- `FromStr` - 从字符串解析
- `Display` - 转换为字符串
- `Clone` / `Copy` / `PartialEq` / `Eq`

### LogRecord 结构体
必须包含：
- `level: LogLevel` - 日志级别
- `logger_name: &str` - 日志器名称
- `message: String` - 日志消息
- `timestamp: chrono::DateTime<chrono::Local>` - 时间戳
- `pid: u32` - 进程ID
- `tid: u64` - 线程ID

### Error 类型
使用 `thiserror` 或者本错误定义，需要覆盖常见错误场景：
- IO错误
- 配置解析错误
- 网络错误
- 日志格式错误

## 模块结构
```
src/
├── lib.rs       # 导出公共API
├── error.rs     # 错误定义
├── level.rs     # LogLevel
├── record.rs    # LogRecord
```

## 交付要求
- 代码符合Rust格式化规范
- 添加文档注释
- `cargo check` 通过
- `cargo test` 运行基础测试
