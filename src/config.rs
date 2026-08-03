//! 持久化配置：store 与 link 目录均可自定义。
//!
//! 配置写在安装根目录（含 jvms.exe 的目录）下的 `jvms.json`：
//! ```json
//! { "store": "D:\\jvms-store", "link": "D:\\jdk" }
//! ```
//!
//! 取值规则：文件不存在 → 用内置默认值；字段缺失 → 该字段用默认；
//! 未知字段 → 忽略。JSON 损坏属于严重错误，由 `preflight` 在命令启动时
//! 中止，绝不静默回退默认——否则可能把系统环境对齐到错误的 link。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::junction::LinkKind;
use crate::paths;

const FILENAME: &str = "jvms.json";

#[derive(Serialize, Deserialize, Default)]
struct ConfigFile {
    #[serde(skip_serializing_if = "Option::is_none")]
    store: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    link: Option<String>,
}

fn config_path() -> PathBuf {
    paths::home().join(FILENAME)
}

/// 读取配置。文件不存在视为「全默认」；JSON 损坏返回 Err 交由调用方中止。
fn read_raw() -> Result<ConfigFile, String> {
    let p = config_path();
    if !p.exists() {
        return Ok(ConfigFile::default());
    }
    let text =
        std::fs::read_to_string(&p).map_err(|e| format!("读取 {} 失败：{e}", p.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{} 不是合法 JSON：{e}", p.display()))
}

/// 命令启动时的配置校验：损坏则打印错误并以非零码退出，绝不继续。
pub fn preflight() {
    if let Err(msg) = read_raw() {
        crate::console::fail(&msg);
        crate::console::hint("请检查或删除该文件后重试。");
        std::process::exit(1);
    }
}

fn write(cfg: &ConfigFile) -> Result<(), String> {
    let p = config_path();
    let json =
        serde_json::to_string_pretty(cfg).map_err(|e| format!("序列化配置失败：{e}"))?;
    std::fs::write(&p, json).map_err(|e| format!("写入 {} 失败：{e}", p.display()))?;
    Ok(())
}

/// 当前生效的 link 目录（即 JAVA_HOME，junction 所在路径）。
pub fn link() -> PathBuf {
    match read_raw() {
        Ok(c) => c
            .link
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(paths::CURRENT_LINK)),
        // preflight 已保证不会以损坏文件到达此处
        Err(_) => PathBuf::from(paths::CURRENT_LINK),
    }
}

pub fn link_str() -> String {
    link().to_string_lossy().into_owned()
}

/// 当前生效的 store 目录（相对路径按安装根目录解析）。
pub fn store() -> PathBuf {
    match read_raw() {
        Ok(c) => match c.store {
            Some(s) => resolve_store(&s),
            None => paths::default_store(),
        },
        Err(_) => paths::default_store(),
    }
}

pub fn store_str() -> String {
    store().to_string_lossy().into_owned()
}

/// 相对路径按安装根目录解析，绝对路径原样返回。
fn resolve_store(s: &str) -> PathBuf {
    let p = PathBuf::from(s.trim());
    if p.is_absolute() {
        p
    } else {
        paths::home().join(s.trim())
    }
}

// ----- 写入 -----

/// init 一次性写入两项（已存在的其他字段保留）。
pub fn apply_init(store: &str, link: &str) -> Result<(), String> {
    let mut c = read_raw().unwrap_or_default();
    c.store = Some(store.to_string());
    c.link = Some(link.to_string());
    write(&c)
}

/// 仅修改 store（可随时改，无需管理员）。
pub fn set_store(v: &str) -> Result<(), String> {
    let mut c = read_raw().unwrap_or_default();
    c.store = Some(v.to_string());
    write(&c)
}

/// 仅修改 link。
pub fn set_link(v: &str) -> Result<(), String> {
    let mut c = read_raw().unwrap_or_default();
    c.link = Some(v.to_string());
    write(&c)
}

/// 重置某个字段为默认（从文件中删除该项）。
pub fn reset(field: Field) -> Result<(), String> {
    let mut c = read_raw().unwrap_or_default();
    match field {
        Field::Store => c.store = None,
        Field::Link => c.link = None,
    }
    write(&c)
}

/// 环境是否已被接管（JAVA_HOME 已指向当前配置的 link）。
///
/// 用于判断 `link` 是否锁定：`init` 之后改 link 必须重跑 `init`。
pub fn is_adopted() -> bool {
    crate::env::get_value(crate::env::Scope::System, "JAVA_HOME").as_deref()
        == Some(link_str().as_str())
}

// ----- 校验 -----

#[derive(Clone, Copy)]
pub enum Field {
    Store,
    Link,
}

impl Field {
    pub fn as_str(self) -> &'static str {
        match self {
            Field::Store => "store",
            Field::Link => "link",
        }
    }
}

/// 校验 link 路径是否合法。
pub fn validate_link(link: &str, store: &str) -> Result<(), String> {
    let raw = link.trim();
    let p = Path::new(raw);
    if !p.is_absolute() {
        return Err("link 必须是绝对路径（如 D:\\jdk）".into());
    }
    // 拒绝盘根（C:\）——需要是某个子目录
    let mut comps = p.components();
    let _ = comps.next(); // Prefix（盘符）
    if comps.next().is_none() {
        return Err("link 不能是盘根（如 C:\\）".into());
    }
    if raw.starts_with("\\\\") {
        return Err("link 不能是网络/UNC 路径".into());
    }
    if crate::env::normalize(raw).ends_with("\\bin") {
        return Err("link 不应包含 \\bin，工具会自动拼接 bin 目录".into());
    }

    // 不能位于 store 目录内部
    let store_abs = resolve_store(store);
    let link_norm = crate::env::normalize(raw);
    let store_norm = crate::env::normalize(store_abs.to_string_lossy().as_ref());
    if link_norm.starts_with(&store_norm) && link_norm != store_norm {
        return Err("link 不能位于 store 目录内部".into());
    }

    // 已存在时的处理：已有的 Junction 允许（use 时会重建）；真实目录非空则拒绝；
    // 文件/符号链接等其他类型拒绝，避免误删或覆盖。
    // 注意：不能用 `symlink_metadata().is_dir()` 判断——Rust 把 Junction 当成
    // symlink，`is_dir()` 对 Junction 返回 false（见 junction.rs）。必须走 inspect。
    match crate::junction::inspect(p) {
        LinkKind::Junction(_) => {}
        LinkKind::Missing => {}
        LinkKind::RealDir => {
            let empty = std::fs::read_dir(p).map(|mut d| d.next().is_none()).unwrap_or(false);
            if !empty {
                return Err(format!(
                    "{} 已存在且是非空真实目录，拒绝覆盖以免误删数据",
                    p.display()
                ));
            }
        }
        LinkKind::Other => {
            return Err(format!(
                "{} 已存在但不是 Junction 或目录（可能是文件或符号链接），无法用作链接。请先移走它。",
                p.display()
            ));
        }
    }
    Ok(())
}

/// 校验 store 路径是否合法（不与 link 混淆）。
///
/// 可写性**不再在此拦截**：若目录当前不可写（如装在 `C:\Program Files` 且未提权），
/// 交给后续的提权流程——`init` 会以管理员身份创建它。这里仅做结构性校验。
pub fn validate_store(store: &str, link: &str) -> Result<(), String> {
    let abs = resolve_store(store);
    // 尽力预建目录：可写就先建好，不可写也不报错（提权后会再建）。
    let _ = std::fs::create_dir_all(&abs);
    let store_norm = crate::env::normalize(abs.to_string_lossy().as_ref());
    let link_norm = crate::env::normalize(link.trim());
    if store_norm == link_norm {
        return Err("store 不能与 link 相同".into());
    }
    if store_norm.starts_with(&link_norm) && store_norm != link_norm {
        return Err("store 不能位于 link 内部".into());
    }
    Ok(())
}

/// 供 `config show` 使用：逐项给出生效值与来源。
pub fn describe() -> Vec<(Field, String, &'static str)> {
    let path = config_path();
    let file = if path.exists() {
        read_raw().unwrap_or_default()
    } else {
        ConfigFile::default()
    };
    let mut out = Vec::new();
    let (store_val, store_src) = match file.store {
        Some(s) => (resolve_store(&s).to_string_lossy().into_owned(), "jvms.json"),
        None => (paths::default_store().to_string_lossy().into_owned(), "默认"),
    };
    let (link_val, link_src) = match file.link {
        Some(l) => (l, "jvms.json"),
        None => (paths::CURRENT_LINK.to_string(), "默认"),
    };
    out.push((Field::Store, store_val, store_src));
    out.push((Field::Link, link_val, link_src));
    out
}
