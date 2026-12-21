//! 自定路径清理（模块 A）。
//!
//! 设计约束（来自任务书）：
//! - 配置存 `%APPDATA%\wc.dyblog.online\custom-paths.json`，原子写入；
//! - 扫描不跟随符号链接 / 目录联接，单条路径 30 秒截断，并发上限 4 线程；
//! - 清理一律走回收站，绝不 `remove_file` / `remove_dir_all`；
//! - 执行前过 7 条安全红线，拒绝的原因写进 `failed`，由界面负责弹窗确认。

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::hash::{BuildHasher, Hash, Hasher};
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// `FILE_ATTRIBUTE_REPARSE_POINT`：符号链接、目录联接、云占位文件都带这个位。
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
/// 单条路径的扫描上限。
const PATH_TIMEOUT: Duration = Duration::from_secs(30);
/// 并发上限。
const MAX_WORKERS: usize = 4;
/// 明确跳过的系统目录（不区分大小写）。
const SKIP_DIRS: [&str; 2] = ["$recycle.bin", "system volume information"];

const REASON_TIMEOUT: &str = "超时：单条路径超过 30 秒，已截断";
const REASON_BUDGET: &str = "超时：总预算耗尽，未扫完";
const REASON_REPARSE: &str = "符号链接/目录联接，已跳过";

// ── A1 数据结构 ─────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CustomPath {
    /// 时间戳 + 随机后缀，不引 uuid 依赖
    pub id: String,
    /// 绝对路径
    pub path: String,
    /// "dir" | "file"
    pub kind: String,
    pub recursive: bool,
    /// 空 = 全部；只支持 `*` 和 `?`
    #[serde(default)]
    pub patterns: Vec<String>,
    #[serde(default)]
    pub note: String,
}

impl CustomPath {
    pub fn new(path: impl Into<String>, kind: &str) -> Self {
        Self {
            id: new_id(),
            path: path.into(),
            kind: kind.to_string(),
            recursive: true,
            patterns: Vec::new(),
            note: String::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct ScanItem {
    pub path: String,
    pub bytes: u64,
    pub files: u64,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct ScanReport {
    pub items: Vec<ScanItem>,
    pub total_bytes: u64,
    pub total_files: u64,
    /// (路径, 原因)
    pub skipped: Vec<(String, String)>,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct CleanResult {
    pub moved: u64,
    pub bytes: u64,
    pub failed: Vec<(String, String)>,
    /// 被其他进程占用而没删掉的条数；进程名由 RestartManager 另查。
    pub locked: u64,
}

// ── A1 配置存储 ─────────────────────────────────────────

/// `%APPDATA%\wc.dyblog.online\custom-paths.json`
pub fn config_file() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|base| {
        PathBuf::from(base)
            .join("wc.dyblog.online")
            .join("custom-paths.json")
    })
}

/// 文件不存在、读不动、JSON 坏了，一律返回空数组，不 panic。
pub fn load() -> Vec<CustomPath> {
    let Some(path) = config_file() else {
        return Vec::new();
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    match serde_json::from_str::<Vec<CustomPath>>(&text) {
        Ok(list) => list,
        Err(_) => Vec::new(),
    }
}

/// 原子写入：先写 `.tmp` 并 flush 到盘，再 `rename` 覆盖正式文件。
pub fn save(list: &[CustomPath]) -> Result<(), String> {
    use std::io::Write;

    let path = config_file().ok_or_else(|| "找不到 APPDATA 环境变量".to_string())?;
    let dir = path
        .parent()
        .ok_or_else(|| "配置目录不可用".to_string())?
        .to_path_buf();
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建配置目录失败：{e}"))?;
    let text = serde_json::to_string_pretty(list).map_err(|e| format!("序列化失败：{e}"))?;
    let tmp = dir.join("custom-paths.json.tmp");
    {
        let mut file = std::fs::File::create(&tmp).map_err(|e| format!("写临时文件失败：{e}"))?;
        file.write_all(text.as_bytes())
            .map_err(|e| format!("写临时文件失败：{e}"))?;
        file.sync_all()
            .map_err(|e| format!("落盘临时文件失败：{e}"))?;
    }
    // Windows 上 std::fs::rename 走 MoveFileEx(REPLACE_EXISTING)，可以覆盖已存在文件。
    std::fs::rename(&tmp, &path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("覆盖配置失败：{e}")
    })?;
    Ok(())
}

/// 毫秒时间戳 + 6 位十六进制随机后缀。
pub fn new_id() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    (
        now.as_nanos(),
        COUNTER.fetch_add(1, Ordering::Relaxed),
        std::process::id(),
        &COUNTER as *const _ as usize,
    )
        .hash(&mut hasher);
    format!("{:x}-{:06x}", now.as_millis(), hasher.finish() & 0xff_ffff)
}

// ── A2 测体积 ───────────────────────────────────────────

/// 并发测体积。`budget` 是整次扫描的总预算，单条路径另有 30 秒上限。
pub fn scan(paths: &[CustomPath], budget: Duration) -> ScanReport {
    scan_with_cancel(paths, budget, None)
}

pub(crate) fn scan_with_cancel(paths: &[CustomPath], budget: Duration, cancel: Option<&std::sync::atomic::AtomicBool>) -> ScanReport {
    let started = Instant::now();
    let global_deadline = started
        .checked_add(budget)
        .unwrap_or_else(|| started + Duration::from_secs(24 * 3600));

    let queue: Mutex<VecDeque<usize>> = Mutex::new((0..paths.len()).collect());
    let slots: Mutex<Vec<(usize, ScanItem, Vec<(String, String)>)>> = Mutex::new(Vec::new());
    let workers = paths.len().min(MAX_WORKERS).max(1);

    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                if cancel.is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed)) { break; }
                let next = match queue.lock() {
                    Ok(mut guard) => guard.pop_front(),
                    Err(_) => None,
                };
                let Some(index) = next else { break };
                let (item, skipped) = scan_one(&paths[index], global_deadline, cancel);
                if let Ok(mut slot) = slots.lock() {
                    slot.push((index, item, skipped));
                }
            });
        }
    });

    let mut collected = slots.into_inner().unwrap_or_default();
    collected.sort_by_key(|(index, _, _)| *index);

    let mut report = ScanReport::default();
    for (_, item, skipped) in collected {
        report.total_bytes = report.total_bytes.saturating_add(item.bytes);
        report.total_files = report.total_files.saturating_add(item.files);
        report.items.push(item);
        report.skipped.extend(skipped);
    }
    report.elapsed_ms = started.elapsed().as_millis() as u64;
    report
}

fn scan_one(cp: &CustomPath, global_deadline: Instant, cancel: Option<&std::sync::atomic::AtomicBool>) -> (ScanItem, Vec<(String, String)>) {
    let mut item = ScanItem {
        path: cp.path.clone(),
        bytes: 0,
        files: 0,
    };
    let mut skipped = Vec::new();
    if Instant::now() >= global_deadline {
        skipped.push((cp.path.clone(), REASON_BUDGET.to_string()));
        return (item, skipped);
    }
    let deadline = earliest(Instant::now() + PATH_TIMEOUT, global_deadline);

    // 受保护 / 非法路径不浪费时间去扫，原因直接进 skipped，界面照着提示即可。
    if let Err(reason) = validate_path(cp) {
        skipped.push((cp.path.clone(), reason));
        return (item, skipped);
    }

    let root = PathBuf::from(cp.path.trim());
    let meta = match std::fs::symlink_metadata(&root) {
        Ok(meta) => meta,
        Err(error) => {
            skipped.push((cp.path.clone(), io_reason(&error)));
            return (item, skipped);
        }
    };
    if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        skipped.push((cp.path.clone(), REASON_REPARSE.to_string()));
        return (item, skipped);
    }

    if meta.is_dir() {
        if cp.kind == "file" {
            skipped.push((cp.path.clone(), "配置为文件，实际是目录".to_string()));
            return (item, skipped);
        }
        let (bytes, files) = walk(&root, cp, deadline, &mut skipped, cancel);
        item.bytes = bytes;
        item.files = files;
    } else if meta.is_file() {
        if cp.kind == "dir" {
            skipped.push((cp.path.clone(), "配置为目录，实际是文件".to_string()));
            return (item, skipped);
        }
        let name = file_name(&root);
        if pattern_hit(&name, &cp.patterns) {
            item.bytes = meta.len();
            item.files = 1;
        }
    } else {
        skipped.push((cp.path.clone(), "既不是文件也不是目录".to_string()));
    }
    (item, skipped)
}

fn walk(
    root: &Path,
    cp: &CustomPath,
    deadline: Instant,
    skipped: &mut Vec<(String, String)>,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> (u64, u64) {
    let mut bytes = 0u64;
    let mut files = 0u64;
    let mut stack = vec![root.to_path_buf()];

    while let Some(dir) = stack.pop() {
        if Instant::now() >= deadline || cancel.is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed)) {
            skipped.push((dir.display().to_string(), REASON_TIMEOUT.to_string()));
            break;
        }
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) => {
                // 权限拒绝等：记账，继续扫同批的其他目录，绝不 panic。
                skipped.push((dir.display().to_string(), io_reason(&error)));
                continue;
            }
        };
        for entry in entries {
            if Instant::now() >= deadline || cancel.is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed)) {
                skipped.push((dir.display().to_string(), REASON_TIMEOUT.to_string()));
                return (bytes, files);
            }
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    skipped.push((dir.display().to_string(), io_reason(&error)));
                    continue;
                }
            };
            let path = entry.path();
            // symlink_metadata 不跟随链接，reparse point 一律不进去。
            let meta = match std::fs::symlink_metadata(&path) {
                Ok(meta) => meta,
                Err(error) => {
                    skipped.push((path.display().to_string(), io_reason(&error)));
                    continue;
                }
            };
            if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                continue;
            }
            if meta.is_dir() {
                if !cp.recursive {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_lowercase();
                if SKIP_DIRS.contains(&name.as_str()) {
                    continue;
                }
                stack.push(path);
            } else if meta.is_file() {
                let name = entry.file_name().to_string_lossy().to_string();
                if pattern_hit(&name, &cp.patterns) {
                    bytes = bytes.saturating_add(meta.len());
                    files += 1;
                }
            }
        }
    }
    (bytes, files)
}

// ── A3 清理 ─────────────────────────────────────────────

/// 清理。逐条处理，部分失败不影响其余条目；`Err` 只用于整批无法执行的情况。
pub fn clean(paths: &[CustomPath]) -> Result<CleanResult, String> {
    clean_with(paths, None)
}

/// 同上，但每清完一条就往进度总线记一笔，界面据此画进度与当前项。
pub fn clean_with(
    paths: &[CustomPath],
    progress: Option<std::sync::Arc<crate::progress::Progress>>,
) -> Result<CleanResult, String> {
    if paths.is_empty() {
        return Err("没有配置任何路径".to_string());
    }
    let mut result = CleanResult::default();

    for cp in paths {
        if progress.as_ref().is_some_and(|p| p.is_cancelled()) {
            break;
        }
        if let Err(reason) = validate_path(cp) {
            result.failed.push((cp.path.clone(), reason));
            if let Some(p) = &progress { p.finish_item(0, &cp.path); }
            continue;
        }
        let root = PathBuf::from(cp.path.trim());
        let meta = match std::fs::symlink_metadata(&root) {
            Ok(meta) => meta,
            Err(error) => {
                result
                    .failed
                    .push((cp.path.clone(), io_reason(&error)));
                if let Some(p) = &progress { p.finish_item(0, &cp.path); }
                continue;
            }
        };
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            result.failed.push((cp.path.clone(), REASON_REPARSE.to_string()));
            if let Some(p) = &progress { p.finish_item(0, &cp.path); }
            continue;
        }

        if meta.is_dir() {
            if cp.kind == "file" {
                result
                    .failed
                    .push((cp.path.clone(), "配置为文件，实际是目录".to_string()));
                if let Some(p) = &progress { p.finish_item(0, &cp.path); }
                continue;
            }
            if cp.patterns.is_empty() {
                // 整棵目录一次性搬进回收站，一个 SHFileOperation 调用。
                let bytes = measure_tree(&root);
                if crate::recycle::bin_has_room(&root, bytes) == Some(false) {
                    result
                        .failed
                        .push((cp.path.clone(), "超出回收站容量，已跳过".to_string()));
                    if let Some(p) = &progress { p.finish_item(0, &cp.path); }
                    continue;
                }
                match send_to_bin(&root) {
                    Ok(()) => {
                        crate::manifest::record_sized(&root, bytes);
                        result.moved += 1;
                        result.bytes = result.bytes.saturating_add(bytes);
                        if let Some(p) = &progress {
                            p.finish_item(bytes, &cp.path);
                        }
                    }
                    Err(error) => {
                        // 整棵改名失败最常见的原因就是树里有文件被占用，这时整棵零删除。
                        // 先试逐文件退路：能删的照删，被占用的点名，别让一个文件毁掉整棵树。
                        let salvaged = salvage_tree(
                            &root,
                            cp.recursive,
                            progress.as_ref().map(|p| p.as_ref()),
                            &mut result,
                        );
                        if salvaged {
                            result.failed.push((
                                cp.path.clone(),
                                format!("整棵回收失败（{error}），已逐文件清掉可删部分；未删项按文件逐条列出"),
                            ));
                        } else {
                            if is_share_violation(&error) {
                                crate::file_cleanup::record_locked(&root);
                                result.locked += 1;
                            }
                            result
                                .failed
                                .push((cp.path.clone(), format!("回收站拒绝：{error}")));
                        }
                        if let Some(p) = &progress { p.finish_item(0, &cp.path); }
                    }
                }
            } else {
                // 只搬命中通配符的文件，目录骨架留着。
                let mut targets = Vec::new();
                collect_matches(&root, cp, &mut targets, &mut result.failed);
                for (path, size) in targets {
                    if progress.as_ref().is_some_and(|p| p.is_cancelled()) {
                        return Ok(result);
                    }
                    if crate::recycle::bin_has_room(&path, size) == Some(false) {
                        result
                            .failed
                            .push((path.display().to_string(), "超出回收站容量，已跳过".to_string()));
                        if let Some(p) = &progress { p.tick(&path, 0); }
                        continue;
                    }
                    match send_to_bin(&path) {
                        Ok(()) => {
                            crate::manifest::record_sized(&path, size);
                            result.moved += 1;
                            result.bytes = result.bytes.saturating_add(size);
                            if let Some(p) = &progress {
                                p.tick(&path, size);
                            }
                        }
                        Err(error) => {
                            if is_share_violation(&error) {
                                crate::file_cleanup::record_locked(&path);
                                result.locked += 1;
                            }
                            result
                                .failed
                                .push((path.display().to_string(), format!("回收站拒绝：{error}")));
                            if let Some(p) = &progress { p.tick(&path, 0); }
                        }
                    }
                }
            }
        } else if meta.is_file() {
            if cp.kind == "dir" {
                result
                    .failed
                    .push((cp.path.clone(), "配置为目录，实际是文件".to_string()));
                if let Some(p) = &progress { p.finish_item(0, &cp.path); }
                continue;
            }
            let name = file_name(&root);
            if !pattern_hit(&name, &cp.patterns) {
                continue; // 不匹配 = 本次不动它，不算失败
            }
            let size = meta.len();
            if crate::recycle::bin_has_room(&root, size) == Some(false) {
                result
                    .failed
                    .push((cp.path.clone(), "超出回收站容量，已跳过".to_string()));
                if let Some(p) = &progress { p.finish_item(0, &cp.path); }
                continue;
            }
            match send_to_bin(&root) {
                Ok(()) => {
                    crate::manifest::record_sized(&root, size);
                    result.moved += 1;
                    result.bytes = result.bytes.saturating_add(size);
                    if let Some(p) = &progress {
                        p.finish_item(size, &cp.path);
                    }
                }
                Err(error) => {
                    if is_share_violation(&error) {
                        crate::file_cleanup::record_locked(&root);
                        result.locked += 1;
                    }
                    result
                        .failed
                        .push((cp.path.clone(), format!("回收站拒绝：{error}")));
                    if let Some(p) = &progress { p.finish_item(0, &cp.path); }
                }
            }
        } else {
            result
                .failed
                .push((cp.path.clone(), "既不是文件也不是目录".to_string()));
            if let Some(p) = &progress { p.finish_item(0, &cp.path); }
        }
    }

    Ok(result)
}

fn collect_matches(
    root: &Path,
    cp: &CustomPath,
    out: &mut Vec<(PathBuf, u64)>,
    failed: &mut Vec<(String, String)>,
) {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) => {
                failed.push((dir.display().to_string(), io_reason(&error)));
                continue;
            }
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                continue;
            }
            if meta.is_dir() {
                if !cp.recursive {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_lowercase();
                if SKIP_DIRS.contains(&name.as_str()) {
                    continue;
                }
                stack.push(path);
            } else if meta.is_file() {
                let name = entry.file_name().to_string_lossy().to_string();
                if pattern_hit(&name, &cp.patterns) {
                    out.push((path, meta.len()));
                }
            }
        }
    }
}

/// 只量体积，用于清理前报数。
fn measure_tree(root: &Path) -> u64 {
    let mut bytes = 0u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                continue;
            }
            if meta.is_dir() {
                stack.push(path);
            } else if meta.is_file() {
                bytes = bytes.saturating_add(meta.len());
            }
        }
    }
    bytes
}

/// 从被包装过的 `io::Error` 里挖回最内层的 Win32 码。
///
/// `recycle.rs` 走 `io::Error::other(...)` 兜底时会把原始错误包一层，
/// 外层的 `raw_os_error()` 已经是 None；只看外层会把「文件被占用」误判成普通失败。
fn win32_code(error: &io::Error) -> Option<i32> {
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(current) = source {
        if let Some(inner) = current.downcast_ref::<io::Error>() {
            if let Some(code) = inner.raw_os_error() {
                return Some(code);
            }
        }
        source = current.source();
    }
    None
}

/// ERROR_SHARING_VIOLATION(32) / ERROR_LOCK_VIOLATION(33)：有别的进程正拿着这个文件。
///
/// 结构化判断优先；`recycle.rs` 里 `io::Error::other(format!(...))` 那一层会把 raw 码
/// 只剩下文本里（std 固定拼 ` (os error N)`，与系统语言无关），所以再补一次文本判定。
fn is_share_violation(error: &io::Error) -> bool {
    if matches!(win32_code(error), Some(32) | Some(33)) || crate::recycle::is_locked(error) {
        return true;
    }
    let text = error.to_string();
    text.contains("os error 32") || text.contains("os error 33")
}

/// 整棵回收失败后的逐文件退路。
///
/// 整目录是同卷事务改名：只要树里有一个文件被别的进程打开，整棵改名就会以
/// `ERROR_ACCESS_DENIED` 失败，结局是「零删除 + 一条目录级的拒绝」——用户既没删掉任何东西，
/// 也不知道到底卡在哪个文件。这里把能删的逐个送进回收站，被占用的单独点名，
/// 最后自底向上收掉已经空了的目录骨架。
///
/// 返回 true 表示至少有一个文件成功进了回收站。
fn salvage_tree(
    root: &Path,
    recursive: bool,
    progress: Option<&crate::progress::Progress>,
    result: &mut CleanResult,
) -> bool {
    /// 逐文件失败时最多点名这么多条，避免一棵脏树把 failed 撑爆。
    const MAX_FAILED_LINES: usize = 20;

    let mut files: Vec<(PathBuf, u64)> = Vec::new();
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                continue;
            }
            if meta.is_dir() {
                if !recursive {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_lowercase();
                if SKIP_DIRS.contains(&name.as_str()) {
                    continue;
                }
                stack.push(path.clone());
                dirs.push(path);
            } else if meta.is_file() {
                files.push((path, meta.len()));
            }
        }
    }
    dirs.push(root.to_path_buf());

    let mut moved_any = false;
    for (path, size) in files {
        if progress.is_some_and(|p| p.is_cancelled()) {
            break;
        }
        if crate::recycle::bin_has_room(&path, size) == Some(false) {
            if result.failed.len() < MAX_FAILED_LINES {
                result
                    .failed
                    .push((path.display().to_string(), "超出回收站容量，已跳过".to_string()));
            }
            continue;
        }
        match send_to_bin(&path) {
            Ok(()) => {
                crate::manifest::record_sized(&path, size);
                result.moved += 1;
                result.bytes = result.bytes.saturating_add(size);
                moved_any = true;
                if let Some(p) = progress {
                    p.tick(&path, size);
                }
            }
            Err(error) => {
                if is_share_violation(&error) {
                    crate::file_cleanup::record_locked(&path);
                    result.locked += 1;
                }
                if result.failed.len() < MAX_FAILED_LINES {
                    result
                        .failed
                        .push((path.display().to_string(), format!("回收站拒绝：{error}")));
                }
                if let Some(p) = progress {
                    p.tick(&path, 0);
                }
            }
        }
    }

    // 自底向上摘空目录：还有占用文件留在里面的目录会以 ERROR_DIR_NOT_EMPTY 失败，
    // 那就留着它——用户能看见是哪个文件没删掉。
    dirs.sort_by_key(|dir| std::cmp::Reverse(dir.components().count()));
    for dir in dirs {
        let _ = std::fs::remove_dir(&dir);
    }
    moved_any
}

// ── 回收站（照抄 recycle.rs 的 FFI 写法，去掉"永久删除"兜底）──

#[repr(C)]
struct ShFileOpStructW {
    hwnd: *mut c_void,
    w_func: u32,
    p_from: *const u16,
    p_to: *const u16,
    f_flags: u16,
    f_any_operations_aborted: i32,
    h_name_mappings: *mut c_void,
    lpsz_progress_title: *const u16,
}

#[link(name = "shell32")]
extern "system" {
    fn SHFileOperationW(op: *mut ShFileOpStructW) -> i32;
}

const FO_DELETE: u32 = 3;
const FOF_SILENT: u16 = 0x0004;
const FOF_NOCONFIRMATION: u16 = 0x0010;
const FOF_ALLOWUNDO: u16 = 0x0040;
const FOF_NOERRORUI: u16 = 0x0400;

/// 送进回收站。失败就报错，**不**退回 `std::fs::remove_*`。
pub(crate) fn send_to_bin(path: &Path) -> io::Result<()> {
    crate::recycle::send_to_bin(path)
}

// ── A4 安全红线 ─────────────────────────────────────────

/// 7 条红线的唯一入口。界面可以先调它给红字提示，`clean` 内部还会再过一遍。
pub fn validate_path(cp: &CustomPath) -> Result<(), String> {
    let raw = cp.path.trim();
    if raw.is_empty() {
        return Err("路径为空".to_string());
    }

    // 红线 3：UNC。\\server\share、\\?\UNC\server\share 都算。
    // 先剥掉 \\?\ / \\.\ 前缀，否则 verbatim 路径会被误判成 UNC。
    let body = strip_verbatim(raw);
    if body.starts_with(r"\\") {
        return Err("拒绝 UNC 网络路径".to_string());
    }

    // 红线 1：非绝对路径。
    let path = Path::new(raw);
    if !path.is_absolute() {
        return Err("拒绝非绝对路径".to_string());
    }

    // 规范化：去掉 `.` 与尾部分隔符；遇到 `..` 直接拒绝（红线 4）。
    let mut norm = String::new();
    let mut has_normal = false;
    for comp in path.components() {
        match comp {
            Component::Prefix(prefix) => norm.push_str(&prefix.as_os_str().to_string_lossy()),
            Component::RootDir => norm.push('\\'),
            Component::CurDir => {}
            Component::ParentDir => return Err("拒绝含 .. 段的路径".to_string()),
            Component::Normal(part) => {
                if !norm.ends_with('\\') {
                    norm.push('\\');
                }
                norm.push_str(&part.to_string_lossy());
                has_normal = true;
            }
        }
    }

    // 红线 2：盘符根 / 卷根。同时兜住 "C:" 这种没有根的写法。
    if !has_normal {
        return Err("拒绝盘符根 / 卷根目录".to_string());
    }

    // 红线 7：过短路径。C:\a 这种只有一级、总长 4 的也拦。
    if norm.len() < 4 || (norm.len() == 4 && norm.matches('\\').count() == 1) {
        return Err(format!("路径过短，拒绝执行：{norm}"));
    }

    // 红线 5 / 6：受保护目录及其父级。
    let key = norm.to_lowercase();
    for safe in protected_roots() {
        if key == safe || safe.starts_with(&format!("{key}\\")) {
            return Err(format!("位于受保护目录或其父级：{safe}"));
        }
    }

    Ok(())
}

/// `%SystemRoot%`、`%ProgramFiles%`、`%ProgramFiles(x86)%`、`%ProgramData%`
/// 以及每个用户的桌面/文档/图片/视频/音乐/下载目录，连同它们的父级。
fn protected_roots() -> Vec<String> {
    let mut roots: Vec<String> = Vec::new();
    for name in [
        "SystemRoot",
        "windir",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramData",
    ] {
        if let Some(value) = std::env::var_os(name) {
            let text = value.to_string_lossy();
            if !text.trim().is_empty() {
                roots.push(normalize_for_compare(&text));
            }
        }
    }

    let system_drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_string());
    let users = PathBuf::from(&system_drive).join("Users");
    roots.push(normalize_for_compare(&users.to_string_lossy()));

    let mut user_dirs: Vec<PathBuf> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&users) {
        for entry in entries.flatten() {
            if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                user_dirs.push(entry.path());
            }
        }
    }
    if user_dirs.is_empty() {
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            user_dirs.push(PathBuf::from(profile));
        }
    }
    for dir in user_dirs {
        roots.push(normalize_for_compare(&dir.to_string_lossy()));
        for folder in [
            "Desktop",
            "Documents",
            "Pictures",
            "Videos",
            "Music",
            "Downloads",
        ] {
            roots.push(normalize_for_compare(
                &dir.join(folder).to_string_lossy(),
            ));
        }
    }

    roots.sort();
    roots.dedup();
    roots
}

fn normalize_for_compare(raw: &str) -> String {
    let body = strip_verbatim(raw);
    let mut norm = String::new();
    for comp in Path::new(&body).components() {
        match comp {
            Component::Prefix(prefix) => norm.push_str(&prefix.as_os_str().to_string_lossy()),
            Component::RootDir => norm.push('\\'),
            Component::CurDir => {}
            Component::ParentDir => {}
            Component::Normal(part) => {
                if !norm.ends_with('\\') {
                    norm.push('\\');
                }
                norm.push_str(&part.to_string_lossy());
            }
        }
    }
    let trimmed = norm.trim_end_matches('\\');
    if trimmed.is_empty() {
        norm.to_lowercase()
    } else {
        trimmed.to_lowercase()
    }
}

fn strip_verbatim(raw: &str) -> String {
    let text = raw.trim();
    for prefix in [r"\\?\UNC\", r"\\?\unc\", r"\\?\", r"\\.\"] {
        if let Some(rest) = text.strip_prefix(prefix) {
            if prefix.eq_ignore_ascii_case(r"\\?\UNC\") {
                return format!(r"\\{rest}");
            }
            return rest.to_string();
        }
    }
    text.to_string()
}

fn trim_trailing_sep(path: &Path) -> PathBuf {
    let text = path.as_os_str().to_string_lossy().to_string();
    let trimmed = text.trim_end_matches('\\');
    if trimmed.is_empty() {
        path.to_path_buf()
    } else {
        PathBuf::from(trimmed)
    }
}

// ── 通配符 ──────────────────────────────────────────────

/// 只支持 `*`（任意串）和 `?`（单字符），不区分大小写。
pub fn glob_match(name: &str, pattern: &str) -> bool {
    let text: Vec<char> = name.to_lowercase().chars().collect();
    let pat: Vec<char> = pattern.to_lowercase().chars().collect();
    let (mut t, mut p) = (0usize, 0usize);
    let (mut star, mut resume) = (usize::MAX, 0usize);

    while t < text.len() {
        if p < pat.len() && (pat[p] == '?' || pat[p] == text[t]) {
            t += 1;
            p += 1;
        } else if p < pat.len() && pat[p] == '*' {
            star = p;
            resume = t;
            p += 1;
        } else if star != usize::MAX {
            p = star + 1;
            resume += 1;
            t = resume;
        } else {
            return false;
        }
    }
    while p < pat.len() && pat[p] == '*' {
        p += 1;
    }
    p == pat.len()
}

fn pattern_hit(name: &str, patterns: &[String]) -> bool {
    if patterns.is_empty() {
        return true;
    }
    patterns
        .iter()
        .filter(|pattern| !pattern.trim().is_empty())
        .any(|pattern| glob_match(name, pattern))
}

// ── 小工具 ──────────────────────────────────────────────

fn earliest(a: Instant, b: Instant) -> Instant {
    if a <= b {
        a
    } else {
        b
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default()
}

fn io_reason(error: &io::Error) -> String {
    match error.raw_os_error() {
        Some(code) => format!("读取失败：{error}（Win32 {code}）"),
        None => format!("读取失败：{error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cp(path: &str) -> CustomPath {
        CustomPath::new(path, "dir")
    }

    #[test]
    fn share_violation_survives_one_wrapper_layer() {
        // 直接带 raw 码
        assert!(is_share_violation(&io::Error::from_raw_os_error(32)));
        assert!(is_share_violation(&io::Error::from_raw_os_error(33)));
        // 拒绝访问不是占用
        assert!(!is_share_violation(&io::Error::from_raw_os_error(5)));
        // recycle.rs 会把内层错误 format 进文本再包一层，raw 码只剩 " (os error 32)"
        let wrapped = io::Error::other(format!(
            "回收站拒绝：回收失败；源或可恢复状态已保留：{}",
            io::Error::from_raw_os_error(32)
        ));
        assert!(wrapped.raw_os_error().is_none());
        assert!(is_share_violation(&wrapped));
    }

    #[test]
    fn rejects_relative_and_unc() {
        assert!(validate_path(&cp(r"temp\cache")).unwrap_err().contains("非绝对"));
        assert!(validate_path(&cp(r"\\server\share\dir"))
            .unwrap_err()
            .contains("UNC"));
        assert!(validate_path(&cp(r"\\?\UNC\server\share\dir"))
            .unwrap_err()
            .contains("UNC"));
    }

    #[test]
    fn rejected_path_finishes_action_without_success_bytes() {
        let progress = crate::progress::Progress::new();
        progress.set_total_items(1);
        progress.set_total(1024);
        let result = clean_with(&[cp(r"relative\cache")], Some(progress.clone())).unwrap();
        assert_eq!(result.failed.len(), 1);
        assert_eq!(result.moved, 0);
        assert_eq!(result.bytes, 0);
        let snapshot = progress.snapshot();
        assert_eq!(snapshot.done_items, 1);
        assert_eq!(snapshot.done_bytes, 0);
        assert_eq!(snapshot.frac, Some(1.0));
    }

    #[test]
    fn rejects_roots_and_dotdot_and_short() {
        assert!(validate_path(&cp(r"C:\")).unwrap_err().contains("盘符根"));
        assert!(validate_path(&cp(r"C:")).unwrap_err().contains("非绝对"));
        assert!(validate_path(&cp(r"D:\a\..\b"))
            .unwrap_err()
            .contains(".."));
        assert!(validate_path(&cp(r"C:\a")).unwrap_err().contains("过短"));
    }

    #[test]
    fn rejects_protected_tree() {
        let system_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        assert!(validate_path(&cp(&system_root)).unwrap_err().contains("受保护"));

        let program_files =
            std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into());
        assert!(validate_path(&cp(&program_files)).unwrap_err().contains("受保护"));

        let program_data = std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".into());
        assert!(validate_path(&cp(&program_data)).unwrap_err().contains("受保护"));

        let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        let users = format!(r"{drive}\Users");
        assert!(validate_path(&cp(&users)).unwrap_err().contains("受保护"));

        let user = std::env::var("USERNAME").unwrap_or_else(|_| "Public".into());
        let user_home = format!(r"{drive}\Users\{user}");
        assert!(validate_path(&cp(&user_home)).unwrap_err().contains("受保护"));

        for folder in ["Desktop", "Documents", "Pictures", "Videos", "Music", "Downloads"] {
            let target = format!(r"{drive}\Users\{user}\{folder}");
            assert!(
                validate_path(&cp(&target)).unwrap_err().contains("受保护"),
                "{folder} 应被拦"
            );
            let parent = format!(r"{drive}\Users\{user}\{folder}\inner");
            assert!(
                validate_path(&cp(&parent)).is_ok(),
                "{folder} 的子目录不在红线 6 的范围内"
            );
        }
    }

    #[test]
    fn accepts_normal_paths() {
        assert!(validate_path(&cp(r"D:\cache\vendor")).is_ok());
        assert!(validate_path(&cp(r"C:\Windows\Temp")).is_ok());
        assert!(validate_path(&cp(r"D:\cache\vendor\")).is_ok());
        assert!(validate_path(&cp(r"\\?\C:\Users\Public\x")).is_ok());
    }

    #[test]
    fn glob_covers_star_and_question() {
        assert!(glob_match("a.log", "*.log"));
        assert!(glob_match("A.LOG", "*.log"));
        assert!(glob_match("cache_01.tmp", "cache_??.tmp"));
        assert!(!glob_match("cache_1.tmp", "cache_??.tmp"));
        assert!(glob_match("thumbcache_256.db", "thumbcache_*.db"));
        assert!(!glob_match("x.tmp", "*.log"));
        assert!(glob_match("anything", "*"));
        assert!(!glob_match("", "*a"));
        assert!(glob_match("", "*"));
        assert!(glob_match("aXbXc", "a*b*c"));
        assert!(!glob_match("ab", "a*c"));
    }

    #[test]
    fn ids_are_unique_and_sortable() {
        let first = new_id();
        let second = new_id();
        assert_ne!(first, second);
        let (left, right) = (first.split('-').next().unwrap(), second.split('-').next().unwrap());
        assert!(left.len() >= 8 && right.len() >= 8);
    }

    #[test]
    fn config_round_trip_json() {
        let list = vec![
            CustomPath {
                id: "1-abcdef".into(),
                path: r"D:\cache".into(),
                kind: "dir".into(),
                recursive: true,
                patterns: vec!["*.tmp".into()],
                note: "自建".into(),
            },
            CustomPath::new(r"D:\a.log", "file"),
        ];
        let text = serde_json::to_string(&list).unwrap();
        let back: Vec<CustomPath> = serde_json::from_str(&text).unwrap();
        assert_eq!(back, list);
    }
}
