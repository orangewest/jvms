//! 接管前的环境快照，供 `uninstall` 还原。
//!
//! 初始化会改写系统 `JAVA_HOME` 与 `PATH`，这些是全局状态，
//! 必须留下可还原的原始值。

use std::io;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use winreg::enums::RegType;

use crate::env::{self, Scope};
use crate::paths;

#[derive(Serialize, Deserialize)]
pub struct EnvBackup {
    /// Unix 时间戳，同时用作文件名
    pub taken_at: u64,
    pub system_java_home: Option<String>,
    pub system_path: Option<String>,
    /// 保存值类型，还原时不能把 REG_EXPAND_SZ 写成 REG_SZ
    pub system_path_expand: bool,
    pub user_java_home: Option<String>,
    pub user_path: Option<String>,
    pub user_path_expand: bool,
}

fn is_expand(t: RegType) -> bool {
    matches!(t, RegType::REG_EXPAND_SZ)
}

pub fn reg_type(expand: bool) -> RegType {
    if expand {
        RegType::REG_EXPAND_SZ
    } else {
        RegType::REG_SZ
    }
}

pub fn capture() -> EnvBackup {
    let sys_path = env::get(Scope::System, "Path");
    let usr_path = env::get(Scope::User, "Path");
    EnvBackup {
        taken_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
        system_java_home: env::get_value(Scope::System, "JAVA_HOME"),
        system_path: sys_path.as_ref().map(|(v, _)| v.clone()),
        system_path_expand: sys_path.map(|(_, t)| is_expand(t)).unwrap_or(false),
        user_java_home: env::get_value(Scope::User, "JAVA_HOME"),
        user_path: usr_path.as_ref().map(|(v, _)| v.clone()),
        user_path_expand: usr_path.map(|(_, t)| is_expand(t)).unwrap_or(true),
    }
}

pub fn save(b: &EnvBackup) -> io::Result<PathBuf> {
    std::fs::create_dir_all(paths::home())?;
    let file = paths::home().join(format!("backup-env-{}.json", b.taken_at));
    let json = serde_json::to_string_pretty(b).map_err(io::Error::other)?;
    std::fs::write(&file, json)?;
    Ok(file)
}

/// 快照是否拍摄于「已被接管之后」。
///
/// 重复执行 init 时，此刻的环境已经是我们改过的样子，把它存下来会顶替掉
/// 真正的原始快照，导致 uninstall 只能还原到「接管后」的状态——
/// 原始的 JAVA_HOME 就永久丢失了。
pub fn is_already_adopted(b: &EnvBackup) -> bool {
    b.system_java_home.as_deref() == Some(paths::current_link_str().as_str())
}

/// 取最近一次快照。多次 init 会留下多份，还原时用最新的。
pub fn load_latest() -> Option<(PathBuf, EnvBackup)> {
    let mut best: Option<(u64, PathBuf)> = None;
    for e in std::fs::read_dir(paths::home()).ok()?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(stamp) = name
            .strip_prefix("backup-env-")
            .and_then(|s| s.strip_suffix(".json"))
            .and_then(|s| s.parse::<u64>().ok())
        else {
            continue;
        };
        if best.as_ref().is_none_or(|(b, _)| stamp > *b) {
            best = Some((stamp, e.path()));
        }
    }
    let (_, path) = best?;
    let text = std::fs::read_to_string(&path).ok()?;
    let parsed = serde_json::from_str(&text).ok()?;
    Some((path, parsed))
}
