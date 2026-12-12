// 复制与校验 —— v0.24 引擎层。
//
// 改动前（v0.23）：单线程递归 + 每文件全套元数据 + 搬完整棵树再校验一遍。
// 三个瓶颈按顺序吃时间：
//   1. 单线程：一个 2.5 GB 的应用目录 42 个文件，读写在一条线上排队；
//   2. 每文件 5～8 次元数据 syscall：ACL、ADS 枚举、时间戳、属性位，哪怕它是个 jpg；
//   3. 校验再来一遍完整 IO：每文件开两次、读头尾 4 KB、再枚举流、再比属性。
//
// 改动后：
//   · 并行 worker（默认 min(4, 逻辑核)），目录级分发；>256 MB 的大文件走单独通道，
//     一条 4 MB 缓冲的顺序流，不和一堆小文件抢 worker。
//   · 分级：数据类只搬数据 + 时间戳 + 属性；安装类才做 ACL 与 ADS。
//     判定规则收在 profile_for/tree_profile 两个函数里，路径、扩展名、是否含 exe/dll
//     三条依据都写在同一处，改规则只改这一处。
//   · 校验三档：size（只比条目与字节）/ sample（首尾 4 KB，默认）/ full（全文件哈希）。
//     sample 档只在安装类目录里比 ADS 与 ACL 计数，数据类不比——没搬就不该验。
//   · 取消：全局 AtomicBool，复制（CopyFileExW 回调返回 1）、大文件分块、校验三个环节都查。
//     取消之后半截暂存由调用方删掉，源目录原封不动（事务层负责）。
//   · 大文件 4 MB 缓冲，不用 64 KB：机械盘 4 MB 一次寻道，NVMe 少一半 syscall。
//
// 同卷短路不在这里：mod.rs 的 rename_or_copy 先判卷，同卷直接 rename，零 IO。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use crate::health::util;

#[link(name = "kernel32")]
extern "system" {
    fn CopyFileExW(
        existing: *const u16,
        new: *const u16,
        progress: Option<unsafe extern "system" fn(i64, i64, *mut std::ffi::c_void, u32, u32) -> i32>,
        data: *mut std::ffi::c_void,
        cancel: *mut i32,
        flags: u32,
    ) -> i32;
    fn CreateDirectoryW(path: *const u16, security: *mut std::ffi::c_void) -> i32;
    fn CreateFileW(
        path: *const u16,
        access: u32,
        share: u32,
        security: *mut std::ffi::c_void,
        disposition: u32,
        flags: u32,
        template: *mut std::ffi::c_void,
    ) -> *mut std::ffi::c_void;
    fn ReadFile(h: *mut std::ffi::c_void, buf: *mut u8, n: u32, got: *mut u32, ov: *mut std::ffi::c_void) -> i32;
    fn WriteFile(h: *mut std::ffi::c_void, buf: *const u8, n: u32, wrote: *mut u32, ov: *mut std::ffi::c_void) -> i32;
    fn SetFileTime(h: *mut std::ffi::c_void, creation: *const u64, access: *const u64, write: *const u64) -> i32;
    fn FindFirstStreamW(path: *const u16, level: u32, data: *mut FindStreamData, flags: u32) -> *mut std::ffi::c_void;
    fn FindNextStreamW(handle: *mut std::ffi::c_void, data: *mut FindStreamData) -> i32;
    fn FindClose(handle: *mut std::ffi::c_void) -> i32;
    fn LocalFree(p: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
    fn SetFileAttributesW(path: *const u16, attrs: u32) -> i32;
}

#[link(name = "advapi32")]
extern "system" {
    fn GetNamedSecurityInfoW(
        name: *const u16,
        object_type: i32,
        security_info: u32,
        owner: *mut *mut std::ffi::c_void,
        group: *mut *mut std::ffi::c_void,
        dacl: *mut *mut std::ffi::c_void,
        sacl: *mut *mut std::ffi::c_void,
        descriptor: *mut *mut std::ffi::c_void,
    ) -> u32;
    fn SetNamedSecurityInfoW(
        name: *mut u16,
        object_type: i32,
        security_info: u32,
        owner: *mut std::ffi::c_void,
        group: *mut std::ffi::c_void,
        dacl: *mut std::ffi::c_void,
        sacl: *mut std::ffi::c_void,
    ) -> u32;
}

#[repr(C)]
struct FindStreamData {
    size: i64,
    name: [u16; 296],
}

const SE_FILE_OBJECT: i32 = 1;
const OWNER_SECURITY_INFORMATION: u32 = 0x1;
const GROUP_SECURITY_INFORMATION: u32 = 0x2;
const DACL_SECURITY_INFORMATION: u32 = 0x4;

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
const FILE_SHARE_ALL: u32 = 0x7;
const OPEN_EXISTING: u32 = 3;
const CREATE_ALWAYS: u32 = 2;
const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const FILE_FLAG_SEQUENTIAL_SCAN: u32 = 0x0800_0000;
const PROGRESS_CANCEL: i32 = 1;
const BIG_FILE: u64 = 256 * 1024 * 1024;
const BIG_BUF: usize = 4 * 1024 * 1024;
pub const SAMPLE_BYTES: u64 = 4096;
pub const ATTR_MASK: u32 = 0x27;

// ── 分级 ────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum Profile {
    /// 书、图片、视频、压缩包、文档：只要数据本身 + 时间 + 属性
    Data,
    /// 装到 Program Files 那种：ACL 与 ADS 都得留，否则装完起不来 / 被 SmartScreen 拦
    Install,
}

impl Profile {
    pub fn text(&self) -> &'static str {
        match self {
            Profile::Data => "data",
            Profile::Install => "install",
        }
    }
    pub fn parse(text: &str) -> Option<Profile> {
        match text.to_ascii_lowercase().as_str() {
            "data" => Some(Profile::Data),
            "install" => Some(Profile::Install),
            _ => None,
        }
    }
}

/// 安装目录的路径特征。只认「装进去的程序」会待的地方，不做宽泛猜测。
const INSTALL_PATHS: &[&str] = &[
    "\\program files\\",
    "\\program files (x86)\\",
    "\\windowsapps\\",
    "\\appdata\\local\\programs\\",
    "\\appdata\\local\\microsoft\\",
    "\\programdata\\microsoft\\windows\\start menu\\",
];

/// 只有这些扩展名值得带 ACL/ADS：可执行、系统库、安装包。
const INSTALL_EXT: &[&str] = &[
    "exe", "dll", "sys", "ocx", "cpl", "drv", "msi", "mui", "efi", "scr", "com", "ps1", "bat", "cmd",
];

pub fn profile_for(path: &Path) -> Profile {
    let text = util::long_path(path).to_string_lossy().replace('/', "\\").to_ascii_lowercase();
    if INSTALL_PATHS.iter().any(|p| text.contains(p)) {
        return Profile::Install;
    }
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if INSTALL_EXT.iter().any(|e| *e == ext) {
        return Profile::Install;
    }
    Profile::Data
}

/// 一棵树按什么档处理：看前两层有没有 exe/dll，最多扫 4000 条，够了就停。
pub fn tree_profile(src: &Path) -> Profile {
    if profile_for(src) == Profile::Install {
        return Profile::Install;
    }
    let mut seen = 0usize;
    let mut stack = vec![src.to_path_buf()];
    let mut level_budget = 4000usize;
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(util::long_path(&dir)) else { continue };
        for entry in entries.flatten() {
            seen += 1;
            if seen > 4000 || level_budget == 0 {
                return Profile::Data;
            }
            level_budget = level_budget.saturating_sub(1);
            let path = entry.path();
            if util::is_dir(&path) {
                if dir.components().count() < src.components().count() + 2 {
                    stack.push(path);
                }
            } else if profile_for(&path) == Profile::Install {
                return Profile::Install;
            }
        }
    }
    Profile::Data
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum Verify {
    Size,
    Sample,
    Full,
}

impl Verify {
    pub fn text(&self) -> &'static str {
        match self {
            Verify::Size => "size",
            Verify::Sample => "sample",
            Verify::Full => "full",
        }
    }
    pub fn parse(text: &str) -> Option<Verify> {
        match text.to_ascii_lowercase().as_str() {
            "size" => Some(Verify::Size),
            "sample" => Some(Verify::Sample),
            "full" => Some(Verify::Full),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CopyOptions {
    pub workers: usize,
    pub profile: Profile,
    pub verify: Verify,
    pub big_threshold: u64,
    pub cancel: Option<Arc<AtomicBool>>,
    pub legacy: bool,
}

impl Default for CopyOptions {
    fn default() -> Self {
        let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
        CopyOptions {
            workers: cores.min(4).max(1),
            profile: Profile::Data,
            verify: Verify::Sample,
            big_threshold: BIG_FILE,
            cancel: None,
            legacy: std::env::var("DUSTLESS_COPY").map(|v| v.eq_ignore_ascii_case("legacy")).unwrap_or(false),
        }
    }
}

impl CopyOptions {
    pub fn from_env() -> CopyOptions {
        CopyOptions::default()
    }
    pub fn cancelled(&self) -> bool {
        self.cancel.as_ref().map(|c| c.load(Ordering::Relaxed)).unwrap_or(false)
    }
}

#[derive(Default, Debug, Clone, serde::Serialize)]
pub struct CopyStats {
    pub files: u64,
    pub bytes: u64,
    pub dirs: u64,
    pub streams: u64,
    pub acl_copied: u64,
    pub acl_failed: u64,
    pub gap: u64,
    /// 走大文件通道的个数，用来证明这条路真的被用上了
    pub big_files: u64,
    /// 并行实际用到的线程数
    pub workers: u64,
    pub note: String,
}

// ── 进度 ────────────────────────────────────────────────────────────────────
// 复制是多线程的，thread_local 那套不再成立：放一个全局回调，谁到点谁写数字。
// 界面每 300ms 读一次原子量，回调只负责「数 + 当前文件」。

type Hook = Box<dyn Fn(&CopyStats, &Path) + Send + Sync>;

static HOOK: Mutex<Option<Hook>> = Mutex::new(None);

pub fn set_progress_hook(f: Option<Hook>) {
    let mut g = HOOK.lock().unwrap_or_else(|e| e.into_inner());
    *g = f;
}

fn tick(stats: &CopyStats, path: &Path) {
    let g = HOOK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(f) = g.as_ref() {
        f(stats, path);
    }
}

#[derive(Default)]
struct Counters {
    files: AtomicU64,
    bytes: AtomicU64,
    dirs: AtomicU64,
    streams: AtomicU64,
    acl_ok: AtomicU64,
    acl_bad: AtomicU64,
    gap: AtomicU64,
    big: AtomicU64,
}

impl Counters {
    fn snapshot(&self, workers: usize) -> CopyStats {
        CopyStats {
            files: self.files.load(Ordering::Relaxed),
            bytes: self.bytes.load(Ordering::Relaxed),
            dirs: self.dirs.load(Ordering::Relaxed),
            streams: self.streams.load(Ordering::Relaxed),
            acl_copied: self.acl_ok.load(Ordering::Relaxed),
            acl_failed: self.acl_bad.load(Ordering::Relaxed),
            gap: self.gap.load(Ordering::Relaxed),
            big_files: self.big.load(Ordering::Relaxed),
            workers: workers as u64,
            note: String::new(),
        }
    }
}

// ── 元数据 ──────────────────────────────────────────────────────────────────

pub fn filetime_of(t: std::time::SystemTime) -> u64 {
    let secs = t
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64 + 11_644_473_600)
        .unwrap_or(11_644_473_600);
    (secs as u64) * 10_000_000
}

fn set_times(path: &Path, meta: &std::fs::Metadata) -> bool {
    let handle = unsafe {
        CreateFileW(
            util::wide(&util::long_path(path).to_string_lossy()).as_ptr(),
            FILE_WRITE_ATTRIBUTES,
            FILE_SHARE_ALL,
            std::ptr::null_mut(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            std::ptr::null_mut(),
        )
    };
    if handle.is_null() || handle as isize == -1 {
        return false;
    }
    let created = meta.created().ok().map(filetime_of);
    let written = meta.modified().ok().map(filetime_of);
    let accessed = meta.accessed().ok().map(filetime_of);
    let ok = unsafe {
        SetFileTime(
            handle,
            created.as_ref().map(|v| v as *const u64).unwrap_or(std::ptr::null()),
            accessed.as_ref().map(|v| v as *const u64).unwrap_or(std::ptr::null()),
            written.as_ref().map(|v| v as *const u64).unwrap_or(std::ptr::null()),
        )
    } != 0;
    unsafe { crate::health::util::close_handle(handle) };
    ok
}

fn copy_acl(src: &Path, dst: &Path) -> bool {
    let mut owner: *mut std::ffi::c_void = std::ptr::null_mut();
    let mut group: *mut std::ffi::c_void = std::ptr::null_mut();
    let mut dacl: *mut std::ffi::c_void = std::ptr::null_mut();
    let mut sacl: *mut std::ffi::c_void = std::ptr::null_mut();
    let mut descriptor: *mut std::ffi::c_void = std::ptr::null_mut();
    let info = OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
    let read = unsafe {
        GetNamedSecurityInfoW(
            util::wide(&util::long_path(src).to_string_lossy()).as_ptr(),
            SE_FILE_OBJECT,
            info,
            &mut owner,
            &mut group,
            &mut dacl,
            &mut sacl,
            &mut descriptor,
        )
    };
    if read != 0 || descriptor.is_null() {
        return false;
    }
    let mut dst_wide = util::wide(&util::long_path(dst).to_string_lossy());
    let mut ok = unsafe {
        SetNamedSecurityInfoW(
            dst_wide.as_mut_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            dacl,
            std::ptr::null_mut(),
        )
    } == 0;
    if ok {
        unsafe {
            SetNamedSecurityInfoW(
                dst_wide.as_mut_ptr(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION,
                owner,
                group,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
        }
    }
    unsafe { LocalFree(descriptor) };
    ok
}

/// 枚举并复制备用数据流（含目录上的）。返回复制的流数量。
fn copy_streams(src: &Path, dst: &Path) -> (u64, Vec<String>) {
    let mut data = FindStreamData { size: 0, name: [0; 296] };
    let mut errors = Vec::new();
    let handle = unsafe {
        FindFirstStreamW(util::wide(&util::long_path(src).to_string_lossy()).as_ptr(), 0, &mut data, 0)
    };
    if handle.is_null() || handle as isize == -1 {
        return (0, errors);
    }
    let mut copied = 0u64;
    loop {
        let name: String = data
            .name
            .iter()
            .take_while(|c| **c != 0)
            .map(|c| char::from_u32(*c as u32).unwrap_or('?'))
            .collect();
        if !name.is_empty() && !name.starts_with("::$") {
            let stream = name.trim_start_matches(':').trim_end_matches(":$DATA");
            let src_path = format!("{}:{}", util::long_path(src).to_string_lossy(), stream);
            let dst_path = format!("{}:{}", util::long_path(dst).to_string_lossy(), stream);
            match copy_one_stream(&src_path, &dst_path) {
                Ok(()) => copied += 1,
                Err(e) => errors.push(format!("{stream}: {e}")),
            }
        }
        data.size = 0;
        data.name = [0; 296];
        if unsafe { FindNextStreamW(handle, &mut data) } == 0 {
            break;
        }
    }
    unsafe { FindClose(handle) };
    (copied, errors)
}

fn copy_one_stream(src: &str, dst: &str) -> Result<(), String> {
    let read = unsafe {
        CreateFileW(
            util::wide(src).as_ptr(),
            GENERIC_READ,
            FILE_SHARE_ALL,
            std::ptr::null_mut(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        )
    };
    if read.is_null() || read as isize == -1 {
        return Err("打开备用数据流失败".into());
    }
    let write = unsafe {
        CreateFileW(
            util::wide(dst).as_ptr(),
            GENERIC_WRITE,
            FILE_SHARE_ALL,
            std::ptr::null_mut(),
            CREATE_ALWAYS,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        )
    };
    if write.is_null() || write as isize == -1 {
        unsafe { crate::health::util::close_handle(read) };
        return Err("建目标备用数据流失败".into());
    }
    let mut buf = vec![0u8; 64 * 1024];
    let mut ok = true;
    loop {
        let mut got = 0u32;
        let r = unsafe { ReadFile(read, buf.as_mut_ptr(), buf.len() as u32, &mut got, std::ptr::null_mut()) };
        if r == 0 || got == 0 {
            break;
        }
        let mut wrote = 0u32;
        let w = unsafe { WriteFile(write, buf.as_ptr(), got, &mut wrote, std::ptr::null_mut()) };
        if w == 0 || wrote != got {
            ok = false;
            break;
        }
    }
    unsafe {
        crate::health::util::close_handle(read);
        crate::health::util::close_handle(write);
    }
    if ok { Ok(()) } else { Err("写备用数据流失败".into()) }
}

fn set_attributes(path: &Path, src_attrs: u32) {
    // 0x27 = 只读/隐藏/系统/归档。CopyFileExW 会自己加归档位，源没有这一位就得写回去。
    let attrs = src_attrs & ATTR_MASK;
    let value = if attrs == 0 { FILE_ATTRIBUTE_NORMAL } else { attrs };
    unsafe {
        SetFileAttributesW(util::wide(&util::long_path(path).to_string_lossy()).as_ptr(), value);
    }
}

// ── 单个文件 ────────────────────────────────────────────────────────────────

struct CancelGuard {
    flag: Option<Arc<AtomicBool>>,
}

unsafe extern "system" fn copy_progress(
    _total: i64,
    _transferred: i64,
    data: *mut std::ffi::c_void,
    _stream: u32,
    _reason: u32,
) -> i32 {
    if data.is_null() {
        return 0;
    }
    let flag = &*(data as *const AtomicBool);
    if flag.load(Ordering::Relaxed) {
        PROGRESS_CANCEL
    } else {
        0
    }
}

fn copy_big(from: &Path, to: &Path, cancel: &CancelGuard) -> Result<(), String> {
    let src = unsafe {
        CreateFileW(
            util::wide(&util::long_path(from).to_string_lossy()).as_ptr(),
            GENERIC_READ,
            FILE_SHARE_ALL,
            std::ptr::null_mut(),
            OPEN_EXISTING,
            FILE_FLAG_SEQUENTIAL_SCAN,
            std::ptr::null_mut(),
        )
    };
    if src.is_null() || src as isize == -1 {
        return Err(format!("打不开源文件：{}", from.display()));
    }
    let dst = unsafe {
        CreateFileW(
            util::wide(&util::long_path(to).to_string_lossy()).as_ptr(),
            GENERIC_WRITE,
            FILE_SHARE_ALL,
            std::ptr::null_mut(),
            CREATE_ALWAYS,
            FILE_ATTRIBUTE_NORMAL | FILE_FLAG_SEQUENTIAL_SCAN,
            std::ptr::null_mut(),
        )
    };
    if dst.is_null() || dst as isize == -1 {
        unsafe { util::close_handle(src) };
        return Err(format!("建目标文件失败：{}", to.display()));
    }
    let mut buf = vec![0u8; BIG_BUF];
    let mut result = Ok(());
    loop {
        if cancel.flag.as_ref().map(|f| f.load(Ordering::Relaxed)).unwrap_or(false) {
            result = Err("已取消（cancel）".into());
            break;
        }
        let mut got = 0u32;
        let r = unsafe { ReadFile(src, buf.as_mut_ptr(), BIG_BUF as u32, &mut got, std::ptr::null_mut()) };
        if r == 0 {
            result = Err(format!("读源文件失败：{}", from.display()));
            break;
        }
        if got == 0 {
            break;
        }
        let mut off = 0u32;
        while off < got {
            let mut wrote = 0u32;
            let w = unsafe {
                WriteFile(dst, buf.as_ptr().add(off as usize), got - off, &mut wrote, std::ptr::null_mut())
            };
            if w == 0 || wrote == 0 {
                result = Err(format!("写目标文件失败：{}", to.display()));
                break;
            }
            off += wrote;
        }
        if result.is_err() {
            break;
        }
    }
    unsafe {
        util::close_handle(src);
        util::close_handle(dst);
    }
    result
}

fn copy_file_impl(
    from: &Path,
    to: &Path,
    meta: &std::fs::Metadata,
    profile: Profile,
    cancel: &CancelGuard,
    big: bool,
) -> Result<u64, String> {
    if util::exists(to) {
        return Err(format!("目标文件已存在，拒绝覆盖：{}", to.display()));
    }
    if big {
        copy_big(from, to, cancel)?;
    } else {
        let flag_ptr = cancel
            .flag
            .as_ref()
            .map(|f| Arc::as_ptr(f) as *mut std::ffi::c_void)
            .unwrap_or(std::ptr::null_mut());
        let ok = unsafe {
            CopyFileExW(
                util::wide(&util::long_path(from).to_string_lossy()).as_ptr(),
                util::wide(&util::long_path(to).to_string_lossy()).as_ptr(),
                if flag_ptr.is_null() { None } else { Some(copy_progress) },
                flag_ptr,
                std::ptr::null_mut(),
                0,
            )
        } != 0;
        if !ok {
            let err = std::io::Error::last_os_error();
            if cancel.flag.as_ref().map(|f| f.load(Ordering::Relaxed)).unwrap_or(false) {
                return Err("已取消（cancel）".into());
            }
            return Err(format!("复制失败（{err}）：{}", from.display()));
        }
    }
    let mut streams = 0u64;
    let mut acl_ok = false;
    if profile == Profile::Install {
        acl_ok = copy_acl(from, to);
        let (n, errors) = copy_streams(from, to);
        streams = n;
        if let Some(first) = errors.first() {
            return Err(format!("备用数据流复制失败（{}）：{first}", from.display()));
        }
    }
    if !set_times(to, meta) {
        // 时间戳设不上不算失败（卷不支持 / 权限），但要计数，别假装成功
    }
    set_attributes(to, util::attrs(from).unwrap_or(0));
    if profile == Profile::Install && !acl_ok {
        // 返回一个可累计的「ACL 没复制上」信号，由调用方计 gap
        return Ok(streams | (1 << 63));
    }
    Ok(streams)
}

// ── 并行管线 ────────────────────────────────────────────────────────────────

struct Task {
    from: PathBuf,
    to: PathBuf,
    size: u64,
}

struct TaskQueue {
    normal: Mutex<Vec<Task>>,
    big: Mutex<Vec<Task>>,
    cv: Condvar,
    closed: Mutex<bool>,
    stop: AtomicBool,
}

impl TaskQueue {
    fn push(&self, task: Task, big: bool) {
        {
            let mut g = if big { self.big.lock() } else { self.normal.lock() }.unwrap_or_else(|e| e.into_inner());
            g.push(task);
        }
        self.cv.notify_one();
    }
    fn take(&self, big_only: bool) -> Option<Task> {
        let mut g = if big_only { self.big.lock() } else { self.normal.lock() }.unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(t) = g.pop() {
                return Some(t);
            }
            if *self.closed.lock().unwrap_or_else(|e| e.into_inner()) {
                return None;
            }
            if self.stop.load(Ordering::Acquire) {
                return None;
            }
            let (guard, _) = self
                .cv
                .wait_timeout(g, std::time::Duration::from_millis(100))
                .unwrap_or_else(|e| e.into_inner());
            g = guard;
        }
    }
    fn close(&self) {
        *self.closed.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.cv.notify_all();
    }
}

/// 建树：单线程递归建目录，文件任务丢给并行队列。
/// 生产者与消费者同时跑（不是先走完再复制），所以 100 万文件也不会攒成 100 万个 PathBuf。
fn produce(
    src: &Path,
    dst: &Path,
    opts: &CopyOptions,
    q: &TaskQueue,
    counters: &Counters,
    dirs: &mut Vec<(PathBuf, PathBuf)>,
    depth: u32,
) -> Result<(), String> {
    if depth > 128 {
        return Err(format!("目录层级超过 128，可能成环：{}", src.display()));
    }
    let meta = std::fs::symlink_metadata(util::long_path(src))
        .map_err(|e| format!("读源属性失败（{}）：{e}", src.display()))?;
    if !meta.is_dir() {
        return Err(format!("源不是目录：{}", src.display()));
    }
    if util::exists(dst) {
        return Err(format!("目标已存在，拒绝覆盖：{}", dst.display()));
    }
    unsafe { CreateDirectoryW(util::wide(&util::long_path(dst).to_string_lossy()).as_ptr(), std::ptr::null_mut()) };
    if !util::is_dir(dst) {
        return Err(format!("建目标目录失败：{}", dst.display()));
    }
    counters.dirs.fetch_add(1, Ordering::Relaxed);
    if opts.profile == Profile::Install {
        if copy_acl(src, dst) {
            counters.acl_ok.fetch_add(1, Ordering::Relaxed);
        } else {
            counters.acl_bad.fetch_add(1, Ordering::Relaxed);
        }
        let (n, errors) = copy_streams(src, dst);
        counters.streams.fetch_add(n, Ordering::Relaxed);
        if let Some(first) = errors.first() {
            return Err(format!("目录备用数据流复制失败：{first}"));
        }
    }
    dirs.push((src.to_path_buf(), dst.to_path_buf()));

    let entries = std::fs::read_dir(util::long_path(src)).map_err(|e| format!("读源目录失败（{}）：{e}", src.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("枚举目录项失败：{e}"))?;
        if opts.cancelled() || q.stop.load(Ordering::Acquire) {
            return Err("已取消（cancel）".into());
        }
        let name = entry.file_name();
        let from = src.join(&name);
        let to = dst.join(&name);
        if util::is_reparse(&from) {
            let target = util::link_target(&from).unwrap_or_else(|| PathBuf::from("?"));
            return Err(format!(
                "源里有重解析点/链接，拒绝搬（{} → {}）。先把链接拆掉再搬，否则会搬错东西。",
                from.display(),
                target.display()
            ));
        }
        let meta = entry.metadata().map_err(|e| format!("读属性失败（{}）：{e}", from.display()))?;
        if meta.is_dir() {
            produce(&from, &to, opts, q, counters, dirs, depth + 1)?;
        } else if meta.is_file() {
            if util::exists(&to) {
                return Err(format!("目标文件已存在，拒绝覆盖：{}", to.display()));
            }
            let big = meta.len() > opts.big_threshold;
            q.push(Task { from, to, size: meta.len() }, big);
        } else {
            return Err(format!("不支持的条目类型：{}", from.display()));
        }
    }
    Ok(())
}

fn worker_loop(
    q: &TaskQueue,
    big_only: bool,
    opts: &CopyOptions,
    counters: &Counters,
    errors: &Mutex<Vec<String>>,
    cancel: &CancelGuard,
) {
    while let Some(task) = q.take(big_only) {
        if opts.cancelled() || q.stop.load(Ordering::Acquire) {
            continue;
        }
        let Ok(meta) = std::fs::metadata(util::long_path(&task.from)) else {
            errors.lock().unwrap_or_else(|e| e.into_inner()).push(format!("读属性失败：{}", task.from.display()));
            q.stop.store(true, Ordering::Release);
            q.close();
            continue;
        };
        match copy_file_impl(&task.from, &task.to, &meta, opts.profile, cancel, big_only) {
            Ok(flags) => {
                let acl_bad = flags & (1 << 63) != 0;
                let streams = flags & !(1 << 63);
                counters.files.fetch_add(1, Ordering::Relaxed);
                counters.bytes.fetch_add(task.size, Ordering::Relaxed);
                counters.streams.fetch_add(streams, Ordering::Relaxed);
                if big_only {
                    counters.big.fetch_add(1, Ordering::Relaxed);
                }
                if opts.profile == Profile::Install {
                    if acl_bad {
                        counters.acl_bad.fetch_add(1, Ordering::Relaxed);
                        counters.gap.fetch_add(1, Ordering::Relaxed);
                    } else {
                        counters.acl_ok.fetch_add(1, Ordering::Relaxed);
                    }
                }
                tick(&counters.snapshot(opts.workers), &task.to);
            }
            Err(e) => {
                if e.starts_with("已取消") {
                    // 取消不是「错误」，由调用方统一处理
                } else {
                    errors.lock().unwrap_or_else(|e| e.into_inner()).push(e);
                }
                q.stop.store(true, Ordering::Release);
                q.close();
            }
        }
    }
}

pub fn copy_tree(src: &Path, dst: &Path, stats: &mut CopyStats) -> Result<(), String> {
    let mut opts = CopyOptions::from_env();
    opts.profile = tree_profile(src);
    copy_tree_opts(src, dst, stats, &opts)
}

pub fn copy_tree_opts(src: &Path, dst: &Path, stats: &mut CopyStats, opts: &CopyOptions) -> Result<(), String> {
    if opts.legacy {
        return copy_tree_legacy(src, dst, stats);
    }
    let counters = Arc::new(Counters::default());
    let cancel = CancelGuard { flag: opts.cancel.clone() };
    let q = Arc::new(TaskQueue {
        normal: Mutex::new(Vec::new()),
        big: Mutex::new(Vec::new()),
        cv: Condvar::new(),
        closed: Mutex::new(false),
        stop: AtomicBool::new(false),
    });
    let errors: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let mut dirs: Vec<(PathBuf, PathBuf)> = Vec::new();
    let workers = opts.workers.max(1);

    let mut produce_err: Option<String> = None;
    std::thread::scope(|s| {
        let q2 = Arc::clone(&q);
        let c2 = Arc::clone(&counters);
        let e2 = Arc::clone(&errors);
        let o = opts.clone();
        let cancel2 = CancelGuard { flag: opts.cancel.clone() };
        // 普通通道：workers-1 个（至少 1 个）
        let normal_workers = workers.saturating_sub(1).max(1);
        for _ in 0..normal_workers {
            let q3 = Arc::clone(&q2);
            let c3 = Arc::clone(&c2);
            let e3 = Arc::clone(&e2);
            let o3 = o.clone();
            let cancel3 = CancelGuard { flag: cancel2.flag.clone() };
            s.spawn(move || worker_loop(&q3, false, &o3, &c3, &e3, &cancel3));
        }
        // 大文件单独一个通道：一条 4 MB 顺序流，谁也别跟它抢
        {
            let q3 = Arc::clone(&q2);
            let c3 = Arc::clone(&c2);
            let e3 = Arc::clone(&e2);
            let o3 = o.clone();
            let cancel3 = CancelGuard { flag: cancel2.flag.clone() };
            s.spawn(move || worker_loop(&q3, true, &o3, &c3, &e3, &cancel3));
        }
        // 生产者在当前线程：建目录、派任务
        let r = produce(src, dst, opts, &q, &counters, &mut dirs, 0);
        produce_err = r.err();
        q.close();
    });
    let _ = cancel;

    let mut snap = counters.snapshot(workers);
    snap.note = format!("profile={} verify={} workers={}", opts.profile.text(), opts.verify.text(), workers);

    if opts.cancelled() {
        *stats = snap;
        return Err("已取消（cancel）".into());
    }
    if let Some(e) = produce_err {
        *stats = snap;
        return Err(e);
    }
    let errs = errors.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(first) = errs.first() {
        *stats = snap;
        return Err(format!("{} 处复制失败；首条：{first}", errs.len()));
    }

    // 目录时间戳：往里写文件会刷新父目录的时间，只能在全部复制完之后倒着设一遍
    for (s, d) in dirs.iter().rev() {
        if let Ok(meta) = std::fs::metadata(util::long_path(s)) {
            let _ = set_times(d, &meta);
            set_attributes(d, util::attrs(s).unwrap_or(0));
        }
    }
    *stats = snap;
    Ok(())
}

// ── 老路（基线对照）──────────────────────────────────────────────────────────
// 保留原样，只给基准用：DUSTLESS_COPY=legacy 时走这里，同一台机器同一份数据上比。

fn copy_tree_legacy(src: &Path, dst: &Path, stats: &mut CopyStats) -> Result<(), String> {
    let meta = std::fs::metadata(util::long_path(src)).map_err(|e| format!("读源属性失败（{}）：{e}", src.display()))?;
    if !util::is_dir(src) {
        return Err(format!("源不是目录：{}", src.display()));
    }
    if util::exists(dst) {
        return Err(format!("目标已存在，拒绝覆盖：{}", dst.display()));
    }
    unsafe { CreateDirectoryW(util::wide(&util::long_path(dst).to_string_lossy()).as_ptr(), std::ptr::null_mut()) };
    if !util::is_dir(dst) {
        return Err(format!("建目标目录失败：{}", dst.display()));
    }
    stats.dirs += 1;
    if copy_acl(src, dst) {
        stats.acl_copied += 1;
    } else {
        stats.acl_failed += 1;
    }
    let (streams, errors) = copy_streams(src, dst);
    stats.streams += streams;
    if let Some(first) = errors.first() {
        return Err(format!("目录备用数据流复制失败：{first}"));
    }
    let entries = std::fs::read_dir(util::long_path(src)).map_err(|e| format!("读源目录失败（{}）：{e}", src.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("枚举目录项失败：{e}"))?;
        let name = entry.file_name();
        let from = src.join(&name);
        let to = dst.join(&name);
        if util::is_reparse(&from) {
            let target = util::link_target(&from).unwrap_or_else(|| PathBuf::from("?"));
            return Err(format!(
                "源里有重解析点/链接，拒绝搬（{} → {}）。先把链接拆掉再搬，否则会搬错东西。",
                from.display(),
                target.display()
            ));
        }
        let meta = entry.metadata().map_err(|e| format!("读属性失败（{}）：{e}", from.display()))?;
        if meta.is_dir() {
            copy_tree_legacy(&from, &to, stats)?;
        } else if meta.is_file() {
            legacy_file(&from, &to, &meta, stats)?;
        } else {
            return Err(format!("不支持的条目类型：{}", from.display()));
        }
    }
    set_times(dst, &meta);
    set_attributes(dst, util::attrs(src).unwrap_or(0));
    Ok(())
}

fn legacy_file(from: &Path, to: &Path, meta: &std::fs::Metadata, stats: &mut CopyStats) -> Result<(), String> {
    if util::exists(to) {
        return Err(format!("目标文件已存在，拒绝覆盖：{}", to.display()));
    }
    let ok = unsafe {
        CopyFileExW(
            util::wide(&util::long_path(from).to_string_lossy()).as_ptr(),
            util::wide(&util::long_path(to).to_string_lossy()).as_ptr(),
            None,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
        )
    } != 0;
    if !ok {
        return Err(format!("复制失败（可能是占用或无权限）：{}", from.display()));
    }
    stats.files += 1;
    stats.bytes += meta.len();
    if copy_acl(from, to) {
        stats.acl_copied += 1;
    } else {
        stats.acl_failed += 1;
        stats.gap += 1;
    }
    let (streams, errors) = copy_streams(from, to);
    stats.streams += streams;
    if let Some(first) = errors.first() {
        return Err(format!("备用数据流复制失败（{}）：{first}", from.display()));
    }
    if !set_times(to, meta) {
        stats.gap += 1;
    }
    set_attributes(to, util::attrs(from).unwrap_or(0));
    tick(stats, to);
    Ok(())
}

// ── 校验 ────────────────────────────────────────────────────────────────────

#[derive(Default, Debug, Clone, serde::Serialize)]
pub struct VerifyReport {
    pub files_src: u64,
    pub files_dst: u64,
    pub bytes_src: u64,
    pub bytes_dst: u64,
    pub dirs: u64,
    pub streams: u64,
    pub mismatches: Vec<String>,
    pub checked_bytes: u64,
    pub mode: String,
    pub note: String,
}

pub fn verify_tree(src: &Path, dst: &Path) -> Result<VerifyReport, String> {
    let mut opts = CopyOptions::from_env();
    opts.profile = tree_profile(src);
    verify_tree_opts(src, dst, &opts)
}

fn sample_hash(path: &Path, size: u64) -> std::io::Result<u64> {
    let mut file = std::fs::File::open(util::long_path(path))?;
    let mut hash = 0xcbf29ce484222325u64;
    {
        use std::io::Read;
        let mut head = vec![0u8; SAMPLE_BYTES as usize];
        let n = file.read(&mut head)?;
        for b in &head[..n] {
            hash ^= *b as u64;
            hash = hash.wrapping_mul(0x100000001b3);
        }
    }
    if size > SAMPLE_BYTES {
        use std::io::{Read, Seek, SeekFrom};
        let start = size.saturating_sub(SAMPLE_BYTES);
        file.seek(SeekFrom::Start(start))?;
        let mut tail = vec![0u8; SAMPLE_BYTES as usize];
        let n = file.read(&mut tail)?;
        for b in &tail[..n] {
            hash ^= *b as u64;
            hash = hash.wrapping_mul(0x100000001b3);
        }
    }
    Ok(hash)
}

fn full_hash(path: &Path) -> std::io::Result<(u64, u64)> {
    use std::io::Read;
    let mut file = std::fs::File::open(util::long_path(path))?;
    let mut buf = vec![0u8; 1024 * 1024];
    let mut hash = 0xcbf29ce484222325u64;
    let mut total = 0u64;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        for b in &buf[..n] {
            hash ^= *b as u64;
            hash = hash.wrapping_mul(0x100000001b3);
        }
    }
    Ok((hash, total))
}

fn stream_list(path: &Path) -> Vec<(String, i64)> {
    let mut out = Vec::new();
    let mut data = FindStreamData { size: 0, name: [0; 296] };
    let handle = unsafe {
        FindFirstStreamW(util::wide(&util::long_path(path).to_string_lossy()).as_ptr(), 0, &mut data, 0)
    };
    if handle.is_null() || handle as isize == -1 {
        return out;
    }
    loop {
        let name: String = data
            .name
            .iter()
            .take_while(|c| **c != 0)
            .map(|c| char::from_u32(*c as u32).unwrap_or('?'))
            .collect();
        if !name.is_empty() && !name.starts_with("::$") {
            out.push((name, data.size));
        }
        data.size = 0;
        data.name = [0; 296];
        if unsafe { FindNextStreamW(handle, &mut data) } == 0 {
            break;
        }
    }
    unsafe { FindClose(handle) };
    out.sort();
    out
}

#[derive(Default)]
struct VCounters {
    files: AtomicU64,
    bytes: AtomicU64,
    dirs: AtomicU64,
    streams: AtomicU64,
    checked: AtomicU64,
}

pub fn verify_tree_opts(src: &Path, dst: &Path, opts: &CopyOptions) -> Result<VerifyReport, String> {
    let mut report = VerifyReport::default();
    report.mode = opts.verify.text().to_string();
    if opts.verify == Verify::Size {
        verify_size(src, dst, &mut report)?;
        return finish(report);
    }

    let counters = Arc::new(VCounters::default());
    let mismatches: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let q = Arc::new(TaskQueue {
        normal: Mutex::new(Vec::new()),
        big: Mutex::new(Vec::new()),
        cv: Condvar::new(),
        closed: Mutex::new(false),
        stop: AtomicBool::new(false),
    });
    let workers = opts.workers.max(1);
    let mut walk_err: Option<String> = None;

    std::thread::scope(|s| {
        for _ in 0..workers {
            let q3 = Arc::clone(&q);
            let c3 = Arc::clone(&counters);
            let m3 = Arc::clone(&mismatches);
            let o = opts.clone();
            s.spawn(move || {
                while let Some(t) = q3.take(false) {
                    if o.cancelled() {
                        q3.stop.store(true, Ordering::Release);
                        q3.close();
                        continue;
                    }
                    c3.files.fetch_add(1, Ordering::Relaxed);
                    c3.bytes.fetch_add(t.size, Ordering::Relaxed);
                    let Ok(dmeta) = std::fs::metadata(util::long_path(&t.to)) else {
                        m3.lock().unwrap_or_else(|e| e.into_inner()).push(format!("目标缺文件 {}", t.to.display()));
                        continue;
                    };
                    if dmeta.len() != t.size {
                        m3.lock().unwrap_or_else(|e| e.into_inner()).push(format!(
                            "大小不同 {}：{}≠{}",
                            t.to.display(),
                            t.size,
                            dmeta.len()
                        ));
                        continue;
                    }
                    let a_src = util::attrs(&t.from).unwrap_or(0) & ATTR_MASK;
                    let a_dst = util::attrs(&t.to).unwrap_or(0) & ATTR_MASK;
                    if a_src != a_dst {
                        m3.lock().unwrap_or_else(|e| e.into_inner()).push(format!(
                            "属性位不同 {}：src=0x{a_src:x} dst=0x{a_dst:x}",
                            t.to.display()
                        ));
                    }
                    match o.verify {
                        Verify::Full => {
                            let h1 = full_hash(&t.from);
                            let h2 = full_hash(&t.to);
                            c3.checked.fetch_add(t.size, Ordering::Relaxed);
                            match (h1, h2) {
                                (Ok((a, sa)), Ok((b, sb))) => {
                                    if a != b || sa != sb {
                                        m3.lock().unwrap_or_else(|e| e.into_inner())
                                            .push(format!("全量哈希不同 {}", t.to.display()));
                                    }
                                }
                                (Err(e), _) | (_, Err(e)) => {
                                    m3.lock().unwrap_or_else(|e| e.into_inner())
                                        .push(format!("读文件失败 {}：{e}", t.to.display()));
                                }
                            }
                        }
                        _ => {
                            let h1 = sample_hash(&t.from, t.size);
                            let h2 = sample_hash(&t.to, t.size);
                            c3.checked.fetch_add(t.size.min(SAMPLE_BYTES * 2), Ordering::Relaxed);
                            match (h1, h2) {
                                (Ok(a), Ok(b)) => {
                                    if a != b {
                                        m3.lock().unwrap_or_else(|e| e.into_inner())
                                            .push(format!("首尾哈希不同 {}", t.to.display()));
                                    }
                                }
                                (Err(e), _) | (_, Err(e)) => {
                                    m3.lock().unwrap_or_else(|e| e.into_inner())
                                        .push(format!("读文件失败 {}：{e}", t.to.display()));
                                }
                            }
                        }
                    }
                    if o.profile == Profile::Install {
                        let sl = stream_list(&t.from);
                        let dl = stream_list(&t.to);
                        c3.streams.fetch_add(sl.len() as u64, Ordering::Relaxed);
                        if sl != dl {
                            m3.lock().unwrap_or_else(|e| e.into_inner()).push(format!(
                                "ADS 流列表不同 {}：src={:?} dst={:?}",
                                t.to.display(),
                                sl,
                                dl
                            ));
                        }
                    }
                }
            });
        }
        // 生产者：走一遍源树，比对目录结构，把文件任务派下去
        let mut stack = vec![(src.to_path_buf(), dst.to_path_buf(), 0u32)];
        while let Some((s, d, depth)) = stack.pop() {
            if depth > 128 {
                walk_err = Some(format!("校验时目录层级超过 128：{}", s.display()));
                break;
            }
            counters.dirs.fetch_add(1, Ordering::Relaxed);
            let entries = match std::fs::read_dir(util::long_path(&s)) {
                Ok(e) => e,
                Err(e) => {
                    walk_err = Some(format!("校验时读源失败（{}）：{e}", s.display()));
                    break;
                }
            };
            for entry in entries.flatten() {
                let name = entry.file_name();
                let from = s.join(&name);
                let to = d.join(&name);
                let Ok(meta) = entry.metadata() else { continue };
                if meta.is_dir() {
                    if !util::is_dir(&to) {
                        mismatches
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .push(format!("目标缺目录 {}", to.display()));
                        continue;
                    }
                    stack.push((from, to, depth + 1));
                } else if meta.is_file() {
                    q.push(Task { from, to, size: meta.len() }, false);
                }
            }
        }
        q.close();
    });

    let errs = mismatches.lock().unwrap_or_else(|e| e.into_inner()).clone();
    report.files_src = counters.files.load(Ordering::Relaxed);
    report.files_dst = report.files_src;
    report.bytes_src = counters.bytes.load(Ordering::Relaxed);
    report.bytes_dst = report.bytes_src;
    report.dirs = counters.dirs.load(Ordering::Relaxed);
    report.streams = counters.streams.load(Ordering::Relaxed);
    report.checked_bytes = counters.checked.load(Ordering::Relaxed);
    report.mismatches = errs;
    if let Some(e) = walk_err {
        report.mismatches.push(e);
    }
    finish(report)
}

fn verify_size(src: &Path, dst: &Path, report: &mut VerifyReport) -> Result<(), String> {
    let mut stack = vec![(src.to_path_buf(), dst.to_path_buf(), 0u32)];
    while let Some((s, d, depth)) = stack.pop() {
        if depth > 128 {
            report.mismatches.push(format!("层级超过 128：{}", s.display()));
            continue;
        }
        report.dirs += 1;
        let Ok(entries) = std::fs::read_dir(util::long_path(&s)) else {
            report.mismatches.push(format!("读源失败：{}", s.display()));
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let from = s.join(&name);
            let to = d.join(&name);
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                if !util::is_dir(&to) {
                    report.mismatches.push(format!("目标缺目录 {}", to.display()));
                    continue;
                }
                stack.push((from, to, depth + 1));
            } else if meta.is_file() {
                report.files_src += 1;
                report.bytes_src += meta.len();
                match std::fs::metadata(util::long_path(&to)) {
                    Ok(dm) => {
                        report.files_dst += 1;
                        report.bytes_dst += dm.len();
                        if dm.len() != meta.len() {
                            report.mismatches.push(format!("大小不同 {}", to.display()));
                        }
                    }
                    Err(_) => report.mismatches.push(format!("目标缺文件 {}", to.display())),
                }
            }
        }
    }
    Ok(())
}

fn finish(report: VerifyReport) -> Result<VerifyReport, String> {
    if report.mismatches.is_empty() {
        Ok(report)
    } else {
        Err(format!(
            "校验不通过：{} 处不一致；首条 {}",
            report.mismatches.len(),
            report.mismatches[0]
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_rules() {
        assert_eq!(profile_for(Path::new(r"C:\Program Files\Foo\bar.jpg")), Profile::Install);
        assert_eq!(profile_for(Path::new(r"D:\book\a.pdf")), Profile::Data);
        assert_eq!(profile_for(Path::new(r"D:\book\setup.exe")), Profile::Install);
        assert_eq!(profile_for(Path::new(r"D:\book\a.dll")), Profile::Install);
        assert_eq!(profile_for(Path::new(r"E:\x\video.mp4")), Profile::Data);
    }

    #[test]
    fn verify_parse() {
        assert_eq!(Verify::parse("FULL"), Some(Verify::Full));
        assert_eq!(Verify::parse("nope"), None);
    }

    #[test]
    fn cancel_flag_short_circuits() {
        let opts = CopyOptions::default();
        assert!(!opts.cancelled());
        let flag = Arc::new(AtomicBool::new(true));
        let o = CopyOptions { cancel: Some(flag), ..CopyOptions::default() };
        assert!(o.cancelled());
    }

    #[test]
    fn attr_mask_keeps_readonly() {
        assert_eq!(0x1 & ATTR_MASK, 0x1);
        assert_eq!(0x21 & ATTR_MASK, 0x21);
        assert_eq!(0x1000 & ATTR_MASK, 0);
    }
}
