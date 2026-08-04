//! 系统 / 用户环境变量的读写。
//!
//! 全部直接操作注册表而非 `setx`：`setx` 会在 1024 字符处静默截断，
//! 本机系统 PATH 已超过 800 字符，用它等于埋一颗定时炸弹。
//! 写回时严格保留原有值类型（`REG_SZ` / `REG_EXPAND_SZ`），见 ADR-0003。

use std::ffi::c_void;
use std::io;
use std::path::{Path, PathBuf};

use winreg::enums::{RegType, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE};
use winreg::{RegKey, RegValue};

use windows_sys::Win32::UI::WindowsAndMessaging::{
    SendMessageTimeoutW, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
};

use crate::paths;

const SYSTEM_ENV: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
const USER_ENV: &str = "Environment";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    System,
    User,
}

impl Scope {
    fn key(self, write: bool) -> io::Result<RegKey> {
        let (root, sub) = match self {
            Scope::System => (HKEY_LOCAL_MACHINE, SYSTEM_ENV),
            Scope::User => (HKEY_CURRENT_USER, USER_ENV),
        };
        let flags = if write { KEY_READ | KEY_WRITE } else { KEY_READ };
        RegKey::predef(root).open_subkey_with_flags(sub, flags)
    }
}

fn decode(v: &RegValue) -> String {
    let units: Vec<u16> = v
        .bytes
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let s = String::from_utf16_lossy(&units);
    s.trim_end_matches('\0').to_string()
}

fn encode(s: &str, vtype: RegType) -> RegValue {
    let mut bytes = Vec::with_capacity(s.len() * 2 + 2);
    for u in s.encode_utf16().chain(Some(0)) {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    RegValue { bytes, vtype }
}

/// 读取变量原值及其注册表值类型。变量不存在时返回 None。
pub fn get(scope: Scope, name: &str) -> Option<(String, RegType)> {
    let key = scope.key(false).ok()?;
    let v = key.get_raw_value(name).ok()?;
    Some((decode(&v), v.vtype))
}

pub fn get_value(scope: Scope, name: &str) -> Option<String> {
    get(scope, name).map(|(v, _)| v)
}

/// 写入变量，沿用传入的值类型
pub fn set(scope: Scope, name: &str, value: &str, vtype: RegType) -> io::Result<()> {
    let key = scope.key(true)?;
    key.set_raw_value(name, &encode(value, vtype))
}

pub fn delete(scope: Scope, name: &str) -> io::Result<()> {
    let key = scope.key(true)?;
    key.delete_value(name)
}

/// 归一化 PATH 条目以便比较：统一分隔符、去尾部斜杠、转小写。
/// 系统里现存的 `C:\Program Files (x86)\jdk/bin` 混用了正反斜杠，必须处理。
pub fn normalize(entry: &str) -> String {
    entry
        .trim()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

pub fn split_path(raw: &str) -> Vec<String> {
    raw.split(';')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// 判断一个 PATH 条目是否属于本工具自己管理。
///
/// 除了当前安装位置，还要认出**陈旧的安装位置**：工具是便携的，
/// 用户可能把它挪过地方再次接管，旧条目必须一并清掉，否则 PATH 里
/// 会堆积多个指向不同副本的目录。判据是该目录下存在 `jvms.exe`。
pub fn is_ours(entry: &str) -> bool {
    let n = normalize(entry);
    if n == normalize(&paths::current_bin()) || n == normalize(&paths::home_str()) {
        return true;
    }
    // 陈旧 link：重新 init 更换 link 时，系统 JAVA_HOME 此刻还是旧值，
    // 其 bin 目录同样要当作「我们的」清理掉，避免 PATH 残留旧条目。
    if let Some(jh) = get_value(Scope::System, "JAVA_HOME") {
        if n == normalize(&format!("{}\\bin", jh)) {
            return true;
        }
    }
    Path::new(entry.trim()).join("jvms.exe").is_file()
}

/// 按路径分段匹配名称信号，而非整串子串匹配——
/// 否则 `C:\tools\javascript\bin` 会被 "java" 误伤。
fn name_looks_java(entry: &str) -> bool {
    normalize(entry).split('\\').any(|seg| {
        seg.starts_with("jdk")
            || seg.starts_with("jre")
            || seg.starts_with("jvms")
            || seg == "java"
            || seg.starts_with("java-")
            || seg.contains("graalvm")
    })
}

/// 判断一个 PATH 条目是否属于 java 工具链，需要在接管时清理掉。
///
/// 两种证据任一成立即可：目录名带 jdk/jre/jvms/graalvm 等信号，
/// 或该目录下确实存在 `java.exe`。前者能识别出旧版 jvms 这类
/// 本身不含 java.exe 但必须清理的条目，后者能兜住命名不规范的安装。
pub fn is_java_entry(entry: &str) -> bool {
    if is_ours(entry) {
        return false;
    }
    name_looks_java(entry) || Path::new(entry.trim()).join("java.exe").is_file()
}

/// 广播环境变更，让新开的终端与资源管理器立即感知。
/// 已运行的进程多半不会理会——这正是我们把 PATH 写死、
/// 只靠 Junction 切换的原因：切换本身不需要任何进程重读环境。
pub fn broadcast_change() {
    let param: Vec<u16> = "Environment".encode_utf16().chain(Some(0)).collect();
    let mut result: usize = 0;
    unsafe {
        SendMessageTimeoutW(
            0xffff as *mut c_void, // HWND_BROADCAST
            WM_SETTINGCHANGE,
            0,
            param.as_ptr() as isize,
            SMTO_ABORTIFHUNG,
            5000,
            &mut result,
        );
    }
}

/// 在指定的 PATH 字符串里定位第一个可执行的 `java.exe`，
/// 等价于 `where java` 的第一条结果。供「当前进程 PATH」与「注册表 PATH」复用。
pub fn resolve_java_exe_from(raw_path: &str) -> Option<PathBuf> {
    split_path(raw_path)
        .into_iter()
        .map(PathBuf::from)
        .map(|d| d.join("java.exe"))
        .find(|p| p.is_file())
}

/// 定位 `java.exe` 实际会从哪里被执行——等价于 `where java` 的第一条结果。
/// 这是体检的终极验证项：绕过一切推理，直接问操作系统。
/// 读的是**当前进程继承到的** PATH，反映你正处其中的这个终端的真实情况。
pub fn resolve_java_exe() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    resolve_java_exe_from(&path.to_string_lossy())
}

/// 注册表中配置生效后的 PATH（系统 + 用户），用于推断「新开终端」会如何解析命令。
///
/// 与 `std::env::var("PATH")`（当前进程继承到的旧值）不同，它反映的是
/// `init` / `doctor --fix` 写回后的目标环境。体检与切换判定据此区分
/// 「真遮蔽」与「当前终端只是环境过期」两种情形。
pub fn registry_path() -> String {
    let sys = get_value(Scope::System, "Path").unwrap_or_default();
    let usr = get_value(Scope::User, "Path").unwrap_or_default();
    format!("{sys};{usr}")
}
