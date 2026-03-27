# Task 10: 配置文件解析

## 任务目标
实现配置文件解析，支持properties和yaml两种格式，从配置文件构建完整的Config对象。

## 约束与验收标准

### 必须完成：
1. ✅ 支持properties格式解析（使用properties crate）
2. ✅ 支持yaml格式解析（使用serde_yaml）
3. ✅ 解析根日志器配置
4. ✅ 解析命名日志器配置
5. ✅ 解析所有Appender配置
6. ✅ 解析全局线程配置
7. ✅ 正确解析尺寸单位（K/M）
8. ✅ 错误处理，提供清晰的错误信息
9. ✅ **优化：只创建被Logger实际引用的Appender，配置里声明但没用到的Appender不创建**
10. ✅ 编译通过
11. ✅ 单元测试

### 配置格式说明（properties）

**根日志器：**
```properties
tlog.rootLogger=LEVEL, appender1, appender2, ...
```

**命名日志器：**
```properties
tlog.logger.name=LEVEL, appender1, ...
tlog.additivity.name=true/false
```

**Appender声明：**
```properties
tlog.appender.NAME=Type
tlog.appender.NAME.Threshold=LEVEL
tlog.appender.NAME.FixedBufferSize=4K
# Only file appenders need layout:
tlog.appender.NAME.layout=LayoutType
tlog.appender.NAME.layout.ConversionPattern=%d{...} - %m%n
```
**注意：**
- `ConsoleAppender` 不需要 `layout`，直接输出结构化数据
- `TcpAppender` 不需要 `layout`，直接发送二进制序列化LogRecord
- `RollingFileAppender` 需要配置 `layout` 进行文本格式化
- `CallbackAppender` 不需要 `layout`，直接传递LogRecord

**ConsoleAppender：**
```properties
tlog.appender.STDOUT=tlog::ConsoleAppender
tlog.appender.STDOUT.threshold=INFO
tlog.appender.STDOUT.target=stdout  # stdout / stderr
tlog.appender.STDOUT.async=true
tlog.appender.STDOUT.buffer_size=4096
```

**RollingFileAppender：**
```properties
tlog.appender.FILE=tlog::RollingFileAppender
tlog.appender.FILE.File=path/to/log.log
tlog.appender.FILE.MaxFileSize=3M
tlog.appender.FILE.MaxBackupIndex=5
```

**TcpAppender：**
```properties
tlog.appender.NET=tlog::TcpAppender
tlog.appender.NET.remote=host:port
```

**全局配置：**
```properties
tlog.flush_time=500ms
```

### 测试用例与测试方法：
- [x] **完整properties解析测试**
  - 测试方法：创建一个完整properties配置字符串，包含rootLogger，多个logger，多个appender
  - 解析后验证：root级别正确，appender列表正确；每个logger级别、additivity正确；每个appender类型、阈值、参数正确
- [x] **完整yaml解析测试**
  - 同上，yaml格式配置，验证结果和properties一致
- [x] **尺寸单位解析测试**
  - 测试方法：分别测试 "1K" → 1024字节， "2M" → 2 * 1024 * 1024字节
  - 验证纯数字 "1024" → 1024字节解析正确
- [x] **Fatal级别解析测试**
  - 测试：rootLogger配置为"fatal, stdout"，验证解析出Fatal级别正确
  - "FATAL"大写也能正确解析
- [x] **错误格式处理测试**
  - 测试无效级别 "foo"，验证返回解析错误，错误信息包含位置
  - 测试缺失appender类型配置，返回明确错误
  - 测试无效尺寸格式 "1X"，返回错误信息清晰
- [x] **默认值填充测试**
  - 测试：logger只指定name和level，不指定appenders和additivity
  - 验证：additivity默认true，appenders默认空，正确填充
  - 测试：appender只指定name和kind，其他参数缺省
  - 验证：threshold默认All，**如果appender需要layout，layout默认ttcc，max_file_size默认100MB正确填充**
- [x] **必选字段缺失错误测试**
  - 测试：rolling_file不指定file_path，返回错误提示"file_path is required for rolling_file appender"
  - 测试：tcp不指定remote_addr，返回错误提示"remote_addr is required for tcp appender"
  - 测试：logger不指定level，使用默认Info，不报错
  - 验证：必选缺失明确错误，可选缺失使用默认值正确
- [x] **未使用Appender不创建测试**
  - 配置声明3个appender：A, B, C
  - rootLogger只引用A和B，不引用C
  - 验证：构建LogManager时只创建A和B实例，C**不会创建**也不会打开资源（文件/连接）
  - 配置错误的C不影响，只要不用就不会报错

### 默认值处理逻辑
- 解析完成后，调用`fill_defaults()`方法自动填充所有可选字段
- 填充之前检查必选字段是否都存在
- 任何必选字段缺失，立即返回错误，不继续构建
- **全局配置默认值：**
  - `flush_time` → 默认为1000ms

## 模块结构
```
src/
├── config_parser.rs      # 配置解析实现
```

## 交付要求
- 代码符合Rust格式化规范
- 添加文档注释
- 编写单元测试，包含示例配置
- `cargo test` 全部通过
