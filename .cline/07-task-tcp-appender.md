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

### 原C版本设计要点（完全对齐原C++实现）：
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
3. **锁设计（完全对齐原C++）**
   - **两把锁：`write_mutex` 保护写入，`send_mutex` 保护发送/重连**
   - 用户线程持有 `write_mutex`，当缓冲区剩余空间 <= 1/4 缓冲区大小时，用户线程获取 `send_mutex` 触发send_buf
   - 异步flush线程（全局调度）只拿 `send_mutex` 执行发送和重连
   - 这样减少锁竞争，写入和发送可并发进行，只有在需要触发发送时才拿第二把锁
4. **连接状态设计：**
   - `socket` 是活跃连接，连接成功后直接shutdown read，只发不收
   - `tmp_socket` 用于正在连接中的临时socket，非连接状态时保存未完成连接
   - 连接失败后保持 `tmp_socket` 直到连接完成或失败
5. **非阻塞connect：** 重连使用非阻塞connect，避免超时阻塞太久
6. **缓冲区策略：**
   - 如果写入后剩余可写空间 <= 1/4 缓冲区容量，主动触发flush发送
   - 如果消息本身比可写空间还大，先flush发送腾出空间，剩余直接发送不进缓冲区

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
| 连接断开中 | **新日志直接丢弃，不进入缓冲区**，保持缓冲区清空；用户线程不尝试重连，Scheduler flush中自动尝试 |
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
- **连接建立后，立即shutdown read，TcpAppender只发送不接收，节省资源避免阻塞**
- 适当超时设置，避免无限阻塞
- 连接断开不缓存，直接丢弃，重连成功重新开始

## TcpAppenderScheduler结构（完全对齐原C++版本）

```rust
pub struct TcpAppenderScheduler {
    /// 活跃连接socket，已连接成功并shutdown read
    socket: Option<TcpStream>,
    /// 正在尝试连接中的临时socket（非阻塞connect）
    tmp_socket: Option<TcpStream>,
    /// 服务器地址
    server_addr: SocketAddr,
    /// 环形缓冲区存储待发送数据
    buffer: HeapRb<u8>,
    /// 最近一次重连时间戳（毫秒）
    last_reconnect_time: u64,
    /// 最小重连间隔（毫秒），默认5秒
    min_reconnect_interval: u64,
    /// 两把锁：写锁保护写入，发送锁保护发送/重连
    write_mutex: Mutex<()>,
    send_mutex: Mutex<()>,
}

impl Scheduler for TcpAppenderScheduler {
    /// 由全局调度线程定时调用，执行flush发送
    fn flush(&self) -> Result<()> {
        let _guard = self.send_mutex.lock();
        if self.socket.is_none() {
            // 未连接，在send_mutex保护下尝试重连
            self.try_connect()
        } else {
            // 已连接，发送缓冲区数据
            self.send_buf()
        }
    }
}

impl TcpAppenderScheduler {
    /// 追加一条已序列化的消息（用户线程调用）
    fn append(&self, data: &[u8]) {
        let _guard = self.write_mutex.lock();
        
        // 未连接直接丢弃，原C设计
        if self.socket.is_none() {
            return;
        }

        let mut remaining = data;

        if remaining.len() > self.buffer.free_len() {
            // 消息大于剩余可写空间，先flush发送腾出空间
            let _guard_send = self.send_mutex.lock();
            self.send_buf().ok();

            // 如果整个消息比缓冲区剩余空间大，但整体还是比整个缓冲区小，可以进缓冲区
            // 否则太大就直接发送，不走缓冲区
            if remaining.len() > self.buffer.capacity() {
                // 大消息直接发送，不走缓冲区
                self.send_directly(remaining);
                return;
            }
        }

        // 循环写入缓冲区
        while !remaining.is_empty() {
            if self.buffer.free_len() == 0 {
                let _guard_send = self.send_mutex.lock();
                self.send_buf().ok();
            }
            let written = self.buffer.push_slice(remaining);
            remaining = &remaining[written..];
        }

        // 剩余可写空间 <= 1/4 总容量，主动触发发送
        if self.buffer.free_len() <= self.buffer.capacity() / 4 {
            let _guard_send = self.send_mutex.lock();
            self.send_buf().ok();
        }
    }

    /// 尝试重连，在send_mutex保护下调用（完全对齐原C++逻辑）
    /// 
    /// 返回 Ok(true) 表示连接成功，Ok(false) 连接失败，Err 错误
    fn try_connect(&mut self) -> Result<bool> {
        // 已经连接直接返回成功
        if self.socket.is_some() {
            return Ok(true);
        }

        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)?
            .as_millis() as u64;

        // 不存在tmp_socket，创建新连接
        if self.tmp_socket.is_none() {
            // 检查最小重连间隔，还没到间隔直接失败
            if now - self.last_reconnect_time < self.min_reconnect_interval {
                return Ok(false);
            }

            // 更新最后重连时间戳
            self.last_reconnect_time = now;

            // 创建TCP socket，设置非阻塞
            let domain = if self.server_addr.is_ipv4() {
                std::net::AddrFamily::Ipv4
            } else {
                std::net::AddrFamily::Ipv6
            };

            let socket = match std::net::TcpStream::connect(self.server_addr) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("create socket failed for reconnect: {}", e);
                    return Ok(false);
                }
            };

            // 设置非阻塞
            socket.set_nonblocking(true)?;
            self.tmp_socket = Some(socket);
        }

        // 检查tmp_socket连接状态：非阻塞connect进行中
        let tmp_socket = self.tmp_socket.as_mut().unwrap();
        match tmp_socket.connect(self.server_addr) {
            Ok(_) => {
                // 连接成功！
                eprintln!("reconnect to {} success", self.server_addr);
                let mut socket = self.tmp_socket.take().unwrap();
                // 设置回阻塞模式
                socket.set_nonblocking(false)?;
                // shutdown read，只发不收
                let _ = socket.shutdown(std::net::Shutdown::Read);
                // 赋值给活跃socket，清空缓冲区准备接收新日志
                self.socket = Some(socket);
                self.buffer.clear();
                Ok(true)
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                // 连接还在进行中，保持tmp_socket，下次重试
                Ok(false)
            }
            Err(e) => {
                // 连接真正失败，关闭tmp_socket，下次重新创建
                if let Some(s) = self.tmp_socket.take() {
                    let _ = s.shutdown(std::net::Shutdown::Both);
                }
                Ok(false)
            }
        }
    }

    /// 发送失败处理，关闭socket清空缓冲区
    fn handle_disconnect(&mut self) {
        // 关闭socket，清空缓冲区
        if let Some(socket) = self.socket.take() {
            let _ = socket.shutdown(std::net::Shutdown::Both);
        }
        self.buffer.clear();
    }

    /// 发送环形缓冲区中可读数据
    fn send_buf(&mut self) -> Result<()> {
        // 循环发送直到缓冲区空或者socket错误
        while !self.buffer.is_empty() && self.socket.is_some() {
            // 使用iovec聚簇发送减少系统调用次数
            let iov = self.buffer.readable_vec();
            let sent = write_vectored(&mut self.socket.as_mut().unwrap(), &iov)?;
            if sent <= 0 {
                if !would_block() {
                    self.handle_disconnect();
                    break;
                }
            }
            self.buffer.advance_read(sent as usize);
        }
        Ok(())
    }

    /// 直接发送大消息，不经过缓冲区
    fn send_directly(&mut self, data: &[u8]) -> Result<()> {
        let mut pos = 0;
        while pos < data.len() && self.socket.is_some() {
            let sent = self.socket.as_mut().unwrap().write(&data[pos..])?;
            if sent <= 0 {
                if !would_block() {
                    self.handle_disconnect();
                    break;
                }
            }
            pos += sent as usize;
        }
        Ok(())
    }
}
```

## 对齐原C版本设计要点：
- ✅ 创建时尝试连接，连接失败不阻塞，后续定时flush重试
- ✅ 连接成功后立即`shutdown(Read)`，只发不收，符合之前要求
- ✅ 两把锁分离：`write_mutex`保护写入，`send_mutex`保护发送/重连，减少竞争
- ✅ 剩余空间<=1/4缓冲区容量时主动触发发送
- ✅ **非阻塞重连完全对齐原C++设计：**
  - 已连接直接返回成功
  - 不存在tmp_socket才创建，检查最小间隔，更新时间戳
  - 创建socket设置非阻塞，connect后EINPROGRESS/WouldBlock保持tmp_socket
  - 下次重试继续检查状态，连接成功才转移到socket，清空缓冲区
  - 连接真正失败才关闭tmp_socket，下次重试重新创建
- ✅ 最小间隔5秒防止风暴
- ✅ 发送错误立即断开连接清空缓冲区
- ✅ 连接断开期间新日志直接丢弃，不缓存不累积
- ✅ 移除不必要的`waiting_msg`，直接处理输入slice符合Rust习惯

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
