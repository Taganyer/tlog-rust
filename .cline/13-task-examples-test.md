# Task 13: 集成测试与示例

## 任务目标
编写完整使用示例和集成测试，确保整个库功能正常工作。

## 约束与验收标准

### 必须完成：
1. ✅ 基础使用示例 `examples/basic.rs`
2. ✅ 配置文件使用示例 `examples/config.rs`
3. ✅ 滚动文件示例 `examples/rolling_file.rs`
4. ✅ TCP发送示例 `examples/tcp_client.rs`（需要tcp-server feature）
5. ✅ Callback示例 `examples/callback.rs`
6. ✅ 多线程并发示例 `examples/multi_thread.rs`
7. ✅ 集成测试覆盖完整流程
8. ✅ 所有示例可正确运行
9. ✅ 所有测试通过

### 示例说明
- **basic.rs**: 直接API调用，不使用配置文件，手动创建组件
- **config.rs**: 从properties/yaml配置文件初始化，展示完整配置用法
- **rolling_file.rs**: 展示RollingFileAppender使用
- **callback.rs**: 展示CallbackAppender自定义处理
- **multi_thread.rs**: 展示多线程并发日志记录，验证线程安全

## 测试用例与测试方法：
- [x] **basic示例运行测试**
  - 命令：`cargo run --example basic`
  - 验证：正常退出，控制台输出不同级别日志，格式正确
- [x] **config示例运行测试**
  - 命令：`cargo run --example config -- examples/config.properties`
  - 验证：正常加载配置，日志输出符合配置级别
- [x] **滚动文件示例测试**
  - 命令：`cargo run --example rolling_file`
  - 验证：生成多个日志文件，触发滚动，内容完整
- [x] **callback示例测试**
  - 命令：`cargo run --example callback`
  - 验证：回调被正确调用，用户数据正确处理
- [x] **多线程并发示例测试**
  - 命令：`cargo run --example multi_thread`
  - 验证：8线程各写1000条，总条数8000，不panic，无数据丢失
- [x] **TCP client/server集成测试**
  - 需要tcp-server feature，启动服务器，客户端发送，验证服务器正确接收
- [x] **全量单元测试**
  - `cargo test --all-targets` 全部通过
  - `cargo test --no-fail-fast` 无失败测试用例

## 验收标准
- `cargo run --example basic` 正常运行输出日志
- `cargo run --example config` 正常加载配置输出日志
- `cargo run --example rolling_file` 生成日志文件并滚动
- `cargo test` 所有测试通过
- `cargo test --features tcp-server` 所有测试通过

## 交付要求
- 示例代码注释清晰
- 所有示例可运行
- 集成测试覆盖主要功能
- 无内存泄漏
