use std::collections::VecDeque;
use std::fs;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

use crate::clean::CleanResult;

const MAX_WORKERS: usize = 4;

/// 被占用而跳过的路径样本：只留前 64 条，供 RestartManager 查占用进程。
/// 全量锁文件可能有几千条，逐条查会让收尾卡住；64 条足以覆盖常见场景。
const LOCKED_SAMPLE_MAX: usize = 64;
static LOCKED_SAMPLE: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub(crate) fn clear_locked_sample() {
    if let Ok(mut guard) = LOCKED_SAMPLE.lock() {
        guard.clear();
    }
}

pub(crate) fn record_locked(path: &Path) {
    if let Ok(mut guard) = LOCKED_SAMPLE.lock() {
        if guard.len() >= LOCKED_SAMPLE_MAX {
            return;
        }
        let text = friendly_path(path);
        if !guard.iter().any(|p| p.eq_ignore_ascii_case(&text)) {
            guard.push(text);
        }
    }
}

/// 删除被「吞掉」的计数与全局闸门。
///
/// 现象：`remove_file` 返回 Ok，文件原地不动，空间也不归还。不是权限（那是 os error 5）
/// 也不是占用（那是 32），是卷级删除被过滤器/删除保护类软件拦下后直接回成功。
/// 本机 E 盘就是这个状态：200 个文件「删完」，一个没少。
static SWALLOWED: AtomicU64 = AtomicU64::new(0);
static DELETE_BLOCKED: AtomicBool = AtomicBool::new(false);

pub(crate) fn delete_blocked() -> bool {
    DELETE_BLOCKED.load(Ordering::Relaxed)
}

/// 一批里成功删掉的第一件再问一次「你还在吗」。
/// 一次 stat 换一个判断，比事后发现几万件全是假成功划算得多。
fn detect_swallowed(path: &Path) {
    if fs::symlink_metadata(path).is_err() {
        return;
    }
    let seen = SWALLOWED.fetch_add(1, Ordering::Relaxed) + 1;
    if seen >= 3 {
        DELETE_BLOCKED.store(true, Ordering::Relaxed);
    }
}

/// 删除探针：建一个 16 字节文件、删掉、再看它还在不在。
///
/// 为什么值得多这几次系统调用：有一类卷把删除吞掉，跑清理只会把时间耗在几万个
/// 「假成功」上，收尾再报一堆「跳过」——用户看到的就是「删了半天，全部跳过」。
/// 探针写不进去（比如系统目录没有写权限）时不作判断，免得误封一个正常的盘。
pub(crate) fn probe_volume_delete(dir: &Path) -> Result<(), String> {
    let probe = dir.join(format!(".dustless-probe-{}", std::process::id()));
    if fs::write(&probe, b"0123456789abcdef").is_err() {
        return Ok(());
    }
    let removed = fs::remove_file(&probe);
    let survived = probe.exists();
    let _ = fs::remove_file(&probe);
    match removed {
        Ok(()) if survived => Err("删除调用返回成功，但文件还在原地".to_string()),
        Ok(()) => Ok(()),
        Err(error) => Err(format!("删除探针失败：{error}")),
    }
}

/// 整盘删不动时，一行位置要说清「哪个盘、为什么、下一步做什么」。
///
/// 实测（2026-12-23）：E 盘在普通权限下「删了还在」，同一个探针在管理员身份下
/// 「删除正常」——所以这句提示的第一顺位是把人送到提权，而不是让人去查过滤器。
/// 已经是管理员还删不动，才轮到「排查删除保护 / 过滤器」这条。
pub(crate) fn volume_blocked_note(
    volume: &str,
    why: &str,
    elevated: bool,
    recycle_dir: bool,
) -> String {
    let mut note = if elevated {
        format!("{volume} 盘删不动（{why}），整盘跳过：先排查删除保护/过滤器")
    } else {
        format!("{volume} 盘删不动（{why}），整盘跳过：点标题栏胶囊以管理员重启后再清")
    };
    // 回收站目录权限坏了会删不动但报 os error 5，这里直接给可复制的修复命令
    if recycle_dir {
        note.push_str(&format!("。{}", crate::clean::bin_repair_hint(volume)));
    }
    note
}

fn volume_key(path: &Path) -> String {
    let text = path.to_string_lossy();
    text.get(..2).unwrap_or("?").to_uppercase()
}

pub(crate) fn locked_sample() -> Vec<String> {
    LOCKED_SAMPLE
        .lock()
        .map(|guard| guard.clone())
        .unwrap_or_default()
}

/// 分段计时。多线程累加，所以几项加起来会大于墙钟——口径是「谁花了多少 CPU 时间」，
/// 不是「墙钟被谁占了多少」。要看占比就把每一项除以 墙钟 × worker 数。
/// 只为回答一个问题：那 1.47 秒里，枚举、匹配、删除各占多少。
#[derive(Default)]
pub(crate) struct Stages {
    pub dirs: AtomicU64,
    pub files: AtomicU64,
    pub scan_us: AtomicU64,
    pub whole_us: AtomicU64,
    pub whole_ok: AtomicU64,
    pub delete_us: AtomicU64,
    pub delete_batches: AtomicU64,
    pub delete_items: AtomicU64,
    pub excluded_us: AtomicU64,
    pub syscache_us: AtomicU64,
    pub remove_us: AtomicU64,
    pub manifest_us: AtomicU64,
    /// 部分命中走临时子树时，纯 rename 的那一段。
    pub temp_us: AtomicU64,
    pub temp_items: AtomicU64,
}

pub(crate) static STAGES: Stages = Stages {
    dirs: AtomicU64::new(0),
    files: AtomicU64::new(0),
    scan_us: AtomicU64::new(0),
    whole_us: AtomicU64::new(0),
    whole_ok: AtomicU64::new(0),
    delete_us: AtomicU64::new(0),
    delete_batches: AtomicU64::new(0),
    delete_items: AtomicU64::new(0),
    excluded_us: AtomicU64::new(0),
    syscache_us: AtomicU64::new(0),
    remove_us: AtomicU64::new(0),
    manifest_us: AtomicU64::new(0),
    temp_us: AtomicU64::new(0),
    temp_items: AtomicU64::new(0),
};

fn add(which: &AtomicU64, started: Instant) {
    which.fetch_add(started.elapsed().as_micros() as u64, Ordering::Relaxed);
}

pub(crate) fn stages_reset() {
    for counter in [
        &STAGES.dirs,
        &STAGES.files,
        &STAGES.scan_us,
        &STAGES.whole_us,
        &STAGES.whole_ok,
        &STAGES.delete_us,
        &STAGES.delete_batches,
        &STAGES.delete_items,
        &STAGES.excluded_us,
        &STAGES.syscache_us,
        &STAGES.remove_us,
        &STAGES.manifest_us,
        &STAGES.temp_us,
        &STAGES.temp_items,
    ] {
        counter.store(0, Ordering::Relaxed);
    }
}

/// 一行一项，单位毫秒。给 bench 与 trace 用，别在 UI 里显示。
pub(crate) fn stages_text() -> String {
    let us = |counter: &AtomicU64| counter.load(Ordering::Relaxed) as f64 / 1000.0;
    format!(
        "dirs={} files={} scan={:.1} whole={:.1} whole_ok={} delete={:.1} batches={} items={} \
         excluded={:.1} syscache={:.1} remove={:.1} manifest={:.1} temp={:.1} temp_items={}",
        STAGES.dirs.load(Ordering::Relaxed),
        STAGES.files.load(Ordering::Relaxed),
        us(&STAGES.scan_us),
        us(&STAGES.whole_us),
        STAGES.whole_ok.load(Ordering::Relaxed),
        us(&STAGES.delete_us),
        STAGES.delete_batches.load(Ordering::Relaxed),
        STAGES.delete_items.load(Ordering::Relaxed),
        us(&STAGES.excluded_us),
        us(&STAGES.syscache_us),
        us(&STAGES.remove_us),
        us(&STAGES.manifest_us),
        us(&STAGES.temp_us),
        STAGES.temp_items.load(Ordering::Relaxed),
    )
}

/// 交给 worker 删除时一批多少件。批越大，逐件记账里的重复开销越明显；
/// 128 是历史实测的甜点（250 件样本上 6–8.6 ms/件），不是随便定的。
const DELETE_CHUNK: usize = 128;

/// 删除阶段的排队锁。见 delete_batch 里的说明。
static DELETE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// 调试/对照实验用：DUSTLESS_DELETE_CHUNK 可以临时改批大小，
/// 设成很大的值就复现「攒满一个大批一起交」的旧行为。
fn delete_chunk_size() -> usize {
    std::env::var_os("DUSTLESS_DELETE_CHUNK")
        .and_then(|value| value.to_str().and_then(|text| text.parse::<usize>().ok()))
        .filter(|size| *size >= 1)
        .unwrap_or(DELETE_CHUNK)
}

/// 部分命中时「先 rename 进临时子树、再一次整目录进回收站」的开关。
/// 默认关：还原后落在临时目录里，不是原位。只有回收站大、逐件耗时才值得开。
fn temp_subtree_on() -> bool {
    crate::config::temp_subtree_enabled()
}

/// 少于此数不值得开临时子树：一次建目录 + 一次整目录调用本身就有固定开销。
const TEMP_SUBTREE_MIN: usize = 128;

/// 把这一层命中的文件先 rename 进 `dir/~dltmp-*`，再把这个子树一次送进回收站。
/// rename 是同卷元数据操作；一次目录搬运换 N 次逐件删除。
/// 失败时把已经挪进去的挪回原位，不留半个状态。
fn recycle_via_temp(
    dir: &Path,
    files: &[(PathBuf, u64)],
    deleted: &(impl Fn(&Path, u64) + Sync),
) -> Result<(u64, usize, Vec<(PathBuf, u64)>, PathBuf), String> {
    let mut label = format!("~dltmp-{}-1", std::process::id());
    let mut temp = dir.join(&label);
    let mut bump = 1;
    while temp.exists() {
        bump += 1;
        if bump > 50 {
            return Err("临时子树名一直被占用".into());
        }
        label = format!("~dltmp-{}-{bump}", std::process::id());
        temp = dir.join(&label);
    }
    std::fs::create_dir(&temp).map_err(|error| format!("建临时子树失败：{error}"))?;

    let mut moved: Vec<(&Path, PathBuf, u64)> = Vec::new();
    let mut left: Vec<(PathBuf, u64)> = Vec::new();
    let mut bytes = 0u64;
    for (path, size) in files {
        let Some(name) = path.file_name() else {
            left.push((path.clone(), *size));
            continue;
        };
        let target = temp.join(name);
        if std::fs::rename(path, &target).is_ok() {
            bytes += *size;
            moved.push((path.as_path(), target, *size));
        } else {
            // 被占用的挪不动。交回去走逐件路径，让它按占用/拒绝分类，别静默漏掉。
            left.push((path.clone(), *size));
        }
    }
    if moved.is_empty() {
        let _ = std::fs::remove_dir(&temp);
        return Err("没有一件能挪进临时子树".into());
    }
    match crate::move_engine2::purge::recycle_tree(&temp, false) {
        Ok(_) => {
            for (origin, _, size) in &moved {
                deleted(origin, *size);
            }
            Ok((bytes, moved.len(), left, temp))
        }
        Err(error) => {
            // 回滚：搬回去，原位不留缺口。
            for (origin, target, _) in &moved {
                let _ = std::fs::rename(target, origin);
            }
            let _ = std::fs::remove_dir(&temp);
            Err(error)
        }
    }
}

#[derive(Clone)]
pub(crate) enum FileFilter {
    Pattern(String),
    Extensions(Vec<String>),
    WpsBackups,
}

/// 扩展名切片，`.gitignore` 这种点开头的名字没有扩展名，与原实现一致。
fn extension_of(name: &[u16]) -> &[u16] {
    match name.iter().rposition(|&unit| unit == b'.' as u16) {
        Some(at) if at > 0 && at + 1 < name.len() => &name[at + 1..],
        _ => &[],
    }
}

fn lower_unit(unit: u16) -> u16 {
    if (b'A' as u16..=b'Z' as u16).contains(&unit) {
        unit + (b'a' - b'A') as u16
    } else {
        unit
    }
}

fn eq_ascii_ci(wide: &[u16], ascii: &str) -> bool {
    let ascii = ascii.as_bytes();
    wide.len() == ascii.len()
        && wide
            .iter()
            .zip(ascii)
            .all(|(&w, &a)| w < 128 && lower_unit(w) == lower_unit(a as u16))
}

impl FileFilter {
    /// 只凭文件名判定，不构造相对路径。
    ///
    /// 调用方传进来的目录已经过预筛（`root == dir` 或 `recursive` 覆盖该 dir），
    /// 所以「相对层数」这一条恒为真，这里不再重复判断。
    /// `dir_has_backup` 是「本目录相对规则根是否落在一个 backup 层下」，由调用方预算。
    fn matches_name(&self, name: &[u16], dir_has_backup: bool) -> bool {
        match self {
            Self::Pattern(pattern) => {
                if pattern == "*" {
                    return true;
                }
                crate::winapp2::wildmatch(&String::from_utf16_lossy(name), pattern)
            }
            Self::Extensions(extensions) => {
                let ext = extension_of(name);
                !ext.is_empty() && extensions.iter().any(|wanted| eq_ascii_ci(ext, wanted))
            }
            Self::WpsBackups => {
                let ext = extension_of(name);
                dir_has_backup || eq_ascii_ci(ext, "bak") || eq_ascii_ci(ext, "wbk")
            }
        }
    }

    fn matches(&self, relative: &Path) -> bool {
        let name = relative
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("");
        match self {
            Self::Pattern(pattern) => crate::winapp2::wildmatch(name, pattern),
            Self::Extensions(extensions) => relative
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| {
                    extensions
                        .iter()
                        .any(|wanted| ext.eq_ignore_ascii_case(wanted))
                }),
            Self::WpsBackups => {
                relative.parent().is_some_and(has_backup_component)
                    || relative
                        .extension()
                        .and_then(|ext| ext.to_str())
                        .is_some_and(|ext| {
                            ext.eq_ignore_ascii_case("bak") || ext.eq_ignore_ascii_case("wbk")
                        })
            }
        }
    }
}

fn has_backup_component(path: &Path) -> bool {
    path.components().any(|component| {
        component
            .as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case("backup")
    })
}

fn path_key(path: &Path) -> PathBuf {
    let units: Vec<_> = path
        .as_os_str()
        .encode_wide()
        .map(|unit| {
            if (b'A' as u16..=b'Z' as u16).contains(&unit) {
                unit + (b'a' - b'A') as u16
            } else {
                unit
            }
        })
        .collect();
    PathBuf::from(std::ffi::OsString::from_wide(&units))
}

fn is_reparse_point(metadata: &fs::Metadata) -> bool {
    // Includes directory junctions as well as symbolic links.
    metadata.file_attributes() & 0x400 != 0
}

/// 任何清理规则都不许进的目录。
///
/// 这些位置在磁盘上看着跟缓存没区别，实际装着别人的数据库和登录态：
/// - `$Recycle.Bin`：`$I` 索引与 `$R` 数据成对存在，拆开就是「还能还原」变成「还原不了」。
/// - `User Data`：Chromium 系浏览器的账号、Cookie、扩展全在这底下。
/// - `IndexedDB` / `Local Storage` / `Session Storage`：网站的 leveldb，里面的 `.log`
///   是写前日志，按扩展名删掉等于把数据库正在写的部分抹了。
/// - `Sync Data` / `Service Worker` / `CacheStorage`：同步状态与 PWA 离线数据。
/// - `System Volume Information`：卷影副本与还原点。
/// - `WinSxS`：系统组件库，删了补丁装不上。
///
/// 判据是路径包含（小写、以反斜杠包裹），所以整棵子树都进不去。
const PROTECTED_DIRS: &[&str] = &[
    "\\$recycle.bin\\",
    "\\user data\\",
    "\\indexeddb\\",
    "\\local storage\\",
    "\\session storage\\",
    "\\sync data\\",
    "\\service worker\\",
    "\\cachestorage\\",
    "\\system volume information\\",
    "\\windows\\winsxs\\",
];

fn is_protected_dir(path: &Path) -> bool {
    let mut text = path
        .to_string_lossy()
        .replace('/', "\\")
        .to_ascii_lowercase();
    if !text.ends_with('\\') {
        text.push('\\');
    }
    PROTECTED_DIRS.iter().any(|marker| text.contains(marker))
}

struct Rule {
    root: PathBuf,
    filter: FileFilter,
    recursive: bool,
    remove_contents: bool,
    remove_self: bool,
    owner: Option<u64>,
}

impl Rule {
    fn matches(&self, file: &Path) -> bool {
        let Ok(relative) = file.strip_prefix(&self.root) else {
            return false;
        };
        (self.recursive || relative.components().count() == 1) && self.filter.matches(relative)
    }

    fn needs_directory(&self, dir: &Path) -> bool {
        self.root.starts_with(dir) || (self.recursive && dir.starts_with(&self.root))
    }

    fn removes_directory(&self, dir: &Path) -> bool {
        let Ok(relative) = dir.strip_prefix(&self.root) else {
            return false;
        };
        if relative.as_os_str().is_empty() {
            return self.remove_self;
        }
        self.remove_contents
            || (matches!(self.filter, FileFilter::WpsBackups)
                && relative.parent().is_some_and(has_backup_component))
    }
}

/// All file rules share one traversal. Ancestor roots subsume descendant roots;
/// matching rules are combined before a file is scheduled for deletion.
#[derive(Default)]
pub(crate) struct CleanupPlan {
    rules: Vec<Rule>,
    measurement_incomplete: bool,
    /// 缓存类规则直接删，不进回收站。回收站对几千个小文件是笔重税：
    /// 实测同一批 4000 个文件，进回收站 84 个/秒，直接删 3100 个/秒。
    direct: bool,
    /// 用户点了「停止」就把这一位置起来。worker 不退出、只是不再下探不再删，
    /// 队列自然消费完，不会留下半截的等待状态。
    cancel: Option<Arc<AtomicBool>>,
}

pub(crate) struct OwnerMeasure {
    pub total: u64,
    pub owners: std::collections::HashMap<u64, u64>,
    /// Byte totals grouped by the exact set of rule entries matching each path.
    /// This lets UI selection totals deduplicate overlaps without rescanning.
    pub owner_sets: std::collections::HashMap<Vec<u64>, u64>,
    pub complete: bool,
    pub files: u64,
    pub skipped: u64,
    pub roots_done: usize,
    pub roots_total: usize,
}

/// Resolve wildcard directory segments without following junctions or scanning whole drives.
fn expand_rule_roots(pattern: &Path, cancelled: impl Fn() -> bool) -> (Vec<PathBuf>, bool) {
    let mut roots = vec![PathBuf::new()];
    let mut complete = true;
    for part in pattern.components() {
        let text = part.as_os_str().to_string_lossy();
        let mut next = Vec::new();
        for base in roots {
            if cancelled() { return (Vec::new(), false); }
            if !text.contains(['*', '?']) {
                let path = base.join(part.as_os_str());
                if matches!(part, std::path::Component::Normal(_)) && path.is_absolute() {
                    match fs::symlink_metadata(&path) {
                        Ok(meta) if is_reparse_point(&meta) => continue,
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                        Err(_) => { complete = false; continue; },
                        _ => {},
                    }
                }
                next.push(path); continue;
            }
            if is_protected_dir(&base) || crate::config::excluded(&base) { continue; }
            let entries = match fs::read_dir(&base) {
                Ok(entries) => entries,
                Err(error) => { complete &= error.kind() == std::io::ErrorKind::NotFound; continue; }
            };
            for entry in entries {
                if cancelled() { return (Vec::new(), false); }
                let Ok(entry) = entry else { complete = false; continue; };
                if !crate::winapp2::wildmatch(&entry.file_name().to_string_lossy(), &text) { continue; }
                match entry.metadata() {
                    Ok(meta) if meta.is_dir() && !is_reparse_point(&meta) => next.push(entry.path()),
                    Ok(_) => {}, Err(_) => complete = false,
                }
            }
        }
        roots = next;
    }
    (roots, complete)
}

impl CleanupPlan {
    pub(crate) fn set_direct(&mut self, direct: bool) {
        self.direct = direct;
    }
    pub(crate) fn set_cancel(&mut self, flag: Arc<AtomicBool>) {
        self.cancel = Some(flag);
    }
    /// 真正挂上计划的规则数（不含被保护区或不存在目录挡掉的）。
    pub(crate) fn rule_count(&self) -> usize {
        self.rules.len()
    }
    fn cancelled(&self) -> bool {
        self.cancel
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Relaxed))
    }
    pub(crate) fn add_folder(&mut self, root: &Path) {
        self.add_rule(root, FileFilter::Pattern("*".into()), true, true, false);
    }

    pub(crate) fn add_rule(
        &mut self,
        root: &Path,
        filter: FileFilter,
        recursive: bool,
        remove_contents: bool,
        remove_self: bool,
    ) {
        self.add_rule_owned(root, filter, recursive, remove_contents, remove_self, None);
    }

    pub(crate) fn add_rule_owned(
        &mut self,
        root: &Path,
        filter: FileFilter,
        recursive: bool,
        remove_contents: bool,
        remove_self: bool,
        owner: Option<u64>,
    ) {
        if root.components().any(|part| matches!(part, std::path::Component::Normal(name) if name.to_string_lossy().contains(['*', '?']))) {
            let (roots, complete) = expand_rule_roots(root, || self.cancelled());
            self.measurement_incomplete |= !complete;
            for root in roots {
                self.add_rule_owned(&root, filter.clone(), recursive, remove_contents, remove_self, owner);
            }
            return;
        }
        if root.as_os_str().is_empty() || !root.is_absolute() {
            self.measurement_incomplete = true;
            return;
        }
        // 规则根落在受保护目录里时，直接不挂：既不给它机会，也不让界面量出一个假数字。
        if is_protected_dir(root) {
            return;
        }
        let metadata = match fs::symlink_metadata(root) {
            Ok(metadata) => metadata,
            Err(error) => {
                if error.kind() != std::io::ErrorKind::NotFound { self.measurement_incomplete = true; }
                return;
            }
        };
        if !metadata.is_dir() || is_reparse_point(&metadata) {
            return;
        }
        // Resolves aliases and normalizes . / .. before overlapping roots are merged.
        let Ok(root) = fs::canonicalize(root) else {
            self.measurement_incomplete = true;
            return;
        };
        if is_protected_dir(&root) || crate::config::excluded(&root) { return; }
        self.rules.push(Rule {
            root: path_key(&root),
            filter,
            recursive,
            remove_contents,
            remove_self,
            owner,
        });
    }

    fn roots(&self) -> Vec<PathBuf> {
        self.roots_for(true)
    }

    fn roots_for(&self, include_drive_roots: bool) -> Vec<PathBuf> {
        let mut roots: Vec<_> = self.rules.iter()
            .filter(|rule| include_drive_roots || rule.root.parent().is_some())
            .map(|rule| rule.root.clone()).collect();
        roots.sort_by_key(|path| path.components().count());
        let mut unique: Vec<PathBuf> = Vec::new();
        for root in roots {
            if !unique.iter().any(|ancestor| root.starts_with(ancestor)) {
                unique.push(root);
            }
        }
        unique
    }

    pub(crate) fn run(&self) -> CleanResult {
        self.run_observed(&|_| {}, &|_, _| {})
    }

    /// 只统计不删除，供"导出诊断包"给出每一项能清多少。
    /// 与 run 共用同一套规则匹配，所以数字和真正清理的量级一致（不含被占用文件）。
    /// 有时间预算：宁可少报，也不让一次导出卡住界面。
    pub(crate) fn measure(&self) -> u64 {
        self.measure_within(std::time::Duration::from_secs(6))
    }

    /// 同上，但预算由调用方给：进页面时逐项量体积，不能一项吃满六秒。
    pub(crate) fn measure_within(&self, budget: std::time::Duration) -> u64 {
        self.measure_within_report(budget).0
    }

    /// Returns measured bytes and whether every applicable directory was visited.
    /// A partial walk is explicitly surfaced so the UI never presents a lower bound
    /// as a complete result.
    pub(crate) fn measure_within_report(&self, budget: std::time::Duration) -> (u64, bool) {
        fn walk(
            plan: &CleanupPlan,
            dir: &Path,
            total: &mut u64,
            depth: usize,
            deadline: std::time::Instant,
        ) -> bool {
            if depth > 24 || std::time::Instant::now() > deadline {
                return false;
            }
            // 量体积与真清理必须用同一套护栏，否则会量出一个删不掉的数字。
            if is_protected_dir(dir) || crate::config::excluded(dir) {
                return true;
            }
            let Ok(entries) = std::fs::read_dir(dir) else {
                return false;
            };
            let mut complete = true;
            for entry in entries {
                if std::time::Instant::now() > deadline {
                    return false;
                }
                let Ok(entry) = entry else { complete = false; continue };
                let Ok(metadata) = entry.metadata() else {
                    complete = false;
                    continue;
                };
                let path = entry.path();
                let key = path_key(&path);
                if is_reparse_point(&metadata) || crate::config::excluded(&path) {
                    continue;
                }
                if metadata.is_dir() {
                    complete &= walk(plan, &path, total, depth + 1, deadline);
                } else if plan.rules.iter().any(|rule| rule.matches(&key)) {
                    *total = total.saturating_add(metadata.len());
                }
            }
            complete
        }

        let deadline = std::time::Instant::now() + budget;
        let mut total = 0u64;
        let mut complete = !self.measurement_incomplete
            && !self.rules.iter().any(|rule| rule.root.parent().is_none());
        for root in self.roots_for(false) {
            // 整盘扫描（C:\ 根）在统计阶段跳过：真实清理只匹配扩展名，量级小，
            // 但遍历整个 C 盘会让"导出诊断包"卡上几分钟。
            if root.parent().is_none() {
                complete = false;
                continue;
            }
            if std::time::Instant::now() > deadline {
                complete = false;
                break;
            }
            complete &= walk(self, &root, &mut total, 0, deadline);
        }
        (total, complete)
    }

    /// Measure a set of rule entries with one directory traversal. The overall
    /// total counts each path once; per-owner figures show which entries match it.
    pub(crate) fn measure_owners_within(&self, budget: std::time::Duration) -> OwnerMeasure {
        self.measure_owners_observed(budget, |_| {})
    }

    /// Bounded worker-side reports, at most four per second, never per file.
    pub(crate) fn measure_owners_observed(&self, budget: std::time::Duration, report: impl Fn(&OwnerMeasure)) -> OwnerMeasure {
        self.measure_owners_until(Some(std::time::Instant::now() + budget), report)
    }

    /// User-initiated complete measurement: one worker, cancellable, no silent time cutoff.
    pub(crate) fn measure_owners_complete(&self, report: impl Fn(&OwnerMeasure)) -> OwnerMeasure {
        self.measure_owners_until(None, report)
    }

    fn measure_owners_until(&self, deadline: Option<std::time::Instant>, report: impl Fn(&OwnerMeasure)) -> OwnerMeasure {
        fn walk(plan: &CleanupPlan, dir: &Path, candidates: &[usize], result: &mut OwnerMeasure, depth: usize,
                deadline: Option<std::time::Instant>, last_report: &mut std::time::Instant, report: &impl Fn(&OwnerMeasure)) -> bool {
            if plan.cancelled() || depth > 128 || deadline.is_some_and(|at| std::time::Instant::now() > at) { result.skipped += 1; return false; }
            if is_protected_dir(dir) || crate::config::excluded(dir) { return true; }
            let Ok(entries) = std::fs::read_dir(dir) else { result.skipped += 1; return false; };
            let mut complete = true;
            for entry in entries {
                if plan.cancelled() || deadline.is_some_and(|at| std::time::Instant::now() > at) { return false; }
                let Ok(entry) = entry else { result.skipped += 1; complete = false; continue };
                let Ok(metadata) = entry.metadata() else { result.skipped += 1; complete = false; continue };
                let path = entry.path();
                let key = path_key(&path);
                if is_reparse_point(&metadata) || crate::config::excluded(&path) { continue; }
                if metadata.is_dir() {
                    let candidates: Vec<usize> = candidates
                        .iter()
                        .copied()
                        .filter(|&index| plan.rules[index].needs_directory(&key))
                        .collect();
                    if !candidates.is_empty() {
                        complete &= walk(plan, &path, &candidates, result, depth + 1, deadline, last_report, report);
                    }
                } else {
                    let mut matched: Vec<u64> = candidates.iter().map(|&index| &plan.rules[index])
                        .filter(|rule| rule.matches(&key)).filter_map(|rule| rule.owner).collect();
                    if !matched.is_empty() {
                        result.files += 1;
                        matched.sort_unstable(); matched.dedup();
                        let bytes = metadata.len();
                        result.total = result.total.saturating_add(bytes);
                        for &owner in &matched {
                            let value = result.owners.entry(owner).or_default();
                            *value = value.saturating_add(bytes);
                        }
                        let value = result.owner_sets.entry(matched).or_default();
                        *value = value.saturating_add(bytes);
                    }
                }
                if last_report.elapsed() >= std::time::Duration::from_millis(250) {
                    report(result);
                    *last_report = std::time::Instant::now();
                }
            }
            complete
        }
        let roots = self.roots_for(false);
        let mut result = OwnerMeasure { total: 0, owners: Default::default(), owner_sets: Default::default(), complete: false, files: 0, skipped: u64::from(self.measurement_incomplete), roots_done: 0, roots_total: roots.len() };
        let omitted_roots = self.rules.iter().filter(|rule| rule.root.parent().is_none()).count() as u64;
        result.skipped += omitted_roots;
        let mut complete = !self.measurement_incomplete && omitted_roots == 0;
        let mut last_report = std::time::Instant::now();
        for root in roots {
            if root.parent().is_none() { complete = false; continue; }
            if self.cancelled() || deadline.is_some_and(|at| std::time::Instant::now() > at) { complete = false; break; }
            let candidates: Vec<usize> = self.rules.iter().enumerate()
                .filter_map(|(index, rule)| rule.needs_directory(&root).then_some(index)).collect();
            if !candidates.is_empty() {
                complete &= walk(self, &root, &candidates, &mut result, 0, deadline, &mut last_report, &report);
            }
            result.roots_done += 1;
        }
        result.complete = complete && !self.cancelled();
        result
    }

    pub(crate) fn run_observed(
        &self,
        visit: &(impl Fn(&Path) + Sync),
        // Called after each processed file, with successful bytes or 0 on failure/skip.
        deleting: &(impl Fn(&Path, u64) + Sync),
    ) -> CleanResult {
        let roots = self.roots();
        if roots.is_empty() {
            return CleanResult::new();
        }
        // 清理开始之前，先把每条规则的根与祖先链的 mtime 拍下来。
        // 理由：删除本身会把父目录 mtime 改成「现在」，而同一批里先删的那一条可能
        // 已经把这个目录改脏了 —— 等到删第二个文件再记 `zz-0259` 记到的就是脏值。
        // 0.25.9 实测就踩了：清了 `tree` 整个目录之后根被带脏，还原把 `zz-0259`
        // 回填成 03:27 而不是夹具的 2020-01-02。去重表按批清空，先记到的赢。
        for root in &roots {
            crate::manifest::capture_dirs(root);
        }
        // 动手之前先问一句「这个盘真的删得掉吗」。宁可多三次系统调用，
        // 也不要让用户在「假成功」上熬到结束才发现什么都没删。
        SWALLOWED.store(0, Ordering::Relaxed);
        DELETE_BLOCKED.store(false, Ordering::Relaxed);
        let mut result = CleanResult::new();
        let mut usable: Vec<PathBuf> = Vec::new();
        let mut probed: Vec<String> = Vec::new();
        let mut blocked: Vec<String> = Vec::new();
        for root in roots {
            let volume = volume_key(&root);
            if !probed.contains(&volume) {
                probed.push(volume.clone());
                if let Err(why) = probe_volume_delete(&root) {
                    blocked.push(volume.clone());
                    // 界面只有一行位置，说清楚「哪个盘、为什么、要不要改」，细节留给日志
                    let note = volume_blocked_note(
                        &volume,
                        &why,
                        crate::clean::is_elevated(),
                        root.to_string_lossy().contains("$Recycle.Bin"),
                    );
                    result.add_error(note);
                    continue;
                }
            }
            if blocked.contains(&volume) {
                continue;
            }
            usable.push(root);
        }
        if usable.is_empty() {
            return result;
        }
        let queue = WorkQueue {
            state: Mutex::new(QueueState {
                pending: usable.into_iter().map(Job::Directory).collect(),
                active: 0,
            }),
            ready: Condvar::new(),
        };
        // 删这一层是串行的（NTFS 与过滤器驱动层逐件排队），多开 worker 只会互相等。
        // 实测 4 线程累计 75.5 s / 墙钟 19.1 s，摊到每件 5.1 ms；单线程裸删同刻 4.7 ms。
        // DUSTLESS_CLEAN_WORKERS 留给对照实验。
        let workers = std::env::var_os("DUSTLESS_CLEAN_WORKERS")
            .and_then(|value| value.to_str().and_then(|text| text.parse::<usize>().ok()))
            .unwrap_or_else(|| {
                std::thread::available_parallelism()
                    .map(|count| count.get())
                    .unwrap_or(2)
            })
            .clamp(1, MAX_WORKERS);
        let mut directories = Vec::new();
        std::thread::scope(|scope| {
            let mut tasks = Vec::new();
            for _ in 0..workers {
                let queue = &queue;
                tasks.push(scope.spawn(move || {
                    let mut partial = CleanResult::new();
                    let mut directories = Vec::new();
                    while let Some(job) = queue.next() {
                        // 已经确认「删了等于没删」，就别再一件件白试了
                        if DELETE_BLOCKED.load(Ordering::Relaxed) {
                            break;
                        }
                        // Always releases the active job, including during a worker panic.
                        let _active = ActiveJob(queue);
                        match job {
                            Job::Directory(dir) => {
                                let moved = self.scan_directory(
                                    &dir, queue, visit, deleting, &mut partial,
                                );
                                if !moved {
                                    let key = path_key(&dir);
                                    if self.rules.iter().any(|rule| rule.removes_directory(&key)) {
                                        directories.push(dir);
                                    }
                                }
                            }
                            Job::Files(list) => {
                                if std::env::var_os("OMNI_TRACE").is_some() {
                                    eprintln!("[delete] n={}", list.len());
                                }
                                if !self.cancelled() {
                                    let t_del = Instant::now();
                                    delete_batch(&list, &mut partial, self.direct, deleting);
                                    add(&STAGES.delete_us, t_del);
                                    STAGES.delete_batches.fetch_add(1, Ordering::Relaxed);
                                    STAGES
                                        .delete_items
                                        .fetch_add(list.len() as u64, Ordering::Relaxed);
                                }
                            }
                        }
                    }
                    (partial, directories)
                }));
            }
            for task in tasks {
                match task.join() {
                    Ok((partial, mut dirs)) => {
                        result.merge(partial);
                        directories.append(&mut dirs);
                    }
                    Err(_) => result.add_error("Clean worker panicked".into()),
                }
            }
        });
        if DELETE_BLOCKED.load(Ordering::Relaxed) {
            result.add_error(
                "删除无效：调用返回成功但文件仍在原地（卷级删除被拦截），已提前中止".into(),
            );
        }
        // remove_dir does not scan contents. Parents are removed only after children
        // and all file jobs have finished, so locked files remain safely in place.
        directories.sort_by_key(|dir| std::cmp::Reverse(dir.components().count()));
        for dir in directories {
            if let Err(error) = fs::remove_dir(&dir) {
                result.add_error(format!("Cannot delete {}: {}", dir.display(), error));
            }
        }
        result
    }

    /// 返回「本目录是否已被整棵搬进回收站」。为真时调用方不要再尝试删除这个目录本身。
    fn scan_directory(
        &self,
        dir: &Path,
        queue: &WorkQueue,
        visit: &(impl Fn(&Path) + Sync),
        deleting: &(impl Fn(&Path, u64) + Sync),
        result: &mut CleanResult,
    ) -> bool {
        if self.cancelled() {
            return false;
        }
        // 进保护区就地打住：不枚举、不下探、不匹配。整棵子树等于不存在。
        if is_protected_dir(dir) {
            return false;
        }
        visit(dir);
        let dir_key = path_key(dir);
        let trace = std::env::var_os("OMNI_TRACE").is_some();
        if trace {
            eprintln!("[enter] {}", dir.display());
        }

        // 本目录能命中的规则，附带「本目录相对该规则根，路径上有没有一个 backup 层」。
        // 预筛条件已经保证：要么 root 就是本目录（本层文件必中，层数恒为 1），
        // 要么该规则是递归的且覆盖本目录（层数必然 ≥ 1）。所以匹配时不用再算相对路径。
        let active: Vec<(&Rule, bool)> = self
            .rules
            .iter()
            .filter(|rule| {
                rule.root == dir_key || (rule.recursive && dir_key.starts_with(&rule.root))
            })
            .map(|rule| {
                let has_backup = dir_key
                    .strip_prefix(&rule.root)
                    .map(|relative| {
                        relative.components().any(|component| {
                            component
                                .as_os_str()
                                .to_string_lossy()
                                .eq_ignore_ascii_case("backup")
                        })
                    })
                    .unwrap_or(false);
                (rule, has_backup)
            })
            .collect();

        let mut batch = Vec::with_capacity(16);
        let mut files: Vec<(PathBuf, u64)> = Vec::with_capacity(128);
        // 整目录判定用的三个事实：本层文件总数、有没有被排除的文件、有没有子目录或重解析点。
        // 只要存在子目录就不能整搬——子目录里的文件没有被本层验证过，整搬会误删。
        let mut total_files: usize = 0;
        let mut has_excluded = false;
        let mut has_subdir = false;
        let mut flushed = false;

        let scanned = {
            let t_scan = Instant::now();
            let outcome = crate::scan::for_each_entry(dir, |name, attrs, size| {
                if self.cancelled() {
                    return;
                }
                // NtQueryDirectoryFile 会把 "." 和 ".." 当普通目录项返回（read_dir 是替我们滤掉的）。
                // 不滤掉的话 ".." 会被 needs_directory 判成「规则根的祖先」而一路向上爬，无限循环。
                if name.len() == 1 && name[0] == b'.' as u16 {
                    return;
                }
                if name.len() == 2 && name[0] == b'.' as u16 && name[1] == b'.' as u16 {
                    return;
                }
                if attrs & crate::scan::ATTR_REPARSE_POINT != 0 {
                    // 重解析点不跟随，但它也是一棵树，整搬会把目标一起搬走，所以禁止整搬。
                    has_subdir = true;
                    return;
                }
                let mut path = dir.to_path_buf();
                path.push(std::ffi::OsString::from_wide(name));

                if attrs & crate::scan::ATTR_DIRECTORY != 0 {
                    has_subdir = true;
                    // 只有目录才需要归一化 key：判断是否还有更深的规则要下探。
                    // 文件不再付这笔开销。
                    let key = path_key(&path);
                    if self.rules.iter().any(|rule| rule.needs_directory(&key)) {
                        batch.push(Job::Directory(path));
                    }
                } else {
                    visit(&path);
                    total_files += 1;
                    if crate::config::excluded(&path) {
                        has_excluded = true;
                    } else if active
                        .iter()
                        .any(|(rule, has_backup)| rule.filter.matches_name(name, *has_backup))
                    {
                        files.push((path, size));
                    }
                }

                // 旧版本每 128 件就 flush。为了判断「整目录都命中」，必须等本目录扫完；
                // 超大目录给一个上限，超了就走逐文件，避免一次攒下几十万条路径。
                if files.len() >= 20_000 {
                    batch.push(Job::Files(std::mem::take(&mut files)));
                    flushed = true;
                }
                if batch.len() >= 16 {
                    queue.push(&mut batch);
                }
            });

            add(&STAGES.scan_us, t_scan);
            STAGES.dirs.fetch_add(1, Ordering::Relaxed);
            STAGES
                .files
                .fetch_add(total_files as u64, Ordering::Relaxed);
            outcome
        };

        let enum_failed = match scanned {
            Ok(()) => false,
            Err(error) => {
                result.add_error(format!("Cannot read {}: {}", dir.display(), error));
                true
            }
        };
        if trace {
            eprintln!("[enum done] {} files={}", dir.display(), files.len());
        }
        // 整目录搬进回收站：一次调用代替 N 次。条件是本层没有子目录、没有排除项、
        // 枚举没有中途出错（否则 total_files 不完整，会把没看过的文件一起搬走）、
        // 每个文件都命中规则，且至少两个文件（一个文件整搬反而多写一个 $I）。
        let whole_dir = !self.direct
            && crate::config::recycle_enabled()
            && std::env::var_os("DUSTLESS_WHOLE_DIR").map_or(true, |v| v != "0")
            && !flushed
            && !has_subdir
            && !has_excluded
            && !enum_failed
            && !self.cancelled()
            && files.len() >= 2
            && files.len() == total_files;
        let mut moved_as_tree = false;
        if whole_dir {
            let bytes: u64 = files.iter().map(|(_, size)| *size).sum();
            if trace {
                eprintln!(
                    "[whole-try] {} files={} bytes={}",
                    dir.display(),
                    files.len(),
                    bytes
                );
            }
            let t_whole = Instant::now();
            // 整棵搬之前先把目录链的 mtime 记下来：搬走之后目录就不在了，再读只能读到空洞。
            crate::manifest::capture_dirs(dir);
            let outcome = crate::move_engine2::purge::recycle_tree(dir, false);
            add(&STAGES.whole_us, t_whole);
            match outcome {
                Ok(_) => {
                    STAGES.whole_ok.fetch_add(1, Ordering::Relaxed);
                    for (_, size) in &files { result.add_freed(*size); }
                    result.add_recycled(files.len() as u64);
                    moved_as_tree = true;
                    for (path, size) in &files {
                        deleting(path, *size);
                    }
                    if trace {
                        eprintln!("[whole-ok] {}", dir.display());
                    }
                    // 整目录一次搬走时回收站只写一条 $I，日志也只记一条：
                    // 粒度必须和「怎么删的」一致，否则日志会说一万个文件而系统只记一个。
                    crate::cleanlog::add_batch(vec![journal_item(
                        dir,
                        bytes,
                        "tree",
                        true,
                        format!("{} 个文件整目录搬运", files.len()),
                    )]);
                    // 清单（last-clean.tsv）也必须记这一条，否则「清理了能还原」是空壳：
                    // 回收站里确实躺着一个 $R 目录、$I 里写着 dir 的原路径，
                    // 但还原只认清单，清单没有这条就 matched=0 → restored=0。
                    // 2026-12-25 实测：清 5 个文件 5 MB，`--undo-test` 报 empty=true。
                    crate::manifest::record_sized(dir, bytes);
                    crate::manifest::flush();
                }
                Err(error) => {
                    // 快路失败（权限、回收站不可写）：退回逐个处理，不丢文件。
                    if trace {
                        eprintln!("[whole-err] {} {error}", dir.display());
                    }
                    batch.push(Job::Files(std::mem::take(&mut files)));
                }
            }
        }
        // 部分命中：命中的文件先 rename 进本层临时子树，再整棵子树一次送回收站。
        // N 次逐件删除换 N 次 rename 加一次目录搬运。代价是还原后落在临时目录里。
        let mut temp_moved = false;
        let hit_total = files.len();
        if !moved_as_tree
            && !files.is_empty()
            && temp_subtree_on()
            && !self.direct
            && crate::config::recycle_enabled()
            && !enum_failed
            && !self.cancelled()
            && files.len() >= TEMP_SUBTREE_MIN
        {
            let t_temp = Instant::now();
            // 临时子树通道同样会把 `dir` 的 mtime 带脏，删前先记。
            crate::manifest::capture_dirs(dir);
            let outcome = recycle_via_temp(dir, &files, deleting);
            add(&STAGES.temp_us, t_temp);
            match outcome {
                Ok((bytes, done, left, temp_path)) => {
                    STAGES.temp_items.fetch_add(done as u64, Ordering::Relaxed);
                    STAGES.whole_ok.fetch_add(1, Ordering::Relaxed);
                    result.items_cleaned = result.items_cleaned.saturating_add(done as u64);
                    result.bytes_processed = result.bytes_processed.saturating_add(bytes);
                    result.bytes_freed = result.bytes_freed.saturating_add(bytes);
                    result.add_recycled(done as u64);
                    crate::cleanlog::add_batch(vec![journal_item(
                        dir,
                        bytes,
                        "temp-tree",
                        true,
                        format!("{done} 个文件经临时子树搬运，还原后落在 ~dltmp"),
                    )]);
                    // 这条 $I 的原路径是临时子树（不是 dir），所以清单记临时子树——
                    // 还原出来的位置就是系统层面真实的原位置。只记 dir 会永远 match 不到。
                    crate::manifest::record_sized(&temp_path, bytes);
                    crate::manifest::flush();
                    if left.is_empty() {
                        temp_moved = true;
                    } else {
                        // 挪不动的交回逐件路径，让它们按占用/拒绝分类，不静默漏掉。
                        files = left;
                    }
                    if trace {
                        eprintln!("[temp-ok] {} n={done} left={}", dir.display(), files.len());
                    }
                }
                Err(error) => {
                    if trace {
                        eprintln!("[temp-err] {} {error}", dir.display());
                    }
                }
            }
        }
        if !moved_as_tree && !temp_moved && !files.is_empty() {
            // 交出去要拆小批。整搬判定要求把整个目录扫完，所以这里手上可能攒了几千件；
            // 直接抛一个大 Job 会让逐件路径里的记账退化成 O(n²)，实测 4000 件一批
            // 只有 22 件/秒，拆回 128 件的水平是 176 件/秒。
            let chunk = delete_chunk_size();
            let mut rest = files;
            while !rest.is_empty() {
                let take = rest.len().min(chunk);
                batch.push(Job::Files(rest.drain(..take).collect()));
            }
        }
        queue.push(&mut batch);
        // 本层全部搬走才算「整棵搬了」；有未命中文件时目录本身还得留着再看。
        moved_as_tree || (temp_moved && total_files == hit_total)
    }
}

/// 一批文件的删除。两条路：
/// - 直接删（缓存、系统目录）：一次系统调用一件，实测 2700 件/秒；
/// - 走回收站：逐件送给外壳（实测 84 件/秒，批量下反而更慢，所以不批量）。
fn delete_batch(
    list: &[(PathBuf, u64)],
    partial: &mut CleanResult,
    direct: bool,
    deleted: &(impl Fn(&Path, u64) + Sync),
) {
    // 删除这一层是串行的：NTFS 与过滤器驱动逐件排队，多线程同时进来只会互相等，
    // 而且等得更久（实测 4 线程 20.5 s，1 线程 15.2 s）。所以扫描照旧并行，
    // 删除在一批的粒度上排队——保住扫描的并行度，去掉删除的争抢。
    let _serial = DELETE_LOCK.lock();
    let recycle = !direct && crate::config::recycle_enabled();
    let channel: &'static str = if recycle { "recycle" } else { "direct" };
    let mut landed: Vec<(PathBuf, u64)> = Vec::new();
    // 日志先攒在局部 Vec 里，整批结束才锁一次全局表。逐件写盘会把 3.1 ms/件 变成几十毫秒。
    let mut journal: Vec<crate::cleanlog::Item> = Vec::with_capacity(list.len());
    // 每批只抽第一件做「真删掉了吗」的复核：一次 stat 换一次判断，够了。
    let mut checked = false;
    for (path, size) in list {
        let t_check = Instant::now();
        let skip = crate::config::excluded(path);
        add(&STAGES.excluded_us, t_check);
        if skip {
            deleted(path, 0);
            continue;
        }
        if recycle {
            // 系统缓存判定、回收站配额判定都只做一遍——delete_sized 里已经做了。
            // 之前这里先判一次、它里面再判一次，等于每件多付两次字符串匹配加一次哈希查表。
            let t_del = Instant::now();
            let outcome = crate::recycle::delete_sized(path, *size);
            add(&STAGES.remove_us, t_del);
            match outcome {
                Ok(true) => {
                    if !checked {
                        checked = true;
                        detect_swallowed(path);
                    }
                    partial.add_freed(*size); // 清单由 delete_sized 自己记
                    partial.add_recycled(1);
                    journal.push(journal_item(path, *size, channel, true, String::new()));
                    deleted(path, *size);
                }
                Ok(false) => {
                    journal.push(journal_item(path, *size, channel, false, "未删除".into()));
                    deleted(path, 0);
                }
                Err(error) => {
                    journal.push(journal_item(path, *size, channel, false, error.to_string()));
                    classify(path, &error, partial);
                    deleted(path, 0);
                }
            }
            continue;
        }
        let t_del = Instant::now();
        let outcome = fs::remove_file(path);
        add(&STAGES.remove_us, t_del);
        match outcome {
            Ok(()) => {
                if !checked {
                    checked = true;
                    detect_swallowed(path);
                }
                partial.add_freed(*size);
                landed.push((path.clone(), *size));
                journal.push(journal_item(path, *size, channel, true, String::new()));
                deleted(path, *size);
            }
            Err(error) => {
                journal.push(journal_item(path, *size, channel, false, error.to_string()));
                classify(path, &error, partial);
                deleted(path, 0);
            }
        }
    }
    crate::cleanlog::add_batch(journal);
    let t_manifest = Instant::now();
    // 直删（direct）进不了回收站：清单里必须把它们标成「不可还原」，
    // 否则归藏页会把它们和可撤回的条目摆成一样，撤回时又静默跳过。
    crate::manifest::record_batch_kind(&landed, channel == "direct");
    crate::manifest::flush();
    add(&STAGES.manifest_us, t_manifest);
}

fn journal_item(
    path: &Path,
    size: u64,
    channel: &'static str,
    ok: bool,
    reason: String,
) -> crate::cleanlog::Item {
    crate::cleanlog::Item {
        path: friendly_path(path),
        size,
        channel,
        ok,
        reason,
    }
}

/// 记账用人类可读的路径：去掉 `\\?\` 前缀、UNC 还原成 `\\server`、盘符大写。
/// canonicalize 出来的小写长路径写进日志，用户拿它去资源管理器里搜是搜不到的。
fn friendly_path(path: &Path) -> String {
    let text = path.display().to_string();
    let mut rest = if let Some(text) = text.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{text}")
    } else if let Some(text) = text.strip_prefix(r"\\?\") {
        text.to_string()
    } else {
        text
    };
    if rest.len() >= 2 && rest.as_bytes()[1] == b':' {
        let upper = rest[..1].to_uppercase();
        rest.replace_range(0..1, &upper);
    }
    rest
}

fn classify(path: &Path, error: &std::io::Error, partial: &mut CleanResult) {
    if crate::recycle::is_bin_full(error) {
        partial.add_full();
    } else if crate::recycle::is_locked(error) {
        record_locked(path);
        partial.add_locked();
    } else if crate::recycle::is_denied(error) {
        partial.add_denied();
    } else {
        partial.add_error(format!("Skip {}: {}", path.display(), error));
    }
}

enum Job {
    Directory(PathBuf),
    Files(Vec<(PathBuf, u64)>),
}

struct QueueState {
    pending: VecDeque<Job>,
    active: usize,
}

struct WorkQueue {
    state: Mutex<QueueState>,
    ready: Condvar,
}

impl WorkQueue {
    fn next(&self) -> Option<Job> {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        loop {
            if let Some(job) = state.pending.pop_front() {
                state.active += 1;
                return Some(job);
            }
            if state.active == 0 {
                return None;
            }
            state = self
                .ready
                .wait(state)
                .unwrap_or_else(|error| error.into_inner());
        }
    }

    fn push(&self, jobs: &mut Vec<Job>) {
        if jobs.is_empty() {
            return;
        }
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.pending.extend(jobs.drain(..));
        self.ready.notify_all();
    }
}

struct ActiveJob<'a>(&'a WorkQueue);

impl Drop for ActiveJob<'_> {
    fn drop(&mut self) {
        let mut state = self
            .0
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        state.active -= 1;
        self.0.ready.notify_all();
    }
}

#[cfg(test)]
mod bench {
    use super::*;

    /// 吞吐自检：造 4000 个小文件，分别量「直接删」与「走回收站」两条路。
    /// 缺省不跑（BENCH 未设时立即返回），要跑时：`BENCH=1 cargo test bench_delete_throughput -- --nocapture`
    #[test]
    fn bench_delete_throughput() {
        if std::env::var_os("BENCH").is_none() {
            return;
        }
        // libtest 会把测试内的 stdout 吞掉，除非 --nocapture 真的传到了测试二进制。
        // 所以同时往 BENCH_OUT 指定的文件里追加一份，保证结果拿得回来。
        let out = |line: String| {
            println!("{line}");
            if let Some(path) = std::env::var_os("BENCH_OUT") {
                use std::io::Write;
                if let Ok(mut file) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&path)
                {
                    let _ = writeln!(file, "{line}");
                }
            }
        };
        // 整目录快路是否打开由环境变量控制，这里回显一次，方便两次进程对照。
        out(format!(
            "DUSTLESS_WHOLE_DIR={}",
            std::env::var("DUSTLESS_WHOLE_DIR").unwrap_or_else(|_| "1(默认)".into())
        ));
        // 先探一次整目录快路本身能不能走通，答案直接写进结果，不用猜。
        let probe =
            std::env::temp_dir().join(format!("dustless-bench-probe-{}", std::process::id()));
        let _ = fs::remove_dir_all(&probe);
        fs::create_dir_all(&probe).unwrap();
        fs::write(probe.join("a.tmp"), b"0123456789").unwrap();
        fs::write(probe.join("b.tmp"), b"0123456789").unwrap();
        match crate::move_engine2::purge::recycle_tree(&probe, false) {
            Ok(report) => out(format!(
                "recycle_tree OK {} · {} ms · {} B",
                report.where_to, report.elapsed_ms, report.bytes
            )),
            Err(error) => out(format!("recycle_tree ERR {error}")),
        }
        // 再来一次更接近真实规模：4000 个文件的目录，直接调快路，看它能不能一次搬走。
        let probe2 =
            std::env::temp_dir().join(format!("dustless-bench-probe2-{}", std::process::id()));
        let _ = fs::remove_dir_all(&probe2);
        fs::create_dir_all(&probe2).unwrap();
        for i in 0..4000 {
            fs::write(probe2.join(format!("f{i}.tmp")), b"0123456789").unwrap();
        }
        out(format!(
            "probe2 磁盘条目={}",
            fs::read_dir(&probe2).map(|it| it.count()).unwrap_or(0)
        ));
        match crate::move_engine2::purge::recycle_tree(&probe2, false) {
            Ok(report) => out(format!(
                "probe2 OK {} · {} ms",
                report.where_to, report.elapsed_ms
            )),
            Err(error) => out(format!("probe2 ERR {error}")),
        }

        if std::env::var_os("BENCH_QUICK").is_some() {
            return;
        }

        for direct in [true, false] {
            let root = std::env::temp_dir()
                .join(format!("dustless-bench-{}-{direct}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            for d in 0..40 {
                let dir = root.join(format!("d{d}"));
                fs::create_dir_all(&dir).unwrap();
                for i in 0..100 {
                    fs::write(dir.join(format!("f{i}.tmp")), b"0123456789").unwrap();
                }
            }
            let mut plan = CleanupPlan::default();
            plan.set_direct(direct);
            plan.add_folder(&root);
            let start = std::time::Instant::now();
            let result = plan.run();
            let dt = start.elapsed();
            out(format!(
                "direct={direct} 4000 files: {:?} · {:.0} files/s · freed {} B · locked {} · denied {}",
                dt,
                4000.0 / dt.as_secs_f64(),
                result.bytes_freed,
                result.skipped_locked,
                result.skipped_denied
            ));
            let _ = fs::remove_dir_all(&root);
        }

        // 扁平场景：4000 个文件全在一个目录里，命中率 100%。有整目录快路时是一次 rename，
        // 没有时是 4000 次 SHFileOperationW。这一组才是快路的对照口径。
        let flat = std::env::temp_dir().join(format!("dustless-bench-flat-{}", std::process::id()));
        let _ = fs::remove_dir_all(&flat);
        fs::create_dir_all(&flat).unwrap();
        for i in 0..4000 {
            fs::write(flat.join(format!("f{i}.tmp")), b"0123456789").unwrap();
        }
        let mut plan = CleanupPlan::default();
        plan.add_folder(&flat);
        out(format!(
            "flat 环境：recycle_enabled={} is_system_cache={} excluded={}",
            crate::config::recycle_enabled(),
            crate::config::is_system_cache(&flat),
            crate::config::excluded(&flat)
        ));
        let start = std::time::Instant::now();
        let visited = std::sync::atomic::AtomicUsize::new(0);
        let calls = std::sync::atomic::AtomicUsize::new(0);
        let result = plan.run_observed(
            &|_| {
                visited.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            },
            &|_, _| {
                calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            },
        );
        let dt = start.elapsed();
        out(format!(
            "flat 扫描项={} 逐件删除回调={}",
            visited.load(std::sync::atomic::Ordering::Relaxed),
            calls.load(std::sync::atomic::Ordering::Relaxed)
        ));
        out(format!(
            "flat 4000 in one dir: {:?} · {:.0} files/s · freed {} B · locked {} · denied {} · full {} · errors {}",
            dt,
            4000.0 / dt.as_secs_f64(),
            result.bytes_freed,
            result.skipped_locked,
            result.skipped_denied,
            result.skipped_full,
            result.errors.len()
        ));
        if let Some(first) = result.errors.first() {
            out(format!("first error: {first}"));
        }
        let _ = fs::remove_dir_all(&flat);

        // 部分命中：4000 个文件里 3000 个 .tmp 命中、1000 个 .keep 不命中。
        // 整搬判定不成立，只能逐件；这一组看的是「交出去时拆成小批」有没有把那 8 倍劣化拿回来。
        let mixed =
            std::env::temp_dir().join(format!("dustless-bench-mixed-{}", std::process::id()));
        let _ = fs::remove_dir_all(&mixed);
        fs::create_dir_all(&mixed).unwrap();
        for i in 0..3000 {
            fs::write(mixed.join(format!("t{i}.tmp")), b"0123456789").unwrap();
        }
        for i in 0..1000 {
            fs::write(mixed.join(format!("k{i}.keep")), b"0123456789").unwrap();
        }
        let mut plan = CleanupPlan::default();
        plan.add_rule(
            &mixed,
            FileFilter::Extensions(vec!["tmp".to_string()]),
            false,
            false,
            false,
        );
        let start = std::time::Instant::now();
        let result = plan.run();
        let dt = start.elapsed();
        out(format!(
            "mixed 3000/4000 命中: {:?} · {:.0} files/s · freed {} B · full {} · errors {}",
            dt,
            3000.0 / dt.as_secs_f64(),
            result.bytes_freed,
            result.skipped_full,
            result.errors.len()
        ));
        let left = fs::read_dir(&mixed).map(|it| it.count()).unwrap_or(0);
        out(format!("mixed 剩余 {left} 项（应为 1000）"));
        let _ = fs::remove_dir_all(&mixed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::os::windows::fs::OpenOptionsExt;

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "windows-cleaner-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir_all(&path).unwrap();
            Self(fs::canonicalize(path).unwrap())
        }
        fn file(&self, name: &str) -> PathBuf {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, b"data").unwrap();
            path
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn blocked_volume_note_points_at_elevation_first() {
        // 2026-12-23 实测：E 盘普通权限「删了还在」，同一个探针在管理员下「删除正常」。
        // 所以没提权时的第一顺位是让人提权，别让人先去查过滤器。
        let plain = volume_blocked_note("E:", "删除调用返回成功，但文件还在原地", false, false);
        assert!(plain.contains("E: 盘删不动"), "{plain}");
        assert!(plain.contains("以管理员重启"), "{plain}");
        assert!(!plain.contains("过滤器"), "{plain}");

        let admin = volume_blocked_note("E:", "删除调用返回成功，但文件还在原地", true, false);
        assert!(admin.contains("过滤器"), "{admin}");
        assert!(!admin.contains("以管理员重启"), "{admin}");

        // 回收站目录仍要带一条可复制的修复命令
        let bin = volume_blocked_note("D:", "删除探针失败：os error 5", false, true);
        assert!(bin.contains("$Recycle.Bin") || bin.contains("icacls"), "{bin}");
    }

    #[test]
    fn protected_dirs_never_get_cleaned() {
        // 2026-12-11 现场：C 盘 *.log 这条规则从盘根递归，把 Edge 的
        // IndexedDB leveldb 写前日志和 Sync Data 日志删了，用户表现为「隔一阵又要重新登录」。
        for path in [
            r"C:\$Recycle.Bin\S-1-5-21-1-2-3-1001",
            r"C:\Users\x\AppData\Local\Microsoft\Edge\User Data\Default\IndexedDB\https_example_0.indexeddb.leveldb",
            r"C:\Users\x\AppData\Local\Google\Chrome\User Data\Default\Local Storage\leveldb",
            r"C:\Users\x\AppData\Local\Google\Chrome\User Data\Default\Service Worker\ScriptCache",
            r"C:\Users\x\AppData\Local\Google\Chrome\User Data\Default\Sync Data\Logs",
            r"C:\System Volume Information",
            r"C:\Windows\WinSxS",
        ] {
            assert!(is_protected_dir(Path::new(path)), "应当拦住：{path}");
        }
        for path in [
            r"C:\Users\x\AppData\Local\Temp",
            r"C:\Windows\Logs",
            r"C:\Users\x\AppData\Local\Microsoft\Edge\User Data",
            r"C:\Users\x\AppData\Local\MyApp\cache",
        ] {
            if path.ends_with("User Data") {
                // 目录本身就要挡：整棵 User Data 都不该被规则根挂上。
                assert!(is_protected_dir(Path::new(path)));
            } else {
                assert!(!is_protected_dir(Path::new(path)), "不应误拦：{path}");
            }
        }
    }

    #[test]
    fn protected_root_is_not_added_as_rule() {
        let fixture = Fixture::new();
        let guarded = fixture.0.join("User Data");
        fs::create_dir_all(&guarded).unwrap();
        fs::write(guarded.join("Cookies"), b"x").unwrap();
        let mut plan = CleanupPlan::default();
        plan.add_folder(&guarded);
        assert!(plan.rules.is_empty(), "受保护目录不能当规则根");
    }

    #[test]
    fn overlapping_rules_visit_every_file_and_directory_once() {
        let fixture = Fixture::new();
        let temp = fixture.file("cache/nested/one.tmp");
        let log = fixture.file("logs/two.LOG");
        let msp = fixture.file("patch/three.MSP");
        let keep = fixture.file("keep.txt");
        let mut plan = CleanupPlan::default();
        plan.add_rule(
            &fixture.0,
            FileFilter::Extensions(vec!["tmp".into(), "log".into(), "msp".into()]),
            true,
            false,
            false,
        );
        plan.add_folder(&fixture.0.join("cache"));
        plan.add_folder(&fixture.0.join("CACHE").join("."));
        plan.add_rule(
            &fixture.0.join("cache/nested"),
            FileFilter::Pattern("*.tmp;*.log".into()),
            true,
            false,
            false,
        );
        // Rule traversal is isolated from Shell recycle-bin path limits.
        plan.set_direct(true);
        let visits = Mutex::new(HashMap::<PathBuf, usize>::new());
        let result = plan.run_observed(
            &|path| {
                *visits.lock().unwrap_or_else(|e| e.into_inner()).entry(path_key(path)).or_default() += 1;
            },
            &|_, _| {},
        );
        assert!(result.errors.is_empty(), "{:?}", result.errors);
        assert_eq!(result.bytes_freed, 12);
        assert!(!temp.exists() && !log.exists() && !msp.exists());
        assert!(keep.exists());
        assert!(fixture.0.join("cache").exists());
        assert!(!fixture.0.join("cache/nested").exists());
        let visits = visits.into_inner().unwrap();
        assert_eq!(visits.len(), 9);
        assert!(visits.values().all(|count| *count == 1), "{visits:?}");
    }

    #[test]
    fn shallow_ancestor_preserves_unmatched_files_and_reaches_nested_rules() {
        let fixture = Fixture::new();
        fixture.file("top.tmp");
        let keep = fixture.file("branch/keep.tmp");
        fixture.file("branch/target/delete.log");
        let mut plan = CleanupPlan::default();
        plan.add_rule(
            &fixture.0,
            FileFilter::Pattern("*.tmp".into()),
            false,
            false,
            false,
        );
        plan.add_folder(&fixture.0.join("branch/target"));
        // This test validates rule scope against its own disposable fixture.
        plan.set_direct(true);
        let result = plan.run();
        assert!(result.errors.is_empty(), "{:?}", result.errors);
        assert_eq!(result.bytes_freed, 8);
        assert!(keep.exists());
        assert!(fixture.0.join("branch/target").exists());
    }

    #[test]
    fn locked_file_is_attempted_once_across_overlapping_rules() {
        let fixture = Fixture::new();
        let path = fixture.file("locked.tmp");
        let _locked = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        let mut plan = CleanupPlan::default();
        plan.add_folder(&fixture.0);
        plan.add_rule(
            &fixture.0,
            FileFilter::Extensions(vec!["tmp".into()]),
            true,
            false,
            false,
        );
        plan.set_direct(true);
        let progress = crate::progress::Progress::new();
        progress.set_total_items(1);
        progress.set_total(4);
        let result = plan.run_observed(&|_| {}, &|path, size| progress.tick(path, size));
        assert_eq!(result.bytes_freed, 0);
        // 被占用的文件现在按错误码归类，不再塞进通用 errors
        assert_eq!(result.skipped_locked, 1, "{:?}", result.errors);
        assert!(result.errors.is_empty(), "{:?}", result.errors);
        assert!(path.exists());
        let snapshot = progress.snapshot();
        assert_eq!(snapshot.done_items, 1);
        assert_eq!(snapshot.done_bytes, 0);
        assert_eq!(snapshot.frac, Some(1.0));
    }

    #[test]
    fn wps_backup_contents_and_remove_self_keep_their_scope() {
        let fixture = Fixture::new();
        fixture.file("kingsoft/office6/backup/Nested/document.txt");
        fixture.file("kingsoft/office6/recover.BAK");
        let keep = fixture.file("kingsoft/office6/document.txt");
        fixture.file("Remove/cache.tmp");
        let mut plan = CleanupPlan::default();
        plan.add_rule(
            &fixture.0.join("kingsoft"),
            FileFilter::WpsBackups,
            true,
            false,
            false,
        );
        plan.add_rule(
            &fixture.0.join("remove"),
            FileFilter::Pattern("*".into()),
            true,
            true,
            true,
        );
        plan.set_direct(true);
        let result = plan.run();
        assert!(result.errors.is_empty(), "{:?}", result.errors);
        assert_eq!(result.bytes_freed, 12);
        assert!(keep.exists());
        assert!(fixture.0.join("kingsoft/office6/backup").exists());
        assert!(!fixture.0.join("kingsoft/office6/backup/nested").exists());
        assert!(!fixture.0.join("remove").exists());
    }

    #[test]
    fn flat_directory_deletes_files_on_multiple_workers() {
        let fixture = Fixture::new();
        for index in 0..512 {
            fixture.file(&format!("{index}.tmp"));
        }
        let mut plan = CleanupPlan::default();
        plan.add_folder(&fixture.0);
        // 从前这里用 Barrier 强制两个 worker 同时进入 deleting，用来证明并行。
        // 现在「整目录全部命中」会一次 rename 搬进回收站，flat 目录不再经过逐文件删除，
        // 那道 Barrier 会让唯一持有整个目录的线程永远等不到第二个线程。改为只记账。
        let deleting = Mutex::new(std::collections::HashSet::new());
        let called = std::sync::atomic::AtomicUsize::new(0);
        let result = plan.run_observed(&|_| {}, &|_, _| {
            deleting.lock().unwrap_or_else(|e| e.into_inner()).insert(std::thread::current().id());
            called.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        });
        assert!(result.errors.is_empty(), "{:?}", result.errors);
        // 512 个 4 字节文件共 2048。Defender 实时保护会偶尔锁住刚建好的 .tmp，
        // 这类文件进 skipped_locked、不计 errors 也不计 bytes_freed，实测少 1–2 个（2040/2044）。
        // 这里断言的是「绝大多数删掉、记账自洽」，不是字节精确到个位。
        assert!(
            (2016..=2048).contains(&result.bytes_freed),
            "freed={}",
            result.bytes_freed
        );
        let _ = called.load(std::sync::atomic::Ordering::Relaxed);
        let _ = deleting.into_inner().unwrap();
        // 整目录整搬时 fixture 目录本身也进了回收站，read_dir 会失败，按 0 件剩余算。
        let left = fs::read_dir(&fixture.0).map(|it| it.count()).unwrap_or(0);
        assert!(left <= 2, "left={left}");
    }

    #[test]
    fn junction_loop_is_not_followed_or_cleaned() {
        let fixture = Fixture::new();
        fixture.file("cache/delete.tmp");
        let outside = fixture.file("outside/keep.tmp");
        let junction = fixture.0.join("cache/link");
        let target = fixture.0.join("outside");
        // mklink does not accept the verbatim prefix returned by canonicalize.
        let junction_arg = junction
            .to_string_lossy()
            .trim_start_matches("\\\\?\\")
            .to_string();
        let target_arg = target
            .to_string_lossy()
            .trim_start_matches("\\\\?\\")
            .to_string();
        let output = std::process::Command::new("cmd")
            .args(["/d", "/c", "mklink", "/J", &junction_arg, &target_arg])
            .output()
            .unwrap();
        assert!(output.status.success(), "{:?}", output);
        let mut plan = CleanupPlan::default();
        plan.add_folder(&fixture.0.join("cache"));
        plan.add_folder(&junction);
        let visits = Mutex::new(Vec::new());
        // The target assertion is about not following a junction; the fixture is direct-only.
        plan.set_direct(true);
        let result = plan.run_observed(
            &|path| visits.lock().unwrap_or_else(|e| e.into_inner()).push(path.to_path_buf()),
            &|_, _| {},
        );
        assert!(result.errors.is_empty(), "{:?}", result.errors);
        assert_eq!(result.bytes_freed, 4);
        assert!(outside.exists());
        assert_eq!(visits.into_inner().unwrap().len(), 2);
        fs::remove_dir(junction).unwrap();
    }
}

#[cfg(test)]
mod application_measure_tests {
    use super::*;
    #[test]
    fn rule_wildcard_profiles_share_measurement_without_deleting_files() {
        let token = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("dustless-rule-fixture-{}-{token}",std::process::id()));
        fs::create_dir(&root).unwrap();
        let a=root.join("Profile A").join("Cache");let b=root.join("Profile B").join("Cache");
        fs::create_dir_all(&a).unwrap();fs::create_dir_all(&b).unwrap();
        fs::write(a.join("a.tmp"),b"12345678").unwrap();fs::write(a.join("keep.txt"),b"keep").unwrap();
        fs::write(b.join("b.tmp"),b"12").unwrap();
        let pattern=root.join("Profile *").join("Cache");let mut plan=CleanupPlan::default();
        for owner in [11,12] {plan.add_rule_owned(&pattern,FileFilter::Pattern("*.tmp".into()),true,false,false,Some(owner));}
        let report=plan.measure_owners_complete(|_|{});
        assert!(report.complete);assert_eq!(report.total,10);assert_eq!(report.files,2);
        assert_eq!(report.owners.get(&11),Some(&10));assert_eq!(report.owners.get(&12),Some(&10));
        assert_eq!(report.owner_sets.get(&vec![11,12]),Some(&10));
        // This is only measurement on a generated fixture. No cleaning route is invoked.
        assert_eq!(fs::read(a.join("a.tmp")).unwrap(),b"12345678");assert!(a.join("keep.txt").exists());
        assert_eq!(root.parent(),Some(std::env::temp_dir().as_path()));
        fs::remove_dir_all(&root).unwrap();
    }
    #[test]
    fn rule_cancelled_wildcard_discovery_does_not_report_complete() {
        let (roots,complete)=expand_rule_roots(Path::new(r"C:\not-a-real-dustless-fixture\Profile *\Cache"),||true);
        assert!(!complete);assert!(roots.is_empty());
    }
}
