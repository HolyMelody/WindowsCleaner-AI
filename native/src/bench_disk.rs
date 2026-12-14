//! 磁盘实测线：E1 基线漂移 / A2 两万三档 / G3 父目录效应 / B3 冷校验 / B4 分块 / C3 跨卷移动。
//!
//! 设计纪律沿用 bench_tax（论文 7.6）：
//! - 每格多次、报中位与极差，不挑最好一次；
//! - 夹具每次重建，删除不动别人；
//! - 一条记录一行 NDJSON，随跑随落盘，Ctrl-C 也能拿到已完成的格子；
//! - 每条记录带盘况标签（桶条目数 / 可用 GB / CPU / 可用内存），因为本机常驻负载很高。
//!
//! 入口由 `bench_tax::cli` 转发，主程序 main.rs 不接线，避免污染既有入口。

use std::ffi::c_void;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;
use std::sync::OnceLock;

struct ContextTag {
    ctx: &'static str,
    volume: String,
    probe: serde_json::Value,
}

static CONTEXT: OnceLock<ContextTag> = OnceLock::new();

/// 标签只能来自本进程的 remove_file 探针，--ctx 是校验条件。
pub(crate) fn establish_context(root: &Path, argv: &[String]) -> Result<(), String> {
    if CONTEXT.get().is_some() {
        return Ok(());
    }
    let expected = flag(argv, "--ctx");
    if expected.is_some_and(|v| v != "bin" && v != "perm") {
        return Err("--ctx 只接受 bin 或 perm".into());
    }
    let volume = volume_root(root);
    let probe_dir = root.join(format!("probe-ctx-{}-{}", stamp(), std::process::id()));
    std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
    std::fs::create_dir(&probe_dir).map_err(|e| format!("创建独立探针目录失败：{e}"))?;
    let files = build_flat(&probe_dir, 40, 1024, "p", true).map_err(|e| e.to_string())?;
    let bin_pre = bin_items(&volume);
    let free_pre = free_bytes(&volume);
    let cpu = cpu_pct();
    let (ok, fail, sys_ms) = remove_each(&files);
    let bin_post = bin_items(&volume);
    let free_post = free_bytes(&volume);
    let delta = bin_post as i64 - bin_pre as i64;
    let ctx = match (ok, fail, delta) {
        (40, 0, 80) => "bin",
        (40, 0, 0) => "perm",
        _ => return Err(format!("上下文无法定性，ok={ok} fail={fail} bin_delta={delta}，保留 {}", probe_dir.display())),
    };
    if expected.is_some_and(|v| v != ctx) {
        return Err(format!("--ctx 与同进程探针不符，要求 {}，实测 {ctx}，bin_delta={delta}", expected.unwrap()));
    }
    let probe = serde_json::json!({
        "phase": "context_probe", "timestamp": stamp(), "ok": ok, "fail": fail,
        "n": 40, "sys_ms": sys_ms, "per_item_ms": sys_ms / ok as f64,
        "bin_pre": bin_pre, "bin_post": bin_post, "bin_delta": delta,
        "free_pre": free_pre, "free_post": free_post,
        "free_delta": free_post as i64 - free_pre as i64,
        "cpu_pct": cpu, "probe_path": probe_dir,
    });
    println!("context ctx={ctx} bin_delta={delta} {:.6} ms/item", sys_ms / ok as f64);
    CONTEXT.set(ContextTag { ctx, volume, probe }).map_err(|_| "上下文已设置".to_string())
}

pub(crate) fn context_probe() -> serde_json::Value {
    CONTEXT.get().expect("先跑上下文探针").probe.clone()
}

/// 手工写 ctx 前缀，避免 serde_json 的键排序把它移到后面。
pub(crate) fn tagged_line(value: &serde_json::Value) -> String {
    let tag = CONTEXT.get().expect("先跑上下文探针");
    let mut row = value.as_object().cloned().expect("NDJSON 记录应为对象");
    row.entry("timestamp").or_insert_with(|| serde_json::json!(stamp()));
    row.insert("build".into(), serde_json::json!(if cfg!(debug_assertions) { "debug" } else { "release" }));
    row.insert("volume".into(), serde_json::json!(tag.volume));
    let baseline = row.get("bin_pre").cloned().unwrap_or_else(|| tag.probe["bin_post"].clone());
    let baseline_source = if row.contains_key("bin_pre") { "before_run" } else { "context_probe" };
    row.entry("bin_baseline").or_insert(baseline);
    row.entry("bin_baseline_source").or_insert_with(|| serde_json::json!(baseline_source));
    let free = row.get("free_pre").and_then(|v| v.as_u64()).unwrap_or_else(|| free_bytes(&tag.volume));
    row.entry("free_gb").or_insert_with(|| serde_json::json!(free as f64 / 1_073_741_824.0));
    row.entry("cpu_pct").or_insert_with(|| serde_json::json!(cpu_pct()));
    // per_item 与写入的原始 sys_ms / ok 保持同一精度。
    if let (Some(sys), Some(ok)) = (row.get("sys_ms").and_then(|v| v.as_f64()), row.get("ok").and_then(|v| v.as_u64())) {
        row.insert("per_item_ms".into(), if ok > 0 { serde_json::json!(sys / ok as f64) } else { serde_json::Value::Null });
    }
    let body = serde_json::Value::Object(row).to_string();
    format!("{{\"ctx\":\"{}\",{}\n", tag.ctx, &body[1..])
}

use crate::health::util;
use crate::move_engine2::copy::{self, CopyOptions, Profile, Verify};
use crate::move_engine2::purge::{self, Mode};

#[repr(C)]
struct SystemTimeW {
    year: u16,
    month: u16,
    dow: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milli: u16,
}

#[repr(C)]
struct MemStatusEx {
    len: u32,
    mem_load: u32,
    total_phys: u64,
    avail_phys: u64,
    total_page: u64,
    avail_page: u64,
    total_virt: u64,
    avail_virt: u64,
    avail_ext: u64,
}

#[repr(C)]
struct ProcMemCounters {
    cb: u32,
    page_faults: u32,
    peak_ws: usize,
    ws: usize,
    quota_peak_paged: usize,
    quota_paged: usize,
    quota_peak_nonpaged: usize,
    quota_nonpaged: usize,
    pagefile: usize,
    peak_pagefile: usize,
}

#[link(name = "kernel32")]
extern "system" {
    fn GetDiskFreeSpaceExW(
        root: *const u16,
        free_to_caller: *mut u64,
        total: *mut u64,
        free_total: *mut u64,
    ) -> i32;
    fn GetLocalTime(st: *mut SystemTimeW);
    fn GetSystemTimes(idle: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
    fn GlobalMemoryStatusEx(m: *mut MemStatusEx) -> i32;
    fn GetCurrentProcess() -> *mut c_void;
    fn CreateFileW(
        path: *const u16,
        access: u32,
        share: u32,
        security: *mut c_void,
        disposition: u32,
        flags: u32,
        template: *mut c_void,
    ) -> *mut c_void;
    fn ReadFile(
        handle: *mut c_void,
        buf: *mut u8,
        want: u32,
        got: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
    fn CloseHandle(handle: *mut c_void) -> i32;
}

#[link(name = "psapi")]
extern "system" {
    fn GetProcessMemoryInfo(p: *mut c_void, c: *mut ProcMemCounters, cb: u32) -> i32;
}

const GENERIC_READ: u32 = 0x8000_0000;
const FILE_SHARE_ALL: u32 = 0x7;
const OPEN_EXISTING: u32 = 3;
const FILE_FLAG_NO_BUFFERING: u32 = 0x2000_0000;
const FILE_FLAG_SEQUENTIAL_SCAN: u32 = 0x0800_0000;

// ── 参数与盘况 ───────────────────────────────────────────────────────────

fn has(argv: &[String], flag: &str) -> bool {
    argv.iter().any(|a| a == flag)
}

fn flag<'a>(argv: &'a [String], name: &str) -> Option<&'a str> {
    argv.iter()
        .position(|a| a == name)
        .and_then(|p| argv.get(p + 1))
        .map(|s| s.as_str())
}

fn flag_usize(argv: &[String], name: &str, def: usize) -> usize {
    flag(argv, name)
        .and_then(|v| v.parse().ok())
        .unwrap_or(def)
}

fn flag_u64(argv: &[String], name: &str, def: u64) -> u64 {
    flag(argv, name)
        .and_then(|v| v.parse().ok())
        .unwrap_or(def)
}

fn flag_f64(argv: &[String], name: &str, def: f64) -> f64 {
    flag(argv, name)
        .and_then(|v| v.parse().ok())
        .unwrap_or(def)
}

/// 卷根：`E:\DustlessTarget\x` → `E:\`。
fn volume_root(path: &Path) -> String {
    let text = path.to_string_lossy();
    let t = text.trim_start_matches(r"\\?\");
    if t.as_bytes().get(1) == Some(&b':') {
        if let Some(head) = t.get(0..3) {
            return head.to_string();
        }
    }
    "C:\\".to_string()
}

fn free_bytes(volume: &str) -> u64 {
    let wide = util::wide(volume);
    let mut free = 0u64;
    let mut total = 0u64;
    let mut free_total = 0u64;
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, &mut total, &mut free_total) };
    if ok == 0 {
        0
    } else {
        free
    }
}

/// `<卷>:\$Recycle.Bin\<SID>\` 下一层条目数。删除被改道的直接证据。
fn bin_items(volume: &str) -> u64 {
    let base = format!("{}$Recycle.Bin", volume);
    let Ok(sids) = std::fs::read_dir(&base) else {
        return 0;
    };
    let mut count = 0u64;
    for sid in sids.flatten() {
        if let Ok(entries) = std::fs::read_dir(sid.path()) {
            count += entries.flatten().count() as u64;
        }
    }
    count
}

fn cpu_pct() -> f64 {
    unsafe {
        let mut i0 = 0u64;
        let mut k0 = 0u64;
        let mut u0 = 0u64;
        if GetSystemTimes(&mut i0, &mut k0, &mut u0) == 0 {
            return 0.0;
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
        let mut i1 = 0u64;
        let mut k1 = 0u64;
        let mut u1 = 0u64;
        if GetSystemTimes(&mut i1, &mut k1, &mut u1) == 0 {
            return 0.0;
        }
        let idle = i1.saturating_sub(i0);
        let total = (k1.saturating_sub(k0)) + (u1.saturating_sub(u0));
        if total == 0 {
            0.0
        } else {
            100.0 * (total.saturating_sub(idle)) as f64 / total as f64
        }
    }
}

pub(crate) fn sample_cpu_pct() -> f64 {
    cpu_pct()
}

fn free_mem_mb() -> u64 {
    let mut m = MemStatusEx {
        len: std::mem::size_of::<MemStatusEx>() as u32,
        mem_load: 0,
        total_phys: 0,
        avail_phys: 0,
        total_page: 0,
        avail_page: 0,
        total_virt: 0,
        avail_virt: 0,
        avail_ext: 0,
    };
    let ok = unsafe { GlobalMemoryStatusEx(&mut m) };
    if ok == 0 {
        0
    } else {
        m.avail_phys / (1024 * 1024)
    }
}

fn peak_ws_mb() -> f64 {
    let mut c = ProcMemCounters {
        cb: std::mem::size_of::<ProcMemCounters>() as u32,
        page_faults: 0,
        peak_ws: 0,
        ws: 0,
        quota_peak_paged: 0,
        quota_paged: 0,
        quota_peak_nonpaged: 0,
        quota_nonpaged: 0,
        pagefile: 0,
        peak_pagefile: 0,
    };
    let ok = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    if ok == 0 {
        0.0
    } else {
        c.peak_ws as f64 / (1024.0 * 1024.0)
    }
}

fn stamp() -> String {
    unsafe {
        let mut st: SystemTimeW = std::mem::zeroed();
        GetLocalTime(&mut st);
        format!(
            "{:04}{:02}{:02}_{:02}{:02}{:02}",
            st.year, st.month, st.day, st.hour, st.minute, st.second
        )
    }
}

/// 一条记录共用的盘况标签。
fn disk_tag() -> serde_json::Value {
    serde_json::json!({
        "cpu_pct": round1(cpu_pct()),
        "free_mem_mb": free_mem_mb(),
        "proc_peak_mb": round1(peak_ws_mb()),
    })
}

// ── 统计 ─────────────────────────────────────────────────────────────────

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = v.len();
    if n == 0 {
        0.0
    } else if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    }
}

/// 极差 / 中位，百分比。用于 E1 的 ≤15% 判据。
fn range_rel(v: &[f64]) -> f64 {
    if v.len() < 2 {
        return 0.0;
    }
    let mn = v.iter().cloned().fold(f64::INFINITY, f64::min);
    let mx = v.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let med = median(v.to_vec());
    if med == 0.0 {
        0.0
    } else {
        (mx - mn) / med * 100.0
    }
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}
fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

// ── NDJSON 落盘 ──────────────────────────────────────────────────────────

struct Sink {
    f: std::fs::File,
}

impl Sink {
    fn new(path: &Path) -> std::io::Result<Self> {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let f = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(path)?;
        let mut sink = Sink { f };
        sink.write(&context_probe());
        Ok(sink)
    }
    fn write(&mut self, v: &serde_json::Value) {
        let line = tagged_line(v);
        let _ = self.f.write_all(line.as_bytes());
        let _ = self.f.flush();
    }
}

// ── 夹具 ─────────────────────────────────────────────────────────────────

/// 在 `dir` 里建 `n` 个 `size` 字节文件，文件名 `<prefix><i>.bin`。
/// `sync` 为真时逐件落盘，避免脏页写回污染下一页的删除/改名计时（6.4.3 的教训）。
fn build_flat(
    dir: &Path,
    n: usize,
    size: usize,
    prefix: &str,
    sync: bool,
) -> std::io::Result<Vec<PathBuf>> {
    std::fs::create_dir_all(dir)?;
    let payload = vec![b'A'; size.max(1)];
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let path = dir.join(format!("{prefix}{i:06}.bin"));
        let mut f = std::fs::File::create(&path)?;
        f.write_all(&payload)?;
        if sync {
            f.sync_all()?;
        }
        out.push(path);
    }
    Ok(out)
}

/// 只列出 `<prefix>` 开头的文件，用于「删受害者、留居民」。
fn list_prefixed(dir: &Path, prefix: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(prefix) {
            out.push(entry.path());
        }
    }
    out.sort();
    out
}

/// 逐件 `DeleteFileW`（本机被改道进回收站，即产品的 t_s 通道）。
/// 返回 (成功数, 失败数, Σ单件毫秒)。
fn remove_each(files: &[PathBuf]) -> (usize, usize, f64) {
    let mut ok = 0usize;
    let mut fail = 0usize;
    let mut sum_ms = 0.0f64;
    for path in files {
        let t = Instant::now();
        let res = std::fs::remove_file(path);
        sum_ms += t.elapsed().as_secs_f64() * 1e3;
        if res.is_ok() {
            ok += 1;
        } else {
            fail += 1;
        }
    }
    (ok, fail, sum_ms)
}

/// 逐件 POSIX 删除（真摘链，不落桶），返回同上。
fn posix_each(files: &[PathBuf]) -> (usize, usize, f64) {
    let mut ok = 0usize;
    let mut fail = 0usize;
    let mut sum_ms = 0.0f64;
    for path in files {
        let t = Instant::now();
        let res = purge::posix_remove(path, false);
        sum_ms += t.elapsed().as_secs_f64() * 1e3;
        if res.is_ok() {
            ok += 1;
        } else {
            fail += 1;
        }
    }
    (ok, fail, sum_ms)
}

fn build_big(dir: &Path, name: &str, size_bytes: u64) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(name);
    let mut f = std::fs::File::create(&path)?;
    let chunk = vec![0x5Au8; 4 * 1024 * 1024];
    let mut left = size_bytes;
    while left > 0 {
        let take = left.min(chunk.len() as u64) as usize;
        f.write_all(&chunk[..take])?;
        left -= take as u64;
    }
    f.sync_all()?;
    Ok(path)
}

/// 全量读一遍并折一个简单哈希，返回 (字节, 哈希)。`nobuf` 走 FILE_FLAG_NO_BUFFERING，
/// 绕过系统文件缓存，作为「冷读」代理（本机非管理员无法清 standby list）。
fn full_read(path: &Path, nobuf: bool) -> std::io::Result<(u64, u64)> {
    let size = std::fs::metadata(path)?.len();
    let mut hash = 0xcbf29ce484222325u64;
    if nobuf {
        let wide = util::wide(&util::long_path(path).to_string_lossy());
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_ALL,
                std::ptr::null_mut(),
                OPEN_EXISTING,
                FILE_FLAG_NO_BUFFERING | FILE_FLAG_SEQUENTIAL_SCAN,
                std::ptr::null_mut(),
            )
        };
        if handle.is_null() || handle as isize == -1 {
            return Err(std::io::Error::last_os_error());
        }
        const CHUNK: usize = 4 * 1024 * 1024;
        let mut buf = vec![0u8; CHUNK + 4096];
        let base = buf.as_ptr() as usize;
        let adj = (4096 - (base & 4095)) & 4095;
        let mut total = 0u64;
        let mut result = Ok(());
        loop {
            let mut got = 0u32;
            let ptr = unsafe { buf.as_mut_ptr().add(adj) };
            let r = unsafe { ReadFile(handle, ptr, CHUNK as u32, &mut got, std::ptr::null_mut()) };
            if r == 0 {
                result = Err(std::io::Error::last_os_error());
                break;
            }
            if got == 0 {
                break;
            }
            let slice = unsafe { std::slice::from_raw_parts(ptr, got as usize) };
            // 只为防优化 + 一致性比对：逐字节 FNV 在 debug 下会变成 CPU 瓶颈（实测把
            // 读写压到 80 MB/s），这里用 O(1) 的廉价折叠，把计时还给确定性 IO。
            hash = hash.wrapping_add(slice[0] as u64).rotate_left(1);
            total += got as u64;
        }
        unsafe {
            CloseHandle(handle);
        }
        result?;
        Ok((total, hash))
    } else {
        let mut f = std::fs::File::open(path)?;
        let mut buf = vec![0u8; 1024 * 1024];
        let mut total = 0u64;
        loop {
            let got = f.read(&mut buf)?;
            if got == 0 {
                break;
            }
            hash = hash.wrapping_add(buf[0] as u64).rotate_left(1);
            total += got as u64;
        }
        Ok((total, hash))
    }
}

fn cleanup_posix(path: &Path) {
    if util::exists(path) {
        let _ = purge::delete_tree(path, Mode::Posix, None);
    }
}

// ── 分派 ─────────────────────────────────────────────────────────────────

/// 返回 true 表示已处理（主程序据此提前退出）。
pub fn dispatch(argv: &[String]) -> bool {
    if !["--bench-e1", "--bench-a2", "--bench-g3", "--bench-b3", "--bench-b4", "--bench-c3"].iter().any(|f| has(argv, f)) {
        return false;
    }
    let probe_root = PathBuf::from(flag(argv, "--root").or_else(|| flag(argv, "--src")).unwrap_or(r"E:\DustlessTarget"));
    if let Err(error) = establish_context(&probe_root, argv) {
        eprintln!("测量中止：{error}");
        return true;
    }
    if has(argv, "--bench-e1") {
        e1(argv);
        return true;
    }
    if has(argv, "--bench-a2") {
        a2(argv);
        return true;
    }
    if has(argv, "--bench-g3") {
        g3(argv);
        return true;
    }
    if has(argv, "--bench-b3") {
        b3(argv);
        return true;
    }
    if has(argv, "--bench-b4") {
        b4(argv);
        return true;
    }
    if has(argv, "--bench-c3") {
        c3(argv);
        return true;
    }
    false
}

// ── E1 基线漂移 ──────────────────────────────────────────────────────────

/// 流程：填盘 → 同上下文 remove_file → 等待 60 秒 → 连续五轮。
/// 是否释放块以 free/bin 原始变化为准，不从标签推断 TRIM 是否发生。
fn e1(argv: &[String]) {
    let root = PathBuf::from(flag(argv, "--root").unwrap_or(r"E:\DustlessTarget\e1"));
    let fill_gb = flag_f64(argv, "--fill-gb", 3.0);
    let settle = flag_u64(argv, "--settle", 60);
    let n = flag_usize(argv, "--n", 4000);
    let reps = flag_usize(argv, "--reps", 5);
    let out = PathBuf::from(
        flag(argv, "--out")
            .map(str::to_string)
            .unwrap_or_else(|| format!("testlogs/bench-e1-{}.ndjson", stamp())),
    );
    let volume = volume_root(&root);
    let mut sink = Sink::new(&out).expect("写不了 NDJSON");
    println!(
        "bench-e1 root={} volume={} fill={}GB settle={}s n={} reps={} out={}",
        root.display(),
        volume,
        fill_gb,
        settle,
        n,
        reps,
        out.display()
    );

    // 每次使用新目录，保留先前夹具和失败文件，不做 POSIX 收尾。
    let run_root = root.join(format!("run-{}-{}", stamp(), std::process::id()));
    std::fs::create_dir(&run_root).expect("创建独立 E1 目录失败");
    let fill_dir = run_root.join("fill");
    let free_before_fill = free_bytes(&volume);
    let files_needed = if fill_gb <= 0.0 {
        0u64
    } else {
        ((fill_gb * 1024.0) / 256.0).ceil().max(1.0) as u64
    };
    let mut fill_paths = Vec::new();
    let t_fill = Instant::now();
    for i in 0..files_needed {
        match build_big(&fill_dir, &format!("fill{i:03}.bin"), 256 * 1024 * 1024) {
            Ok(p) => fill_paths.push(p),
            Err(e) => {
                println!("preheat 写失败：{e}");
                break;
            }
        }
    }
    let fill_ms = t_fill.elapsed().as_millis() as u64;
    let free_after_fill = free_bytes(&volume);
    println!(
        "preheat {} 文件 {:.1} GB，{} ms，free {}→{}（{:+.2} GB）",
        fill_paths.len(),
        (fill_paths.len() as f64 * 256.0) / 1024.0,
        fill_ms,
        free_before_fill,
        free_after_fill,
        (free_after_fill as i64 - free_before_fill as i64) as f64 / 1e9
    );
    sink.write(&serde_json::json!({
        "phase": "preheat", "item": "E1", "fill_files": fill_paths.len(),
        "fill_ms": fill_ms, "free_before": free_before_fill, "free_after": free_after_fill,
        "disk": disk_tag(),
    }));

    let bin_before_delete = bin_items(&volume);
    let free_before_delete = free_bytes(&volume);
    let (fill_ok, fill_fail, fill_delete_ms) = remove_each(&fill_paths);
    let free_after_delete = free_bytes(&volume);
    let bin_after_delete = bin_items(&volume);
    sink.write(&serde_json::json!({
        "phase": "preheat_delete", "item": "E1", "ok": fill_ok, "fail": fill_fail,
        "sys_ms": fill_delete_ms, "n": fill_paths.len(),
        "bin_pre": bin_before_delete, "bin_post": bin_after_delete,
        "bin_delta": bin_after_delete as i64 - bin_before_delete as i64,
        "free_pre": free_before_delete, "free_post": free_after_delete,
        "free_delta": free_after_delete as i64 - free_before_delete as i64,
        "settle_s": settle, "run_root": run_root,
    }));

    if settle > 0 {
        println!("settle {settle}s ...");
        std::thread::sleep(std::time::Duration::from_secs(settle));
    }

    let mut per_items = Vec::new();
    let mut rerouted = false;
    let mut reclaimed = false;
    let mut all_bin_proven = reps == 5;
    let mut all_perm_proven = reps == 5;
    for rep in 1..=reps {
        let base = run_root.join("fx").join(format!("r{rep}"));
        let free_pre = free_bytes(&volume);
        let bin_pre = bin_items(&volume);
        let files = build_flat(&base, n, 1024, "f", true).expect("建夹具失败");
        let free_built = free_bytes(&volume);
        let cpu0 = cpu_pct();
        let t = Instant::now();
        let (ok, fail, sys_ms) = remove_each(&files);
        let wall_ms = t.elapsed().as_secs_f64() * 1e3;
        let free_post = free_bytes(&volume);
        let bin_post = bin_items(&volume);
        let per_item = if ok > 0 { sys_ms / ok as f64 } else { 0.0 };
        let bin_delta = bin_post as i64 - bin_pre as i64;
        let free_delta = free_post as i64 - free_built as i64;
        all_bin_proven &= ok == n && fail == 0 && bin_delta == 2 * ok as i64;
        all_perm_proven &= ok == n && fail == 0 && bin_delta == 0;
        if bin_delta > 0 {
            rerouted = true;
        }
        if free_delta > 0 {
            reclaimed = true;
        }
        per_items.push(sys_ms);
        println!(
            "E1 r{rep} {}/{} sys {:.0} ms  {:.2} ms/件  wall {:.0} ms  freeΔ删后 {:+.2} MB  binΔ {:+}  cpu {:.0}%",
            ok,
            ok + fail,
            sys_ms,
            per_item,
            wall_ms,
            free_delta as f64 / 1e6,
            bin_delta,
            cpu0
        );
        sink.write(&serde_json::json!({
            "phase": "run", "item": "E1", "rep": rep, "n": n,
            "ok": ok, "fail": fail, "sys_ms": round3(sys_ms), "wall_ms": round3(wall_ms),
            "per_item_ms": round3(per_item),
            "free_pre": free_pre, "free_built": free_built, "free_post": free_post,
            "free_delta_after_delete": free_delta,
            "bin_pre": bin_pre, "bin_post": bin_post,
            "bin_delta": bin_delta,
            "cpu_pct": round1(cpu0), "volume": &volume,
        }));
    }

    let med = median(per_items.clone());
    let rng = range_rel(&per_items);
    println!(
        "E1 汇总：{reps} 次 sys_ms 中位 {:.0}，极差 {:.1}%（判据 ≤15%）",
        med, rng
    );
    println!("E1 每轮产品口径证明={all_bin_proven}，永久删除对照证明={all_perm_proven}。TRIM 未直接测量，预热删除释放情况见原始记录。");
    sink.write(&serde_json::json!({
        "phase": "summary", "item": "E1", "reps": reps,
        "median_sys_ms": round3(med), "range_pct": round1(rng),
        "criterion_pct": 15.0, "pass": rng <= 15.0 && all_bin_proven && n == 4000 && settle >= 60 && fill_fail == 0 && fill_ok > 0,
        "all_bin_proven": all_bin_proven, "all_perm_proven": all_perm_proven,
        "trim_observed": false, "settle_s": settle, "run_root": run_root,
        "rerouted": rerouted, "free_reclaimed": reclaimed,
        "disk": disk_tag(),
    }));

    println!("夹具保留于 {}，free now {}", run_root.display(), free_bytes(&volume));
}

// ── A2 两万文件三档删除 ──────────────────────────────────────────────────

/// 三档 = purge 的三个 Mode（整目录语义）：recycle / posix / legacy，各 reps 次。
/// 另测逐件通道（unlink 回收站 / posix）以核对「recycle 档 N×5.7ms」判据——
/// 该判据只对逐件进桶成立，整目录进桶按 6.4 是 40–48 µs/件。
fn a2(argv: &[String]) {
    let root = PathBuf::from(flag(argv, "--root").unwrap_or(r"DustlessTarget-a2".into()));
    let root = if root.is_relative() {
        PathBuf::from(format!(r"E:\DustlessTarget\{}", root.display()))
    } else {
        root
    };
    let n = flag_usize(argv, "--n", 20000);
    let reps = flag_usize(argv, "--reps", 3);
    let out = PathBuf::from(
        flag(argv, "--out")
            .map(str::to_string)
            .unwrap_or_else(|| format!("testlogs/bench-a2-{}.ndjson", stamp())),
    );
    let volume = volume_root(&root);
    let mut sink = Sink::new(&out).expect("写不了 NDJSON");
    println!(
        "bench-a2 root={} volume={} n={} reps={} out={}",
        root.display(),
        volume,
        n,
        reps,
        out.display()
    );

    let mut whole: Vec<(String, f64)> = Vec::new();
    let mut perf: Vec<(String, f64)> = Vec::new();

    for rep in 1..=reps {
        // 整目录三档
        for (mode, name) in [
            (Mode::Recycle, "recycle"),
            (Mode::Posix, "posix"),
            (Mode::Legacy, "legacy"),
        ] {
            let base = root.join("fx").join(format!("w-{name}-r{rep}"));
            let _ = std::fs::remove_dir_all(util::long_path(&base));
            if build_flat(&base, n, 1024, "f", false).is_err() {
                println!("A2 整目录夹具失败 {name} r{rep}");
                continue;
            }
            let free_pre = free_bytes(&volume);
            let bin_pre = bin_items(&volume);
            let cpu0 = cpu_pct();
            let t = Instant::now();
            let res = purge::delete_tree(&base, mode, None);
            let wall_ms = t.elapsed().as_secs_f64() * 1e3;
            let free_post = free_bytes(&volume);
            let bin_post = bin_items(&volume);
            match res {
                Ok(r) => {
                    let per = if r.files > 0 {
                        wall_ms / r.files as f64
                    } else {
                        0.0
                    };
                    whole.push((name.to_string(), wall_ms));
                    println!(
                        "A2 整目录 {name} r{rep} files={} {:.0} ms {:.3} ms/件 freeΔ{:+.1}MB binΔ{:+} rec={}",
                        r.files,
                        wall_ms,
                        per,
                        (free_post as i64 - free_pre as i64) as f64 / 1e6,
                        bin_post as i64 - bin_pre as i64,
                        r.recoverable
                    );
                    sink.write(&serde_json::json!({
                        "item": "A2", "family": "whole", "mode": name, "rep": rep,
                        "n": n, "files": r.files, "wall_ms": round3(wall_ms),
                        "per_item_ms": round3(per), "recoverable": r.recoverable,
                        "free_delta": free_post as i64 - free_pre as i64,
                        "bin_delta": bin_post as i64 - bin_pre as i64,
                        "bin_pre": bin_pre, "bin_post": bin_post,
                        "ok": r.files, "sys_ms": wall_ms,
                        "timing_basis": "whole_directory_wall",
                        "cpu_pct": round1(cpu0), "volume": &volume,
                    }));
                }
                Err(e) => println!("A2 整目录 {name} r{rep} 失败：{e}"),
            }
            cleanup_posix(&base);
        }

        // 逐件通道：逐件进桶（改判据 N×5.7ms）与逐件 POSIX。
        let base = root.join("fx").join(format!("p-unlink-r{rep}"));
        let _ = std::fs::remove_dir_all(util::long_path(&base));
        if let Ok(files) = build_flat(&base, n, 1024, "f", true) {
            let free_pre = free_bytes(&volume);
            let bin_pre = bin_items(&volume);
            let cpu0 = cpu_pct();
            let t = Instant::now();
            let (ok, fail, sys_ms) = remove_each(&files);
            let wall_ms = t.elapsed().as_secs_f64() * 1e3;
            let free_post = free_bytes(&volume);
            let bin_post = bin_items(&volume);
            let per = if ok > 0 { sys_ms / ok as f64 } else { 0.0 };
            perf.push(("unlink".into(), sys_ms));
            println!(
                "A2 逐件 unlink r{rep} {}/{} sys {:.0} ms {:.3} ms/件 freeΔ{:+.1}MB binΔ{:+}",
                ok,
                ok + fail,
                sys_ms,
                per,
                (free_post as i64 - free_pre as i64) as f64 / 1e6,
                bin_post as i64 - bin_pre as i64
            );
            sink.write(&serde_json::json!({
                "item": "A2", "family": "perfile", "mode": "unlink", "rep": rep,
                "n": n, "ok": ok, "fail": fail, "sys_ms": round3(sys_ms), "wall_ms": round3(wall_ms),
                "per_item_ms": round3(per),
                "free_delta": free_post as i64 - free_pre as i64,
                "bin_delta": bin_post as i64 - bin_pre as i64,
                "bin_pre": bin_pre, "bin_post": bin_post,
                "cpu_pct": round1(cpu0), "volume": &volume,
            }));
        }
        cleanup_posix(&base);

        // 逐件 POSIX 只跑一轮（真删除，快；用于和 unlink 对照）。
        if rep == 1 {
            let base = root.join("fx").join("p-posix");
            let _ = std::fs::remove_dir_all(util::long_path(&base));
            if let Ok(files) = build_flat(&base, n, 1024, "f", true) {
                let cpu0 = cpu_pct();
                let t = Instant::now();
                let (ok, fail, sys_ms) = posix_each(&files);
                let wall_ms = t.elapsed().as_secs_f64() * 1e3;
                let per = if ok > 0 { sys_ms / ok as f64 } else { 0.0 };
                perf.push(("posix".into(), sys_ms));
                println!(
                    "A2 逐件 posix r1 {}/{} sys {:.0} ms {:.3} ms/件",
                    ok,
                    ok + fail,
                    sys_ms,
                    per
                );
                sink.write(&serde_json::json!({
                    "item": "A2", "family": "perfile", "mode": "posix", "rep": 1,
                    "n": n, "ok": ok, "fail": fail, "sys_ms": round3(sys_ms), "wall_ms": round3(wall_ms),
                    "per_item_ms": round3(per), "cpu_pct": round1(cpu0), "volume": &volume,
                }));
            }
            cleanup_posix(&base);
        }
    }

    println!("── A2 汇总（整目录，N={n}）──");
    for name in ["recycle", "posix", "legacy"] {
        let v: Vec<f64> = whole
            .iter()
            .filter(|(m, _)| m == name)
            .map(|(_, x)| *x)
            .collect();
        if !v.is_empty() {
            println!(
                "  {name}: 中位 {:.1} ms，区间 {:.1}–{:.1} ms，每件 {:.4} ms",
                median(v.clone()),
                v.iter().cloned().fold(f64::INFINITY, f64::min),
                v.iter().cloned().fold(f64::NEG_INFINITY, f64::max),
                median(v.clone()) / n as f64
            );
        }
    }
    println!("── A2 汇总（逐件，N={n}）──");
    for name in ["unlink", "posix"] {
        let v: Vec<f64> = perf
            .iter()
            .filter(|(m, _)| m == name)
            .map(|(_, x)| *x)
            .collect();
        if !v.is_empty() {
            let med = median(v.clone());
            println!(
                "  {name}: 中位 {:.0} ms = {:.2} ms/件，极差 {:.1}%，对照 N×5.7ms={:.0} ms（偏差 {:+.1}%）",
                med,
                med / n as f64,
                range_rel(&v),
                n as f64 * 5.7,
                (med / (n as f64 * 5.7) - 1.0) * 100.0
            );
        }
    }
    sink.write(&serde_json::json!({
        "phase": "summary", "item": "A2", "n": n, "reps": reps,
        "disk": disk_tag(),
    }));
    cleanup_posix(&root.join("fx"));
    println!("cleanup done");
}

// ── G3 父目录效应 + 桶规模斜率 ───────────────────────────────────────────

/// 同一批受害者文件，分别放进「空目录」与「已有 P 条」的目录各删一次。
/// 再补一段桶条目规模 → 删除成本斜率，增量目标 ≥10 万条。
fn g3(argv: &[String]) {
    let root = PathBuf::from(flag(argv, "--root").unwrap_or(r"E:\DustlessTarget\g3"));
    let m = flag_usize(argv, "--m", 1000);
    let reps = flag_usize(argv, "--reps", 3);
    let occ_spec = flag(argv, "--occs").unwrap_or("0,1000,4000,8000,16000");
    let occs: Vec<usize> = occ_spec
        .split(',')
        .filter_map(|s| s.trim().parse().ok())
        .collect();
    let inflate_n = flag_usize(argv, "--inflate", 50000);
    let out = PathBuf::from(
        flag(argv, "--out")
            .map(str::to_string)
            .unwrap_or_else(|| format!("testlogs/bench-g3-{}.ndjson", stamp())),
    );
    let volume = volume_root(&root);
    let mut sink = Sink::new(&out).expect("写不了 NDJSON");
    println!(
        "bench-g3 root={} volume={} m={} occs={:?} reps={} inflate={} out={}",
        root.display(),
        volume,
        m,
        occs,
        reps,
        inflate_n,
        out.display()
    );

    let mut by_occ: Vec<(usize, f64)> = Vec::new();
    for rep in 1..=reps {
        for &occ in &occs {
            let dir = root.join("fx").join(format!("o{occ}-r{rep}"));
            let _ = std::fs::remove_dir_all(util::long_path(&dir));
            let Ok(_) = build_flat(&dir, occ, 1024, "resident", false) else {
                println!("G3 居民夹具失败 occ={occ} r{rep}");
                continue;
            };
            let victims = build_flat(&dir, m, 1024, "victim", true).expect("受害者夹具失败");
            let bin_pre = bin_items(&volume);
            let cpu0 = cpu_pct();
            let t = Instant::now();
            let (ok, fail, sys_ms) = remove_each(&victims);
            let wall_ms = t.elapsed().as_secs_f64() * 1e3;
            let bin_post = bin_items(&volume);
            let per = if ok > 0 { sys_ms / ok as f64 } else { 0.0 };
            by_occ.push((occ, per));
            println!(
                "G3 occ={occ:>6} r{rep} 删 {ok}/{m} {:.2} ms/件 wall {:.0} ms binΔ{:+}",
                per,
                wall_ms,
                bin_post as i64 - bin_pre as i64
            );
            sink.write(&serde_json::json!({
                "item": "G3", "part": "parent", "occupancy": occ, "rep": rep,
                "m": m, "ok": ok, "fail": fail, "sys_ms": round3(sys_ms),
                "wall_ms": round3(wall_ms), "per_item_ms": round3(per),
                "bin_delta": bin_post as i64 - bin_pre as i64,
                "cpu_pct": round1(cpu0), "volume": &volume,
            }));
            cleanup_posix(&dir);
        }
    }

    println!("── G3 父目录效应（m={m}）──");
    let mut med_by_occ: Vec<(usize, f64)> = Vec::new();
    for &occ in &occs {
        let v: Vec<f64> = by_occ
            .iter()
            .filter(|(o, _)| *o == occ)
            .map(|(_, x)| *x)
            .collect();
        if !v.is_empty() {
            let len = v.len();
            let med = median(v);
            med_by_occ.push((occ, med));
            println!("  occ={occ:>6}: 中位 {:.2} ms/件（{} 次）", med, len);
        }
    }
    if let Some(&(o0, p0)) = med_by_occ.first() {
        for &(o, p) in &med_by_occ[1..] {
            println!(
                "  差值 occ {o0}→{o}: {:+.2} ms/件（{:+.0}%）",
                p - p0,
                if p0 > 0.0 { (p / p0 - 1.0) * 100.0 } else { 0.0 }
            );
        }
    }
    // 拐点：相邻档之间涨幅最大的一处
    let mut best_jump = (0.0f64, 0usize, 0usize);
    for w in med_by_occ.windows(2) {
        let (o1, p1) = w[0];
        let (o2, p2) = w[1];
        let jump = if p1 > 0.0 { p2 / p1 } else { 1.0 };
        if jump > best_jump.0 {
            best_jump = (jump, o1, o2);
        }
    }
    if best_jump.0 > 0.0 {
        println!(
            "  拐点：occ {} → {} 每件成本 ×{:.2}",
            best_jump.1, best_jump.2, best_jump.0
        );
    }

    // 桶规模斜率：先测基线条目规模下的删除成本，再灌入 ≥+10 万桶条目，再测一次。
    println!("── G3 桶规模斜率（目标增量 ≥10 万条）──");
    let ms_per_2k = |root: &Path, volume: &str, tag: &str, sink: &mut Sink| -> Option<f64> {
        let dir = root.join("fx").join(tag);
        let _ = std::fs::remove_dir_all(util::long_path(&dir));
        let files = build_flat(&dir, 2000, 1024, "s", true).ok()?;
        let bin0 = bin_items(volume);
        let cpu0 = cpu_pct();
        let t = Instant::now();
        let (ok, fail, sys_ms) = remove_each(&files);
        let wall_ms = t.elapsed().as_secs_f64() * 1e3;
        let per = if ok > 0 { sys_ms / ok as f64 } else { 0.0 };
        let bin1 = bin_items(volume);
        println!(
            "  斜率测 {tag}: bin {bin0} → {bin1}，{:.2} ms/件，wall {:.0} ms",
            per, wall_ms
        );
        sink.write(&serde_json::json!({
            "item": "G3", "part": "slope_point", "tag": tag,
            "bin_items": bin1, "per_item_ms": round3(per), "wall_ms": round3(wall_ms),
            "ok": ok, "fail": fail, "sys_ms": sys_ms,
            "bin_pre": bin0, "bin_post": bin1, "bin_delta": bin1 as i64 - bin0 as i64,
            "cpu_pct": round1(cpu0), "volume": volume,
        }));
        cleanup_posix(&dir);
        Some(per)
    };

    let bin_a = bin_items(&volume);
    let per_a = ms_per_2k(&root, &volume, "slope-a", &mut sink);

    // 本上下文不进桶时只记录该上下文，不能外推产品路径的桶规模效应。
    let probe_dir = root.join("fx").join("probe");
    let _ = std::fs::remove_dir_all(util::long_path(&probe_dir));
    let mut probe_delta = 0i64;
    if let Ok(files) = build_flat(&probe_dir, 200, 1024, "p", true) {
        let b0 = bin_items(&volume);
        let _ = remove_each(&files);
        probe_delta = bin_items(&volume) as i64 - b0 as i64;
    }
    cleanup_posix(&probe_dir);

    if probe_delta == 0 {
        println!(
            "  桶斜率 [未运行]：本上下文探针 binΔ=0，当前 bin={bin_a}，缺 ctx=bin 下 ≥10 万条梯度，无法判断产品路径斜率。下一条命令 --bench-g3 --ctx bin --inflate 50000。"
        );
        sink.write(&serde_json::json!({
            "item": "G3", "part": "slope", "not_run": true,
            "why": "current context probe bin_delta=0; product-context slope remains unmeasured",
            "next_command": "omnisweep-native.exe --bench-g3 --ctx bin --inflate 50000 --out testlogs/bench-g3-new-ctx-bin.ndjson",
            "bin_items": bin_a, "per_item_ms": per_a.map(round3),
            "disk": disk_tag(),
        }));
    } else {
        let infl_dir = root.join("fx").join("inflate");
        let _ = std::fs::remove_dir_all(util::long_path(&infl_dir));
        let t_inf = Instant::now();
        if let Ok(files) = build_flat(&infl_dir, inflate_n, 1024, "infl", false) {
            let _ = remove_each(&files);
        }
        cleanup_posix(&infl_dir);
        let infl_ms = t_inf.elapsed().as_millis() as u64;
        let bin_b = bin_items(&volume);
        println!(
            "  灌桶：删了 {inflate_n} 件，{} ms，bin {bin_a} → {bin_b}（{:+}）",
            infl_ms,
            bin_b as i64 - bin_a as i64
        );
        let per_b = ms_per_2k(&root, &volume, "slope-b", &mut sink);
        if let (Some(pa), Some(pb)) = (per_a, per_b) {
            let dbin = bin_b as i64 - bin_a as i64;
            if dbin != 0 {
                println!(
                    "  斜率：{:.3} ms/件 @bin{} → {:.3} ms/件 @bin{}，斜率 {:+.4} ms / 10 万条",
                    pa,
                    bin_a,
                    pb,
                    bin_b,
                    (pb - pa) / (dbin as f64 / 100_000.0)
                );
                sink.write(&serde_json::json!({
                    "item": "G3", "part": "slope", "bin_a": bin_a, "bin_b": bin_b,
                    "per_a_ms": round3(pa), "per_b_ms": round3(pb),
                    "delta_bin": dbin,
                    "slope_ms_per_100k": round3((pb - pa) / (dbin as f64 / 100_000.0)),
                    "disk": disk_tag(),
                }));
            }
        }
    }
    sink.write(&serde_json::json!({
        "phase": "summary", "item": "G3", "disk": disk_tag(),
    }));
    cleanup_posix(&root.join("fx"));
    println!("cleanup done");
}

// ── B3 冷缓存 full 校验 ──────────────────────────────────────────────────

fn b3(argv: &[String]) {
    let root = PathBuf::from(flag(argv, "--root").unwrap_or(r"E:\DustlessTarget\b3"));
    let size_mb = flag_u64(argv, "--mb", 256);
    let reps = flag_usize(argv, "--reps", 3);
    let out = PathBuf::from(
        flag(argv, "--out")
            .map(str::to_string)
            .unwrap_or_else(|| format!("testlogs/bench-b3-{}.ndjson", stamp())),
    );
    let volume = volume_root(&root);
    let mut sink = Sink::new(&out).expect("写不了 NDJSON");
    println!(
        "bench-b3 root={} volume={} mb={} reps={} out={}",
        root.display(),
        volume,
        size_mb,
        reps,
        out.display()
    );
    let src_dir = root.join("src");
    let src = build_big(&src_dir, "big.bin", size_mb * 1024 * 1024).expect("建大文件失败");
    let dst_root = root.join("dst");

    let mut hots = Vec::new();
    let mut colds = Vec::new();
    for rep in 1..=reps {
        let _ = std::fs::remove_dir_all(util::long_path(&dst_root));
        let mut stats = copy::CopyStats::default();
        let mut opts = CopyOptions::default();
        opts.verify = Verify::Size;
        opts.profile = Profile::Data;
        let t = Instant::now();
        let copied = copy::copy_tree_opts(&src_dir, &dst_root, &mut stats, &opts);
        let copy_ms = t.elapsed().as_millis() as u64;
        if copied.is_err() {
            println!("B3 复制失败：{}", copied.unwrap_err());
            continue;
        }
        let dst = dst_root.join("big.bin");
        let cpu0 = cpu_pct();
        let t = Instant::now();
        let hot = full_read(&dst, false);
        let hot_ms = t.elapsed().as_secs_f64() * 1e3;
        let t = Instant::now();
        let cold = full_read(&dst, true);
        let cold_ms = t.elapsed().as_secs_f64() * 1e3;
        match (hot, cold) {
            (Ok((hb, hhash)), Ok((cb, chash))) => {
                let same = hb == cb;
                hots.push(hot_ms);
                colds.push(cold_ms);
                let mb = hb as f64 / (1024.0 * 1024.0);
                println!(
                    "B3 r{rep} {:.0} MB copy {} ms，hot {:.0} ms（{:.0} MB/s），cold {:.0} ms（{:.0} MB/s），同字节={}",
                    mb,
                    copy_ms,
                    hot_ms,
                    mb / (hot_ms / 1000.0),
                    cold_ms,
                    mb / (cold_ms / 1000.0),
                    same
                );
                sink.write(&serde_json::json!({
                    "item": "B3", "rep": rep, "bytes": hb, "copy_ms": copy_ms,
                    "hot_ms": round1(hot_ms), "cold_ms": round1(cold_ms),
                    "hot_ratio": round3(if hot_ms > 0.0 { cold_ms / hot_ms } else { 0.0 }),
                    "same_hash": same, "cpu_pct": round1(cpu0), "volume": &volume,
                }));
            }
            _ => println!("B3 r{rep} 读失败"),
        }
        let _ = std::fs::remove_dir_all(util::long_path(&dst_root));
    }
    if !hots.is_empty() {
        println!(
            "B3 汇总：hot 中位 {:.0} ms，cold 中位 {:.0} ms，cold/hot = {:.2}×",
            median(hots.clone()),
            median(colds.clone()),
            median(colds.clone()) / median(hots.clone()).max(1.0)
        );
    }
    cleanup_posix(&root);
    println!("cleanup done");
}

// ── B4 300 MB 单文件分块 ─────────────────────────────────────────────────

fn b4(argv: &[String]) {
    let root = PathBuf::from(flag(argv, "--root").unwrap_or(r"E:\DustlessTarget\b4"));
    let size_mb = flag_u64(argv, "--mb", 300);
    let reps = flag_usize(argv, "--reps", 3);
    let out = PathBuf::from(
        flag(argv, "--out")
            .map(str::to_string)
            .unwrap_or_else(|| format!("testlogs/bench-b4-{}.ndjson", stamp())),
    );
    let volume = volume_root(&root);
    let mut sink = Sink::new(&out).expect("写不了 NDJSON");
    println!(
        "bench-b4 root={} volume={} mb={} reps={} out={}",
        root.display(),
        volume,
        size_mb,
        reps,
        out.display()
    );
    let src_dir = root.join("src");
    let src = build_big(&src_dir, "big.bin", size_mb * 1024 * 1024).expect("建大文件失败");
    let bytes = std::fs::metadata(&src).map(|m| m.len()).unwrap_or(0);

    let mut chunked = Vec::new();
    let mut plain = Vec::new();
    // copy_tree_opts 对目标只用 create_dir（非递归），先把父目录建出来。
    let _ = std::fs::create_dir_all(root.join("dst"));
    for rep in 1..=reps {
        for (label, threshold, bucket) in [
            ("chunk4MB", copy::CopyOptions::default().big_threshold, &mut chunked),
            ("plain64K", u64::MAX, &mut plain),
        ] {
            let dst = root.join("dst").join(format!("{label}-r{rep}"));
            let _ = std::fs::remove_dir_all(util::long_path(&dst));
            let mut stats = copy::CopyStats::default();
            let mut opts = CopyOptions::default();
            opts.verify = Verify::Size;
            opts.profile = Profile::Data;
            opts.big_threshold = threshold;
            let cpu0 = cpu_pct();
            let t = Instant::now();
            let res = copy::copy_tree_opts(&src_dir, &dst, &mut stats, &opts);
            let ms = t.elapsed().as_secs_f64() * 1e3;
            if let Err(e) = res {
                println!("B4 {label} r{rep} 复制失败：{e}");
                continue;
            }
            let got = std::fs::metadata(dst.join("big.bin")).map(|m| m.len()).unwrap_or(0);
            bucket.push(ms);
            println!(
                "B4 {label} r{rep} {} MB {:.0} ms {:.0} MB/s 同大小={}",
                bytes / (1024 * 1024),
                ms,
                bytes as f64 / (1024.0 * 1024.0) / (ms / 1000.0),
                got == bytes
            );
            sink.write(&serde_json::json!({
                "item": "B4", "path": label, "rep": rep, "bytes": bytes,
                "ms": round1(ms), "mbps": round1(bytes as f64 / (1024.0 * 1024.0) / (ms / 1000.0)),
                "same_size": got == bytes, "cpu_pct": round1(cpu0), "volume": &volume,
            }));
            let _ = std::fs::remove_dir_all(util::long_path(&dst));
        }
    }
    if !chunked.is_empty() && !plain.is_empty() {
        println!(
            "B4 汇总：分块 4MB 中位 {:.0} ms，普通 64K 中位 {:.0} ms，差 {:+.0}%",
            median(chunked.clone()),
            median(plain.clone()),
            (median(chunked.clone()) / median(plain.clone()).max(1.0) - 1.0) * 100.0
        );
    }
    cleanup_posix(&root);
    println!("cleanup done");
}

// ── C3 跨卷移动（复制 + 校验 + 删源）─────────────────────────────────────

fn c3(argv: &[String]) {
    let src_root = PathBuf::from(flag(argv, "--src").unwrap_or(r"E:\DustlessTarget\c3\src"));
    let dst_root = PathBuf::from(flag(argv, "--dst").unwrap_or(r"C:\Users\xyh\AppData\Local\Temp\phanthy-codeo\c3dst"));
    let n = flag_usize(argv, "--n", 4000);
    let size_kb = flag_usize(argv, "--size-kb", 1);
    let reps = flag_usize(argv, "--reps", 5);
    let out = PathBuf::from(
        flag(argv, "--out")
            .map(str::to_string)
            .unwrap_or_else(|| format!("testlogs/bench-c3-{}.ndjson", stamp())),
    );
    let src_vol = volume_root(&src_root);
    let dst_vol = volume_root(&dst_root);
    let mut sink = Sink::new(&out).expect("写不了 NDJSON");
    println!(
        "bench-c3 src={}({}) dst={}({}) n={} size={}KB reps={} out={}",
        src_root.display(),
        src_vol,
        dst_root.display(),
        dst_vol,
        n,
        size_kb,
        reps,
        out.display()
    );
    if src_vol == dst_vol {
        println!("警告：源与目标同一卷，不是跨卷移动");
    }

    let mut totals = Vec::new();
    let _ = std::fs::create_dir_all(&dst_root);
    for rep in 1..=reps {
        let _ = std::fs::remove_dir_all(util::long_path(&src_root));
        let files = build_flat(&src_root, n, size_kb * 1024, "f", true).expect("建夹具失败");
        let bytes: u64 = files
            .iter()
            .filter_map(|p| std::fs::metadata(p).ok().map(|m| m.len()))
            .sum();
        let dst = dst_root.join(format!("r{rep}"));
        let _ = std::fs::remove_dir_all(util::long_path(&dst));
        let mut stats = copy::CopyStats::default();
        let mut opts = CopyOptions::default();
        opts.verify = Verify::Sample;
        opts.profile = Profile::Data;
        let cpu0 = cpu_pct();

        let t = Instant::now();
        let copied = copy::copy_tree_opts(&src_root, &dst, &mut stats, &opts);
        let copy_ms = t.elapsed().as_secs_f64() * 1e3;
        if copied.is_err() {
            println!("C3 r{rep} 复制失败：{}", copied.unwrap_err());
            continue;
        }
        let t = Instant::now();
        let verified = copy::verify_tree_opts(&src_root, &dst, &opts);
        let verify_ms = t.elapsed().as_secs_f64() * 1e3;
        let vok = verified.is_ok();
        let t = Instant::now();
        let del = purge::delete_tree(&src_root, Mode::Posix, None);
        let delete_ms = t.elapsed().as_secs_f64() * 1e3;
        let del_ok = del.is_ok();
        let total_ms = copy_ms + verify_ms + delete_ms;
        totals.push(total_ms);
        println!(
            "C3 r{rep} {} MB copy {:.0} ms，verify {:.0} ms（{}），del_src {:.0} ms（{}），合计 {:.0} ms",
            bytes / (1024 * 1024),
            copy_ms,
            verify_ms,
            vok,
            delete_ms,
            del_ok,
            total_ms
        );
        sink.write(&serde_json::json!({
            "item": "C3", "rep": rep, "bytes": bytes, "src_vol": src_vol, "dst_vol": dst_vol,
            "copy_ms": round1(copy_ms), "verify_ms": round1(verify_ms),
            "delete_src_ms": round1(delete_ms), "total_ms": round1(total_ms),
            "verify_ok": vok, "delete_ok": del_ok,
            "cpu_pct": round1(cpu0), "volume": &src_vol,
        }));
        let _ = std::fs::remove_dir_all(util::long_path(&dst));
    }
    if !totals.is_empty() {
        println!("C3 汇总：端到端中位 {:.0} ms，极差 {:.1}%", median(totals.clone()), range_rel(&totals));
    }
    cleanup_posix(&src_root);
    println!("cleanup done");
}
