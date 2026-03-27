# Task 02: 日志级别过滤与配置结构

## 任务目标
定义配置结构，实现日志级别过滤逻辑，为后续模块打下基础。

## 约束与验收标准

### 必须完成：
1. ✅ 定义 `Config` 整体配置结构
2. ✅ 定义 `LoggerConfig` 单个日志器配置
3. ✅ 定义 `AppenderConfig` Appender配置
4. ✅ 实现日志级别过滤：只有 >= 当前级别的日志才被允许
5. ✅ 支持日志器继承：子日志器继承父日志器配置
6. ✅ 所有类型 `Send + Sync`
7. ✅ 编译通过
8. ✅ 单元测试覆盖级别过滤逻辑

### 测试用例与测试方法：
- [x] **级别过滤测试 - Logger级别检查**
  - 测试方法：创建LoggerConfig，设置级别为Error，验证不同级别是否通过过滤
  - 断言：Error级别允许，Fatal允许，Off允许；Debug/Info/Warn都不允许
  - 设置级别为Warn，验证Warn/Error/Fatal/Off允许，Debug/Info不允许
- [x] **级别过滤测试 - Appender阈值检查**
  - 测试方法：AppenderConfig设置阈值为Info，验证Info及以上允许，Debug不允许
- [x] **两级过滤组合测试**
  - 测试方法：Logger级别Info，Appender阈值Error
  - 验证：只有Error及Fatal能通过两级过滤，Info/Warn被Appender拒绝
- [x] **默认配置测试**
  - 测试方法：创建Config默认值，验证根日志器级别默认正确，刷新间隔合理
- [x] **配置结构序列化测试（如果启用serde）**
  - 测试方法：将Config序列化/反序列化验证正确

## 配置结构定义要求

### LoggerConfig
```rust
pub struct LoggerConfig {
    /// 日志器名称
    pub name: String,
    /// 日志级别
    pub level: LogLevel,
    /// 关联的appender名称列表
    pub appenders: Vec<String>,
    /// 是否继承父appender
    pub additivity: bool,
}
```

### AppenderConfig
```rust
pub struct AppenderConfig {
    /// Appender名称
    pub name: String
    /// Appender类型（console/rolling_file/tcp/callback）
    pub kind: String,
    /// 日志级别阈值
    pub threshold: LogLevel,
    /// Layout类型
    pub layout: String,
    /// Layout参数（如转换模式）
    pub layout_pattern: Option<String>,
    /// 文件路径（rolling_file）
    pub file_path: Option<String>,
    /// 单个文件最大大小
    pub max_file_size: Option<u64>,
    /// 最大备份数
    pub max_backup_index: Option<u32>,
    /// 远程地址（tcp）
    pub remote_addr: Option<String>,
    /// 环形缓冲区大小
    pub buffer_size: Option<usize>,
    /// 其他自定义参数
    pub extras: HashMap<String, String>,
}
```

### Config
```rust
pub struct Config {
    /// 根日志器配置
    pub root: LoggerConfig,
    /// 命名日志器配置
    pub loggers: HashMap<String, LoggerConfig>,
    /// Appender配置
    pub appenders: HashMap<String, AppenderConfig>,
    /// 自动刷新间隔（毫秒）
    pub flush_interval_ms: u64,
}
```

## 默认值规则

### 必选字段（用户未指定必须返回错误）：

**LoggerConfig：**
- `name` - 日志器名称，命名日志器必须指定，根日志器不需要

**AppenderConfig：**
- `name` - Appender名称必须指定
- `kind` - Appender类型必须指定
- 根据kind不同还需要：
  - `rolling_file` 必须指定 `file_path`
  - `tcp` 必须指定 `remote_addr`

### 有默认值字段（用户不指定使用默认值）：

**LoggerConfig：**
- `level` - 默认 `LogLevel::Info`
- `appenders` - 默认空vec（继承父logger）
- `additivity` - 默认 `true`

**AppenderConfig：**
- `threshold` - 默认 `LogLevel::All`（不过滤）
- `layout` - 默认 `"ttcc"` (TTCCLayout)
- `layout_pattern` - 默认 `None`（根据layout类型使用默认格式）
- `max_file_size` - 默认 `100 * 1024 * 1024` (100MB)
- `max_backup_index` - 默认 `5`（保留5个备份）
- `buffer_size` - 默认 `4096`（环形缓冲区容量，单位：字节，4KB默认）

**Config：**
- `root.level` - 默认 `LogLevel::Info`
- `flush_interval_ms` - 默认 `1000`（1秒刷新一次）

## 默认值处理规则
- 构建配置时，所有可选字段自动填充默认值
- 必选字段缺失返回明确错误信息，不使用默认值
- 配置解析阶段检查，提前失败不继续构建

### 级别过滤逻辑
- 对于Logger：只有 `record.level >= logger.level` 才允许
- 对于Appender：只有 `record.level >= appender.threshold` 才允许
- 两级都通过才会最终输出

## 模块结构
```
src/
├── config.rs     # 配置结构定义
```

## 交付要求
- 代码符合Rust格式化规范
- 添加文档注释
- 编写单元测试
- `cargo test` 全部通过
