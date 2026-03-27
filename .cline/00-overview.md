# tlog-rust 项目整体说明

## 项目简介

将原C语言版本的 [tlog](/home/taganyer/CLionProjects/tlog) 日志库完整重写为Rust语言实现，遵循Rust最佳实践，保持原库核心功能，提供安全、高性能的日志记录能力。

## 核心特性

- ✅ 多日志器分级配置（根日志器 + 命名日志器）
- ✅ 7种日志级别：ALL < DEBUG < INFO < WARN < ERROR < FATAL < OFF
- ✅ 4种Appender输出：
  - ConsoleAppender - 控制台输出
  - RollingFileAppender - 滚动文件输出
  - TcpAppender - TCP网络输出
  - CallbackAppender - 用户回调输出
- ✅ 4种Layout格式化：
  - SimpleLayout - 简单格式
  - ISO8601TimeLayout - ISO8601时间格式
  - TTCCLayout - 时间+线程+级别+日志器+消息格式
  - PatternLayout - 自定义格式
- ✅ 异步日志刷新，环形缓冲区
- ✅ 支持 properties 和 yaml 两种配置文件格式
- ✅ TCP日志服务器（基于tokio，可选feature）
- ✅ 配置文件热重载（定时检查，动态更新日志级别和新增Appender）
- ✅ Appender支持热修改日志级别
- ✅ 只创建被实际使用的Appender，节省资源
- ✅ 线程安全，兼容异步
- ✅ 无unsafe代码，内存安全

## 技术选型

| 功能 | 使用库 | 说明 |
|-----|--------|------|
| properties配置 | `properties` | 解析properties格式 |
| yaml配置 | `serde_yaml` + `serde` | 解析yaml格式 |
| 时间处理 | `chrono` | 时间格式化 |
| 环形缓冲区 | `ringbuf` | 高性能无锁并发环形缓冲区 |
| 定时调度 | `tokio` | 异步定时调度，可选feature |
| TcpServer | `tokio` | 异步IO，可选feature |
| 线程同步 | `parking_lot` | 更轻量的锁实现 |

## 项目结构

```
tlog-rust/
├── src/
│   ├── lib.rs              # 库入口
│   ├── error.rs            # 错误定义
│   ├── level.rs            # 日志级别
│   ├── record.rs           # 日志记录
│   ├── config.rs           # 配置结构
│   ├── layout/             # 日志格式化
│   │    mod.rs
│   │    simple.rs
│   │    iso8601.rs
│   │    ttcc.rs
│   │    pattern.rs
│   ├── appender/           # 输出目的地
│   │   ├ mod.rs
│   │   ├ console.rs
│   │   ├ rolling_file.rs
│   │   ├ tcp.rs
│   │   ├ callback.rs
│   ├── buffer.rs            # 环形缓冲区
│   ├── scheduler.rs         # 异步调度
│   ├── logger.rs            # 日志器
│   ├── config_parser.rs     # 配置解析
│   ├── manager.rs           # 全局管理器
│   └── server.rs            # TCP服务器（feature）
├── examples/               # 使用示例
├── tests/                  # 测试
├── Cargo.toml
└── README.md
```

## 执行顺序

项目按照Harness Engineering 工程化范式拆分任务，每个任务在独立Task文件中描述，按顺序执行：

1. [Task 01 - 项目初始化与核心定义](./01-task-core.md)
2. [Task 02 - 日志级别过滤与配置结构](./02-task-config.md)
3. [Task 03 - Layout日志格式化模块](./03-task-layout.md)
4. [Task 04 - 异步缓冲与调度](./04-task-buffer-scheduler.md)
5. [Task 05 - Appender输出模块基础](./05-task-appender-base.md)
6. [Task 06 - RollingFileAppender实现](./06-task-rollingfile.md)
7. [Task 07 - TcpAppender实现](./07-task-tcp-appender.md)
8. [Task 08 - CallbackAppender实现](./08-task-callback.md)
9. [Task 09 - Logger日志器实现](./09-task-logger.md)
10. [Task 10 - 配置文件解析](./10-task-config-parser.md)
11. [Task 11 - Manager管理器](./11-task-manager.md)
12. [Task 12 - TCP日志服务器](./12-task-tcp-server.md)
13. [Task 13 - 集成测试与示例](./13-task-examples-test.md)
14. [Task 14 - 项目完善与发布准备](./14-task-finalize.md)

## 设计原则

- 遵循Rust官方最佳实践
- 无unsafe代码，内存安全
- 零成本抽象，高性能
- 线程安全，Send + Sync
- 兼容同步/异步代码
- 可配置、可扩展
- 符合crates.io发布标准
