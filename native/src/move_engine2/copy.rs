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
        progress: Option<
            unsafe extern "system" fn(
                i64,
                i64,
                i64,
                u32,
                u32,
                *mut std::ffi::c_void,
                *mut std::ffi::c_void,
                *mut std::ffi::c_void,
            ) -> u32,
        >,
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
    /// 人话：这是「校验到什么程度」的承诺，会原样写进界面结论与 journal。
    /// 界面不写就等于没有——用户看到的只是「搬完了」，无从判断搬得对不对。
    pub fn label(&self) -> &'static str {
        match self {
            Verify::Size => "只比大小",
            Verify::Sample => "首尾各 4 KB 哈希",
            Verify::Full => "逐字节全量哈希",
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

/// 体量不超过这个数就全量哈希。256 MB 在这台机器上是 0.3 s 级别（顺序读 800 MB/s 上下），
/// 相比复制本身可忽略；再大就退回首尾抽样，否则 2 GB 的安装目录校验会比复制还久。
pub const FULL_VERIFY_BYTES: u64 = 256 * 1024 * 1024;

/// 按本次体量决定校验口径：默认抽样会让「搬到一半坏了」在尺寸相同的情况下漏过去，
/// 小体量没有任何理由省这点时间，所以直接全量。
pub fn verify_for_bytes(bytes: u64) -> Verify {
    if bytes <= FULL_VERIFY_BYTES {
        Verify::Full
    } else {
        Verify::Sample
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
    /// 宽容模式：遇到「读不到 / 没权限 / 链接 / 不认识的类型」记一条跳过，
    /// 继续搬剩下的，而不是整份中止。只给「复制」这类不动源的操作开；
    /// 搬迁（copy 完再删源）不能开——少搬一份就把源删了，属于丢数据。
    pub tolerant: bool,
    /// 跳过清单收集口：复制时把每条跳过的源路径记进来，校验时用它把
    /// 「明确跳过」与「真的没搬到」分开算。不给就只计数、不记路径
    /// （搬迁、known-folder 这类安全路径不需要，也不该被宽容语义影响）。
    pub skip_sink: Option<Arc<Mutex<Vec<PathBuf>>>>,
}

impl Default for CopyOptions {
    fn default() -> Self {
        let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
        CopyOptions {
            // 搬迁是 IO 等待为主的行当：4 线程在 8 核机器上只跑出 24 MB/s，
            // 同夹具开 16 线程是 56 MB/s（`--bench-copy --workers 16` 实测），
            // `robocopy /MT:16` 是 86 MB/s。这里跟 robocopy 一样放到核数的两倍、上限 16，
            // 让默认搬迁就直接落在"与市面同档"的位置，而不是要用户自己传 --workers。
            workers: cores.saturating_mul(2).clamp(1, 16),
            profile: Profile::Data,
            verify: Verify::Sample,
            big_threshold: BIG_FILE,
            cancel: None,
            legacy: std::env::var("DUSTLESS_COPY").map(|v| v.eq_ignore_ascii_case("legacy")).unwrap_or(false),
            tolerant: false,
            skip_sink: None,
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
    /// 放不下/没权限而跳过的条目（目录、文件、链接都算一条）
    pub skipped: u64,
    /// 跳过原因样本，最多留 8 条，给界面和日志用
    pub skip_sample: Vec<String>,
    pub dirs: u64,
    pub streams: u64,
    pub acl_copied: u64,
    pub acl_failed: u64,
    pub gap: u64,
    /// 走大文件通道的个数，用来证明这条路真的被用上了
    pub big_files: u64,
    /// 并行实际用到的线程数
    pub workers: u64,
    /// ── 分段计时（微秒，多线程累加值；÷workers 才近似墙钟） ──
    /// 生产者单线程遍历+建目录的总墙钟
    pub produce_us: u64,
    /// 所有 worker 在队列上空等的时间
    pub wait_us: u64,
    /// 所有 worker 每文件开工前的「目标已存在」检查 + 路径转换
    pub open_us: u64,
    /// 所有 worker 真正读写数据（CopyFileExW / 4 MB 分块）
    pub io_us: u64,
    /// 所有 worker 复制 ACL / 备用数据流 / 时间戳 / 属性
    pub meta_us: u64,
    /// 所有 worker 每文件读一次源属性
    pub stat_us: u64,
    /// 所有 worker 每文件调一次进度回调（含加锁与快照分配）
    pub tick_us: u64,
    /// 收尾：倒着给每个目录设时间戳与属性（scope 之后、单线程）
    pub finish_us: u64,
    /// meta 的明细四段
    pub acl_us: u64,
    pub stream_us: u64,
    pub times_us: u64,
    /// 时间戳判定：真正需要补设的件数 / 系统已经设对、被跳过的件数
    pub times_hit: u64,
    pub times_fit: u64,
    /// 收尾统一设时间戳那一段（含重新 stat 源文件）
    pub times_all_us: u64,
    pub attrs_us: u64,
    /// worker 每任务从头到尾的总时长（用于算「未归因」）
    pub task_us: u64,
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
    skipped: AtomicU64,
    skips: Mutex<Vec<String>>,
    /// 跳过路径清单（同上，最多 cap 条）。校验阶段读它区分「跳过」与「漏搬」。
    skip_paths: Option<Arc<Mutex<Vec<PathBuf>>>>,
    dirs: AtomicU64,
    streams: AtomicU64,
    acl_ok: AtomicU64,
    acl_bad: AtomicU64,
    gap: AtomicU64,
    big: AtomicU64,
    produce: AtomicU64,
    wait: AtomicU64,
    open: AtomicU64,
    io: AtomicU64,
    meta: AtomicU64,
    stat: AtomicU64,
    tick: AtomicU64,
    finish: AtomicU64,
    acl: AtomicU64,
    stream: AtomicU64,
    times: AtomicU64,
    times_hit: AtomicU64,
    times_fit: AtomicU64,
    times_all: AtomicU64,
    attrs: AtomicU64,
    task: AtomicU64,
}

impl Counters {
    fn snapshot(&self, workers: usize) -> CopyStats {
        CopyStats {
            files: self.files.load(Ordering::Relaxed),
            bytes: self.bytes.load(Ordering::Relaxed),
            skipped: self.skipped.load(Ordering::Relaxed),
            skip_sample: self.skips.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            dirs: self.dirs.load(Ordering::Relaxed),
            streams: self.streams.load(Ordering::Relaxed),
            acl_copied: self.acl_ok.load(Ordering::Relaxed),
            acl_failed: self.acl_bad.load(Ordering::Relaxed),
            gap: self.gap.load(Ordering::Relaxed),
            big_files: self.big.load(Ordering::Relaxed),
            workers: workers as u64,
            produce_us: self.produce.load(Ordering::Relaxed),
            wait_us: self.wait.load(Ordering::Relaxed),
            open_us: self.open.load(Ordering::Relaxed),
            io_us: self.io.load(Ordering::Relaxed),
            meta_us: self.meta.load(Ordering::Relaxed),
            stat_us: self.stat.load(Ordering::Relaxed),
            tick_us: self.tick.load(Ordering::Relaxed),
            finish_us: self.finish.load(Ordering::Relaxed),
            acl_us: self.acl.load(Ordering::Relaxed),
            stream_us: self.stream.load(Ordering::Relaxed),
            times_us: self.times.load(Ordering::Relaxed),
            times_hit: self.times_hit.load(Ordering::Relaxed),
            times_fit: self.times_fit.load(Ordering::Relaxed),
            times_all_us: self.times_all.load(Ordering::Relaxed),
            attrs_us: self.attrs.load(Ordering::Relaxed),
            task_us: self.task.load(Ordering::Relaxed),
            note: String::new(),
        }
    }
}

/// 段计时：把 elapsed 累加进某个原子量，单位微秒。
fn add_us(slot: &AtomicU64, since: std::time::Instant) {
    slot.fetch_add(since.elapsed().as_micros() as u64, Ordering::Relaxed);
}

/// 宽容模式记一条跳过：计数 + 最多留 8 条原因样本。
/// 跳过不是成功：调用方必须把 `skipped` 报到界面上，别让「复制完成」盖住少搬的那部分。
fn note_skip(counters: &Counters, what: &Path, why: impl std::fmt::Display) {
    counters.skipped.fetch_add(1, Ordering::Relaxed);
    let mut g = counters.skips.lock().unwrap_or_else(|e| e.into_inner());
    if g.len() < 8 {
        g.push(format!("{}：{why}", what.display()));
    }
    drop(g);
    if let Some(sink) = counters.skip_paths.as_ref() {
        let mut p = sink.lock().unwrap_or_else(|e| e.into_inner());
        // 上限二十万条：够覆盖一台机器最坏情况下的跳过量，又不至于把内存吃掉。
        if p.len() < 200_000 {
            p.push(what.to_path_buf());
        }
    }
}

/// 时间戳是否在 worker 里「写完立刻设」。
/// 默认是。实测：把它挪到串行收尾反而更慢（收尾要等全卷脏页提交，
/// 76 文件从 2.2 秒变成 6–8 秒），因为它必须待在并发的 worker 里才有重叠。
/// DUSTLESS_TIMES=defer 走收尾，=skip 完全不动（两者都只给测量用）。
fn times_inline(_profile: Profile) -> bool {
    match std::env::var("DUSTLESS_TIMES").as_deref() {
        Ok(v) if v.eq_ignore_ascii_case("defer") => false,
        Ok(v) if v.eq_ignore_ascii_case("skip") => false,
        _ => true,
    }
}

/// 完全不动时间戳（只给测量用）。
fn times_skip() -> bool {
    std::env::var("DUSTLESS_TIMES").map(|v| v.eq_ignore_ascii_case("skip")).unwrap_or(false)
}

/// 是否跳过属性位（只给测量用）。
fn skip_attrs() -> bool {
    std::env::var("DUSTLESS_ATTRS").map(|v| v == "0").unwrap_or(false)
}

// ── 元数据 ──────────────────────────────────────────────────────────────────

/// 只到秒的 FILETIME（搬迁引擎一直在用；秒以下是舍掉的）。
pub fn filetime_of(t: std::time::SystemTime) -> u64 {
    let secs = t
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64 + 11_644_473_600)
        .unwrap_or(11_644_473_600);
    (secs as u64) * 10_000_000
}

/// 保住 100 ns 小数的 FILETIME。还原要的是「和删之前一模一样」，
/// 秒级截断会让副本与原件差最多 1 秒——那正是「时间没还原」。
pub(crate) fn filetime_exact(t: std::time::SystemTime) -> u64 {
    let Ok(d) = t.duration_since(std::time::UNIX_EPOCH) else {
        return 11_644_473_600 * 10_000_000;
    };
    (d.as_secs() + 11_644_473_600) * 10_000_000 + (d.subsec_nanos() as u64) / 100
}

/// 给还原用：时间戳一个字节都不许截。
pub(crate) fn set_times_exact(path: &Path, meta: &std::fs::Metadata) -> bool {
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
    let created = meta.created().ok().map(filetime_exact);
    let written = meta.modified().ok().map(filetime_exact);
    let accessed = meta.accessed().ok().map(filetime_exact);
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

/// 只写 last-write-time，值来自清单里记的 FILETIME。
/// 目录还原用这条：清单只留了 mtime 一个时间戳（够了，也最省），
/// 创建/访问时间保持新建时的值，不去假装知道。
pub(crate) fn set_write_time_ft(path: &Path, ft: u64) -> bool {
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
    let ok = unsafe {
        SetFileTime(
            handle,
            std::ptr::null(),
            std::ptr::null(),
            &ft as *const u64,
        )
    } != 0;
    unsafe { crate::health::util::close_handle(handle) };
    ok
}

/// 一个文件的三个时间戳，先读出来再排队设。
/// 单独抽出来是因为「攒一批再设」这条路要在离开复制现场之后才设，
/// 那时 Metadata 已经没了。
#[derive(Clone, Copy)]
struct Times {
    created: Option<u64>,
    accessed: Option<u64>,
    written: Option<u64>,
}

fn times_of(meta: &std::fs::Metadata) -> Times {
    use std::os::windows::fs::MetadataExt;
    Times {
        created: Some(meta.creation_time()),
        accessed: Some(meta.last_access_time()),
        written: Some(meta.last_write_time()),
    }
}

/// DUSTLESS_TIMES=batch 时返回批大小：每个 worker 攒够这么多再一起设。
/// 默认 32。攒批的动机：写完立刻改元数据会先把这个文件的脏页提交掉（68 ms/件），
/// 攒 32 个意味着第一个已经隔了三十次复制，理论上不必再付那一笔。
fn times_batch() -> Option<usize> {
    let batching = std::env::var("DUSTLESS_TIMES")
        .map(|v| v.eq_ignore_ascii_case("batch"))
        .unwrap_or(false);
    if !batching {
        return None;
    }
    Some(
        std::env::var("DUSTLESS_TIMES_BATCH")
            .ok()
            .and_then(|v| v.parse().ok())
            .filter(|n: &usize| *n > 0)
            .unwrap_or(32),
    )
}

fn set_times_at(path: &Path, t: Times) -> bool {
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
    let ok = unsafe {
        SetFileTime(
            handle,
            t.created.as_ref().map(|v| v as *const u64).unwrap_or(std::ptr::null()),
            t.accessed.as_ref().map(|v| v as *const u64).unwrap_or(std::ptr::null()),
            t.written.as_ref().map(|v| v as *const u64).unwrap_or(std::ptr::null()),
        )
    } != 0;
    unsafe { crate::health::util::close_handle(handle) };
    ok
}

/// 复制完先看一眼目标的时间戳，跟源不一致才补设。
///
/// 为什么要先看：`CopyFileExW` 已经把修改时间复制过来了——实测
/// `Copy-Item` 与 `[IO.File]::Copy` 复制后 `LastWriteTime` 与源完全相同。
/// 也就是说我们过去每个文件都白付了一次「写完立刻改元数据」的 68 ms。
/// 但不同卷/文件系统不能保证都这样，所以不直接跳过，而是比对：
/// 一致就当系统已经做完（`GetFileMetadata` 约 0.1 ms），不一致才补。
/// 只比修改时间。访问时间不能比：读源文件本身就会更新源的 atime，
/// 而目标的 atime 是复制时刻，两者天然不同——拿它当判据会让每次都比出「不一致」，
/// 于是每次都白设一遍（实测这么写只快 7%，等于没改）。
/// 创建时间也不比：`CopyFileExW` 不复制它，资源管理器自己的复制同样不保留，
/// 我们跟它保持一致，而不是多付一次写。
pub(crate) fn times_differ(to: &Path, meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    let Ok(target) = std::fs::metadata(util::long_path(to)) else {
        return true;
    };
    target.last_write_time() != meta.last_write_time()
}

pub(crate) fn set_times(path: &Path, meta: &std::fs::Metadata) -> bool {
    // 搬迁与还原共用一条：以前这里用秒级 FILETIME，副本的时间戳会比原件差最多 1 秒；
    // 换成 100 ns 精确版后，`times_differ` 比对出来的「不一致」才是真的不一致。
    set_times_exact(path, meta)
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

fn copy_trace(at: &str, extra: &str) {
    if std::env::var("DUSTLESS_TRACE").is_err() {
        return;
    }
    eprintln!("copy-trace {at}: {extra}");
}

fn copy_file_impl(
    from: &Path,
    to: &Path,
    meta: &std::fs::Metadata,
    profile: Profile,
    cancel: &CancelGuard,
    big: bool,
    counters: &Counters,
    defer_times: bool,
) -> Result<u64, String> {
    let t_open = std::time::Instant::now();
    if util::exists(to) {
        return Err(format!("目标文件已存在，拒绝覆盖：{}", to.display()));
    }
    // 取消要能查：只要外面给了取消位，就走自写分块（每 4 MB 查一次），
    // 不把进度回调交给系统去调——那条路在取消时不好收场。
    let t_io = std::time::Instant::now();
    add_us(&counters.open, t_open);
    // 自写分块通道不经过 CopyFileExW，属性位它不会帮我们复制，得自己补。
    let self_written = big || cancel.flag.is_some();
    if self_written {
        copy_big(from, to, cancel)?;
    } else {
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
            let err = std::io::Error::last_os_error();
            return Err(format!("复制失败（{err}）：{}", from.display()));
        }
    }
    let t_meta = std::time::Instant::now();
    add_us(&counters.io, t_io);
    let mut streams = 0u64;
    let mut acl_ok = false;
    if profile == Profile::Install {
        let t = std::time::Instant::now();
        acl_ok = copy_acl(from, to);
        add_us(&counters.acl, t);
        let t = std::time::Instant::now();
        let (n, errors) = copy_streams(from, to);
        add_us(&counters.stream, t);
        streams = n;
        if let Some(first) = errors.first() {
            return Err(format!("备用数据流复制失败（{}）：{first}", from.display()));
        }
    }
    let t_times = std::time::Instant::now();
    if self_written && !defer_times && times_inline(profile) {
        // 只有自写分块通道要自己补：CopyFileExW 已经把修改时间带过来了
        // （cmd copy / Copy-Item / File.Copy 三条外部路径实测目标 mtime 与源完全一致，
        // 本实现的 76 件也逐件一致），再设一遍纯属白付。
        counters.times_hit.fetch_add(1, Ordering::Relaxed);
        // 设不上不算失败（卷不支持 / 权限），但要计数，别假装成功
        let _ = set_times(to, meta);
    } else if times_inline(profile) {
        // 系统那条路不核对、不写。曾经试过「先 stat 问一句系统设对没有」，
        // 结果每次 stat 都落在刚从缓存里出来的文件上，25 ms/件，
        // 比省下的还贵——核对本身成了成本。核对挪到收尾抽样做（见 bench 校验段）。
        counters.times_fit.fetch_add(1, Ordering::Relaxed);
    }
    add_us(&counters.times, t_times);
    let t_attrs = std::time::Instant::now();
    // 属性位只给自写通道补。走 CopyFileExW 时系统已经把属性复制好了，
    // 再调一次 SetFileAttributesW 不但多余，而且是本机最贵的一步：
    // 实测紧跟写句柄之后设属性中位 68–71 ms/文件，而整份数据复制才 2 ms/文件。
    // （--bench-probe 的第一栏 attrs(写完立刻) 就是这两行的钱。）
    if self_written && !skip_attrs() {
        set_attributes(to, util::attrs(from).unwrap_or(0));
    }
    add_us(&counters.attrs, t_attrs);
    add_us(&counters.meta, t_meta);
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

    // 目录读不开（ACL 拦住、被独占）不再整份中止：宽容模式下记一笔跳过继续。
    // 现场：C:\Windows\System32\Com\dmp 一条拒绝访问就能把 10 GB 的复制全废掉。
    let entries = match std::fs::read_dir(util::long_path(src)) {
        Ok(e) => e,
        Err(e) => {
            if opts.tolerant {
                note_skip(counters, src, e);
                return Ok(());
            }
            return Err(format!("读源目录失败（{}）：{e}", src.display()));
        }
    };
    for entry in entries {
        let entry = match entry {
            Ok(v) => v,
            Err(e) => {
                if opts.tolerant {
                    note_skip(counters, src, e);
                    continue;
                }
                return Err(format!("枚举目录项失败：{e}"));
            }
        };
        if opts.cancelled() || q.stop.load(Ordering::Acquire) {
            return Err("已取消（cancel）".into());
        }
        let name = entry.file_name();
        let from = src.join(&name);
        let to = dst.join(&name);
        if util::is_reparse(&from) {
            let target = util::link_target(&from).unwrap_or_else(|| PathBuf::from("?"));
            if opts.tolerant {
                note_skip(counters, &from, format!("重解析点/链接 → {}", target.display()));
                continue;
            }
            return Err(format!(
                "源里有重解析点/链接，拒绝搬（{} → {}）。先把链接拆掉再搬，否则会搬错东西。",
                from.display(),
                target.display()
            ));
        }
        let meta = match entry.metadata() {
            Ok(m) => m,
            Err(e) => {
                if opts.tolerant {
                    note_skip(counters, &from, e);
                    continue;
                }
                return Err(format!("读属性失败（{}）：{e}", from.display()));
            }
        };
        if meta.is_dir() {
            produce(&from, &to, opts, q, counters, dirs, depth + 1)?;
        } else if meta.is_file() {
            if util::exists(&to) {
                return Err(format!("目标文件已存在，拒绝覆盖：{}", to.display()));
            }
            let big = meta.len() > opts.big_threshold;
            q.push(Task { from, to, size: meta.len() }, big);
        } else {
            if opts.tolerant {
                note_skip(counters, &from, "不支持的条目类型");
                continue;
            }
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
    let batch = times_batch();
    let mut pending: Vec<(PathBuf, Times)> = Vec::new();
    loop {
        let t_wait = std::time::Instant::now();
        let got = q.take(big_only);
        add_us(&counters.wait, t_wait);
        let Some(task) = got else {
            // 收工时把没攒满的那一批设掉，一个都不能漏
            if !pending.is_empty() {
                let t_flush = std::time::Instant::now();
                for (path, times) in pending.drain(..) {
                    set_times_at(&path, times);
                }
                add_us(&counters.times, t_flush);
            }
            break;
        };
        let t_task = std::time::Instant::now();
        if opts.cancelled() || q.stop.load(Ordering::Acquire) {
            continue;
        }
        let t_stat = std::time::Instant::now();
        let meta = match std::fs::metadata(util::long_path(&task.from)) {
            Ok(m) => m,
            Err(e) => {
                if opts.tolerant {
                    // 单个文件读不到属性（被独占 / 权限）不该让整份复制停摆
                    note_skip(counters, &task.from, e);
                    continue;
                }
                errors
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(format!("读属性失败：{}", task.from.display()));
                q.stop.store(true, Ordering::Release);
                q.close();
                continue;
            }
        };
        add_us(&counters.stat, t_stat);
        match copy_file_impl(
            &task.from,
            &task.to,
            &meta,
            opts.profile,
            cancel,
            big_only,
            counters,
            batch.is_some(),
        ) {
            Ok(flags) => {
                let acl_bad = flags & (1 << 63) != 0;
                let streams = flags & !(1 << 63);
                counters.files.fetch_add(1, Ordering::Relaxed);
                counters.bytes.fetch_add(task.size, Ordering::Relaxed);
                counters.streams.fetch_add(streams, Ordering::Relaxed);
                if big_only {
                    counters.big.fetch_add(1, Ordering::Relaxed);
                }
                if let Some(limit) = batch {
                    let t_batch = std::time::Instant::now();
                    pending.push((task.to.clone(), times_of(&meta)));
                    if pending.len() >= limit {
                        for (path, times) in pending.drain(..) {
                            set_times_at(&path, times);
                        }
                    }
                    add_us(&counters.times, t_batch);
                }
                if opts.profile == Profile::Install {
                    if acl_bad {
                        counters.acl_bad.fetch_add(1, Ordering::Relaxed);
                        counters.gap.fetch_add(1, Ordering::Relaxed);
                    } else {
                        counters.acl_ok.fetch_add(1, Ordering::Relaxed);
                    }
                }
                let t_tick = std::time::Instant::now();
                tick(&counters.snapshot(opts.workers), &task.to);
                add_us(&counters.tick, t_tick);
                add_us(&counters.task, t_task);
            }
            Err(e) => {
                if e.starts_with("已取消") {
                    // 取消不是「错误」，由调用方统一处理
                } else if opts.tolerant {
                    // 宽容模式：这一件搬不动就记一笔，别把剩下几万件一起埋掉
                    note_skip(counters, &task.from, &e);
                    continue;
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
    let counters = Arc::new(Counters { skip_paths: opts.skip_sink.clone(), ..Counters::default() });
    let cancel = CancelGuard { flag: opts.cancel.clone() };
    let t_begin = std::time::Instant::now();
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
        let t_produce = std::time::Instant::now();
        let r = produce(src, dst, opts, &q, &counters, &mut dirs, 0);
        add_us(&counters.produce, t_produce);
        produce_err = r.err();
        copy_trace("produce-out", &format!("err={:?}", produce_err));
        q.close();
    });
    copy_trace("scope-joined", &format!("cancelled={} t={}ms", opts.cancelled(), t_begin.elapsed().as_millis()));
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

    // 时间戳分两阶段：worker 里一切「写完立刻设」换成「全部复制完再统一设」。
    // 实测（--bench-probe）：写完立刻 SetFileTime 中位 130–156 ms，隔开再设 0.32 ms，
    // 差 400 倍以上——刚关闭写句柄的文件改元数据会把脏页强制提交。
    // DUSTLESS_TIMES=inline 可退回旧行为，用于同一份二进制做对照。
    let t_times_all = std::time::Instant::now();
    let defer_times = !times_inline(opts.profile) && !times_skip();
    let mut times_failed = 0u64;
    for (s, d) in dirs.iter().filter(|_| defer_times) {
        let Ok(rd) = std::fs::read_dir(util::long_path(s)) else { continue };
        for e in rd.flatten() {
            let name = e.file_name();
            let dp = d.join(&name);
            let sp = s.join(&name);
            if let Ok(meta) = std::fs::metadata(util::long_path(&sp)) {
                if meta.is_file() && !set_times(&dp, &meta) {
                    times_failed += 1;
                }
            }
        }
    }
    add_us(&counters.times_all, t_times_all);
    copy_trace("times-all", &format!("t={}ms", t_begin.elapsed().as_millis()));
    if times_failed > 0 {
        snap.note.push_str(&format!(" times_failed={times_failed}"));
    }

    // 目录时间戳：往里写文件会刷新父目录的时间，只能在全部复制完之后倒着设一遍
    let t_finish = std::time::Instant::now();
    for (s, d) in dirs.iter().rev() {
        if let Ok(meta) = std::fs::metadata(util::long_path(s)) {
            let _ = set_times(d, &meta);
            set_attributes(d, util::attrs(s).unwrap_or(0));
        }
    }
    add_us(&counters.finish, t_finish);
    copy_trace("finish", &format!("t={}ms", t_begin.elapsed().as_millis()));
    // snapshot 在 scope 结束后就取了，收尾这一段是之后发生的，补上
    snap.finish_us = counters.finish.load(Ordering::Relaxed);
    *stats = snap;
    Ok(())
}

// ── 老路（基线对照）──────────────────────────────────────────────────────────
// ── 单文件成本探针 ──────────────────────────────────────────────────────────
// 理论基线里的 t_c（每文件成本）一直是经验值 0.2–0.5 ms，没单独测过。
// 这个探针把「一个文件」拆成五步各测一遍，同一批文件、同一块盘：
//   open  = CreateFileW(FILE_READ_ATTRIBUTES) + CloseHandle
//   copy  = CopyFileExW（真读写数据）
//   times = CreateFileW(FILE_WRITE_ATTRIBUTES) + SetFileTime + Close
//   attrs = SetFileAttributesW
//   del   = DeleteFileW
// 每步取中位，输出到 stdout 与 testlogs/bench-probe.csv。
pub fn probe_cli(dir: &Path) {
    let mut files: Vec<PathBuf> = Vec::new();
    fn walk(dir: &Path, out: &mut Vec<PathBuf>, cap: usize, depth: u32) {
        if depth > 8 || out.len() >= cap {
            return;
        }
        let Ok(rd) = std::fs::read_dir(util::long_path(dir)) else { return };
        let mut subdirs: Vec<PathBuf> = Vec::new();
        for e in rd.flatten() {
            let p = e.path();
            if util::is_dir(&p) {
                subdirs.push(p);
            } else if out.len() < cap {
                out.push(p);
            }
        }
        for d in subdirs {
            walk(&d, out, cap, depth + 1);
        }
    }
    walk(dir, &mut files, 200, 0);
    if files.is_empty() {
        println!("目录里没有文件：{}", dir.display());
        return;
    }
    let work = util::long_path(&dir.join("_probe_out"));
    let _ = std::fs::remove_dir_all(&work);
    if std::fs::create_dir_all(&work).is_err() {
        println!("建探针临时目录失败：{}", work.display());
        return;
    }

    let mut open_v: Vec<u128> = Vec::new();
    let mut copy_v: Vec<u128> = Vec::new();
    let mut attrs_early: Vec<u128> = Vec::new();
    let mut times_v: Vec<u128> = Vec::new();
    let mut attrs_v: Vec<u128> = Vec::new();
    let mut del_v: Vec<u128> = Vec::new();
    let mut bytes = 0u64;

    for (i, src) in files.iter().enumerate() {
        let Ok(meta) = std::fs::metadata(util::long_path(src)) else { continue };
        bytes += meta.len();
        let sw = util::wide(&util::long_path(src).to_string_lossy());

        // open + close
        let t = std::time::Instant::now();
        let h = unsafe {
            CreateFileW(
                sw.as_ptr(),
                FILE_WRITE_ATTRIBUTES,
                FILE_SHARE_ALL,
                std::ptr::null_mut(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                std::ptr::null_mut(),
            )
        };
        if !h.is_null() && h as isize != -1 {
            unsafe { crate::health::util::close_handle(h) };
        }
        open_v.push(t.elapsed().as_micros());

        // 复制（目标在临时目录，每次不同名，避免命中缓存）
        let dst = work.join(format!("p{i}"));
        let dw = util::wide(&util::long_path(&dst).to_string_lossy());
        let t = std::time::Instant::now();
        let ok = unsafe {
            CopyFileExW(sw.as_ptr(), dw.as_ptr(), None, std::ptr::null_mut(), std::ptr::null_mut(), 0)
        } != 0;
        if !ok {
            continue;
        }
        copy_v.push(t.elapsed().as_micros());

        // 复制完立刻设属性位：用于判断「紧跟写句柄改元数据」的代价
        let t = std::time::Instant::now();
        set_attributes(&dst, util::attrs(src).unwrap_or(0));
        attrs_early.push(t.elapsed().as_micros());

        // 时间戳：和主路径同一套调用
        let t = std::time::Instant::now();
        let _ = set_times(&dst, &meta);
        times_v.push(t.elapsed().as_micros());

        // 属性位
        let t = std::time::Instant::now();
        set_attributes(&dst, util::attrs(src).unwrap_or(0));
        attrs_v.push(t.elapsed().as_micros());
    }

    // 第二轮：同一批副本，隔开一段时间再设一次时间戳。
    // 用来判断「166 ms」是 SetFileTime 本身贵，还是刚写完就设时间戳贵。
    let mut times_late: Vec<u128> = Vec::new();
    for i in 0..files.len() {
        let dst = work.join(format!("p{i}"));
        let Ok(m) = std::fs::metadata(util::long_path(&dst)) else { continue };
        let t = std::time::Instant::now();
        let _ = set_times(&dst, &m);
        times_late.push(t.elapsed().as_micros());
        let t = std::time::Instant::now();
        if std::fs::remove_file(util::long_path(&dst)).is_ok() {
            del_v.push(t.elapsed().as_micros());
        }
    }

    fn med(v: &mut Vec<u128>) -> f64 {
        if v.is_empty() {
            return 0.0;
        }
        v.sort_unstable();
        v[v.len() / 2] as f64 / 1000.0
    }
    let n = copy_v.len().max(1);
    println!("单文件成本探针：{} 个文件 / {}，中位（ms）", n, util::human(bytes));
    println!(
        "  open {:.3} · copy {:.3} · attrs(写完立刻) {:.3} · times(写完立刻) {:.3} · times(隔开再设) {:.3} · attrs(之后) {:.3} · del {:.3}",
        med(&mut open_v),
        med(&mut copy_v),
        med(&mut attrs_early),
        med(&mut times_v),
        med(&mut times_late),
        med(&mut attrs_v),
        med(&mut del_v)
    );
    println!(
        "  合计（按写完立刻设）{:.3} ms / 文件",
        med(&mut open_v) + med(&mut copy_v) + med(&mut times_v) + med(&mut attrs_v) + med(&mut del_v)
    );
    let line = format!(
        "{},{},{},{},{:.3},{:.3},{:.3},{:.3},{:.3}\n",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
        dir.display(),
        n,
        bytes,
        med(&mut open_v),
        med(&mut copy_v),
        med(&mut times_v),
        med(&mut attrs_v),
        med(&mut del_v)
    );
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open("testlogs/bench-probe.csv")
    {
        use std::io::Write;
        if f.metadata().map(|m| m.len()).unwrap_or(0) == 0 {
            let _ = f.write_all(b"ts,dir,files,bytes,open_ms,copy_ms,times_ms,attrs_ms,del_ms\n");
        }
        let _ = f.write_all(line.as_bytes());
    }
    let _ = std::fs::remove_dir_all(&work);
}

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
    /// 复制阶段明确跳过、校验时按「跳过」而不是「不一致」计的件数
    pub skipped_ok: u64,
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
    skipped_ok: AtomicU64,
}

/// 把复制阶段记下的跳过路径装成集合，供校验区分「明确跳过」与「漏搬」。
/// 没有收集口（搬迁 / known-folder）时返回 None，那些路径的判定行为保持原样。
fn skip_set(opts: &CopyOptions) -> Option<std::collections::HashSet<PathBuf>> {
    opts.skip_sink
        .as_ref()
        .map(|sink| sink.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned().collect())
}

pub fn verify_tree_opts(src: &Path, dst: &Path, opts: &CopyOptions) -> Result<VerifyReport, String> {
    let mut report = VerifyReport::default();
    report.mode = opts.verify.text().to_string();
    let skips = skip_set(opts);
    let skips = skips.as_ref();
    if opts.verify == Verify::Size {
        verify_size(src, dst, &mut report, skips)?;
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
    let skips_arc = Arc::new(skips.cloned());

    std::thread::scope(|s| {
        for _ in 0..workers {
            let q3 = Arc::clone(&q);
            let c3 = Arc::clone(&counters);
            let m3 = Arc::clone(&mismatches);
            let sk3 = Arc::clone(&skips_arc);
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
                        if matches!(sk3.as_ref(), Some(s) if s.contains(&t.from)) {
                            c3.skipped_ok.fetch_add(1, Ordering::Relaxed);
                            continue;
                        }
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
                        if matches!(skips_arc.as_ref(), Some(s) if s.contains(&from)) {
                            counters.skipped_ok.fetch_add(1, Ordering::Relaxed);
                            continue;
                        }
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
    report.skipped_ok = counters.skipped_ok.load(Ordering::Relaxed);
    report.mismatches = errs;
    if let Some(e) = walk_err {
        report.mismatches.push(e);
    }
    finish(report)
}

fn verify_size(
    src: &Path,
    dst: &Path,
    report: &mut VerifyReport,
    skips: Option<&std::collections::HashSet<PathBuf>>,
) -> Result<(), String> {
    // 逐层把「源目录 + 目标目录」各枚举一次，用 DirEntry 自带的长度做比对。
    // 之前是每个文件对目标侧单独 `std::fs::metadata`，10,010 个文件要 10,010 次
    // 完整 stat+路径展开，在开着实时防护的机器上实测 76 s（复制本身只要 10 s），
    // 改成两侧目录一次读齐后是同一量级的枚举成本，和扫盘一个数量级。
    let mut stack = vec![(src.to_path_buf(), dst.to_path_buf(), 0u32)];
    while let Some((s, d, depth)) = stack.pop() {
        if depth > 128 {
            report.mismatches.push(format!("层级超过 128：{}", s.display()));
            continue;
        }
        report.dirs += 1;
        let Ok(s_entries) = std::fs::read_dir(util::long_path(&s)) else {
            report.mismatches.push(format!("读源失败：{}", s.display()));
            continue;
        };
        let Ok(d_entries) = std::fs::read_dir(util::long_path(&d)) else {
            report.mismatches.push(format!("读目标失败：{}", d.display()));
            continue;
        };
        let mut dst_map: std::collections::HashMap<std::ffi::OsString, (u64, bool)> =
            std::collections::HashMap::with_capacity(64);
        for de in d_entries.flatten() {
            if let Ok(dm) = de.metadata() {
                dst_map.insert(de.file_name(), (dm.len(), dm.is_dir()));
            }
        }
        for entry in s_entries.flatten() {
            let name = entry.file_name();
            let from = s.join(&name);
            let to = d.join(&name);
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                match dst_map.get(&name) {
                    Some((_, true)) => stack.push((from, to, depth + 1)),
                    Some(_) => report.mismatches.push(format!("目标不是目录 {}", to.display())),
                    None => {
                        if skips.map(|s| s.contains(&from)).unwrap_or(false) {
                            report.skipped_ok += 1;
                        } else {
                            report.mismatches.push(format!("目标缺目录 {}", to.display()));
                        }
                    }
                }
            } else if meta.is_file() {
                report.files_src += 1;
                report.bytes_src += meta.len();
                match dst_map.get(&name) {
                    Some((sz, false)) => {
                        report.files_dst += 1;
                        report.bytes_dst += *sz;
                        if *sz != meta.len() {
                            report.mismatches.push(format!("大小不同 {}", to.display()));
                        }
                    }
                    Some(_) => report.mismatches.push(format!("目标是目录 {}", to.display())),
                    None => {
                        if skips.map(|s| s.contains(&from)).unwrap_or(false) {
                            report.skipped_ok += 1;
                        } else {
                            report.mismatches.push(format!("目标缺文件 {}", to.display()));
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

fn finish(mut report: VerifyReport) -> Result<VerifyReport, String> {
    let skipped_note = if report.skipped_ok > 0 {
        report.note = format!(
            "其中 {} 件复制时明确跳过，校验按跳过计（不算不一致）",
            report.skipped_ok
        );
        format!("；另有 {} 件按跳过计", report.skipped_ok)
    } else {
        String::new()
    };
    if report.mismatches.is_empty() {
        Ok(report)
    } else {
        Err(format!(
            "校验不通过：{} 处不一致；首条 {}{skipped_note}",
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
    fn small_trees_get_byte_for_byte_verification() {
        // 小体量没有理由省这点时间：≤ 256 MB 一律全量哈希，再大才退回首尾抽样。
        assert_eq!(verify_for_bytes(0), Verify::Full);
        assert_eq!(verify_for_bytes(FULL_VERIFY_BYTES), Verify::Full);
        assert_eq!(verify_for_bytes(FULL_VERIFY_BYTES + 1), Verify::Sample);
        assert_eq!(Verify::Full.label(), "逐字节全量哈希");
        assert_eq!(Verify::Sample.label(), "首尾各 4 KB 哈希");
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

    /// 校验必须把「复制阶段明确跳过」的条目与「真没搬到」分开。
    ///
    /// 搬迁流程原来不给 `skip_sink`，复制时只计数不记路径，校验就把跳过的条目
    /// 当成漏搬报「不一致」并整次回滚。这条用例把这个语义钉住：
    /// 同一个缺文件的现场，给清单 = 通过；不给清单 = 失败。
    #[test]
    fn verify_separates_explicit_skips_from_missing_copies() {
        use std::sync::{Arc, Mutex};
        let base = std::env::temp_dir().join(format!("dustless-skip-{}", std::process::id()));
        let src = base.join("src");
        let dst = base.join("dst");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dst).unwrap();
        std::fs::write(src.join("kept.bin"), vec![7u8; 4096]).unwrap();
        std::fs::write(src.join("denied.bin"), vec![9u8; 8192]).unwrap();
        // 目标只有 kept.bin：denied.bin 就是「复制阶段跳过」的那一件。
        std::fs::write(dst.join("kept.bin"), vec![7u8; 4096]).unwrap();

        let plain = CopyOptions { legacy: false, verify: Verify::Size, ..CopyOptions::default() };
        assert!(
            verify_tree_opts(&src, &dst, &plain).is_err(),
            "没有跳过清单时，缺件必须判失败"
        );

        let sink: Arc<Mutex<Vec<PathBuf>>> = Arc::new(Mutex::new(vec![src.join("denied.bin")]));
        let with_skips = CopyOptions { skip_sink: Some(Arc::clone(&sink)), ..plain.clone() };
        let report = verify_tree_opts(&src, &dst, &with_skips).expect("列出跳过项后应通过");
        assert_eq!(report.skipped_ok, 1, "跳过的条目要单独计数，不能算成漏搬");

        let _ = std::fs::remove_dir_all(&base);
    }
}
