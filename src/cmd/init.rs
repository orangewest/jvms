//! 接管：一次性把环境配置到位。见 ADR-0002。
//!
//! 这是唯一会主动改写环境变量的命令。此后 `JAVA_HOME` 与 `PATH` 永久固定，
//! 切换版本只重建 Junction，因此再也不需要管理员权限。
//!
//! 注册进 PATH 的是 **exe 当前所在目录**，`store` 也在该目录下——
//! 工具是绿色便携的，装在哪就在哪工作。

use crate::backup;
use crate::console::{self, BOLD, CYAN, DIM, RESET};
use crate::junction::{self, LinkKind};
use crate::paths;
use crate::say;
use crate::store;

pub fn run() -> i32 {
    console::emit(&format!("{BOLD}接管环境{RESET}"));
    console::emit("");

    let home = paths::home_str();
    console::info(&format!("安装位置：{CYAN}{home}{RESET}"));

    if let Some(reason) = unsuitable_location(&home) {
        console::fail(&format!("此位置不适合作为安装目录：{reason}"));
        console::hint("请把 jvms.exe 移动到合适的目录后重新执行 init。");
        return 1;
    }

    if let Err(e) = std::fs::create_dir_all(paths::store()) {
        console::fail(&format!("无法创建 {}：{e}", paths::store_str()));
        return 1;
    }
    console::ok(&format!("仓库目录就绪：{}", paths::store_str()));

    // 快照必须在任何改动之前，否则备份下来的就不是原始值了
    let snapshot = backup::capture();
    if backup::is_already_adopted(&snapshot) {
        // 重复执行 init：此刻的环境已是接管后的样子，有备份就沿用，避免顶替掉
        // 真正的原始快照。若没有任何备份（例如安装目录被整体挪走后重跑），
        // 按用户要求不再卡住——直接按当前目录重新接管，只是不再保证可回滚。
        match backup::load_latest() {
            Some((p, _)) => console::info(&format!("环境已被接管，沿用既有备份：{}", p.display())),
            None => console::info("环境已被接管且未找到原始备份，按当前目录重新接管（不写回滚备份）。"),
        }
    } else {
        match backup::save(&snapshot) {
            Ok(p) => console::ok(&format!("环境备份已保存：{}", p.display())),
            Err(e) => {
                // 没有备份就无法安全卸载，不允许带着风险继续
                console::fail(&format!("环境备份失败，已中止（未做任何更改）：{e}"));
                return 1;
            }
        }
    }

    let changes = match super::apply_env_layout() {
        Ok(c) => c,
        Err(e) => {
            console::fail(&e);
            return 1;
        }
    };

    console::ok("系统 PATH 已更新");
    for r in &changes.sys_removed {
        console::hint(&format!("移除 {r}"));
    }
    console::hint(&format!("置顶 {}", paths::CURRENT_BIN));
    console::hint(&format!("置顶 {home}"));

    let old = changes.old_java_home.as_deref().unwrap_or("(未设置)");
    console::ok(&format!(
        "系统 JAVA_HOME：{DIM}{old}{RESET} → {CYAN}{}{RESET}",
        paths::CURRENT_LINK
    ));

    if changes.cleared_user_java_home {
        console::ok("已清除用户级 JAVA_HOME（它会遮蔽系统级）");
    }
    if !changes.usr_removed.is_empty() {
        console::ok("用户 PATH 已清理");
        for r in &changes.usr_removed {
            console::hint(&format!("移除 {r}"));
        }
    }
    console::ok("已广播环境变更通知");

    // init 刻意不建 Junction——此刻 store 可能还是空的，
    // 无从决定该指向哪个版本。链接由第一次 use 创建。
    console::emit("");
    match junction::inspect(&paths::current_link()) {
        LinkKind::Junction(t) => {
            console::info(&format!("当前链接已存在，指向 {}", t.display()));
        }
        LinkKind::RealDir | LinkKind::Other => {
            console::warn(&format!(
                "{} 已存在且不是 Junction，切换前需要你手动确认并移走它。",
                paths::CURRENT_LINK
            ));
        }
        LinkKind::Missing => {
            console::warn("尚未建立当前链接，此刻 java 命令不可用——执行一次切换即可生效。");
            let dists = store::list();
            match dists.iter().find(|d| d.is_valid()) {
                Some(d) => say!("  {DIM}例如：jvms use {}{RESET}", d.alias),
                None => say!(
                    "  {DIM}把解压好的 JDK 放进 {}，然后执行 jvms use <别名>{RESET}",
                    paths::store_str()
                ),
            }
        }
    }

    console::emit("");
    console::info("移动本程序后需重新执行 init，否则 PATH 中的路径会失效。");
    console::info("已打开的终端不会感知本次变更，请重开终端。");
    0
}

/// 拦住那些注册进 PATH 会出事的位置。
///
/// 安装目录会被写死进系统 PATH 并承载整个 store，选错了代价很高：
/// 构建产物目录会被清理工具抹掉，只读目录会让后续新增 JDK 又要提权。
fn unsuitable_location(home: &str) -> Option<String> {
    let n = crate::env::normalize(home);
    let segments: Vec<&str> = n.split('\\').collect();

    // cargo clean / 重新构建都会抹掉这里
    if segments
        .windows(2)
        .any(|w| w[0] == "target" && matches!(w[1], "debug" | "release"))
    {
        return Some("这是构建产物目录，重新构建或清理时会被删除".into());
    }
    if segments.iter().any(|s| *s == "temp" || *s == "tmp") {
        return Some("这是临时目录，内容可能被系统清理".into());
    }
    if !paths::home_is_writable() {
        // 见 ADR-0001：目录不可写会导致新增 JDK 时又需要管理员
        return Some("目录不可写，后续新增 JDK 时会需要管理员权限".into());
    }
    None
}
