# Task 06: RollingFileAppender实现

## 任务目标
实现滚动文件Appender，支持按文件大小自动滚动，清理旧日志文件。
按原C版本设计：RollingFileAppender默认异步模式，自带环形缓冲区和Scheduler，注册到全局调度线程池。
**原C版本设计要点**：多个RollingFileAppender使用同一个文件路径时，通过RollingFilePool共享同一个文件，避免冲突。

## 约束与验收标准

### 必须完成：
1. ✅ 实现 `RollingFileAppender` 继承Appender trait
2. ✅ 实现 `RollingFilePool` 全局共享文件池，解决多个Appender共享同一个文件路径问题
3. ✅ 支持配置文件路径
4. ✅ 支持配置单个文件最大大小
5. ✅ 支持配置最大备份文件数量
6. ✅ 当当前文件超过大小限制时，自动滚动到新文件
7. ✅ 超过最大备份数量时，删除最旧的文件
8. ✅ 集成Layout进行格式化
9. ✅ 支持级别过滤
10. ✅ 自带环形缓冲区Scheduler，注册到全局调度
11. ✅ 支持追加写入，程序重启后保留旧日志
12. ✅ 线程安全，多线程并发写入（多个Appender共享同一路径也安全）
13. ✅ 编译通过
14. ✅ 单元测试

### 原C版本设计理解：

#### 1. RollingFilePool设计：
原C版本通过全局RollingFilePool管理打开的文件，**同一个文件路径只会被打开一次**，多个Appender指向同一路径时复用同一个RollingFile实例，避免多进程/多Appender对同一个文件竞争。

- 按文件路径作为key，缓存已经打开的RollingFile实例
- 使用Arc共享所有权，最后一个Appender释放后自动关闭文件
- 避免重复打开同一个文件导致inode混乱、滚动冲突

#### 2. 自带Scheduler和环形缓冲区（按原C正确设计）：
- RollingFile通常异步写入，减少用户线程阻塞在磁盘IO
- 每个RollingFileAppender拥有独立**字节环形缓冲区**
- 用户线程尝试写入格式化后的字节：
  - 缓冲区空间足够 → 写入后立刻返回
  - 空间不足 → 当前线程同步触发flush，腾出空间再写入
- 全局Scheduler定时异步flush，保证即使没写满，残留数据也定期写出
- 即使共享同一个RollingFile，每个Appender仍有独立缓冲区和调度

#### 3. 滚动规则：
- 当写入累计超过文件最大大小时，触发滚动
- 滚动时关闭当前文件，创建新文件继续写入
- 超过最大备份数量时删除最旧文件

#### 4. 线程安全：
- 使用 `ringbuf::HeapRb` 无锁并发环形缓冲区
- 写入端（用户线程append）和读取端（Scheduler flush）可以并发操作无需互相锁定
- 只对文件IO操作和滚动处理加锁
- 减少锁竞争，提升性能
- 共享RollingFile的多个Appender之间通过文件锁保证安全

### 测试用例与测试方法：
- [x] **单文件写入测试**
  - 测试方法：设置MaxFileSize足够大，写入多条日志，总大小不超过限制
  - 验证只有一个日志文件，所有日志内容都正确写入
  - 验证文件内容顺序正确，没有丢失
- [x] **触发滚动测试**
  - 测试方法：设置MaxFileSize很小，比如100字节，写入超过大小
  - 验证生成多个文件，所有日志不丢失
  - 验证超过MaxBackupIndex时删除最旧
- [x] **滚动备份计数测试**
  - 测试方法：MaxBackupIndex=3，连续滚动4次
  - 验证：最多保留3个备份，总文件数不超过限制，超出会删除最老的
- [x] **程序启动恢复测试**
  - 测试方法：手动创建已有日志文件，启动RollingFileAppender
  - 验证能正确识别现有备份数量，继续追加写入
  - 验证不会覆盖现有备份
- [x] **级别过滤测试**
  - 测试方法：阈值设置为Warn，写入Debug/Info/Warn/Error/Fatal
  - 验证只有Warn及以上写入文件，Debug/Info不写入
- [x] **程序重启追加测试**
  - 测试方法：第一次运行写入部分日志，达到50%大小，退出
  - 第二次重新打开RollingFileAppender，继续写入
  - 验证新日志追加在文件末尾，原有日志保留
  - 总大小累计计算，正确触发滚动
- [x] **多个Appender共享同一文件测试**
  - 测试方法：创建两个RollingFileAppender指向同一个文件路径
  - 验证两个Appender获取同一个RollingFile实例（Arc指针相等）
  - 两个Appender并发写入，总日志正确写入文件不混乱
  - 关闭一个Appender，另一个仍正常工作，文件不提前关闭
- [x] **异步缓冲测试**
  - 测试方法：异步模式写入1000条日志
  - 验证未flush前数据在缓冲区，调用Scheduler flush后全部写入磁盘
- [x] **缓冲区满测试**
  - 测试方法：缓冲区配置4KB，快速写入超过容量
  - 验证：用户线程触发同步flush，腾出空间后继续写入，不丢数据
- [x] **定时flush残留数据测试**
  - 测试方法：写入少量数据，远小于缓冲区容量
  - 验证：定时flush会将数据写出，不会一直留在缓冲区中

## 滚动规则
- 按文件大小触发滚动
- 滚动后创建新文件，旧文件保留并按序号管理
- 当备份数量超过 `max_backup_index` 时，删除索引最大的旧文件

## 功能要求
- **RollingFilePool**：全局单例，按路径共享RollingFile
  - `get_or_create(path, ...) -> Arc<RollingFile>`
  - 同一个路径返回同一个实例，自动引用计数
  - 最后一个引用释放自动关闭文件
- 程序启动时：扫描目录查找已有日志文件，打开最新文件追加写入
  - 如果存在当前文件，以追加模式打开继续写入
  - 如果不存在当前文件但有备份，将最新备份改名为当前文件打开追加
  - 如果都不存在创建新文件
- 在打开文件时检查现有文件大小，如果已经超过限制，直接滚动
- 每次写入后检查大小，超过限制则触发滚动
- 正确处理文件IO错误

### 追加模式要求
- 程序重启不覆盖旧日志，继续在最后文件末尾追加
- 保持现有滚动序列，不重置序号

## 结构拆分

按照职责拆分三个独立类：

### 1. `RollingFile` - 核心滚动文件处理
```rust
/// Represents an open rolling file with rotation logic
pub struct RollingFile {
    base_path: PathBuf,
    current_file: File,
    current_size: u64,
    max_file_size: u64,
    max_backup_index: u32,
    mutex: Mutex<()>,
    ...
}

impl RollingFile {
    /// Open or recover rolling file from disk
    pub fn open(
        path: &Path,
        max_file_size: u64,
        max_backup_index: u32,
    ) -> Result<Self>;
    
    /// Write buffered data to file
    pub fn write(&mut self, data: &[u8]) -> Result<()>;
    
    /// Check if current file exceeds max size and needs rotation
    pub fn needs_rotation(&self) -> bool;
    
    /// Perform rotation: rename current, create new file, delete old backups
    pub fn rotate(&mut self) -> Result<()>;
    
    /// Flush buffers to disk
    pub fn flush(&mut self) -> Result<()>;
    
    /// Close file handle
    pub fn close(&mut self) -> Result<()>;
}
```

### 2. `RollingFilePool` - 全局共享文件池
```rust
/// Global pool of open rolling files, sharing by path
pub struct RollingFilePool {
    files: Mutex<HashMap<PathBuf, Weak<RollingFile>>>,
}

impl RollingFilePool {
    /// Get global singleton instance
    pub fn instance() -> &'static Self;
    
    /// Get or create a rolling file for given path max_file_size max_backup_index 要选最大的
    pub fn get_or_create(
        &self,
        path: &Path,
        max_file_size: u64,
        max_backup_index: u32,
    ) -> Result<Arc<RollingFile>>;
}
```

### 3. `RollingFileAppender` - Appender实现
```rust
pub struct RollingFileAppender {
    file: Arc<RollingFile>,
    layout: Box<dyn Layout>,
    threshold: LogLevel,
    ...
}

impl Appender for RollingFileAppender {
    fn append(&self, record: &LogRecord) -> Result<()>;
    ...
}
```

### 4. `RollingFileScheduler` - 异步刷新调度
```rust
pub struct RollingFileScheduler {
    file: Arc<RollingFile>,
    buffer: ringbuf::HeapRb<u8>,
    write_mutex: parking_lot::Mutex<()>,
    ...
}

impl Scheduler for RollingFileScheduler {
    fn flush(&self) -> Result<()> {
        // 从缓冲区读取数据，写入RollingFile
        // 检查大小，触发滚动
    }
}
```

## 模块结构
```
src/appender/
├── rolling_file.rs  # RollingFile + RollingFilePool + RollingFileAppender + RollingFileScheduler
```

## 交付要求
- 代码符合Rust格式化规范
- 添加文档注释
- 编写单元测试，覆盖共享文件场景
- `cargo test` 全部通过
