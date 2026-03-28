# Task 10: 配置文件解析

## 任务目标
完整解析原C版本tlog风格properties配置文件，支持所有原配置语法，生成配置结构供LogManager初始化组件。

## 约束与验收标准

### 必须完成：
1. ✅ 完全遵循原C版本 `tlog` properties配置语法格式
2. ✅ 支持根日志器配置 `tlog.rootLogger`
3. ✅ 支持命名日志器配置 `tlog.logger.{name}`
4. ✅ 支持additivity配置 `tlog.additivity.{name}=false/true`
5. ✅ 支持Appender配置 `tlog.appender.{name}=type [param]...`
6. ✅ 支持Appender属性 `tlog.appender.{name}.{key}=value`
7. ✅ 支持layout属性 `tlog.appender.{name}.layout.{key}=value`
8. ✅ 支持TCP Server配置 `tlog.server.{name}=tlog::TcpServer {appender}`
9. ✅ 支持Server属性 `tlog.server.{name}.{key}=value`
10. ✅ 支持全局配置 `tlog.thread.flush_time`
11. ✅ 支持K/M/G大小单位解析（如 `4K` → 4096 字节，`1M` → 1MiB）
12. ✅ 支持ms/s时间单位解析（如 `500ms` → 500毫秒，`1s` → 1秒）
13. ✅ 错误处理：配置解析错误返回友好错误信息，不panic
14. ✅ 线程安全
15. ✅ 编译通过
16. ✅ 单元测试覆盖所有语法

## 原C配置语法（完整对齐）

### 根日志器配置
```properties
# 格式：tlog.rootLogger=LEVEL, appender1, appender2, ...
tlog.rootLogger=ALL, STDOUT, FILE
```

### 命名日志器配置
```properties
# 格式：tlog.logger.LOGGER_NAME=LEVEL, appender1, appender2, ...
tlog.logger.module1=DEBUG, NET
# 可选：是否继承根日志器appender，默认true
tlog.additivity.module1=false
```

### Appender配置
```properties
# 格式：tlog.appender.NAME=full_type_name [arg]...
# 示例：
tlog.appender.STDOUT=tlog::ConsoleAppender
tlog.appender.FILE=tlog::RollingFileAppender
tlog.appender.NET=tlog::TcpAppender
# Appender通用参数
tlog.appender.NAME.Threshold=ERROR
tlog.appender.NAME.layout=tlog::PatternLayout
tlog.appender.NAME.FixedBufferSize=4K
# Appender特定参数
tlog.appender.FILE.File=path/to/logfile.log
tlog.appender.FILE.MaxFileSize=3M
tlog.appender.FILE.MaxBackupIndex=2
# Layout子参数（layout后面追加.key）
tlog.appender.STDOUT.layout.ConversionPattern=%d{%%Y-%%m-%%d %%H:%%M:%%S.%%Q} [%T] %%-5p %%.16c - %%m%%n
```

### TCP Server配置
```properties
# 格式：tlog.server.NAME=tlog::TcpServer APPENDER_NAME
# APPENDER_NAME必须是已定义的Appender名称
tlog.server.server1=tlog::TcpServer appender1
# Server参数
tlog.server.server1.local=0.0.0.0:8099
tlog.server.server1.FixedBufferSize=1M
```

### 全局配置
```properties
# 自动flush间隔（毫秒）
tlog.thread.flush_time=500ms
```

### 单位支持

#### 大小单位（FixedBufferSize/MaxFileSize等）：
| 单位 | 含义 | 值 |
|------|------|-----|
| `K` or `k` | kibibytes | 1024 |
| `M` or `m` | mebibytes | 1024*1024 |
| `G` or `g` | gibibytes | 1024*1024*1024 |
| 省略单位 | 直接字节值 | 直接解析为整数 |

示例：
- `4K` → 4096 字节
- `1M` → 1,048,576 字节
- `10000` → 10000 字节

#### 时间单位（flush_time等）：
| 单位 | 含义 |
|------|------|
| `ms`  | 毫秒 |
| `s` or `sec` | 秒 |
| 省略单位 | 毫秒 |

示例：
- `500ms` → 500毫秒
- `1s` → 1000毫秒
- `500` → 500毫秒

## 配置结构定义

```rust
/// 单个Appender配置
pub struct AppenderConfig {
    /// Appender类型（如 "ConsoleAppender", "RollingFileAppender"）
    pub name: String,
    pub type_name: String,
    /// 通用属性
    pub threshold: Option<Level>,
    pub fixed_buffer_size: Option<usize>,
    /// Layout类型和参数
    pub layout_type: Option<String>,
    pub layout_params: HashMap<String, String>,
    /// Appender特定参数
    pub params: HashMap<String, String>,
}

/// 单个TCP Server配置
pub struct ServerConfig {
    pub name: String,
    /// 输出转发到哪个Appender
    pub appender_name: String,
    pub local_addr: SocketAddr,
    pub fixed_buffer_size: Option<usize>,
    pub params: HashMap<String, String>,
}

/// 日志器配置
pub struct LoggerConfig {
    pub name: String,
    pub level: Option<Level>,
    pub appenders: Vec<String>,
    /// 是否继承父日志器appender，默认true
    pub additivity: Option<bool>,
}

/// 全局配置
pub struct Config {
    /// 根日志器配置
    pub root: LoggerConfig,
    /// 命名日志器配置
    pub loggers: Vec<LoggerConfig>,
    /// Appender配置列表
    pub appenders: Vec<AppenderConfig>,
    /// TCP Server配置列表
    pub servers: Vec<ServerConfig>,
    /// 全局自动flush间隔（毫秒），默认500ms
    pub flush_interval_ms: u64,
}
```

## 语法解析规则

1. **注释**：以 `#` 开头的行是注释，忽略
   - `#` 不在行首也算注释，整行忽略
   - 空行忽略

2. **key分割**：`key=value`，分割第一个 `=` 符号，`key` 修剪前后空格，`value` 修剪前后空格
   - key使用点分割层级：`tlog.appender.NAME.param`
   - 第一个段必须是`tlog`，忽略其他不认识的key

3. **value分割**：逗号或者空格分割列表，逗号前后空格自动修剪
   - `ALL, STDOUT, FILE` → `["ALL", "STDOUT", "FILE"]`

4. **Appender初始化参数**：type后面空格分割额外参数，只有第一个参数（有些情况需要）
   - 大多数Appender不需要额外参数，只有TcpServer需要指定appender名称

5. **错误处理**：
   - 语法错误：返回具体行号和错误信息
   - 未知类型：警告跳过，继续解析其他部分
   - 值解析错误（如大小单位错误）：使用默认值，记录警告信息
   - 不中断解析，尽量解析出所有正确配置

## 测试用例

### 基础语法测试
- [x] 解析注释和空行正确忽略
- [x] 解析根日志器配置正常
- [x] 解析多个命名日志器正常
- [x] 解析additivity配置正确
- [x] 大小单位解析正确（K/M/G/无单位）
- [x] 时间单位解析正确（ms/s/无单位）

### 完整配置测试
- [x] 示例配置 `/home/taganyer/CLionProjects/tlog/resource/auto_client.properties` 完整解析正确
- [x] 示例配置 `/home/taganyer/CLionProjects/tlog/resource/server.properties` 完整解析正确
- [x] 解析错误返回友好错误信息

### 边界测试
- [x] 不认识的配置key忽略不报错
- [x] 参数大小写不敏感？（原C不要求，这里按大小写敏感处理，除非明确要求）
- [x] Appender名称带点？不支持，原C也不支持，名称中不能有点

## 模块结构
```
src/
├── config_parser.rs  # 配置文件解析实现
├── config.rs         # 配置结构定义（已存在）
```

## 交付要求
- 代码符合Rust格式化规范
- 添加文档注释
- 单元测试覆盖主要语法和边界
- 提供原C版本配置示例解析测试
- `cargo test` 全部通过
