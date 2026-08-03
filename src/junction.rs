//! Junction（目录联接）的创建与读取。
//!
//! 见 ADR-0008：标准库的 `symlink_dir` 创建的是符号链接，需要管理员权限，
//! 因此这里直接用 `DeviceIoControl` 操作重解析点。这是整个工具免管理员的关键。

use std::ffi::c_void;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::ptr;

use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;

const FSCTL_SET_REPARSE_POINT: u32 = 0x0009_00A4;
const FSCTL_GET_REPARSE_POINT: u32 = 0x0009_00A8;

const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
const MAX_REPARSE_SIZE: usize = 16 * 1024;

/// NT 命名空间前缀。重解析点内部存的是 `\??\C:\...`，展示前须剥离。
const NT_PREFIX: &str = r"\??\";

/// `C:\jdk` 位置上实际存在的东西。区分这几种状态是安全红线所在：
/// 真实目录绝不能删（见 ADR-0004）。
#[derive(Debug, PartialEq, Eq)]
pub enum LinkKind {
    /// 路径不存在
    Missing,
    /// 是 Junction，附带其指向的目标
    Junction(PathBuf),
    /// 是普通真实目录——可能装着用户数据，禁止删除
    RealDir,
    /// 是文件，或其他类型的重解析点（如符号链接）
    Other,
}

fn wide(s: &Path) -> Vec<u16> {
    s.as_os_str().encode_wide().chain(Some(0)).collect()
}

struct Handle(*mut c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

fn open_reparse(path: &Path, write: bool) -> io::Result<Handle> {
    let access = if write {
        GENERIC_READ | GENERIC_WRITE
    } else {
        GENERIC_READ
    };
    let h = unsafe {
        CreateFileW(
            wide(path).as_ptr(),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            ptr::null_mut(),
        )
    };
    if h == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    Ok(Handle(h))
}

/// 判定路径上是什么。任何删除操作前都必须先调用它。
pub fn inspect(path: &Path) -> LinkKind {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(_) => return LinkKind::Missing,
    };
    // 不能用 `meta.is_dir()`：Rust 把重解析点归类为 symlink，对 Junction 返回 false。
    // 必须直接看 Windows 的原始属性位。
    let attrs = meta.file_attributes();
    if attrs & FILE_ATTRIBUTE_DIRECTORY == 0 {
        return LinkKind::Other;
    }
    if attrs & FILE_ATTRIBUTE_REPARSE_POINT == 0 {
        return LinkKind::RealDir;
    }
    match read_target(path) {
        Ok(t) => LinkKind::Junction(t),
        // 是重解析点但不是 mount point（例如目录符号链接），不归本工具管
        Err(_) => LinkKind::Other,
    }
}

/// 读取 Junction 指向的目标路径
pub fn read_target(path: &Path) -> io::Result<PathBuf> {
    let h = open_reparse(path, false)?;
    let mut buf = vec![0u8; MAX_REPARSE_SIZE];
    let mut returned: u32 = 0;

    let ok = unsafe {
        DeviceIoControl(
            h.0,
            FSCTL_GET_REPARSE_POINT,
            ptr::null(),
            0,
            buf.as_mut_ptr() as *mut c_void,
            buf.len() as u32,
            &mut returned,
            ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }

    let tag = u32::from_le_bytes(buf[0..4].try_into().unwrap());
    if tag != IO_REPARSE_TAG_MOUNT_POINT {
        return Err(io::Error::other("不是 Junction"));
    }

    let sub_offset = u16::from_le_bytes(buf[8..10].try_into().unwrap()) as usize;
    let sub_len = u16::from_le_bytes(buf[10..12].try_into().unwrap()) as usize;

    // PathBuffer 从整个结构的第 16 字节开始
    let start = 16 + sub_offset;
    let units: Vec<u16> = buf[start..start + sub_len]
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let s = std::ffi::OsString::from_wide(&units)
        .to_string_lossy()
        .into_owned();

    Ok(PathBuf::from(s.strip_prefix(NT_PREFIX).unwrap_or(&s)))
}

/// 创建 Junction。`link` 必须不存在，`target` 必须是已存在的本地目录。
pub fn create(link: &Path, target: &Path) -> io::Result<()> {
    // Junction 必须先有一个空目录承载重解析点
    std::fs::create_dir(link)?;

    // 出错时清掉刚建的空目录，不留残骸
    match write_reparse(link, target) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = std::fs::remove_dir(link);
            Err(e)
        }
    }
}

fn write_reparse(link: &Path, target: &Path) -> io::Result<()> {
    // 目标必须是绝对路径，否则重解析点指向不确定。
    // 这里刻意不用 canonicalize——它会解析掉路径中所有的链接，
    // 使 Junction 指向解析后的真实位置而非用户指定的位置。
    let target = std::path::absolute(target)?;
    let target = target.to_string_lossy();
    let plain = target.strip_prefix(r"\\?\").unwrap_or(&target);
    let substitute = format!("{NT_PREFIX}{plain}");

    let sub: Vec<u16> = substitute.encode_utf16().collect();
    let print: Vec<u16> = plain.encode_utf16().collect();

    let sub_bytes = sub.len() * 2;
    let print_bytes = print.len() * 2;
    // 两个名字各自带一个 NUL 结尾
    let path_bytes = sub_bytes + 2 + print_bytes + 2;
    // 4 个 WORD 的偏移字段 + 路径区
    let data_len = 8 + path_bytes;

    let mut buf = vec![0u8; 8 + data_len];
    buf[0..4].copy_from_slice(&IO_REPARSE_TAG_MOUNT_POINT.to_le_bytes());
    buf[4..6].copy_from_slice(&(data_len as u16).to_le_bytes());
    // 6..8 Reserved = 0
    buf[8..10].copy_from_slice(&0u16.to_le_bytes()); // SubstituteNameOffset
    buf[10..12].copy_from_slice(&(sub_bytes as u16).to_le_bytes());
    buf[12..14].copy_from_slice(&((sub_bytes + 2) as u16).to_le_bytes()); // PrintNameOffset
    buf[14..16].copy_from_slice(&(print_bytes as u16).to_le_bytes());

    let mut p = 16;
    for u in &sub {
        buf[p..p + 2].copy_from_slice(&u.to_le_bytes());
        p += 2;
    }
    p += 2; // substitute 的 NUL
    for u in &print {
        buf[p..p + 2].copy_from_slice(&u.to_le_bytes());
        p += 2;
    }

    let h = open_reparse(link, true)?;
    let mut returned: u32 = 0;
    let ok = unsafe {
        DeviceIoControl(
            h.0,
            FSCTL_SET_REPARSE_POINT,
            buf.as_ptr() as *const c_void,
            buf.len() as u32,
            ptr::null_mut(),
            0,
            &mut returned,
            ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// 删除 Junction 本身。删的是链接，不动目标目录。
/// 调用前必须已用 `inspect` 确认是 Junction。
pub fn remove(link: &Path) -> io::Result<()> {
    std::fs::remove_dir(link)
}
