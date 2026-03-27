# Task 09: Logger日志器实现

## 任务目标
实现Logger日志器核心，支持多级配置和继承，是日志记录的入口点。

## 约束与验收标准

### 必须完成：
1. ✅ 实现 `Logger` 结构体
2. ✅ 支持级别过滤
3. ✅ 支持多个Appender输出
4. ✅ 支持继承父Logger的Appender（additivity）
5. ✅ 支持按名称层级查找父Logger
6. ✅ 线程安全，可并发日志记录
7. ✅ 编译通过
8. ✅ 单元测试

### 测试用例与测试方法：
- [x] **级别过滤测试**
  - 测试方法：Logger设置级别为Error，分别调用debug, info, warn, error, fatal
  - 验证只有error和fatal到达Appender，其他级别被过滤
- [x] **多Appender分发测试**
  - 测试方法：Logger关联两个MockAppender，各计数
  - 写入一条日志，验证两个Appender都被调用一次
- [x] **父Logger继承测试**
  - 测试结构：根logger有一个Appender，子logger有自己的Appender，additivity=true
  - 写入一条日志，验证根和子的Appender都被调用一次
  - total 2次调用
- [x] **additivity=false不继承测试**
  - 同上，但子logger additivity=false
  - 验证只有子logger自己Appender调用，根不调用
  - total 1次调用
- [x] **层级查找父logger测试**
  - 测试名称层级 "com.example.module"
  - 父logger依次是 "com.example" → "com" → root
  - 验证层级查找正确找到每一级父logger
- [x] **多线程并发日志测试**
  - 测试方法：10个线程并发向同一个logger写1000条日志
  - 验证Appender总计数正好10000条，无丢失无重复
  - 验证线程安全不panic
- [x] **空Appender列表测试**
  - 测试：logger没有Appender，additivity=false
  - 写入日志直接返回，不panic

## Logger设计
- 每个Logger有唯一名称，支持层级结构（用`.`分隔）
- 每个Logger持有自己的Appender列表
- 根据additivity决定是否调用父Logger的Appender
- 日志记录流程：
  1. 检查级别，不满足直接返回
  2. 创建LogRecord
  3. 调用当前Logger所有Appender
  4. 如果additivity为true，递归调用父Logger所有Appender

## 模块结构
```
src/
├── logger.rs      # Logger实现
```

## 交付要求
- 代码符合Rust格式化规范
- 添加文档注释
- 编写单元测试
- `cargo test` 全部通过
