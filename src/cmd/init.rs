//! 接管：一次性把环境配置到位。见 ADR-0002。
//!
//! 这是唯一会主动改写环境变量的命令。此后 `JAVA_HOME` 与 `PATH` 永久固定，
//! 切换版本只重建 Junction，因此再也不需要管理员权限。
//!
//! `store` 与 `link` 目录可经 `jvms.json` 自定义：`init` 交互式询问二者，
//! 并把结果写进配置。`link` 被烤进系统环境，故更换 `link` 必须重跑 `init`。

use std::io::Write;
use std::path::Path;

use crate::backup;
use crate::config;
use crate::console::{self, BOLD, CYAN, DIM, RESET};
use crate::elevate;
use crate::env::{self, Scope};
use crate::junction::{self, LinkKind};
use crate::paths;
use crate::say;
use crate::store;

/// `store_in` / `link_in` 为内部隐藏参数：仅在提权子进程中使用，避免隐藏控制台无
/// 法读取 stdin 时还要交互。普通用户直接 `jvms init` 即可，会先在原进程里交互询问。
pub fn run(store_in: Option<String>, link_in: Option<String>) -> i32 {
    console::emit(&format!("{BOLD}接管环境{RESET}"));
    console::emit("");

    let home = paths::home_str();
    console::info(&format!("安装位置：{CYAN}{home}{RESET}"));

    if let Some(reason) = unsuitable_location(&home) {
        console::fail(&format!("此位置不适合作为安装目录：{reason}"));
        console::hint("请把 jvms.exe 移动到合适的目录后重新执行 init。");
        return 1;
    }

    // 1. 决定 store / link：优先用内部 flag（提权子进程），否则交互式询问
    let store = match store_in {
        Some(s) => s,
        None => prompt("仓库目录", &paths::default_store().to_string_lossy()),
    };
    let link = match link_in {
        Some(l) => l,
        None => prompt("当前链接/JAVA_HOME", paths::CURRENT_LINK),
    };

    // 2. 校验（不合法就完全不碰环境）
    if let Err(e) = config::validate_store(&store, &link) {
        console::fail(&format!("store 不合法：{e}"));
        return 1;
    }
    if let Err(e) = config::validate_link(&link, &store) {
        console::fail(&format!("link 不合法：{e}"));
        return 1;
    }

    // 3. 未提权则把选择交给提权子进程——隐藏控制台没有 stdin，必须在父进程问完
    if !elevate::is_elevated() {
        let args = [
            "init".to_string(),
            "--__store".to_string(),
            store.clone(),
            "--__link".to_string(),
            link.clone(),
        ];
        if let Some(code) = elevate::ensure(&args) {
            return code;
        }
        return 0;
    }

    // 4. 提权后：写入配置
    if let Err(e) = config::apply_init(&store, &link) {
        console::fail(&e);
        return 1;
    }

    if let Err(e) = std::fs::create_dir_all(paths::store()) {
        console::fail(&format!("无法创建 {}：{e}", paths::store_str()));
        return 1;
    }
    console::ok(&format!("仓库目录就绪：{}", paths::store_str()));

    // 换 link：清理旧 link 处可能遗留的 Junction（新 link 留到首次 use 建立）
    cleanup_old_link();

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
    console::hint(&format!("置顶 {}", paths::current_bin()));
    console::hint(&format!("置顶 {home}"));

    let old = changes.old_java_home.as_deref().unwrap_or("(未设置)");
    console::ok(&format!(
        "系统 JAVA_HOME：{DIM}{old}{RESET} → {CYAN}{}{RESET}",
        paths::current_link_str()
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
                paths::current_link_str()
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

/// 若系统 `JAVA_HOME` 当前指向一个与配置 link 不同的旧链接，且那里是 Junction，
/// 则移除它——避免更换 link 后旧 junction 与旧 PATH 条目残留。
fn cleanup_old_link() {
    let new_link = paths::current_link();
    let Some(prev) = env::get_value(Scope::System, "JAVA_HOME") else {
        return;
    };
    if env::normalize(&prev) == env::normalize(&new_link.to_string_lossy()) {
        return;
    }
    let prev_path = Path::new(&prev);
    if let LinkKind::Junction(_) = junction::inspect(prev_path) {
        if junction::remove(prev_path).is_ok() {
            console::info(&format!("已清理旧链接 {}", prev));
        }
    }
}

/// 交互式询问；用户直接回车则用默认。
fn prompt(label: &str, default: &str) -> String {
    print!("{label} [默认: {default}]: ");
    let _ = std::io::stdout().flush();
    let mut buf = String::new();
    match std::io::stdin().read_line(&mut buf) {
        Ok(_) => {
            let t = buf.trim();
            if t.is_empty() {
                default.to_string()
            } else {
                t.to_string()
            }
        }
        Err(_) => default.to_string(),
    }
}

/// 拦住那些注册进 PATH 会出事的位置。
///
/// 只挡「会被清理工具抹掉」的位置（构建产物目录、临时目录）——这些位置无论
/// store 配在哪都会丢。安装根目录本身是否可写不再硬性拦截：store 现在可配到
/// 任意可写磁盘，真正的「新增 JDK 需管理员」风险由 `validate_store` 按 store
/// 实际位置判定（见 ADR-0001）。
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
    None
}
