# Task 11: Manager管理器

## 任务目标
实现全局LogManager，管理所有Logger、Appender、Layout实例，提供统一入口API。

## 约束与验收标准

### 必须完成：
1. ✅ 实现全局 `LogManager` 单例
2. ✅ 支持从Config构建所有组件
3. ✅ 支持从配置文件直接初始化
4. ✅ 支持获取/创建指定名称的Logger
5. ✅ 获取根Logger
6. ✅ 支持关闭/刷新所有日志
7. ✅ 线程安全，惰性初始化
8. ✅ 暴露宏接口：`debug!`, `info!`, `warn!`, `error!`, `fatal!`
9. ✅ 支持配置文件热重载（定时检查，更新日志级别和新增Appender）
10. ✅ 编译通过
11. ✅ 单元测试

### 测试用例与测试方法：
- [x] **从文件初始化测试**
  - 测试方法：从示例properties文件初始化LogManager
  - 验证成功初始化，根logger正确获取
  - 验证命名logger都正确创建，配置正确应用
- [x] **获取logger惰性创建测试**
  - 测试：获取一个未配置的logger "com.example"
  - 验证正确找到父logger "com" 继承配置，能正常写日志
- [x] **日志宏输出测试**
  - 测试：分别用 `debug!`, `info!`, `warn!`, `error!`, `fatal!` 宏输出格式化日志
  - 验证格式化正确，参数替换正确，输出到达Appender
  - 低于级别不输出，节省格式化开销
- [x] **多级logger层级查找测试**
  - 配置root、com、com.example三级
  - 获取 "com.example.module"
  - 验证父logger找到 "com.example"，继承关系正确
- [x] **shutdown关闭测试**
  - 测试：初始化后写入一些日志，然后shutdown
  - 验证shutdown内部先调用flush_all刷出所有缓冲区，再关闭所有appender
  - 验证所有缓冲区都flush，所有appender都关闭
  - shutdown之后写入日志不panic
- [x] **flush_all测试**
  - 测试：异步缓冲下，调用flush_all所有logger都flush
  - 验证所有待写日志都写入Appender
- [x] **配置热重载测试**
  - 测试：启动后台定时检查，修改配置文件中某些logger级别，新增appender和logger
  - 验证：只检查修改过的配置，没修改不重新解析
  - 验证：解析错误不影响现有配置，保持原样
  - 验证：更新logger级别，新增appender能正常创建，logger关联新appender生效
  - 验证：已存在的appender保留实例，不修改不重建
  - 验证：新出现的logger/appender添加进去，原来存在的不删除保持原样

### 配置热重载设计规则：
- 使用tokio异步任务（或后台线程）定时检查配置文件修改时间
- 只有文件修改时间变化时才重新解析，未修改不做任何处理
- 重新解析过程出错 → **忽略错误，保持当前配置不变不替换**
- 更新内容：
  - **Logger级别**：更新所有存在logger的级别
  - **Appender配置**：新增的Appender创建，已存在的不修改（保留原有实例）
  - **Logger-Appender关联**：更新logger引用的appender列表
- 更新规则：
  - 已存在logger：更新级别和appender列表，其他不变
  - 新出现在配置中的logger/appender：添加进去，正常创建
  - 原来存在现在不在配置中的logger/appender：**保留不删除**，继续使用

### 公共API要求

```rust
// 初始化
LogManager::init_from_file(path: &str) -> Result<()>;
LogManager::init(config: Config) -> Result<()>;

// 获取logger
let root = LogManager::root_logger();
let logger = LogManager::get_logger("name");

// 关闭
/// Shutdown will first call flush_all() to flush all buffers,
/// then stop all schedulers, close all appenders, release all resources.
LogManager::shutdown();
/// Flush all buffered logs in all appenders
LogManager::flush_all();

// 热重载配置（可选）
/// Start background thread to check config file modification periodically
LogManager::start_config_reload(interval: Duration);
/// Stop config reload checking
LogManager::stop_config_reload();
/// Check for config changes and reload log levels manually
LogManager::reload_config() -> Result<()>;
```

### 宏定义要求

```rust
debug!(logger, "format string {}", args);
info!(logger, "format string {}", args);
warn!(logger, "format string {}", args);
error!(logger, "format string {}", args);
fatal!(logger, "format string {}", args);
```

## 模块结构
```
src/
├── manager.rs      # LogManager实现
```

## 交付要求
- 代码符合Rust格式化规范
- 添加文档注释
- 编写单元测试
- `cargo test` 全部通过
