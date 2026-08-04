//! 体检。见 ADR-0005、ADR-0007。
//!
//! 7 项检查覆盖从注册表配置到实际 `java.exe` 解析的整条链路。
//! `--fix` 只修其中的环境变量问题（1~4），链接类问题（5~6）只报警不动手。

use crate::config;
use crate::console::{self, BOLD, CYAN, DIM, RESET};
use crate::elevate;
use crate::env::{self, Scope};
use crate::junction::{self, LinkKind};
use crate::paths;
use crate::say;
use crate::store;

/// 环境变量层面的问题——`--fix` 能处理的那一类
fn env_issues() -> Vec<String> {
    let mut issues = Vec::new();

    if env::get_value(Scope::System, "JAVA_HOME").as_deref() != Some(paths::current_link_str().as_str()) {
        issues.push("系统 JAVA_HOME 未指向当前链接".into());
    }
    if env::get_value(Scope::User, "JAVA_HOME").is_some() {
        issues.push("存在用户级 JAVA_HOME".into());
    }

    let sys = env::get_value(Scope::System, "Path").unwrap_or_default();
    let sys_entries = env::split_path(&sys);
    let ours = env::normalize(&paths::current_bin());
    let pos = sys_entries.iter().position(|e| env::normalize(e) == ours);
    match pos {
        None => issues.push("系统 PATH 中缺少当前链接的 bin 目录".into()),
        Some(i) => {
            if sys_entries[..i].iter().any(|e| env::is_java_entry(e)) {
                issues.push("系统 PATH 中有其他 java 条目排在前面".into());
            }
        }
    }
    // 用户 PATH 排在系统 PATH 之后，本身不会造成遮蔽，
    // 但残留条目迟早惹麻烦，一并算作待清理项
    let usr = env::get_value(Scope::User, "Path").unwrap_or_default();
    if env::split_path(&usr).iter().any(|e| env::is_java_entry(e)) {
        issues.push("用户 PATH 中残留 java 条目".into());
    }

    issues
}

pub fn run(fix: bool, raw_args: &[String]) -> i32 {
    // 确有可修项才打扰用户授权，否则白弹一次 UAC
    if fix && !elevate::is_elevated() && !env_issues().is_empty() {
        if let Some(code) = elevate::ensure(raw_args) {
            return code;
        }
    }

    console::emit(&format!("{BOLD}环境体检{RESET}"));
    console::emit("");

    let mut bad = 0;

    // ---- 0：配置合法性 ----
    let link_v = config::link_str();
    let store_v = config::store_str();
    if let Err(e) = config::validate_link(&link_v, &store_v) {
        bad += 1;
        console::fail(&format!("配置的 link 不合法：{e}"));
        console::hint("执行 jvms config set link <合法路径> 修正");
    }
    if let Err(e) = config::validate_store(&store_v, &link_v) {
        bad += 1;
        console::fail(&format!("配置的 store 不合法：{e}"));
        console::hint("执行 jvms config set store <合法路径> 修正");
    }

    // ---- 1 ----
    let sys_home = env::get_value(Scope::System, "JAVA_HOME");
    if sys_home.as_deref() == Some(paths::current_link_str().as_str()) {
        console::ok(&format!("系统 JAVA_HOME = {}", paths::current_link_str()));
    } else {
        bad += 1;
        console::fail(&format!(
            "系统 JAVA_HOME = {}",
            sys_home.as_deref().unwrap_or("(未设置)")
        ));
        console::hint(&format!("应为 {}，执行 jvms doctor --fix 修复", paths::current_link_str()));
    }

    // ---- 2 ----
    match env::get_value(Scope::User, "JAVA_HOME") {
        None => console::ok("用户级 JAVA_HOME 未设置"),
        Some(v) => {
            bad += 1;
            console::fail(&format!("用户级 JAVA_HOME = {v}"));
            console::hint("用户级会遮蔽系统级，执行 jvms doctor --fix 清除");
        }
    }

    // ---- 3 / 4 ----
    let sys = env::get_value(Scope::System, "Path").unwrap_or_default();
    let sys_entries = env::split_path(&sys);
    let ours = env::normalize(&paths::current_bin());
    match sys_entries.iter().position(|e| env::normalize(e) == ours) {
        None => {
            bad += 2;
            console::fail(&format!("系统 PATH 不含 {}", paths::current_bin()));
            console::hint("执行 jvms doctor --fix 修复");
            console::fail("无法判断遮蔽情况（前一项未通过）");
        }
        Some(i) => {
            console::ok(&format!("系统 PATH 含 {}（第 {} 位）", paths::current_bin(), i + 1));
            let shadows: Vec<&String> = sys_entries[..i]
                .iter()
                .filter(|e| env::is_java_entry(e))
                .collect();
            if shadows.is_empty() {
                console::ok("其之前无其他 java 条目");
            } else {
                bad += 1;
                console::fail("有其他 java 条目排在它之前，会造成遮蔽");
                for s in shadows {
                    console::hint(s);
                }
                console::hint("执行 jvms doctor --fix 清除");
            }
        }
    }

    // ---- 5 / 6 ----
    let link = paths::current_link();
    match junction::inspect(&link) {
        LinkKind::Junction(target) => {
            console::ok(&format!("{} 是 Junction", paths::current_link_str()));
            if store::has_java(&target) {
                let alias = store::current_alias();
                let tag = alias
                    .map(|a| format!("  {DIM}别名 {a}{RESET}"))
                    .unwrap_or_default();
                console::ok(&format!("指向 {CYAN}{}{RESET}{tag}", target.display()));
                // 链接目标不在配置的 store 下 → 仓库疑似已迁移
                if !env::normalize(&target.to_string_lossy()).starts_with(&env::normalize(&store_v))
                {
                    bad += 1;
                    console::warn(&format!(
                        "链接指向 {}，不在配置的 store（{}）下，可能仓库已迁移",
                        target.display(),
                        store_v
                    ));
                    console::hint("执行 jvms use <别名> 重建链接到新仓库");
                }
            } else {
                bad += 1;
                console::fail(&format!("链接目标无效：{}", target.display()));
                console::hint("目标已被删除或改名，执行 jvms use <别名> 重新指定");
            }
        }
        LinkKind::Missing => {
            bad += 2;
            console::fail(&format!("{} 不存在", paths::current_link_str()));
            console::hint("执行 jvms use <别名> 建立链接");
            console::fail("无链接目标可检查");
        }
        LinkKind::RealDir => {
            bad += 2;
            console::fail(&format!("{} 是真实目录，不是 Junction", paths::current_link_str()));
            // 见 ADR-0004：真实目录可能装着用户数据，绝不自动删除
            console::hint("其中可能是真实 JDK 或你的数据，本工具不会自动处理，请确认后自行移走");
            console::fail("无链接目标可检查");
        }
        LinkKind::Other => {
            bad += 2;
            console::fail(&format!(
                "{} 既非 Junction 也非普通目录（可能是符号链接或文件）",
                paths::current_link_str()
            ));
            console::hint("请自行确认并移除");
            console::fail("无链接目标可检查");
        }
    }

    // ---- 7：终极验证。绕过前面所有推理，直接问操作系统会执行哪个 java。----
    // 这里用注册表里配置好的 PATH（系统+用户）推断，而不是当前进程继承到的旧 PATH——
    // 否则 --fix 刚写回注册表、当前终端还是旧环境时，会和第 3/4 项自相矛盾地报 "✗"。
    match env::resolve_java_exe_from(&env::registry_path()) {
        Some(p) if env::normalize(&p.to_string_lossy()) == env::normalize(&format!("{}\\java.exe", paths::current_bin())) => {
            console::ok(&format!("java 实际解析到 {}", p.display()));
        }
        Some(p) => {
            bad += 1;
            console::fail(&format!("java 实际解析到 {}", p.display()));
            console::hint(&format!("期望 {}\\java.exe", paths::current_bin()));
            console::hint("若刚执行过 init 或 --fix，当前终端仍是旧环境，请重开终端后再查");
        }
        None => {
            bad += 1;
            console::fail("当前 PATH 中找不到 java.exe");
            console::hint("若刚执行过 init，请重开终端；否则执行 jvms use <别名>");
        }
    }

    console::emit("");

    if fix {
        return do_fix(bad);
    }

    if bad == 0 {
        console::ok(&format!("{BOLD}全部通过{RESET}"));
    } else {
        console::warn(&format!("{bad} 项未通过，可执行 jvms doctor --fix 修复其中的环境变量问题"));
    }
    i32::from(bad > 0)
}

fn do_fix(bad: usize) -> i32 {
    let issues = env_issues();
    if issues.is_empty() {
        console::info("环境变量层面无需修复。");
        if bad > 0 {
            // 见 ADR-0007：链接类问题需要用户决定切到哪个版本，--fix 不代为决定
            console::warn("剩余问题属于链接层面，--fix 不会自动处理，请按上面的建议操作。");
        }
        return i32::from(bad > 0);
    }

    console::emit(&format!("{BOLD}开始修复{RESET}"));
    for i in &issues {
        say!("  {DIM}· {i}{RESET}");
    }

    match super::apply_env_layout() {
        Ok(c) => {
            for r in &c.sys_removed {
                console::hint(&format!("系统 PATH 移除 {r}"));
            }
            for r in &c.usr_removed {
                console::hint(&format!("用户 PATH 移除 {r}"));
            }
            console::ok("环境变量已修复");
            console::info("请重开终端使变更生效。");
            0
        }
        Err(e) => {
            console::fail(&e);
            1
        }
    }
}
