//! 从仓库移除一个发行版。
//!
//! 删的是几百 MB 到几 GB 的真实文件且不可逆，因此默认需要确认；
//! 正在使用中的版本一律拒绝删除——那会让当前链接立刻断链。

use crate::console::{self, CYAN, DIM, RESET};
use crate::paths;
use crate::say;
use crate::store;
use crate::util;

pub fn run(alias: &str, yes: bool) -> i32 {
    let Some(dist) = store::find(alias) else {
        console::fail(&format!("别名 {CYAN}{alias}{RESET} 不在仓库中"));
        return 1;
    };

    if store::current_alias().as_deref() == Some(dist.alias.as_str()) {
        console::fail(&format!(
            "{CYAN}{}{RESET} 正在使用中，删除它会让 {} 断链。",
            dist.alias,
            paths::current_link_str()
        ));
        console::hint("先 jvms use <其他别名> 切走，再删除。");
        return 1;
    }

    let size = util::dir_size(&dist.path);
    if !yes {
        say!(
            "将删除 {CYAN}{}{RESET}  {DIM}{}（{}）{RESET}",
            dist.alias,
            dist.path.display(),
            util::human_size(size)
        );
        if !util::confirm("此操作不可撤销，确认删除？") {
            console::info("已取消。");
            return 0;
        }
    }

    match std::fs::remove_dir_all(&dist.path) {
        Ok(()) => {
            console::ok(&format!(
                "已删除 {CYAN}{}{RESET}，释放 {}",
                dist.alias,
                util::human_size(size)
            ));
            0
        }
        Err(e) => {
            console::fail(&format!("删除失败：{e}"));
            console::hint("可能有进程正在占用其中的文件（如运行中的 JVM 或 IDE）。");
            1
        }
    }
}
