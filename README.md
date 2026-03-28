# tlog-rust

[![Crates.io](https://img.shields.io/crates/v/tlog-rust.svg)](https://crates.io/crates/tlog-rust)
[![Documentation](https://docs.rs/tlog-rust/badge.svg)](https://docs.rs/tlog-rust)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](https://opensource.org/licenses/MIT)

一个高性能、线程安全的 Rust 日志库。

这是对原始 C++ tlog 库 (https://github.com/Taganyer/tlog) 的完整 Rust 重写，**完全使用 AI 生成**，遵循 Rust 最佳实践，不使用 unsafe 代码，完全线程安全。

## 特性

- 🚀 **高性能**：异步日志 + 后台调度，最大程度减少对主线程的阻塞
- 🧵 **线程安全**：100% 线程安全设计，所有类型都实现了 `Send` 和 `Sync`
- 📁 **滚动文件输出**：基于文件大小的自动日志轮转，可配置保留文件数量
- 🖥️ **控制台输出**：支持彩色控制台输出，可配置输出到 stdout 或 stderr
- 🔌 **TCP 输出**：支持通过 TCP 将日志发送到远程服务器，可选内置 TCP 服务端
- 📞 **回调支持**：自定义回调 Appender，方便与其他系统集成
- 🎨 **多种布局**：支持 PatternLayout、SimpleLayout、ISO8601TimeLayout、TTCCLayout
- ⚙️ **配置文件**：支持 properties 格式配置文件
- 📊 **日志级别**：完整支持 Trace、Debug、Info、Warn、Error、Fatal 六个日志级别
- 🌳 **分层日志器**：支持日志器层级结构，配置可继承
- 🕒 **异步调度**：高效的后台线程池处理 I/O 操作
- ❌ **无 unsafe 代码**：完全内存安全，遵循 Rust 最佳实践

## 安装

在你的 `Cargo.toml` 中添加依赖：

```toml
[dependencies]
tlog-rust = "0.1.0"
```

默认启用 TCP 服务端特性，如果不需要可以禁用：

```toml
[dependencies]
tlog-rust = { version = "0.1.0", default-features = false }
```

## 快速开始

### 基础使用

```rust
use tlog_rust::{LogManager, info, debug, error};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // 初始化全局日志管理器
    let _guard = LogManager::init()?;
    
    // 通过名称获取日志器
    let logger = LogManager::get_logger("myapp");
    
    // 使用不同级别记录日志
    logger.debug("这是一条调试信息");
    logger.info("这是一条普通信息");
    logger.warn("这是一条警告信息");
    logger.error("这是一条错误信息");
    
    // 或者使用便捷宏
    info!("myapp", "通过宏输出的信息");
    debug!("myapp", "通过宏输出的调试信息");
    error!("myapp", "通过宏输出的错误信息");
    
    Ok(())
}
```

### 控制台和文件配置示例

```rust
use tlog_rust::{Config, LogManager, ConsoleAppender, PatternLayout, LoggerConfig, LogLevel};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut config = Config::default();
    
    // 创建一个带模式布局的控制台 Appender
    let mut console = ConsoleAppender::builder();
    console.layout(PatternLayout::new("%d{[%Y-%m-%d %H:%M:%S]} [%p] %c - %m%n").into());
    
    // 添加 Appender 到配置
    config.add_appender("console", Box::new(console.build()));
    
    // 配置根日志器
    let mut root_config = LoggerConfig::root();
    root_config.add_appender("console");
    root_config.set_level(LogLevel::Info);
    config.set_root_logger(root_config);
    
    // 应用配置
    LogManager::configure(config)?;
    
    // 输出日志
    LogManager::info("root", "应用已启动");
    
    Ok(())
}
```

### 滚动文件示例

```rust
use tlog_rust::{Config, LogManager, RollingFileAppender, PatternLayout, LoggerConfig};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut config = Config::default();
    
    // 创建一个滚动文件 Appender，文件达到 10MB 时轮转，保留 5 个文件
    let rolling = RollingFileAppender::builder("app.log")
        .max_file_size(10 * 1024 * 1024)  // 每个文件 10MB
        .max_files(5)                      // 最多保留 5 个文件
        .layout(PatternLayout::new("%d [%p] %c - %m%n").into())
        .build();
    
    config.add_appender("file", Box::new(rolling));
    
    let mut root = LoggerConfig::root();
    root.add_appender("file");
    config.set_root_logger(root);
    
    LogManager::configure(config)?;
    
    // 输出大量日志 - 当文件达到 10MB 时会自动轮转
    for i in 0..10000 {
        LogManager::info("app", "日志消息编号 {}", i);
    }
    
    Ok(())
}
```

### 从文件加载配置

```rust
use tlog_rust::{ConfigParser, LogManager};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // 从 properties 文件解析配置
    let config = ConfigParser::parse_file("config.properties")?;
    
    // 应用配置
    LogManager::configure(config)?;
    
    // 开始记录日志
    LogManager::info("app", "应用已从配置文件启动");
    
    Ok(())
}
```

## 配置说明

### 配置文件格式

tlog-rust 支持 Java properties 风格的配置文件。示例：

```properties
# 根日志器配置
rootLogger=INFO, console, file

# 日志器配置
logger.com.example=DEBUG
logger.com.example.myapp=INFO, appender

# 控制台 Appender
appender.console=Console
appender.console.layout=Pattern
appender.console.layout.pattern=%d{[%Y-%m-%d %H:%M:%S]} [%p] %c - %m%n
appender.console.target=stdout

# 滚动文件 Appender
appender.file=RollingFile
appender.file.file=app.log
appender.file.maxSize=10MB
appender.file.maxFiles=5
appender.file.layout=Pattern
appender.file.layout.pattern=%d [%p] %c - %m%n
```

### 配置选项

#### 日志级别

- `TRACE` - 详细调试信息
- `DEBUG` - 开发调试信息
- `INFO` - 程序运行一般信息
- `WARN` - 潜在危险情况
- `ERROR` - 错误事件，不影响程序继续运行
- `FATAL` - 严重错误事件，可能导致程序终止

#### Appender 类型

| 类型 | 说明 |
|------|------|
| `Console` | 输出到控制台（stdout 或 stderr） |
| `RollingFile` | 写入文件并按大小自动轮转 |
| `Tcp` | 通过 TCP 发送到远程服务器 |
| `Callback` | 对每个日志事件调用自定义回调 |

#### 布局类型

| 类型 | 说明 |
|------|------|
| `Pattern` | 可自定义格式的模式布局 |
| `Simple` | 简单的级别+消息格式 |
| `ISO8601` | ISO8601 时间戳格式 |
| `TTCC` | 线程、时间、分类、消息格式 |

#### 模式转换字符

| 字符 | 说明 | 示例 |
|------|------|------|
| `%d` | 日期时间 | `%d{[%Y-%m-%d %H:%M:%S]}` |
| `%p` | 日志级别 | `[%p]` |
| `%c` | 日志器名称 | `%c` |
| `%t` | 线程名称 | `[%t]` |
| `%m` | 日志消息 | `%m` |
| `%n` | 换行符 | `%n` |
| `%f` | 文件名（如果可用） | `%f` |
| `%l` | 行号（如果可用） | `%l` |

### 滚动文件配置

| 配置项 | 说明 | 默认值 |
|--------|------|--------|
| `file` | 基础文件名 | 必填 |
| `maxSize` | 轮转前的最大文件大小 | 10MB |
| `maxFiles` | 保留的最大文件数 | 5 |

### TCP Appender 配置

| 配置项 | 说明 | 默认值 |
|--------|------|--------|
| `host` | 远程服务器主机名 | 必填 |
| `port` | 远程服务器端口 | 必填 |
| `bufferSize` | 缓冲区大小（字节） | 8192 |

## 示例

查看 [examples](examples/) 目录获取更多完整示例：

- [basic.rs](examples/basic.rs) - 基础使用
- [config.rs](examples/config.rs) - 从文件加载配置
- [rolling_file.rs](examples/rolling_file.rs) - 滚动文件 Appender
- [callback.rs](examples/callback.rs) - 回调 Appender
- [multi_thread.rs](examples/multi_thread.rs) - 多线程日志
- [tcp_client.rs](examples/tcp_client.rs) - TCP 客户端发送日志
- [server_parse.rs](examples/server_parse.rs) - TCP 服务端接收日志

运行示例：

```bash
cargo run --example basic
```

## 架构

tlog-rust 使用异步架构：

1. 日志消息在记录时排队到环形缓冲区
2. 后台调度线程处理写入到各个 Appender
3. 这确保了除非队列已满，否则日志记录永远不会阻塞应用线程

这种设计为多线程并发应用提供了出色的性能。

## 许可证

MIT 许可证 - 详见 [LICENSE](LICENSE) 文件。

## 贡献

欢迎贡献！欢迎在 GitHub 上提交 issue 和拉取请求。
