//! 列出仓库中的所有发行版。
//!
//! 别名是主列——GraalVM 的 IMPLEMENTOR 就是 "Oracle Corporation"，
//! 与普通 Oracle JDK 无法区分，探测信息只能作辅助，目录名才是用户的识别依据。

use crate::console::{self, CYAN, DIM, GREEN, RED, RESET, YELLOW};
use crate::paths;
use crate::say;
use crate::store;

pub fn run() -> i32 {
    let dists = store::list();
    if dists.is_empty() {
        console::warn(&format!("仓库为空：{}", paths::store_str()));
        console::hint("把解压好的 JDK 目录放进去，或执行 jvms add <路径>");
        return 0;
    }

    let current = store::current_alias();
    let alias_w = dists.iter().map(|d| d.alias.chars().count()).max().unwrap_or(4).max(4);
    let ver_w = dists
        .iter()
        .filter_map(|d| d.version.as_ref())
        .map(|v| v.chars().count())
        .max()
        .unwrap_or(7)
        .max(7);

    for d in &dists {
        let active = current.as_deref() == Some(d.alias.as_str());
        let marker = if active {
            format!("{GREEN}*{RESET}")
        } else {
            " ".to_string()
        };
        let name = if active {
            format!("{GREEN}{:<w$}{RESET}", d.alias, w = alias_w)
        } else {
            format!("{CYAN}{:<w$}{RESET}", d.alias, w = alias_w)
        };

        match &d.problem {
            Some(p) => {
                say!("{marker} {name}  {RED}✗ {p}{RESET}");
            }
            None => {
                let ver = d.version.as_deref().unwrap_or("-");
                let vendor = d.vendor.as_deref().unwrap_or("");
                say!("{marker} {name}  {ver:<w$}  {DIM}{vendor}{RESET}", w = ver_w);
            }
        }
    }

    if current.is_none() {
        console::emit("");
        match crate::junction::inspect(&paths::current_link()) {
            crate::junction::LinkKind::Missing => {
                say!("{YELLOW}!{RESET} 尚未选定版本，执行 jvms use <别名>");
            }
            crate::junction::LinkKind::Junction(t) => {
                say!("{YELLOW}!{RESET} 当前链接指向仓库之外：{}", t.display());
            }
            _ => {
                say!("{YELLOW}!{RESET} {} 不是 Junction，执行 jvms doctor 查看详情", paths::current_link_str());
            }
        }
    }
    0
}
