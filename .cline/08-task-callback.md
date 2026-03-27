# Task 08: CallbackAppender实现

## 任务目标
实现回调Appender，将日志通过用户回调函数传出，支持用户自定义处理。
按原C版本设计，只支持同步直接调用。

## 约束与验收标准

### 必须完成：
1. ✅ 实现 `CallbackAppender` 继承Appender trait
2. ✅ 支持设置用户回调函数
3. ✅ 每次日志输出调用回调
4. ✅ 支持级别过滤
5. ✅ **只支持同步模式**，回调直接在用户线程执行
6. ✅ 编译通过
7. ✅ 单元测试

### 原C版本设计要点：
- **只支持同步模式**，回调直接在用户线程执行
- 不需要异步调度，不需要内部锁保护
- **线程安全由用户回调自己保证**，CallbackAppender不加锁
- 如果回调处理较慢，用户可以在回调中自己转发到异步队列
- 设计极简，零额外开销

### 测试用例与测试方法：
- [x] **每条日志正确调用回调测试**
  - 测试方法：创建一个原子计数器，每次调用递增，写入N条日志
  - 验证计数器等于写入的符合级别日志数量
  - 验证每条日志内容和级别正确传递
- [x] **级别过滤测试**
  - 测试方法：阈值设置为Info，写入Debug、Info、Error、Fatal
  - 验证只调用了3次回调（Info、Error、Fatal），Debug不调用

## 回调类型定义

```rust
/// Log message callback
/// Called when a log record is ready to be processed
pub type LogCallback = Box<dyn Fn(&LogRecord) + Send + Sync + 'static>;
```

## 功能要求
- 用户可以在初始化时设置回调
- 每条符合级别要求的日志都会调用回调
- 只支持同步模式，直接在append时调用回调
- **CallbackAppender本身不加锁，线程安全由用户回调保证**
- 回调类型要求 `Fn + Send + Sync`，保证可多线程调用

## 模块结构
```
src/appender/
├── callback.rs  # CallbackAppender
```

## 交付要求
- 代码符合Rust格式化规范
- 添加文档注释
- 编写单元测试
- `cargo test` 全部通过
