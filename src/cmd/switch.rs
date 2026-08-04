//! 切换。核心命令，永不提权。见 ADR-0004。
//!
//! Windows 无法原子替换 Junction，只能先删后建，其间有一个 java 不可用的窗口。
//! 因此严格按「先校验 → 记旧目标 → 删建 → 失败回滚」四步走。

use std::path::{Path, PathBuf};

use crate::console::{self, CYAN, DIM, GREEN, RESET};
use crate::env;
use crate::junction::{self, LinkKind};
use crate::paths;
use crate::say;
use crate::store;

pub fn run(alias: &str) -> i32 {
    // ---- 第一步：完整校验。校验不过就完全不碰当前链接。----
    let Some(dist) = store::find(alias) else {
        console::fail(&format!("别名 {CYAN}{alias}{RESET} 不在仓库中"));
        let names: Vec<String> = store::list().into_iter().map(|d| d.alias).collect();
        if names.is_empty() {
            console::hint(&format!("仓库为空，先把 JDK 放进 {}", paths::store_str()));
        } else {
            console::hint(&format!("可用别名：{}", names.join("、")));
        }
        return 1;
    };

    if let Some(problem) = &dist.problem {
        console::fail(&format!("{CYAN}{alias}{RESET} 不是有效的 JDK：{problem}"));
        console::hint("已跳过切换，当前链接保持原样。");
        return 1;
    }

    let link = paths::current_link();

    // 真实目录里可能装着用户数据，误删不可逆——这是硬红线
    let previous: Option<PathBuf> = match junction::inspect(&link) {
        LinkKind::Junction(t) => Some(t),
        LinkKind::Missing => None,
        LinkKind::RealDir => {
            // 空真实目录可安全替换为 Junction；非空真实目录拒删（可能装用户数据）
            let empty = std::fs::read_dir(&link)
                .map(|mut d| d.next().is_none())
                .unwrap_or(false);
            if empty {
                if let Err(e) = std::fs::remove_dir(&link) {
                    console::fail(&format!(
                        "无法移除空目录 {}：{e}",
                        paths::current_link_str()
                    ));
                    return 1;
                }
                None
            } else {
                console::fail(&format!(
                    "{} 是一个非空真实目录，不是 Junction。",
                    paths::current_link_str()
                ));
                console::hint("它可能是一整套真实的 JDK 或你的数据，本工具拒绝删除。请确认后自行移走。");
                return 1;
            }
        }
        LinkKind::Other => {
            console::fail(&format!(
                "{} 存在，但既不是 Junction 也不是普通目录（可能是符号链接或文件）。",
                paths::current_link_str()
            ));
            console::hint("请自行确认并移除后重试。");
            return 1;
        }
    };

    if previous.as_deref() == Some(dist.path.as_path()) {
        console::ok(&format!("{CYAN}{alias}{RESET} 已经是当前版本，无需切换。"));
        return 0;
    }

    // ---- 第二步 / 第三步：删除并重建 ----
    if previous.is_some() {
        if let Err(e) = junction::remove(&link) {
            console::fail(&format!("无法移除当前链接 {}：{e}", paths::current_link_str()));
            console::hint("通常是有进程把工作目录设在了该路径下，关掉它再试。");
            return 1;
        }
    }

    if let Err(e) = junction::create(&link, &dist.path) {
        console::fail(&format!("创建链接失败：{e}"));
        return rollback(&link, previous.as_deref());
    }

    // ---- 完成：校验切换是否真的对 `java` 生效 ----
    // use 只重建 Junction，绝不碰 PATH。若环境没接管（缺 C:\jdk\bin）
    // 或 PATH 被其它 java 条目遮蔽，链接切了 java 也还是旧的。
    // 这里直接问操作系统 java 会从哪执行，把真相告诉用户，而不是假报成功。
    let ver = describe(&dist);
    say!("{GREEN}✓{RESET} 已切换到 {CYAN}{}{RESET}{ver}", dist.alias);
    say!("  {DIM}{} → {}{RESET}", paths::current_link_str(), dist.path.display());

    let expected = format!("{}\\java.exe", paths::current_bin());
    match env::resolve_java_exe() {
        Some(p)
            if env::normalize(&p.to_string_lossy()) == env::normalize(&expected) =>
        {
            console::ok("java 已通过当前链接解析到新版本");
            say!("  {DIM}已启动的 JVM 进程不受影响。{RESET}");
            say!("  {DIM}{}{RESET}", shell_refresh_hint());
        }
        Some(p) => {
            // 可能是 PATH 真遮蔽，也可能只是当前终端环境过期（注册表已正确，
            // 但本进程 PATH 仍是旧的）。用注册表 PATH 再判定一次，避免把
            // 「重开终端就好」误报成「需要 doctor --fix」。
            let reg_ok = env::resolve_java_exe_from(&env::registry_path())
                .map(|rp| env::normalize(&rp.to_string_lossy()) == env::normalize(&expected))
                .unwrap_or(false);
            console::warn(&format!("链接已切换，但 java 实际解析到 {}", p.display()));
            if reg_ok {
                console::hint(&format!(
                    "注册表 PATH 已正确指向 {}，当前终端只是环境过期——重开终端（或 hash -r）后即为新版本",
                    paths::current_bin()
                ));
            } else {
                console::hint(&format!(
                    "有其它 java 条目排在 {} 之前，执行 jvms doctor --fix 清理",
                    paths::current_bin()
                ));
            }
        }
        None => {
            console::warn("链接已切换，但当前 PATH 中找不到可用的 java.exe");
            console::hint("可能尚未执行 jvms init 接管环境，请重开终端或执行 jvms doctor --fix");
        }
    }
    0
}

/// 交互 shell（bash/zsh/fish、Git Bash、MSYS、Cygwin）会把命令的绝对路径
/// 缓存进命令哈希表。切换 Junction 后哈希仍指向旧真实路径，必须清缓存或重开
/// 终端才能看到新版本。cmd / PowerShell 不缓存，切换即时生效。
/// 根据环境推断当前 shell，给出对应的清缓存提示。
fn shell_refresh_hint() -> String {
    let shell = std::env::var("SHELL").unwrap_or_default();
    let msystem = std::env::var("MSYSTEM").is_ok();
    let ostype = std::env::var("OSTYPE").unwrap_or_default().to_lowercase();
    let is_bash_like = msystem
        || shell.contains("bash")
        || shell.contains("zsh")
        || shell.contains("fish")
        || ostype.contains("linux")
        || ostype.contains("msys")
        || ostype.contains("cygwin");
    if is_bash_like {
        "若本终端执行 java -version 仍显示旧版本，请先运行 hash -r（bash/zsh）或重开终端——shell 会把命令路径缓存进哈希表。".into()
    } else {
        "若本终端仍显示旧版本，请重开终端使环境生效。".into()
    }
}

fn describe(d: &store::Distribution) -> String {
    match (&d.version, &d.vendor) {
        (Some(v), Some(vd)) => format!("  {DIM}{v} · {vd}{RESET}"),
        (Some(v), None) => format!("  {DIM}{v}{RESET}"),
        _ => String::new(),
    }
}

/// 重建失败时把链接恢复原状。连回滚都失败就只能给手工修复命令了——
/// 此时用户的 java 命令是坏的，必须把恢复方法说清楚。
fn rollback(link: &Path, previous: Option<&Path>) -> i32 {
    let Some(prev) = previous else {
        console::hint("切换前本就没有当前链接，环境未被破坏。");
        return 1;
    };
    match junction::create(link, prev) {
        Ok(()) => {
            console::warn(&format!("已回滚到原版本：{}", prev.display()));
            1
        }
        Err(e) => {
            console::fail(&format!("回滚也失败了：{e}"));
            console::fail("当前 java 命令不可用，请以管理员身份手动执行：");
            say!("    mklink /J \"{}\" \"{}\"", link.display(), prev.display());
            2
        }
    }
}
