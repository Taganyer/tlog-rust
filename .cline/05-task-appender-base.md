# Task 05: Appender输出模块基础

## 任务目标
定义Appender trait，实现ConsoleAppender输出到控制台。
参考原C版本tlog设计：每个Appender可独立拥有自己的环形缓冲区，注册到全局调度线程池定时flush。

## 约束与验收标准

### 必须完成：
1. ✅ 定义 `Appender` trait
2. ✅ 实现 `ConsoleAppender` 输出到stdout/stderr
3. ✅ **不集成Layout，直接输出结构化格式，由上层处理格式化**
4. ✅ 支持级别过滤
5. ✅ 支持热修改级别：提供set_threshold接口
6. ✅ 支持同步/异步两种模式：同步直接写入，异步自带缓冲区Scheduler注册到全局
7. ✅ 所有类型 `Send + Sync`
8. ✅ 编译通过
9. ✅ 单元测试

### 原C版本tlog异步策略解析：

原C版本采用**每个Appender独立异步设计**：
1. **每个Appender可独立配置是否异步**
   - 如果开启异步：Appender内置Scheduler和环形缓冲区，Scheduler自动注册到全局调度
   - 如果关闭异步：直接写入输出，不经过缓冲区，不需要创建Scheduler
   - 开启异步后，每个Appender拥有独立的**字节环形缓冲区**
   - 用户线程尝试将日志字节写入缓冲区：
     - 缓冲区有足够空间 → 写入后立刻返回
     - 缓冲区空间不足 → 当前线程**同步触发flush**，腾出空间后再写入
2. **双重flush保障：**
   - **用户线程主动flush：** 缓冲区满时，当前线程同步flush腾出空间
   - **全局定时异步flush：** 后台全局调度线程定时唤醒，对每个注册的Scheduler执行flush
   - 这样既保证缓冲区不会溢出，又保证即使没有写满，残留数据也会定期写出
3. **流程：**
   ```
   用户线程 → logger → appender → 
     异步 → 格式化/序列化得到字节 → 尝试写入环形缓冲区 → 
       空间足够 → 返回
       空间不足 → 当前线程同步flush → 腾出空间 → 写入 → 返回
     同步 → 直接do_append写入 → 返回
   
   后台全局Scheduler 定时唤醒 → 遍历所有注册的Scheduler → 调用flush → 批量写出缓冲区数据
   ```
4. **设计说明：**
   - 不需要`is_async()`方法，同步模式不创建Scheduler不注册，异步模式创建并注册
   - 不同Appender隔离，一个Appender慢不影响其他
   - 批量写入，减少IO操作次数，提升性能
   - 可按Appender配置不同缓冲区大小
   - 避免缓冲区无限增长，满了就flush，空间不够才阻塞用户线程

### 测试用例与测试方法：
- [x] **AppenderBase级别过滤测试**
  - 测试方法：设置阈值为Info，构造不同级别LogRecord
  - 断言：Info级别调用append会调用do_append，Debug级别直接跳过不调用
  - Error/Fatal级别的验证会通过，Debug不通过
- [x] **同步模式测试**
  - 测试方法：创建ConsoleAppender同步模式，写入多条日志
  - 验证：每条日志直接输出，不需要等待后台flush
- [x] **异步模式测试**
  - 测试方法：创建ConsoleAppender异步模式，写入多条日志
  - 验证：日志写入缓冲区，未flush前不会输出；调用Scheduler flush后全部输出正确
- [x] **异步缓冲区满测试**
  - 测试方法：缓冲区大小配置为4K（4096字节），写入超过容量的数据
  - 验证：缓冲区满时当前线程触发flush腾出空间，继续写入，不丢弃数据
- [x] **定时flush残留数据测试**
  - 测试方法：写入少量数据，远小于缓冲区容量，不触发满
  - 验证：定时flush会将残留数据写出，不会一直留在缓冲区中
- [x] **set_threshold热修改测试**
  - 测试：初始阈值Info，调用set_threshold修改为Debug
  - 验证：修改后Debug级别日志能正确输出，过滤规则生效
  - 验证：线程安全，多线程下修改阈值不出现数据竞争

## Trait定义

```rust
pub trait Appender: Send + Sync {
    /// 处理一条日志记录
    /// - 同步模式：直接写入输出
    /// - 异步模式：写入内部环形缓冲区，由Scheduler后续flush
    fn append(&self, record: &LogRecord) -> Result<()>;
    /// 刷新缓冲区到输出（由Scheduler调用，异步模式必须实现）
    fn flush(&self) -> Result<()>;
    /// 获取阈值，低于此级别的日志不输出
    fn threshold(&self) -> LogLevel;
    /// 设置新的阈值级别（支持热重载修改）
    fn set_threshold(&self, level: LogLevel);
    /// 是否应该输出这条日志
    fn should_log(&self, record: &LogRecord) -> bool {
        record.level >= self.threshold()
    }
}
```

## ConsoleAppender 要求
- **全局单例：** stdout和stderr各只有一个全局实例，不允许多次创建，避免重复打开
- 使用静态引用或Arc共享单例实例，多次配置ConsoleAppender只获取同一个实例
- 支持输出到stdout或stderr（两种各一个单例）
- **不集成Layout，直接输出序列化后的LogRecord二进制，或者简单文本换行结构**
- 支持配置级别阈值
- 可配置同步/异步模式
- 异步模式使用 `ringbuf::HeapRb` 字节环形缓冲区
- **双重flush保障：**
  - 用户线程写入：空间足够返回，空间不足当前线程同步flush腾出空间
  - 全局定时异步flush：残留数据定期输出，不一直缓存
- 使用 `ringbuf` 无锁并发特性实现读写分离，减少锁竞争
- 每次append后同步模式可选择立即flush

## 模块结构
```
src/appender/
├── mod.rs          # 导出Appender trait和具体类型
├── console.rs      # ConsoleAppender
```

## 交付要求
- 代码符合Rust格式化规范
- 添加文档注释
- 编写单元测试
- `cargo test` 全部通过
