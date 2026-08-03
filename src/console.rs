//! 控制台输出。负责两件事：把代码页切到 UTF-8（否则 cmd.exe 下中文乱码），
//! 以及在提权子进程中把所有输出同时写入日志文件供父进程回显。

use std::cell::RefCell;
use std::fs::File;
use std::io::Write;

use windows_sys::Win32::System::Console::SetConsoleOutputCP;

const CP_UTF8: u32 = 65001;

thread_local! {
    /// 非 None 时，所有输出同时写入此文件（提权子进程模式）
    static TEE: RefCell<Option<File>> = const { RefCell::new(None) };
}

pub fn init() {
    unsafe {
        SetConsoleOutputCP(CP_UTF8);
    }
}

/// 开启输出转录。提权后的进程有独立控制台且会立刻关闭，
/// 必须把结果落盘才能让父进程显示回原终端。
pub fn tee_to(file: File) {
    TEE.with(|t| *t.borrow_mut() = Some(file));
}

pub fn emit(line: &str) {
    println!("{line}");
    TEE.with(|t| {
        if let Some(f) = t.borrow_mut().as_mut() {
            let _ = writeln!(f, "{line}");
            let _ = f.flush();
        }
    });
}

pub const RESET: &str = "\x1b[0m";
pub const RED: &str = "\x1b[31m";
pub const GREEN: &str = "\x1b[32m";
pub const YELLOW: &str = "\x1b[33m";
pub const CYAN: &str = "\x1b[36m";
pub const DIM: &str = "\x1b[90m";
pub const BOLD: &str = "\x1b[1m";

#[macro_export]
macro_rules! say {
    ($($arg:tt)*) => { $crate::console::emit(&format!($($arg)*)) };
}

pub fn ok(msg: &str) {
    emit(&format!("{GREEN}✓{RESET} {msg}"));
}

pub fn fail(msg: &str) {
    emit(&format!("{RED}✗{RESET} {msg}"));
}

pub fn warn(msg: &str) {
    emit(&format!("{YELLOW}!{RESET} {msg}"));
}

pub fn info(msg: &str) {
    emit(&format!("{CYAN}·{RESET} {msg}"));
}

/// 失败项的具体修复建议，缩进以区别于检查项本身
pub fn hint(msg: &str) {
    emit(&format!("  {DIM}→ {msg}{RESET}"));
}
