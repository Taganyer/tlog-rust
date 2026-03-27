# Task 04: 全局调度线程池

## 任务目标
参考原C版本tlog设计：实现全局调度，管理各个Appender的异步Scheduler，定时触发flush。使用tokio做定时任务调度，无需自定义线程池。

## 约束与验收标准

### 原C版本设计理解：

原C版本采用**每个Appender独立Scheduler + 全局调度**架构：
1. **每个异步Appender拥有自己独立的Scheduler和字节环形缓冲区**
   - Appender开启异步时，创建自己的环形缓冲区
   - 用户线程写入字节 → 尝试推入缓冲区：
     - 空间足够 → 写入后立刻返回
     - 空间不足 → 当前线程**同步触发flush**，腾出空间再写入
2. **双重flush保障：**
   - 用户端主动flush：缓冲区满时，当前线程同步flush腾出空间
   - **全局定时异步flush**：每个Scheduler注册到全局调度器
   - tokio定时唤醒，调用每个Scheduler::flush()，将缓冲区残留数据写出
   - Scheduler从自己缓冲区取出批量日志 → 实际写入输出
3. **优势：**
   - 隔离性好：一个慢Appender不会阻塞其他Appender
   - 可独立配置：每个Appender可不同缓冲区大小
   - 扩展性好：新增异步Appender只需注册Scheduler，不用修改全局结构
   - 保证不丢日志：满了主动flush + 定时flush残留，数据不会一直缓存
   - 适合Rust：使用ringbuf无锁并发，读写分离锁竞争少

### 必须完成：
1. ✅ 定义 `Scheduler` trait，供Appender实现
2. ✅ 实现 `GlobalScheduler` 全局调度器，使用tokio runtime定时调度
3. ✅ 支持注册/移除Scheduler（使用Weak弱引用自动清理）
4. ✅ 支持手动唤醒触发flush
5. ✅ 关闭时flush所有剩余任务
6. ✅ 线程安全
7. ✅ tokio作为可选feature（不强制依赖，无tokio也可同步编译）
8. ✅ 编译通过
9. ✅ 单元测试

**技术选型：**
- 环形缓冲区每个Appender自己实现，优先使用 `ringbuf` crate（高性能、无锁并发）
- 全局定时调度使用tokio，作为可选feature
- tokio是成熟异步运行时，定时任务调度稳定可靠

### 测试用例与测试方法：
- [x] **注册/移除测试**
  - 测试方法：创建MockScheduler，注册到GlobalScheduler，再移除
  - 验证：注册后Scheduler会被定时调用，移除后不再调用
- [x] **定时flush测试**
  - 测试方法：注册MockScheduler，设置flush间隔100ms
  - 验证：MockScheduler::flush()每~100ms被调用一次
- [x] **手动唤醒测试**
  - 测试方法：注册Scheduler后，手动submit_task唤醒
  - 验证：flush立即被调用，不需要等待定时间隔
- [x] **多线程并发注册测试**
  - 测试：10个线程同时注册100个Scheduler
  - 验证：所有Scheduler都被正确注册，没有数据竞争
- [x] **关闭测试**
  - 测试：关闭GlobalScheduler，验证所有Scheduler都被flush一次
  - 关闭后所有任务正常完成，不阻塞

## Scheduler trait定义

```rust
/// Trait for schedulable tasks that need periodic flushing
pub trait Scheduler: Send + Sync {
    /// Invoked by GlobalScheduler to flush buffered logs
    fn flush(&self) -> Result<()>;
    /// Called during shutdown to force flush all remaining data
    fn shutdown(&self) -> Result<()> {
        self.flush()
    }
}
```

## 全局调度结构

```rust
/// Global scheduler for scheduling asynchronous appenders with tokio
pub struct GlobalScheduler {
    schedulers: Mutex<Vec<Weak<dyn Scheduler>>>,
    flush_interval_ms: u64,
    handle: Option<tokio::task::JoinHandle<()>>,
    ...
}
```

## 无tokio兼容
- 如果tokio feature未启用，提供同步API供手动flush
- 同步模式用户需要手动调用flush，也可自行实现调度
- 所有核心功能不需要tokio也能编译，tokio仅用于定时调度

## 模块结构
```
src/
├── scheduler.rs   # 全局调度 + Scheduler trait
```

## 交付要求
- 代码符合Rust格式化规范
- 添加文档注释
- 编写单元测试（feature-gated）
- `cargo test --features tokio-scheduler` 全部通过
- `cargo test --no-default-features` 编译通过
