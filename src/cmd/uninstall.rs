//! 卸载：从备份还原环境变量、移除当前链接。
//!
//! **不删 store**——里面是用户的 JDK，动辄几个 G，不能替用户做主。

use crate::backup;
use crate::console::{self, BOLD, DIM, RESET};
use crate::elevate;
use crate::env::{self, Scope};
use crate::junction::{self, LinkKind};
use crate::paths;
use crate::say;
use crate::util;

pub fn run(yes: bool, raw_args: &[String]) -> i32 {
    let Some((file, snap)) = backup::load_latest() else {
        console::fail(&format!("在 {} 下找不到环境备份，无法还原。", paths::home_str()));
        console::hint("若你从未执行过 jvms init，本就无需卸载。");
        return 1;
    };

    console::emit(&format!("{BOLD}卸载{RESET}"));
    say!("  {DIM}还原自 {}{RESET}", file.display());
    say!(
        "  {DIM}系统 JAVA_HOME → {}{RESET}",
        snap.system_java_home.as_deref().unwrap_or("(删除)")
    );
    say!("  {DIM}保留仓库 {}（其中的 JDK 不会被删除）{RESET}", paths::store_str());
    console::emit("");

    // 确认必须在提权之前完成：提权后的进程控制台是隐藏的，读不到 stdin。
    // 确认通过后给子进程补上 -y，避免它再问一次。
    if !elevate::is_elevated() {
        if !yes && !util::confirm("确认还原环境变量并移除当前链接？") {
            console::info("已取消。");
            return 0;
        }
        let mut args = raw_args.to_vec();
        if !yes {
            args.push("-y".to_string());
        }
        if let Some(code) = elevate::ensure(&args) {
            return code;
        }
    }

    // 还原系统 PATH
    if let Some(p) = &snap.system_path {
        match env::set(
            Scope::System,
            "Path",
            p,
            backup::reg_type(snap.system_path_expand),
        ) {
            Ok(()) => console::ok("系统 PATH 已还原"),
            Err(e) => console::fail(&format!("还原系统 PATH 失败：{e}")),
        }
    }

    // 还原系统 JAVA_HOME：原本没有就删掉，别留个我们造的值
    match &snap.system_java_home {
        Some(v) => match env::set(Scope::System, "JAVA_HOME", v, backup::reg_type(false)) {
            Ok(()) => console::ok(&format!("系统 JAVA_HOME 已还原为 {v}")),
            Err(e) => console::fail(&format!("还原系统 JAVA_HOME 失败：{e}")),
        },
        None => match env::delete(Scope::System, "JAVA_HOME") {
            Ok(()) => console::ok("系统 JAVA_HOME 已删除（接管前本就不存在）"),
            Err(_) => console::info("系统 JAVA_HOME 已不存在"),
        },
    }

    // 还原用户级
    if let Some(v) = &snap.user_java_home {
        match env::set(Scope::User, "JAVA_HOME", v, backup::reg_type(false)) {
            Ok(()) => console::ok(&format!("用户级 JAVA_HOME 已还原为 {v}")),
            Err(e) => console::fail(&format!("还原用户级 JAVA_HOME 失败：{e}")),
        }
    }
    if let Some(p) = &snap.user_path {
        match env::set(Scope::User, "Path", p, backup::reg_type(snap.user_path_expand)) {
            Ok(()) => console::ok("用户 PATH 已还原"),
            Err(e) => console::fail(&format!("还原用户 PATH 失败：{e}")),
        }
    }

    // 移除当前链接。同样只删 Junction，真实目录绝不碰。
    match junction::inspect(&paths::current_link()) {
        LinkKind::Junction(_) => match junction::remove(&paths::current_link()) {
            Ok(()) => console::ok(&format!("已移除 {}", paths::current_link_str())),
            Err(e) => console::fail(&format!("移除 {} 失败：{e}", paths::current_link_str())),
        },
        LinkKind::Missing => console::info(&format!("{} 本就不存在", paths::current_link_str())),
        _ => console::warn(&format!(
            "{} 不是 Junction，未做处理，请自行确认。",
            paths::current_link_str()
        )),
    }

    env::broadcast_change();
    console::emit("");
    console::ok("卸载完成");
    console::info(&format!(
        "仓库 {} 及其中的 JDK 已保留，如不再需要请自行删除。",
        paths::store_str()
    ));
    console::info("请重开终端使变更生效。");
    0
}
