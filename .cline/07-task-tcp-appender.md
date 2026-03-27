# Task 07: TcpAppender实现

## 任务目标
实现TCP网络Appender，将日志发送到远程日志服务器，支持自动重连。
按原C版本设计：TcpAppender默认异步模式，自带环形缓冲区和Scheduler，注册到全局调度线程池。

## 约束与验收标准

### 必须完成：
1. ✅ 实现 `TcpAppender` 继承Appender trait
2. ✅ 支持配置远程地址（host:port）
3. ✅ 支持配置环形缓冲区大小
4. ✅ 连接断开后自动尝试重连（最小重连间隔防风暴）
5. ✅ **连接断开期间不记录日志，直接丢弃，清空缓冲区**（原C设计）
6. ✅ 重连成功后重新开始记录新日志
7. ✅ **不集成Layout，直接发送序列化后的LogRecord二进制数据，支持非文本传输**
8. ✅ 支持级别过滤
9. ✅ 自带Scheduler注册到全局调度
10. ✅ 线程安全
11. ✅ 编译通过
12. ✅ 单元测试

### 原C版本设计要点：
1. **独立Scheduler + 环形缓冲区**
   - TcpAppender必须异步，网络IO慢，不能阻塞用户线程
   - 每个TcpAppender有独立RingBuffer存储待发送消息
   - 后台Scheduler定时flush，从RingBuffer取数据发送
2. **自动重连策略（原C版本设计）**
   - 连接失败记录时间，最小重连间隔5秒，避免频繁重连风暴
   - **连接断开期间，不接收新日志，直接丢弃，不写入缓冲区，避免缓冲区无限增长**
   - **重连成功前，缓冲区保持清空，不累积断开期间的消息**
   - 仅在连接正常时，才将日志序列化后写入缓冲区
   - 优势：不会因为断开太久累积大量日志导致OOM，服务恢复后继续正常工作
3. **双重flush设计**
   - 使用 `ringbuf::HeapRb` 无锁并发字节环形缓冲区
   - 用户线程写入：
     - 连接正常，尝试写入缓冲区：
       - 空间足够 → 写入后立刻返回
       - 空间不足 → 当前线程触发同步flush发送，腾出空间再写入
       - **消息本身大于整个缓冲区 → 先flush缓冲，剩余大消息直接发送，不进入缓冲区**
     - 连接断开 → 直接丢弃
   - **双重flush保障：** 用户线程满了主动flush + 全局定时异步flush
   - 保证缓冲区不会溢出，残留数据定期发送，不一直缓存
   - 只对socket发送操作和连接状态变更加锁
   - 减少锁竞争，性能更好

### 测试用例与测试方法：
- [x] **基本发送测试**
  - 测试方法：启动本地echo TCP服务器，连接后发送多条日志
  - 验证服务器接收到的日志内容和发送的一致
- [x] **级别过滤测试**
  - 测试方法：阈值设置为Error，发送Debug/Info/Warn/Error/Fatal
  - 验证只有Error和Fatal被发送到服务器
- [x] **连接断开丢弃日志测试**
  - 测试方法：连接成功后关闭服务器，再发送100条日志
  - 验证所有100条被直接丢弃，缓冲区保持为空
  - 重启服务器，下一次Scheduler flush自动重连成功
  - 重连后发送新日志能正常被接收，旧日志不会"冒泡"出来
- [x] **最小重连间隔测试**
  - 测试：连续多次连接失败，验证不会频繁重试，至少间隔最小时间
- [x] **缓冲区满测试（连接正常时）**
  - 测试：发送速度快于发送速度，缓冲区打满
  - 验证用户线程触发同步flush，腾出空间继续写入，不丢日志
- [x] **定时flush残留数据测试**
  - 测试：连接正常，写入少量数据，远小于缓冲区容量
  - 验证：定时flush会将数据全部发送，不会一直留在缓冲区
- [x] **大消息分段发送测试**
  - 测试：发送一条大消息，大小超过缓冲区剩余空间
  - 验证：先写满缓冲区，触发同步flush腾出空间，剩余部分继续写入
  - 整个大消息完整发送，不会截断或丢失

## 重连策略设计（原C版本准确实现）

| 状态 | 行为 |
|------|------|
| 已连接正常 | 新日志写入缓冲区，Scheduler定时发送 |
| 连接断开中 | **新日志直接丢弃，不进入缓冲区**，保持缓冲区清空 |
| 重连成功 | 清空所有未发送缓冲，开始接收新日志 |

**为什么这样设计：**
- 避免网络断开长时间累积大量日志导致内存泄漏
- 避免重连瞬间发送大量历史日志冲击服务器
- 如果需要持久化断开期间的日志，用户可以在前端配置本地RollingFileAppender
- TcpAppender只负责网络发送，断开丢弃是合理设计

## 功能要求
- 使用Rust标准库 `std::net::TcpStream`
- **不集成Layout，直接发送序列化后的LogRecord二进制数据**，原生支持非文本日志传输
- 远程日志服务器负责反序列化和格式化输出
- 适当超时设置，避免无限阻塞
- 连接断开不缓存，直接丢弃，重连成功重新开始

## TcpAppenderScheduler结构

```rust
pub struct TcpAppenderScheduler {
    socket: Option<TcpStream>,
    server_addr: SocketAddr,
    buffer: ringbuf::HeapRb<u8>,
    min_reconnect_interval: Duration,
    last_reconnect_time: Instant,
    write_mutex: Mutex<()>,
    send_mutex: Mutex<()>,
    ...
}

impl Scheduler for TcpAppenderScheduler {
    fn flush(&self) -> Result<()> {
        // 检查连接状态
        // 如果未连接且到达重连间隔，尝试重连
        // 重连成功，清空缓冲区，准备接收新日志
        // 已连接，从缓冲区取出数据发送
        // 发送失败断开连接，清空缓冲区
    }
}

impl TcpAppenderScheduler {
    fn append(&self, data: &[u8]) {
        if !self.is_connected() {
            // 断开状态，直接丢弃，不写入缓冲区
            return;
        }
        // 如果消息本身比整个缓冲区还大，先发缓冲区，再直接发送整个消息不进缓冲区
        if data.len() > self.buffer.capacity() {
            self.flush().ok();
            if let Some(ref mut socket) = self.get_socket_mut() {
                let _ = socket.write_all(data);
            }
            return;
        }
        let mut remaining = data;
        // 循环写入：缓冲区满则flush腾出空间，继续写入剩余
        while !remaining.is_empty() {
            if self.buffer.free_len() == 0 {
                // 缓冲区满了，先flush腾出空间
                self.flush().ok();
            }
            let written = self.buffer.push_slice(remaining);
            remaining = &remaining[written..];
        }
    }
}
```

## 模块结构
```
src/appender/
├── tcp.rs  # TcpAppender + TcpAppenderScheduler
```

## 交付要求
- 代码符合Rust格式化规范
- 添加文档注释
- 编写单元测试（需要模拟服务器）
- `cargo test` 全部通过
