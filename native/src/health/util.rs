// 体检的底层取数：卷、文件属性、重解析点、目录体积、JSON 读取。
// 这里只做「读」，不动任何东西。所有超时都走 Budget，宁可少扫也不卡界面。

use serde_json::Value;
use std::fs;
use std::io::Read;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

pub const INVALID_FILE_ATTRIBUTES: u32 = 0xFFFF_FFFF;
pub const ATTR_DIRECTORY: u32 = 0x10;
pub const ATTR_REPARSE: u32 = 0x400;
pub const ATTR_SYSTEM: u32 = 0x4;
pub const ATTR_HIDDEN: u32 = 0x2;
pub const ATTR_READONLY: u32 = 0x1;

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const DRIVE_REMOTE: u32 = 4;
const DRIVE_RAMDISK: u32 = 6;

const FSCTL_GET_REPARSE_POINT: u32 = 0x0009_00A8;
const FSCTL_IS_VOLUME_DIRTY: u32 = 0x0009_00EE;
const GENERIC_READ: u32 = 0x8000_0000;
const FILE_SHARE_ALL: u32 = 0x7;
const OPEN_EXISTING: u32 = 3;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
const REPARSE_TAG_SYMLINK: u32 = 0xA000_000C;

#[link(name = "kernel32")]
extern "system" {
    fn GetFileAttributesW(path: *const u16) -> u32;
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> *mut std::ffi::c_void;
    fn Process32FirstW(snapshot: *mut std::ffi::c_void, entry: *mut std::ffi::c_void) -> i32;
    fn Process32NextW(snapshot: *mut std::ffi::c_void, entry: *mut std::ffi::c_void) -> i32;
    fn GetDiskFreeSpaceExW(
        dir: *const u16,
        free_to_caller: *mut u64,
        total: *mut u64,
        free: *mut u64,
    ) -> i32;
    fn GetDriveTypeW(root: *const u16) -> u32;
    fn GetVolumeInformationW(
        root: *const u16,
        name_buf: *mut u16,
        name_size: u32,
        serial: *mut u32,
        max_component: *mut u32,
        fs_flags: *mut u32,
        fs_buf: *mut u16,
        fs_size: u32,
    ) -> i32;
    fn CreateFileW(
        path: *const u16,
        access: u32,
        share: u32,
        sa: *mut std::ffi::c_void,
        disposition: u32,
        flags: u32,
        template: *mut std::ffi::c_void,
    ) -> *mut std::ffi::c_void;
    fn DeviceIoControl(
        handle: *mut std::ffi::c_void,
        code: u32,
        in_buf: *mut std::ffi::c_void,
        in_size: u32,
        out_buf: *mut std::ffi::c_void,
        out_size: u32,
        returned: *mut u32,
        overlapped: *mut std::ffi::c_void,
    ) -> i32;
    fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
}

/// 关句柄。copy 模块也要用，所以公开。
pub fn close_handle(handle: *mut std::ffi::c_void) {
    unsafe { CloseHandle(handle) };
}

pub fn wide(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

pub fn long_path(path: &Path) -> PathBuf {
    // \\?\ 前缀让 260 字符上限失效；只对绝对路径加，避免 UNC 被写坏。
    let text = path.to_string_lossy().into_owned();
    if text.starts_with("\\\\?\\") || text.starts_with("\\\\.\\") {
        return path.to_path_buf();
    }
    if text.starts_with("\\\\") {
        return PathBuf::from(format!("\\\\?\\UNC\\{}", &text[2..]));
    }
    if text.len() >= 2 && text.as_bytes()[1] == b':' {
        return PathBuf::from(format!("\\\\?\\{text}"));
    }
    path.to_path_buf()
}

pub fn attrs(path: &Path) -> Option<u32> {
    let w = wide(&long_path(path).to_string_lossy());
    let value = unsafe { GetFileAttributesW(w.as_ptr()) };
    (value != INVALID_FILE_ATTRIBUTES).then_some(value)
}

pub fn exists(path: &Path) -> bool {
    attrs(path).is_some()
}

pub fn is_dir(path: &Path) -> bool {
    attrs(path).is_some_and(|a| a & ATTR_DIRECTORY != 0)
}

/// 存在性判断的廉价版：先挡住 UNC 路径和不存在的盘符，再落到 GetFileAttributesW。
///
/// 卸载表、App Paths、服务 ImagePath 里常有指向网络路径或已拔掉的移动盘的字符串。
/// 对这类路径直接调 GetFileAttributesW，可能一直等到 SMB 超时，单个键就能把整个
/// 模块卡到十几秒。挡掉之后「不存在」的结论依然正确：盘符不在 GetLogicalDrives
/// 里就是不可达，UNC 在只读体检里也不去碰网络（碰了会替用户拉起连接）。
pub fn quick_exists(path: &Path) -> bool {
    let text = path.to_string_lossy();
    let text = text.trim();
    if text.starts_with("\\\\") || text.starts_with("//") {
        return false;
    }
    if let Some(letter) = volume_of(path) {
        if !present_drives().contains(&letter) {
            return false;
        }
    }
    exists(path)
}

fn present_drives() -> &'static Vec<char> {
    static DRIVES: std::sync::OnceLock<Vec<char>> = std::sync::OnceLock::new();
    DRIVES.get_or_init(|| {
        (b'A'..=b'Z')
            .filter(|letter| {
                let root = format!("{}:\\", *letter as char);
                unsafe { GetDriveTypeW(wide(&root).as_ptr()) != 0 }
            })
            .map(|letter| letter as char)
            .collect()
    })
}

pub fn is_reparse(path: &Path) -> bool {
    attrs(path).is_some_and(|a| a & ATTR_REPARSE != 0)
}

pub fn is_symlink_like(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) || is_reparse(path)
}

/// 读出目录的联接/符号链接指向。读不到就返回 None，绝不猜。
pub fn link_target(path: &Path) -> Option<PathBuf> {
    if !is_reparse(path) {
        return None;
    }
    let handle = unsafe {
        CreateFileW(
            wide(&long_path(path).to_string_lossy()).as_ptr(),
            GENERIC_READ,
            FILE_SHARE_ALL,
            std::ptr::null_mut(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            std::ptr::null_mut(),
        )
    };
    if handle.is_null() {
        return None;
    }
    let mut buf = vec![0u8; 16 * 1024];
    let mut returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            handle,
            FSCTL_GET_REPARSE_POINT,
            std::ptr::null_mut(),
            0,
            buf.as_mut_ptr() as *mut std::ffi::c_void,
            buf.len() as u32,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    unsafe { CloseHandle(handle) };
    if ok == 0 || returned < 16 {
        return None;
    }
    let tag = u32::from_le_bytes(buf[0..4].try_into().ok()?);
    if tag != REPARSE_TAG_MOUNT_POINT && tag != REPARSE_TAG_SYMLINK {
        return None;
    }
    // 偏移是从 PathBuffer 起算的，PathBuffer 在结构体里位于 offset 16
    // （tag 4 + dataLen 2 + reserved 2 + 四个 USHORT）。原来写成 8 会读进字段区，
    // 表现为「名字前面多一截乱码、末尾缺几个字符」。
    const PATH_BUFFER: usize = 16;
    let subst_off = u16::from_le_bytes(buf[8..10].try_into().ok()?) as usize;
    let subst_len = u16::from_le_bytes(buf[10..12].try_into().ok()?) as usize;
    if subst_len == 0 || PATH_BUFFER + subst_off + subst_len > returned as usize {
        return None;
    }
    let raw: Vec<u16> = buf[PATH_BUFFER + subst_off..PATH_BUFFER + subst_off + subst_len]
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let text = String::from_utf16_lossy(&raw);
    let text = text.trim_start_matches("\\??\\").trim_start_matches("\\\\?\\");
    let text = text.trim_end_matches('\0');
    if text.is_empty() {
        None
    } else {
        Some(PathBuf::from(text))
    }
}

/// 路径比较（重解析点读回来的是普通路径，调用方手里常带 \\?\，直接比会假不等）
pub fn same_path(a: &Path, b: &Path) -> bool {
    fn norm(p: &Path) -> String {
        let t = long_path(p).to_string_lossy().replace('/', "\\");
        let t = t.trim_start_matches(r"\\?\").to_string();
        if t.ends_with('\\') {
            t[..t.len() - 1].to_ascii_lowercase()
        } else {
            t.to_ascii_lowercase()
        }
    }
    norm(a) == norm(b)
}

pub fn volume_of(path: &Path) -> Option<char> {    let text = path.to_string_lossy();
    if text.starts_with("\\\\") {
        return None;
    }
    let mut chars = text.chars();
    let letter = chars.next()?;
    (chars.next() == Some(':')).then(|| letter.to_ascii_uppercase())
}

pub fn drive_type(root: &Path) -> u32 {
    unsafe { GetDriveTypeW(wide(&format!("{}\\", root.to_string_lossy())).as_ptr()) }
}

pub fn is_fixed_volume(root: &Path) -> bool {
    drive_type(root) == DRIVE_FIXED
}

pub fn is_network(root: &Path) -> bool {
    drive_type(root) == DRIVE_REMOTE
}

pub fn is_removable(root: &Path) -> bool {
    matches!(drive_type(root), DRIVE_REMOVABLE | DRIVE_RAMDISK)
}

pub struct VolumeFacts {
    pub filesystem: String,
    pub label: String,
    pub serial: u32,
    pub free: u64,
    pub total: u64,
}

pub fn volume_facts(root: &Path) -> Option<VolumeFacts> {
    let root_text = format!("{}\\", root.to_string_lossy());
    let mut label = vec![0u16; 261];
    let mut fs_name = vec![0u16; 32];
    let mut serial = 0u32;
    let mut max_component = 0u32;
    let mut fs_flags = 0u32;
    let ok = unsafe {
        GetVolumeInformationW(
            wide(&root_text).as_ptr(),
            label.as_mut_ptr(),
            label.len() as u32,
            &mut serial,
            &mut max_component,
            &mut fs_flags,
            fs_name.as_mut_ptr(),
            fs_name.len() as u32,
        )
    };
    if ok == 0 {
        return None;
    }
    let (mut free_to_caller, mut total, mut free) = (0u64, 0u64, 0u64);
    let space_ok = unsafe {
        GetDiskFreeSpaceExW(
            wide(&root_text).as_ptr(),
            &mut free_to_caller,
            &mut total,
            &mut free,
        )
    };
    Some(VolumeFacts {
        filesystem: nul_trim(&fs_name),
        label: nul_trim(&label),
        serial,
        free: if space_ok == 0 { 0 } else { free },
        total: if space_ok == 0 { 0 } else { total },
    })
}

/// 卷脏标记：上次非正常关机，NTFS 还没修完。读不到就当未知。
/// 先拿卷句柄（\\.\C:），拿不到再退回目录句柄；两者都要读属性权限。
pub fn volume_dirty(root: &Path) -> Option<bool> {
    let letter = volume_of(root)?;
    let candidates = [
        format!("\\\\.\\{letter}:"),
        format!("{letter}:\\"),
    ];
    for text in candidates {
        let handle = unsafe {
            CreateFileW(
                wide(&text).as_ptr(),
                GENERIC_READ,
                FILE_SHARE_ALL,
                std::ptr::null_mut(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                std::ptr::null_mut(),
            )
        };
        if handle.is_null() {
            continue;
        }
        let mut out = [0u8; 8];
        let mut returned = 0u32;
        let ok = unsafe {
            DeviceIoControl(
                handle,
                FSCTL_IS_VOLUME_DIRTY,
                std::ptr::null_mut(),
                0,
                out.as_mut_ptr() as *mut std::ffi::c_void,
                out.len() as u32,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        unsafe { CloseHandle(handle) };
        if ok != 0 {
            return Some(out[0] != 0);
        }
    }
    None
}

pub fn logical_drives() -> Vec<String> {
    let mut out = Vec::new();
    for letter in b'A'..=b'Z' {
        let root = format!("{}:\\", letter as char);
        if unsafe { GetDriveTypeW(wide(&root).as_ptr()) } == 0 {
            continue;
        }
        out.push(format!("{}:", letter as char));
    }
    out
}

fn nul_trim(buf: &[u16]) -> String {
    let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// 扫描时间预算。整个体检不许无限跑下去。
pub struct Budget {
    deadline: Instant,
    pub truncated: bool,
}

impl Budget {
    pub fn new(ms: u64) -> Self {
        Budget {
            deadline: Instant::now() + Duration::from_millis(ms),
            truncated: false,
        }
    }

    pub fn expired(&mut self) -> bool {
        if Instant::now() >= self.deadline {
            self.truncated = true;
            true
        } else {
            false
        }
    }

    pub fn left(&self) -> Duration {
        self.deadline.saturating_duration_since(Instant::now())
    }
}

pub struct TreeSize {
    pub bytes: u64,
    pub files: u64,
    pub dirs: u64,
    pub denied: u64,
    pub truncated: bool,
}

impl TreeSize {
    pub fn empty() -> Self {
        TreeSize {
            bytes: 0,
            files: 0,
            dirs: 0,
            denied: 0,
            truncated: false,
        }
    }
}

/// 目录体积。跳过重解析点（防环），超过预算就停并置 truncated。
pub fn tree_size(path: &Path, budget: &mut Budget) -> TreeSize {
    let mut acc = TreeSize::empty();
    tree_size_into(path, budget, &mut acc, 0);
    acc
}

/// 单个目录的独立预算：一个巨型目录不能把整轮体检的时间吃光。
/// 更像是「量到限额就报已量到的部分」，并在 truncated 里说明。
pub fn size_of(path: &Path, ms: u64) -> TreeSize {
    let mut budget = Budget::new(ms);
    let mut acc = TreeSize::empty();
    tree_size_into(path, &mut budget, &mut acc, 0);
    acc
}

/// 在模块预算额度内量一个目录：上限取「单项上限」和「模块剩余时间」的较小值。
/// 不这么做的话，N 个各带 2.5 秒上限的目录能把总耗时拖成几十秒，预算形同虚设。
pub fn size_within(path: &Path, cap_ms: u64, budget: &mut Budget) -> TreeSize {
    let left = budget.left().as_millis() as u64;
    if left == 0 {
        budget.truncated = true;
        let mut acc = TreeSize::empty();
        acc.truncated = true;
        return acc;
    }
    size_of(path, cap_ms.min(left))
}

fn tree_size_into(path: &Path, budget: &mut Budget, acc: &mut TreeSize, depth: u32) {
    if depth > 32 || budget.expired() {
        acc.truncated = true;
        return;
    }
    let Ok(entries) = fs::read_dir(long_path(path)) else {
        acc.denied += 1;
        return;
    };
    for entry in entries.flatten() {
        if budget.expired() {
            acc.truncated = true;
            return;
        }
        let child = entry.path();
        let Ok(meta) = entry.metadata() else {
            acc.denied += 1;
            continue;
        };
        let attr = attrs(&child).unwrap_or(0);
        if attr & ATTR_REPARSE != 0 {
            continue;
        }
        if meta.is_dir() {
            acc.dirs += 1;
            tree_size_into(&child, budget, acc, depth + 1);
        } else if meta.is_file() {
            acc.files += 1;
            acc.bytes = acc.bytes.saturating_add(meta.len());
        }
    }
}

pub fn human(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let v = bytes as f64;
    if v >= GB {
        format!("{:.2} GB", v / GB)
    } else if v >= MB {
        format!("{:.1} MB", v / MB)
    } else if v >= KB {
        format!("{:.0} KB", v / KB)
    } else {
        format!("{bytes} B")
    }
}

pub fn read_json(path: &Path) -> Option<Value> {
    let bytes = fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn mtime(path: &Path) -> Option<SystemTime> {
    fs::metadata(long_path(path)).ok().and_then(|m| m.modified().ok())
}

pub fn describe_time(t: Option<SystemTime>) -> String {
    match t {
        Some(t) => {
            let secs = t
                .duration_since(SystemTime::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            format_epoch(secs)
        }
        None => "未知".to_string(),
    }
}

/// 不引入 chrono，本地时间换算交给系统：算出来的 UTC 与本地差放在另外的字段里说明。
pub fn format_epoch(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let (y, mo, d) = civil_from_days(days);
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{m:02}:{s:02}Z")
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// 读前 n 个字节，用来验 SQLite 头、判断缓存文件是否可读。
pub fn head_bytes(path: &Path, n: usize) -> Option<Vec<u8>> {
    let mut file = fs::File::open(long_path(path)).ok()?;
    let mut buf = vec![0u8; n];
    let read = file.read(&mut buf).ok()?;
    buf.truncate(read);
    Some(buf)
}

pub fn short(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// FNV-1a 取 8 位十六进制，用来给「按路径出现」的检查项一个稳定 id。
pub fn fnv8(text: &str) -> String {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in text.replace('/', "\\").to_lowercase().bytes() {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{:08x}", hash as u32)
}

/// 只读地跑一条系统命令。拿不到输出就返回 None，交给上层报 Unknown。
/// 带超时的外部命令。返回 (退出码, 合并输出, 是否超时被杀)。
///
/// 有些系统查询只能借外部命令做（比如 schtasks：Task Scheduler 的 COM 与
/// 任务目录对普通账户都拒绝访问），而这类命令的耗时不由我们控制。
/// 体检是「按需执行、不许无限跑」，所以给它们硬上限，超时就杀掉、答案标未知，
/// 而不是让整个扫描陪着等。
pub fn run_within(program: &str, args: &[&str], ms: u64) -> Option<(i32, String, bool)> {
    use std::io::Read;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    let mut child = Command::new(program)
        .args(args)
        .creation_flags(0x0800_0000)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + Duration::from_millis(ms);
    let mut timed_out = false;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    timed_out = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => break,
        }
    }
    let mut text = String::new();
    if let Some(out) = child.stdout.take() {
        let mut buf = Vec::new();
        let _ = std::io::BufReader::new(out).read_to_end(&mut buf);
        text.push_str(&String::from_utf8_lossy(&buf).replace('\0', ""));
    }
    if let Some(err) = child.stderr.take() {
        let mut buf = Vec::new();
        let _ = std::io::BufReader::new(err).read_to_end(&mut buf);
        text.push_str(&String::from_utf8_lossy(&buf).replace('\0', ""));
    }
    let code = child.wait().ok().and_then(|s| s.code()).unwrap_or(-1);
    Some((code, text, timed_out))
}

pub fn run(program: &str, args: &[&str]) -> Option<(i32, String)> {
    use std::os::windows::process::CommandExt;
    let output = std::process::Command::new(program)
        .args(args)
        .creation_flags(0x0800_0000)
        .output()
        .ok()?;
    let mut text = String::from_utf8_lossy(&output.stdout).replace('\0', "");
    text.push_str(&String::from_utf8_lossy(&output.stderr).replace('\0', ""));
    Some((output.status.code().unwrap_or(-1), text))
}

/// REG_MULTI_SZ → Vec<String>。winreg 的字符串取值会丢掉多串语义，只能自己解。
pub fn multi_sz(bytes: &[u8]) -> Vec<String> {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let mut out = Vec::new();
    let mut start = 0usize;
    for (i, unit) in units.iter().enumerate() {
        if *unit == 0 {
            if i > start {
                out.push(String::from_utf16_lossy(&units[start..i]));
            }
            start = i + 1;
        }
    }
    if start < units.len() {
        out.push(String::from_utf16_lossy(&units[start..]));
    }
    out.into_iter().filter(|s| !s.trim().is_empty()).collect()
}

pub fn reg_string(root: &winreg::RegKey, name: &str) -> Option<String> {
    root.get_value::<String, _>(name)
        .ok()
        .filter(|v| !v.trim().is_empty())
}

/// 取 REG_SZ / REG_EXPAND_SZ / REG_MULTI_SZ 的原文。类型不同不能混读，
/// 混读出来的空串会被当成「值不存在」，诊断就会走错路。
pub fn reg_text(root: &winreg::RegKey, name: &str) -> Option<String> {
    use winreg::enums::{REG_EXPAND_SZ, REG_MULTI_SZ, REG_SZ};
    let value = root.get_raw_value(name).ok()?;
    match value.vtype {
        REG_SZ | REG_EXPAND_SZ => {
            let units: Vec<u16> = value
                .bytes
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            let end = units.iter().position(|u| *u == 0).unwrap_or(units.len());
            let text = String::from_utf16_lossy(&units[..end]);
            (!text.trim().is_empty()).then_some(text)
        }
        REG_MULTI_SZ => {
            let list = multi_sz(&value.bytes);
            (!list.is_empty()).then(|| list.join(";"))
        }
        _ => None,
    }
}

pub fn reg_multi(root: &winreg::RegKey, name: &str) -> Vec<String> {
    use winreg::enums::REG_MULTI_SZ;
    let Ok(value) = root.get_raw_value(name) else {
        return Vec::new();
    };
    if value.vtype != REG_MULTI_SZ {
        return Vec::new();
    }
    multi_sz(&value.bytes)
}

pub fn expand_env(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('%') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let name = &after[..end];
        match std::env::var(name) {
            Ok(v) => out.push_str(&v),
            Err(_) => {
                out.push('%');
                out.push_str(name);
                out.push('%');
            }
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// 一次快照拿全部进程名（小写）。比 sysinfo::new_all() 快两个数量级：
/// 后者每次要读全部进程的 CPU/内存，几百毫秒起步；这里只有一次 Toolhelp 快照。
pub fn process_id_names() -> Vec<(u32, String)> {
    #[repr(C)]
    struct Entry {
        size: u32,
        usage: u32,
        pid: u32,
        heap: *mut std::ffi::c_void,
        module: u32,
        threads: u32,
        parent: u32,
        prio_class: i32,
        // 这里只有 9 个 DWORD 到 dwFlags 为止，再多一个字段 szExeFile 就会
        // 整体后移 4 字节，读出来的进程名前面会少两个字符
        // （explorer.exe 读成 plorer.exe）。按 PROCESSENTRY32W 原样排。
        flags: u32,
        exe: [u16; 260],
    }
    let mut out = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(2, 0); // TH32CS_SNAPPROCESS
        if snap.is_null() || snap as isize == -1 {
            return out;
        }
        let mut entry: Entry = std::mem::zeroed();
        entry.size = std::mem::size_of::<Entry>() as u32;
        if Process32FirstW(snap, (&mut entry) as *mut Entry as *mut std::ffi::c_void) != 0 {
            loop {
                let mut text = String::new();
                for ch in entry.exe.iter() {
                    if *ch == 0 {
                        break;
                    }
                    text.push(char::from_u32(*ch as u32).unwrap_or('?'));
                }
                out.push((entry.pid, text.to_lowercase()));
                entry.size = std::mem::size_of::<Entry>() as u32;
                if Process32NextW(snap, (&mut entry) as *mut Entry as *mut std::ffi::c_void) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    out
}

pub fn process_names() -> Vec<String> {
    process_id_names().into_iter().map(|(_, name)| name).collect()
}

/// 只读判断：当前令牌里的 Administrators 组是否启用。不做任何提权动作。
pub fn is_elevated() -> bool {
    // 只看令牌里的 Administrators 组是否启用，不做提权动作。
    #[link(name = "advapi32")]
    extern "system" {
        fn CheckTokenMembership(token: *mut std::ffi::c_void, sid: *mut u8, is_member: *mut i32) -> i32;
    }
    #[link(name = "advapi32")]
    extern "system" {
        fn AllocateAndInitializeSid(
            identifier_authority: *mut u8,
            sub_authority_count: u8,
            sub0: u32,
            sub1: u32,
            sub2: u32,
            sub3: u32,
            sub4: u32,
            sub5: u32,
            sub6: u32,
            sub7: u32,
            sid: *mut *mut u8,
        ) -> i32;
        fn FreeSid(sid: *mut u8) -> *mut u8;
    }
    let mut authority = [0u8; 6];
    authority[0] = 6; // SECURITY_NT_AUTHORITY
    let mut sid: *mut u8 = std::ptr::null_mut();
    let ok = unsafe { AllocateAndInitializeSid(authority.as_mut_ptr(), 2, 32, 0, 0, 0, 0, 0, 0, 0, &mut sid) };
    if ok == 0 {
        return false;
    }
    let mut member = 0i32;
    let ok2 = unsafe { CheckTokenMembership(std::ptr::null_mut(), sid, &mut member) };
    unsafe { FreeSid(sid) };
    ok2 != 0 && member != 0
}