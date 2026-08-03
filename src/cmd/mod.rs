pub mod add;
pub mod config;
pub mod doctor;
pub mod init;
pub mod list;
pub mod remove;
pub mod switch;
pub mod uninstall;

use crate::backup;
use crate::env::{self, Scope};
use crate::paths;

/// 重建 PATH：剔除所有 java 工具链条目（含旧版 jvms 与本工具自身的旧条目），
/// 再把 `prepend` 里的条目插到最前面。
///
/// 插到最前是刻意的：只要 `C:\jdk\bin` 排在所有其他 java 条目之前，
/// 就不可能出现「JAVA_HOME 已切换但 java -version 还是旧版」的遮蔽失败。
pub fn rebuild_path(raw: &str, prepend: &[&str]) -> (String, Vec<String>) {
    let mut removed = Vec::new();
    let mut kept = Vec::new();
    for e in env::split_path(raw) {
        if env::is_ours(&e) || env::is_java_entry(&e) {
            removed.push(e);
        } else {
            kept.push(e);
        }
    }
    let mut out: Vec<String> = prepend.iter().map(|s| s.to_string()).collect();
    out.extend(kept);
    (out.join(";"), removed)
}

/// 本工具在系统 PATH 中占据的两条：link 的 bin 目录，以及 jvms 自身所在目录。
/// 前者由配置决定（默认 C:\jdk\bin），后者随 exe 实际位置而定——工具是绿色便携的。
pub fn prepend() -> [String; 2] {
    [paths::current_bin(), paths::home_str()]
}

#[derive(Default)]
pub struct EnvChanges {
    pub sys_removed: Vec<String>,
    pub usr_removed: Vec<String>,
    pub old_java_home: Option<String>,
    pub cleared_user_java_home: bool,
}

/// 把环境变量写成接管后的目标状态。幂等——重复执行结果相同。
///
/// `init` 与 `doctor --fix` 共用它，保证两者产生的环境完全一致，
/// 不会出现「修复后的状态和初始化的状态略有出入」这种诡异问题。
pub fn apply_env_layout() -> Result<EnvChanges, String> {
    let mut changes = EnvChanges::default();

    let (sys_raw, sys_type) =
        env::get(Scope::System, "Path").ok_or_else(|| "读不到系统 PATH".to_string())?;
    let head = prepend();
    let head_refs: Vec<&str> = head.iter().map(String::as_str).collect();
    let (new_sys, removed) = rebuild_path(&sys_raw, &head_refs);
    changes.sys_removed = removed;
    if new_sys != sys_raw {
        env::set(Scope::System, "Path", &new_sys, sys_type)
            .map_err(|e| format!("写入系统 PATH 失败：{e}"))?;
    }

    changes.old_java_home = env::get_value(Scope::System, "JAVA_HOME");
    if changes.old_java_home.as_deref() != Some(paths::current_link_str().as_str()) {
        env::set(
            Scope::System,
            "JAVA_HOME",
            &paths::current_link_str(),
            backup::reg_type(false),
        )
        .map_err(|e| format!("写入系统 JAVA_HOME 失败：{e}"))?;
    }

    // 用户级 JAVA_HOME 会遮蔽系统级，留着它等于埋雷
    if env::get_value(Scope::User, "JAVA_HOME").is_some() {
        env::delete(Scope::User, "JAVA_HOME")
            .map_err(|e| format!("清除用户级 JAVA_HOME 失败：{e}"))?;
        changes.cleared_user_java_home = true;
    }

    // 用户 PATH 只清理，不插入——系统 PATH 里已经有了，重复只会让 PATH 更长
    if let Some((usr_raw, usr_type)) = env::get(Scope::User, "Path") {
        let (new_usr, usr_removed) = rebuild_path(&usr_raw, &[]);
        changes.usr_removed = usr_removed;
        if new_usr != usr_raw {
            env::set(Scope::User, "Path", &new_usr, usr_type)
                .map_err(|e| format!("写入用户 PATH 失败：{e}"))?;
        }
    }

    env::broadcast_change();
    Ok(changes)
}
