//! store 扫描与 JDK 发行版探测。
//!
//! 目录名即别名，不维护任何元数据文件——有元数据就必然出现
//! 「登记了但目录没了」或「目录在但没登记」的不一致，还要写同步逻辑。
//! 版本与厂商一律运行时从 JDK 自带的 `release` 文件读取。

use std::path::{Path, PathBuf};

use crate::paths;

pub struct Distribution {
    /// 别名，即目录名
    pub alias: String,
    pub path: PathBuf,
    pub version: Option<String>,
    pub vendor: Option<String>,
    /// 非 None 表示这个目录不是合法发行版，附带原因
    pub problem: Option<String>,
}

impl Distribution {
    pub fn is_valid(&self) -> bool {
        self.problem.is_none()
    }
}

/// 合法性的唯一充要条件：根下存在 `bin\java.exe`
pub fn has_java(dir: &Path) -> bool {
    dir.join("bin").join("java.exe").is_file()
}

/// 探测「解压时多套了一层」这种极常见的错误，
/// 例如 `store\jdk11\jdk-11.0.2\bin\java.exe`。
/// 只报告不自动修复——移动用户目录是不可逆操作。
fn find_nested_root(dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() && has_java(&p) {
            return Some(p);
        }
    }
    None
}

/// 从 JDK 标准的 `release` 文件读取一个键的值（值带引号）
fn read_release(dir: &Path, key: &str) -> Option<String> {
    let text = std::fs::read_to_string(dir.join("release")).ok()?;
    for line in text.lines() {
        if let Some(rest) = line.trim().strip_prefix(&format!("{key}=")) {
            return Some(rest.trim().trim_matches('"').to_string());
        }
    }
    None
}

fn inspect(alias: String, path: PathBuf) -> Distribution {
    if has_java(&path) {
        return Distribution {
            version: read_release(&path, "JAVA_VERSION"),
            vendor: read_release(&path, "IMPLEMENTOR"),
            alias,
            path,
            problem: None,
        };
    }

    let problem = match find_nested_root(&path) {
        Some(nested) => {
            let name = nested
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            format!("bin\\java.exe 不存在（检测到子目录 {name}\\ 才是 JDK 根，请把它的内容上移一层）")
        }
        None => "bin\\java.exe 不存在，不是有效的 JDK 目录".to_string(),
    };

    Distribution {
        alias,
        path,
        version: None,
        vendor: None,
        problem: Some(problem),
    }
}

/// 列出 store 中所有条目，含无效条目。
/// 无效的照常列出并标注原因，静默隐藏只会让用户以为工具没扫到。
pub fn list() -> Vec<Distribution> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(paths::store()) else {
        return out;
    };
    for e in entries.flatten() {
        let path = e.path();
        if !path.is_dir() {
            continue;
        }
        let alias = e.file_name().to_string_lossy().into_owned();
        out.push(inspect(alias, path));
    }
    out.sort_by_key(|d| d.alias.to_lowercase());
    out
}

pub fn find(alias: &str) -> Option<Distribution> {
    let dir = paths::store().join(alias);
    if !dir.is_dir() {
        return None;
    }
    // 用磁盘上的真实目录名做别名，避免大小写不一致造成显示混乱
    let real = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| alias.to_string());
    Some(inspect(real, dir))
}

/// 当前生效的别名：读当前链接的 Junction 目标，
/// 若其父目录正是 store，则目录名即为别名。
pub fn current_alias() -> Option<String> {
    let target = crate::junction::read_target(&paths::current_link()).ok()?;
    let store = crate::env::normalize(&paths::store_str());
    let parent = target.parent()?;
    if crate::env::normalize(&parent.to_string_lossy()) != store {
        return None;
    }
    Some(target.file_name()?.to_string_lossy().into_owned())
}
