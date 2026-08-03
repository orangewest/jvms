//! 把一个已解压的 JDK 目录纳入仓库。
//!
//! 这只是个便利命令——仓库没有元数据，用户直接把文件夹拖进 store 效果完全相同。

use std::path::Path;

use crate::console::{self, CYAN, DIM, RESET};
use crate::paths;
use crate::say;
use crate::store;
use crate::util;

pub fn run(source: &str, alias: Option<&str>, move_it: bool) -> i32 {
    let src = Path::new(source);
    if !src.is_dir() {
        console::fail(&format!("路径不存在或不是目录：{source}"));
        return 1;
    }
    let src = match std::fs::canonicalize(src) {
        Ok(p) => {
            let s = p.to_string_lossy().into_owned();
            std::path::PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(&s).to_string())
        }
        Err(e) => {
            console::fail(&format!("无法解析路径 {source}：{e}"));
            return 1;
        }
    };

    if !store::has_java(&src) {
        console::fail("该目录下不存在 bin\\java.exe，不是有效的 JDK 根目录。");
        console::hint("若解压时多套了一层，请指向真正包含 bin\\ 的那一层。");
        return 1;
    }

    let name = match alias {
        Some(a) => a.to_string(),
        None => src
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
    };
    if name.is_empty() || name.contains(['\\', '/', ':']) {
        console::fail(&format!("别名不合法：{name}"));
        return 1;
    }

    let dest = paths::store().join(&name);
    if dest.exists() {
        console::fail(&format!("别名 {CYAN}{name}{RESET} 已存在：{}", dest.display()));
        return 1;
    }
    if let Err(e) = std::fs::create_dir_all(paths::store()) {
        console::fail(&format!("无法创建仓库目录：{e}"));
        return 1;
    }

    if move_it {
        // 同盘 rename 是瞬时的；跨盘会失败，退回复制后删除
        match std::fs::rename(&src, &dest) {
            Ok(()) => {
                console::ok(&format!("已移入 {CYAN}{name}{RESET}"));
                say!("  {DIM}{} → {}{RESET}", src.display(), dest.display());
                return 0;
            }
            Err(_) => console::info("跨卷移动，改为复制后删除源目录..."),
        }
    }

    let size = util::dir_size(&src);
    console::info(&format!("正在复制 {}（{}）...", src.display(), util::human_size(size)));
    if let Err(e) = util::copy_dir(&src, &dest) {
        console::fail(&format!("复制失败：{e}"));
        // 不留半拉子目录，否则 ls 会列出一个无效条目
        let _ = std::fs::remove_dir_all(&dest);
        return 1;
    }

    if move_it {
        if let Err(e) = std::fs::remove_dir_all(&src) {
            console::warn(&format!("复制完成，但删除源目录失败：{e}"));
        }
    }

    console::ok(&format!("已纳入 {CYAN}{name}{RESET}"));
    say!("  {DIM}{}{RESET}", dest.display());
    say!("  {DIM}执行 jvms use {name} 切换到它{RESET}");
    0
}
