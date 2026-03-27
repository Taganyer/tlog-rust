# Task 03: Layout日志格式化模块

## 任务目标
实现Layout trait和四种具体的日志格式化器，将LogRecord格式化为可输出的字符串。

## 约束与验收标准

### 必须完成：
1. ✅ 定义 `Layout` trait
2. ✅ 实现 `SimpleLayout`
3. ✅ 实现 `ISO8601TimeLayout`
4. ✅ 实现 `TTCCLayout`
5. ✅ 实现 `PatternLayout`（支持自定义格式）
6. ✅ 所有类型 `Send + Sync`
7. ✅ 编译通过
8. ✅ 单元测试覆盖各种格式

### 测试用例与测试方法：
- [x] **SimpleLayout 格式测试**
  - 测试方法：构造一个LogRecord，调用format，验证输出是否为 `LEVEL - message` 格式
  - 检查级别名称正确，消息内容正确
- [x] **ISO8601TimeLayout 时间格式测试**
  - 测试方法：构造LogRecord，获取当前时间，验证输出开头是 `YYYY-MM-DDTHH:MM:SS` 格式
  - 通过正则匹配验证格式正确性 `^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}`
- [x] **TTCCLayout 完整格式测试**
  - 测试方法：构造LogRecord，验证输出包含时间、tid、级别、名称、消息
  - 验证毫秒部分正确 `\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2},\d{3} \[\d+\] \w+ [\w\.]+ - `
  - 验证tid是当前线程ID，和LogRecord中的一致
- [x] **PatternLayout 所有转换符测试**
  - `%%`：测试输出一个%字符，验证转义正确
  - `%c`：验证输出正确的日志器名称
  - `%d{}`：验证时间格式正确解析和格式化
  - `%m`：验证输出正确的消息内容
  - `%n`：验证输出换行符
  - `%p`：验证输出正确的级别名称
  - `%P`：验证输出正确的进程ID
  - `%T`：验证输出正确的线程ID
- [x] **PatternLayout 格式修饰测试**
  - `%10c`：验证左补空格到10个字符，不足补空格
  - `%-10c`：验证右补空格到10个字符
  - `%.5c`：验证截断超过5个字符只保留前5个
  - `%-10.5c`：验证组合修饰正确工作
- [x] **PatternLayout 复杂格式组合测试**
  - 测试方法：使用 `%d{%Y-%m-%d %H:%M:%S} [%T] %p %c - %m%n` 格式验证输出正确
  - 验证所有部分组合输出符合预期

## 格式要求

### SimpleLayout
格式：`LEVEL - message`
示例：`DEBUG - Hello, tlog`

### ISO8601TimeLayout
格式：`YYYY-MM-DDTHH:MM:SS message`
示例：`2024-01-01T12:00:00 Hello, tlog`

### TTCCLayout
格式：`YYYY-MM-DD HH:MM:SS,mmm [tid] LEVEL name - message`
示例：`2024-01-01 12:00:00,123 [12345] DEBUG root - Hello, tlog`

### PatternLayout 转换符

| 转换符  | 描述                      |
|------|-------------------------|
| `%%` | 输出 `%` 字符               |
| `%c` | 日志器名称                   |
| `%d` | 日期时间，格式放在 `{}` 内     |
| `%m` | 日志消息内容                  |
| `%n` | 换行符                     |
| `%p` | 日志级别                    |
| `%P` | 进程ID                    |
| `%T` | 线程ID                    |

时间格式符（在 `%d{}` 内）：
| 符 | 描述 |
|---|------|
| `%Y` | 4位年份 |
| `%m` | 2位月份 |
| `%d` | 2位日期 |
| `%H` | 2位小时 |
| `%M` | 2位分钟 |
| `%S` | 2位秒 |
| `%q` | 3位毫秒 |
| `%Q` | 6位微秒 |

格式修饰：
- `%Nc`：左补空格到N个字符长度
- `%-Nc`：右补空格到N个字符长度
- `%.Nc`：截断超过N个字符
- `%-N.Mc`：右补到N，最多M个字符

## Trait定义

```rust
pub trait Layout: Send + Sync {
    fn format(&self, record: &LogRecord) -> String;
}
```

## 模块结构
```
src/layout/
├── mod.rs         # 导出Layout trait和具体类型
├── simple.rs      # SimpleLayout
├── iso8601.rs     # ISO8601TimeLayout
├── ttcc.rs        # TTCCLayout
├── pattern.rs     # PatternLayout
```

## 交付要求
- 代码符合Rust格式化规范
- 添加文档注释
- 编写单元测试覆盖所有格式
- `cargo test` 全部通过
