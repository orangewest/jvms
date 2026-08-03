//! UAC 自我提权。见 ADR-0006。
//!
//! 需要写 HKLM 的命令不要求用户预先开管理员终端，而是自己弹 UAC。
//! 难点在于提权后的进程有独立控制台且会立即关闭，输出回不到原终端——
//! 因此子进程把所有输出转录到临时日志，父进程等它退出后读回来显示。

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::ptr;

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE};
use windows_sys::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetExitCodeProcess, OpenProcessToken, WaitForSingleObject, INFINITE,
};
use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};

use crate::console;
use crate::paths;

/// 隐藏标记：子进程据此得知自己是被提权拉起的，需要转录输出
pub const ELEVATED_FLAG: &str = "--__elevated";

/// 隐藏参数：父进程把日志文件路径直接传给提权子进程，
/// 避免父子因 UAC 提权导致环境变量（如 LOCALAPPDATA）不同而算错路径。
pub const LOG_FLAG: &str = "--__log";

const ERROR_CANCELLED: u32 = 1223;
const SW_HIDE: i32 = 0;

fn wide(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

pub fn is_elevated() -> bool {
    unsafe {
        let mut token: HANDLE = ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut size = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut elevation as *mut _ as *mut c_void,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        );
        CloseHandle(token);
        ok != 0 && elevation.TokenIsElevated != 0
    }
}

/// 含空格的参数要加引号，否则提权后命令行会被拆错
fn quote(arg: &str) -> String {
    if arg.contains(' ') && !arg.starts_with('"') {
        format!("\"{arg}\"")
    } else {
        arg.to_string()
    }
}

/// 确保以管理员身份运行。
///
/// - 已是管理员：返回 `None`，调用方应直接执行命令本身。
/// - 不是管理员：弹 UAC 重新拉起自身，等子进程结束后把其输出搬回当前终端，
///   返回 `Some(退出码)`——表示命令已由子进程完成，调用方**不应**再执行该命令：
///   命令行模式下应以此退出码结束进程，交互控制台下应继续循环。
pub fn ensure(args: &[String]) -> Option<i32> {
    if is_elevated() {
        return None;
    }

    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(e) => {
            console::fail(&format!("无法定位自身可执行文件：{e}"));
            std::process::exit(1);
        }
    };

    let log = paths::elevation_log();
    let _ = std::fs::remove_file(&log);

    let params: String = args
        .iter()
        .map(|a| quote(a))
        .chain(std::iter::once(format!("--__log {}", quote(&log.to_string_lossy()))))
        .chain(std::iter::once(ELEVATED_FLAG.to_string()))
        .collect::<Vec<_>>()
        .join(" ");

    console::info("此操作需要管理员权限，正在请求授权...");

    let verb = wide("runas");
    let file = wide(&exe.to_string_lossy());
    let par = wide(&params);

    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.lpParameters = par.as_ptr();
    info.nShow = SW_HIDE;

    let launched = unsafe { ShellExecuteExW(&mut info) };
    if launched == 0 {
        let err = unsafe { GetLastError() };
        if err == ERROR_CANCELLED {
            // 用户在 UAC 弹窗点了「否」，属主动取消而非错误
            console::warn("已取消授权，未做任何更改。");
            return Some(0);
        }
        console::fail(&format!("提权失败（错误码 {err}）"));
        std::process::exit(1);
    }

    let code = unsafe {
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut c: u32 = 1;
        GetExitCodeProcess(info.hProcess, &mut c);
        CloseHandle(info.hProcess);
        c
    };

    // 把提权进程的输出搬回当前终端
    match std::fs::read_to_string(&log) {
        Ok(text) if !text.trim().is_empty() => print!("{text}"),
        Ok(_) => console::warn(&format!(
            "提权进程未产生输出（日志为空）：{}",
            log.display()
        )),
        Err(e) => console::warn(&format!(
            "提权进程未产生输出，且无法读取日志 {}：{e}",
            log.display()
        )),
    }
    let _ = std::fs::remove_file(&log);

    Some(code as i32)
}

/// 子进程侧：开启输出转录。日志路径由父进程通过 `--__log` 传入，
/// 保证父子使用完全相同的路径（UAC 提权后环境变量会变化）。
pub fn start_transcript(log: PathBuf) {
    match std::fs::File::create(&log) {
        Ok(f) => {
            console::tee_to(f);
            // 把 panic 也写进转录日志：否则子进程一旦 panic，父进程只会看到空日志。
            let prev = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                let _ = console::emit(&format!("提权子进程发生 panic：{info}"));
                prev(info);
            }));
            // 启动标记：用于确认子进程确实进入了转录模式（排查空日志）
            console::emit("提权子进程已启动");
        }
        Err(e) => {
            // 转录开不了就退而求其次：至少把错误打到隐藏控制台，便于排查
            eprintln!("无法创建提权转录日志 {}：{e}", log.display());
        }
    }
}
