//! 路径解析。
//!
//! 工具是绿色便携的：**exe 所在目录即安装根目录**，`store` 与 `link` 默认在其中，
//! 但二者均可经 `jvms.json` 自定义（见 `config` 模块）。整个目录拷到哪里都能用，
//! 接管时注册进 PATH 的也是这个实际位置。
//!
//! `link` 等同于 `JAVA_HOME` 且被写死进系统 PATH，必须是一个不随 exe 位置变化的
//! 固定路径——因此默认是 `C:\jdk`，但用户可在配置里改到任意本地盘的固定目录。

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// link 的默认值：恒等于 JAVA_HOME，切换即重建此 Junction。
pub const CURRENT_LINK: &str = r"C:\jdk";

/// store 子目录的默认名（位于安装根目录下）。
pub const DEFAULT_STORE_NAME: &str = "store";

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

/// store 的默认位置：安装根目录下的 `DEFAULT_STORE_NAME`。
pub fn default_store() -> PathBuf {
    home().join(DEFAULT_STORE_NAME)
}

/// 当前生效的 store 目录（来自配置，回退默认）。
pub fn store() -> PathBuf {
    crate::config::store()
}

pub fn store_str() -> String {
    crate::config::store_str()
}

/// 当前生效的 link 目录（来自配置，回退 `CURRENT_LINK`）。
pub fn current_link() -> PathBuf {
    crate::config::link()
}

pub fn current_link_str() -> String {
    crate::config::link_str()
}

/// link 下的 bin 目录，即注册进 PATH 的条目（由 link 派生，不再写死）。
pub fn current_bin() -> String {
    format!("{}\\bin", current_link().to_string_lossy())
}

pub fn current_bin_str() -> String {
    current_bin()
}

/// 提权子进程与父进程之间传递输出的日志文件。
///
/// 不能放在 `temp_dir()`：被 UAC 提权后的子进程会重定向到系统临时目录，
/// 其 `TEMP` 与父进程（标准用户）不同，父进程读不到子进程写下的日志，
/// 表现为「提权进程未产生输出」。
///
/// 这里放在用户级的 `LocalAppData` 下：`LOCALAPPDATA` 按账户解析、UAC 提权
/// 不会重定向它，所以父子两边算出的路径完全一致；同时它是当前用户可写目录，
/// 父进程结束后能自行清理，不会在安装目录（如 `Program Files`）留下残留文件。
pub fn elevation_log() -> PathBuf {
    let local = std::env::var_os("LOCALAPPDATA").unwrap_or_default();
    if local.is_empty() {
        home().join("jvms-elevated.log")
    } else {
        PathBuf::from(local).join("jvms-elevated.log")
    }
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
