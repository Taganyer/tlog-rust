# Task 12: TCP日志服务器

## 任务目标
基于tokio实现必选TCP日志服务器，接收来自TcpAppender的二进制LogRecord，反序列化后整条交给本地配置的Appender处理。
必须使用tokio，这是项目必选功能，和TcpAppender匹配。

## 约束与验收标准

### 必须完成：
1. ✅ **基于tokio实现异步TCP服务器**（必选依赖，项目必须带tokio）
2. ✅ 支持配置多个命名TcpServer（同原C，可以配置多个服务器绑定不同端口）
3. ✅ 每个server指定一个已存在的Appender转发日志
4. ✅ 支持绑定指定地址端口
5. ✅ 支持多个客户端并发连接
6. ✅ 接收TcpAppender发送的**二进制序列化LogRecord**
7. ✅ 反序列化得到完整LogRecord
8. ✅ 将整条LogRecord交给配置好的Appender处理
9. ✅ **只支持配置已存在的Appender转发，不单独支持滚动文件配置**
10. ✅ 客户端连接接受后，立即shutdown write，TCP服务器只接收不发送，节省资源避免阻塞
11. ✅ 必须支持Graceful shutdown优雅关闭
12. ✅ 关闭前flush所有Appender
13. ✅ 线程安全
14. ✅ 编译通过
15. ✅ 集成测试

### 设计说明：
- TCP Server接收的就是完整序列化LogRecord二进制，不需要按行分割
- 反序列化后直接调用 `appender.append(record)`，整条传递给Appender
- 由已配置的Appender处理输出（RollingFile/Console/Callback等都可以）
- TCPServer本身不做写文件，不单独配置滚动，只做接收+反序列化+转发
- 这保证了客户端和服务端一致，完整传递所有日志元数据

### 测试用例与测试方法：
- [x] **服务器启动绑定测试**
  - 测试方法：绑定本地随机端口，验证成功启动
- [x] **单客户端连接发送测试**
  - 客户端TcpAppender发送3条日志，服务端验证都正确接收、反序列化，转发给Appender
  - 验证Appender收到的日志内容、级别和发送一致
- [x] **多客户端并发连接测试**
  - 3个客户端各发送100条日志，服务端总共接收300条不丢
  - 验证总条数正确，内容完整
- [x] **客户端断开重连测试**
  - 客户端连接，断开，再连接发送
  - 服务端正常处理两次发送，不panic
- [x] **优雅关闭测试**
  - 发送一批日志，然后触发关闭
  - 验证关闭前调用flush_all，所有日志都处理完
- [x] **客户端异常断开测试**
  - 客户端连接，发送2条完整日志，然后直接断开连接不发送第三条的后半部分
  - 验证已经完整接收的2条日志正常写入Appender
  - 不完整的第三条直接丢弃，不写入
  - 服务端不panic，其他客户端不受影响

## 功能要求
- **始终在端口监听**，接受新连接不停止
- 绑定端口时必须设置 `SO_REUSEADDR` 地址重用，快速重启不需要等待TIME_WAIT
- 接受多个客户端连接，每个连接单独处理
- **客户端连接接受后，立即shutdown write**，TCP服务器只接收不发送，节省资源避免阻塞
- 读取完整二进制LogRecord，反序列化
- 将整条LogRecord转发给配置的Appender
- **客户端异常断开处理：**
  - 已经完整接收的LogRecord必须正常写入Appender
  - 只接收了一部分不完整的LogRecord直接丢弃，不尝试写入
  - 断开后正常清理连接资源，不影响其他客户端和主监听循环
- TCPServer本身不管理输出，只负责接收和转发
- 优雅关闭：关闭时调用LogManager::flush_all()然后退出

## 配置格式（完全对齐原C版本）
properties格式示例：
```properties
# 格式：tlog.server.{server_name}=tlog::TcpServer {appender_name}
# appender_name: 指定接收到的日志输出到哪个已配置的Appender
tlog.server.server1=tlog::TcpServer appender1
# 绑定的本地地址和端口
tlog.server.server1.local=0.0.0.0:9999
# 接收缓冲区大小
tlog.server.server1.FixedBufferSize=1M
```

yaml格式示例：
```yaml
server:
  server1:
    appender: appender1
    local: 0.0.0.0:9999
    fixed_buffer_size: 1M
```

完整示例对齐原C：
```properties
tlog.server.server1=tlog::TcpServer appender1
tlog.server.server1.local=127.0.0.1:8099
tlog.server.server1.FixedBufferSize=1M
tlog.appender.appender1=tlog::RollingFileAppender
tlog.appender.appender1.MaxFileSize=3MB
tlog.appender.appender1.MaxBackupIndex=2
tlog.appender.appender1.File=tlog_server.log
tlog.appender.appender1.Threshold=ERROR
tlog.appender.appender1.layout=tlog::PatternLayout
tlog.appender.appender1.layout.ConversionPattern=%d{%Y-%m-%d %H:%M:%S.%Q} [%T] %-5p %.16c - %m%n
tlog.appender.appender1.FixedBufferSize=1K
```

## 模块结构
```
src/
├── tcp_server.rs      # TCP服务器实现
```

## 依赖
- 必须依赖tokio，项目必须带tokio
- 使用tokio的TcpListener异步监听

## 交付要求
- 代码符合Rust格式化规范
- 添加文档注释
- 提供简单启动二进制示例
- `cargo test` 通过（tokio默认包含）
