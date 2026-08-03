//! 路径解析。
//!
//! 工具是绿色便携的：**exe 所在目录即安装根目录**，`store` 是它的子目录。
//! 整个目录拷到哪里都能用，接管时注册进 PATH 的也是这个实际位置。
//!
//! 唯一的例外是 `CURRENT_LINK`：它等同于 `JAVA_HOME` 且被写死进系统 PATH，
//! 必须是一个不随 exe 位置变化的固定路径。

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// 当前链接：恒等于 JAVA_HOME，切换即重建此 Junction
pub const CURRENT_LINK: &str = r"C:\jdk";

/// 写入系统 PATH 的字面量条目
pub const CURRENT_BIN: &str = r"C:\jdk\bin";

static HOME: OnceLock<PathBuf> = OnceLock::new();

/// 安装根目录 = 可执行文件所在目录。
///
/// 定位失败时退回当前工作目录——极罕见，但不能让整个程序崩掉。
pub fn home() -> &'static Path {
    HOME.get_or_init(|| {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."))
    })
}

pub fn home_str() -> String {
    home().to_string_lossy().into_owned()
}

pub fn store() -> PathBuf {
    home().join("store")
}

pub fn store_str() -> String {
    store().to_string_lossy().into_owned()
}

pub fn current_link() -> PathBuf {
    PathBuf::from(CURRENT_LINK)
}

/// 提权子进程与父进程之间传递输出的日志文件
pub fn elevation_log() -> PathBuf {
    std::env::temp_dir().join("jvms-elevated.log")
}

/// 安装位置是否可写。放在 `Program Files` 之类的目录下会导致
/// 新增 JDK 时又需要管理员，与本工具的设计目标冲突。
pub fn home_is_writable() -> bool {
    let probe = home().join(".jvms-write-probe");
    match std::fs::write(&probe, b"") {
        Ok(()) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}
