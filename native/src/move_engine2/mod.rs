// 搬迁引擎 2 —— 事务化、不杀进程、目标可选、只搬一个。
//
// 上游骨架（software_move_engine.rs）是对的：候选三路来源、稳定 key、黑名单、
// staging → 校验 → rename → manifest → 源改名 backup → 建指针 → 删 backup。
// 这里保留顺序，改掉七处伤人的地方：
//   L785-802 taskkill /F 强杀       → busy.rs：只报不杀
//   L536     fs::copy 丢 ACL/ADS/时间 → copy.rs：GetNamedSecurityInfo + SetFileTime + 流复制
//   L971-978 两遍全量校验            → copy.rs：一遍，大小 + 首尾 4 KB 哈希 + 计数
//   L587-615 cmd /c mklink /J        → link.rs：DeviceIoControl 直接写重解析点
//   L985    manifest 复制完才写      → journal.rs：每步 fsync 的 jsonl，可 --resume
//   L733-783 占用只看 exe 路径       → busy.rs：主模块 + DLL + 服务 + 自启 + 计划任务 + RM
//   L14/L898 写死 {盘}:\MovedApps    → target.rs：用户自选 + 记忆 + 最近列表 + NTFS 校验
//
// 对外只暴露 move2_cli：返回 true 表示已处理完并应退出。

pub mod bench;
pub mod busy;
pub mod copy;
pub mod guard;
pub mod journal;
pub mod known;
mod known_txn;
pub mod link;
pub mod purge;
pub mod target;
pub mod txn;
pub mod ui;

// 索引层按约定单独放在 native/src/index/。主程序还没加 `mod index;`，
// 这里用 path 把它拉进来；等接线方在主程序写上一行 `mod index;`，删掉下面这行即可
// （两边同时存在会把同一份代码编两遍）。
#[path = "../index/mod.rs"]
pub mod index;

use std::path::{Path, PathBuf};

use crate::health::util;
use journal::{Journal, Snapshot};

#[link(name = "kernel32")]
extern "system" {
    fn CreateMutexW(attrs: *mut std::ffi::c_void, owner: i32, name: *const u16) -> *mut std::ffi::c_void;
    fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    fn GetLastError() -> u32;
}

const MOVEFILE_COPY_ALLOWED: u32 = 0x2;
const ERROR_ALREADY_EXISTS: u32 = 183;

// ── 保护名单：这些目录绝不允许搬 ────────────────────────────────────────────
// 上游只挡了少数安装路径；这里连系统根、用户根、盘根一起挡，避免「手滑搬 C:\」。
const PROTECTED: &[&str] = &[
    "windows",
    "system32",
    "syswow64",
    "winsxs",
    "program files",
    "program files (x86)",
    "programdata",
    "$recycle.bin",
    "system volume information",
    "recovery",
    "users",
    "appdata",
    "perflogs",
    "windows.old",
    "onedrive",
];

fn is_protected(path: &Path) -> Option<String> {
    let text = util::long_path(path).to_string_lossy().replace('/', "\\");
    let lower = text.to_lowercase();
    // 盘根
    let trimmed = lower.trim_end_matches('\\');
    if trimmed.len() == 2 && trimmed.ends_with(':') {
        return Some("盘根目录不能搬".into());
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if PROTECTED.iter().any(|p| name == *p) {
        return Some(format!("「{name}」是系统/用户目录，禁止搬"));
    }
    // 用户根 C:\Users\<name>
    if let Ok(profile) = std::env::var("USERPROFILE") {
        if util::long_path(path).to_string_lossy().to_lowercase() == profile.to_lowercase() {
            return Some("用户根目录不能搬".into());
        }
    }
    // Windows 目录之下也不许动
    if let Ok(windir) = std::env::var("WINDIR") {
        if lower.starts_with(&windir.to_lowercase()) {
            return Some("Windows 目录内的东西不能搬".into());
        }
    }
    None
}

// ── 互斥：同一个源目录同时只能有一个搬迁 ────────────────────────────────────
struct SourceLock(*mut std::ffi::c_void);

impl SourceLock {
    fn acquire(source: &Path) -> Result<SourceLock, String> {
        let name = format!(
            "Local\\Dustless.Move2.{}",
            util::fnv8(&util::long_path(source).to_string_lossy())
        );
        let handle = unsafe { CreateMutexW(std::ptr::null_mut(), 0, util::wide(&name).as_ptr()) };
        if handle.is_null() {
            return Err("创建互斥量失败".into());
        }
        let err = unsafe { GetLastError() };
        if err == ERROR_ALREADY_EXISTS {
            util::close_handle(handle);
            return Err(format!(
                "这个目录已经有一个搬迁在进行（互斥量 {}）。等它结束，或先 move2 rollback。",
                name
            ));
        }
        Ok(SourceLock(handle))
    }
}

impl Drop for SourceLock {
    fn drop(&mut self) {
        util::close_handle(self.0);
    }
}

// ── 进度：给界面读的几个数 ─────────────────────────────────────────────────
// 复制线程只往上写，界面每 300ms 读一次，不做回压；phase=0 表示没在搬。
//   1 复制中 / 2 校验中 / 3 收尾（改名、建指针、删旧）
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering as AtOrd};

pub static P_PHASE: AtomicU8 = AtomicU8::new(0);
pub static P_DONE: AtomicU64 = AtomicU64::new(0);
pub static P_TOTAL: AtomicU64 = AtomicU64::new(0);
pub static P_FILES: AtomicU64 = AtomicU64::new(0);
static P_LABEL: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

fn p_label(text: &str) {
    if let Ok(mut g) = P_LABEL.lock() {
        g.clear();
        g.push_str(text);
    }
}

pub fn progress_snapshot() -> (u8, u64, u64, u64, String) {
    let label = P_LABEL.lock().map(|g| g.clone()).unwrap_or_default();
    (
        P_PHASE.load(AtOrd::Relaxed),
        P_DONE.load(AtOrd::Relaxed),
        P_TOTAL.load(AtOrd::Relaxed),
        P_FILES.load(AtOrd::Relaxed),
        label,
    )
}

fn p_begin(total: u64) {
    P_TOTAL.store(total, AtOrd::Relaxed);
    P_DONE.store(0, AtOrd::Relaxed);
    P_FILES.store(0, AtOrd::Relaxed);
    P_PHASE.store(1, AtOrd::Relaxed);
    copy::set_progress_hook(Some(Box::new(move |st, path| {
        P_DONE.store(st.bytes, AtOrd::Relaxed);
        P_FILES.store(st.files, AtOrd::Relaxed);
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        p_label(&name);
        // 命令行自检：DUSTLESS_PROGRESS=1 时每 50 个文件打一行，用来核对进度是真在走
        if std::env::var_os("DUSTLESS_PROGRESS").is_some() && (st.files == 1 || st.files % 50 == 0) {
            eprintln!(
                "progress {}/{} files={} {}",
                util::human(st.bytes),
                util::human(total),
                st.files,
                path.display()
            );
        }
    })));
}

/// 不管是从哪条路退出（成功、失败、resume 跳过复制），都把进度清干净，
/// 否则界面会一直挂着一条走到一半的墨线。
struct ProgressGuard;

impl Drop for ProgressGuard {
    fn drop(&mut self) {
        copy::set_progress_hook(None);
        P_PHASE.store(0, AtOrd::Relaxed);
        P_DONE.store(0, AtOrd::Relaxed);
        P_TOTAL.store(0, AtOrd::Relaxed);
        P_FILES.store(0, AtOrd::Relaxed);
        p_label("");
    }
}

fn rename_long(from: &Path, to: &Path) -> Result<(), String> {
    let ok = unsafe {
        MoveFileExW(
            util::wide(&util::long_path(from).to_string_lossy()).as_ptr(),
            util::wide(&util::long_path(to).to_string_lossy()).as_ptr(),
            MOVEFILE_COPY_ALLOWED,
        )
    } != 0;
    if ok {
        Ok(())
    } else {
        Err(format!(
            "改名失败（Win32 {}）：{} → {}",
            unsafe { GetLastError() },
            from.display(),
            to.display()
        ))
    }
}

fn remove_tree(path: &Path) -> Result<(), String> {
    if !util::exists(path) {
        return Ok(());
    }
    if util::is_reparse(path) {
        return link::remove_junction(path);
    }
    std::fs::remove_dir_all(util::long_path(path))
        .map_err(|e| format!("删除失败（{}）：{e}", path.display()))?;
    // remove_dir_all 返回 Ok 不等于目录没了：有的卷把删除吞掉、照样回成功。
    // 这里必须再看一眼，否则搬迁会「复制成功、源还在」，用户以为数据搬走了。
    if util::exists(path) {
        return Err(format!(
            "删除旧副本无效（{}）：删除调用返回成功但目录仍在原地，多半是删除保护/过滤器拦下了这个盘",
            path.display()
        ));
    }
    Ok(())
}

// ── 取消 ────────────────────────────────────────────────────────────────────
// 界面按「停」、命令行 --cancel-after、Ctrl+C 都只做一件事：把这个位置起来。
// 复制（CopyFileExW 回调 / 大文件分块）、校验、删旧副本三个环节每步都查它。
// 位置是全局的：一个进程同时只搬一个目录（互斥量已经保证了这一点）。
static CANCEL: std::sync::OnceLock<std::sync::Arc<std::sync::atomic::AtomicBool>> = std::sync::OnceLock::new();

pub fn cancel_flag() -> std::sync::Arc<std::sync::atomic::AtomicBool> {
    CANCEL
        .get_or_init(|| std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)))
        .clone()
}

pub fn request_cancel() {
    cancel_flag().store(true, AtOrd::Relaxed);
}

pub fn clear_cancel() {
    cancel_flag().store(false, AtOrd::Relaxed);
}

fn copy_options(profile: copy::Profile) -> copy::CopyOptions {
    let mut opts = copy::CopyOptions::from_env();
    opts.profile = profile;
    opts.cancel = Some(cancel_flag());
    if let Ok(v) = std::env::var("DUSTLESS_VERIFY") {
        if let Some(mode) = copy::Verify::parse(&v) {
            opts.verify = mode;
        }
    }
    if let Ok(v) = std::env::var("DUSTLESS_WORKERS") {
        if let Ok(n) = v.parse::<usize>() {
            opts.workers = n.clamp(1, 32);
        }
    }
    opts
}

/// 复制阶段记下的「明确跳过」路径清单，校验阶段按同一份清单判定。
pub(crate) type SkipSink = std::sync::Arc<std::sync::Mutex<Vec<std::path::PathBuf>>>;

/// 搬迁流程专用的选项：复制与校验共用同一个跳过收集口。
///
/// 原来这里只调 `copy_options(profile)`，`skip_sink` 是 `None`，于是复制阶段
/// 「读不到 / 没权限 / 链接 / 认不出的类型」只计数不记路径；校验阶段拿不到清单，
/// 就把这些条目当成「真没搬到」，整次搬迁报校验不一致并回滚。
/// 表现是：宽容模式下明确跳过了 N 件，用户看到的却是「搬迁失败」。
fn copy_options_shared(profile: copy::Profile, skips: &SkipSink) -> copy::CopyOptions {
    let mut opts = copy_options(profile);
    opts.skip_sink = Some(std::sync::Arc::clone(skips));
    opts
}

/// 校验口径：环境变量 `DUSTLESS_VERIFY` 优先（size/sample/full），
/// 没设就按本次体量自动定（≤ 256 MB 全量哈希，更大退回首尾抽样）。
/// 复制阶段与校验阶段都走这一个函数——口径必须是一次定下来的，不能两边各算各的。
pub(crate) fn verify_mode_for(bytes: u64) -> copy::Verify {
    if let Ok(v) = std::env::var("DUSTLESS_VERIFY") {
        if let Some(mode) = copy::Verify::parse(&v) {
            return mode;
        }
    }
    copy::verify_for_bytes(bytes)
}

fn copy_options_shared_for(
    profile: copy::Profile,
    skips: &SkipSink,
    bytes: u64,
) -> copy::CopyOptions {
    let mut opts = copy_options_shared(profile, skips);
    opts.verify = verify_mode_for(bytes);
    opts
}

fn sanitized_name(source: &Path) -> String {
    let name = source
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "app".into());
    name.chars()
        .map(|c| if "<>:\"/\\|?*".contains(c) { '_' } else { c })
        .collect::<String>()
        .trim()
        .to_string()
}

fn app_key(source: &Path) -> String {
    util::fnv8(&util::long_path(source).to_string_lossy())
}

// ── 计划 ────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, serde::Serialize)]
pub struct MovePlan {
    pub id: String,
    pub source: String,
    pub staged: String,
    pub dest: String,
    pub dest_staging: String,
    pub target_root: String,
    pub bytes: u64,
    pub files: u64,
    pub footprint_truncated: bool,
    pub browser_guard: bool,
    pub note: String,
}

/// 只做检查、不动文件。所有拒绝理由都在这里一次性给全。
pub fn prepare(source: &Path, target_root: Option<&Path>) -> Result<MovePlan, String> {
    if !util::exists(source) {
        return Err(format!("源不存在：{}", source.display()));
    }
    if !util::is_dir(source) {
        return Err(format!("源不是目录：{}（一次只搬一个目录或一个应用）", source.display()));
    }
    if util::is_reparse(source) {
        return Err(format!("源本身已经是链接：{}。先把链接拆掉。", source.display()));
    }
    if let Some(reason) = is_protected(source) {
        return Err(reason);
    }
    // 源不能是目标根的子目录，也不能是目标根的父目录（会自己套自己）
    let guard = guard::inspect(source);
    if !guard.allow {
        return Err(guard.reason.clone());
    }

    let root = match target_root {
        Some(r) => r.to_path_buf(),
        None => target::preferred_for(&app_key(source))
            .ok_or_else(|| "没有目标根：先用 move2 target-set <目录> 选一个，或带 --to".to_string())?,
    };
    target::validate(&root)?;

    // 检查阶段就得拦下「读不动的目录」。
    // footprint() 遇到 read_dir 失败是安静地当 0 件，于是界面上显示「0 文件，可以搬」，
    // 一直拖到 apply 阶段改名失败才暴露（夜班观察项 O1：deny 目录 `ok=true`、0 文件）。
    // 这里直接读一次根目录：读不动就当场拒绝，别让用户以为检查过了。
    if let Err(e) = std::fs::read_dir(util::long_path(source)) {
        return Err(format!(
            "源目录读不动（{e}）：{}。检查阶段直接拒，不搬到一半才发现。",
            source.display()
        ));
    }

    let (bytes, files, truncated) = target::footprint(source, 20_000);
    target::has_room(&root, bytes)?;

    let hits = busy::detect(source);
    if !hits.is_empty() {
        let mut text = String::from("这些程序正在用这个目录，先自己关掉再来：\n");
        for hit in &hits {
            text.push_str(&format!("  [{}] {}：{}\n", hit.kind, hit.name, hit.detail));
        }
        text.push_str("（本工具不会替你杀进程：强杀会让浏览器的 WAL、Office 的未保存文档、数据库的半写页丢数据）");
        return Err(text);
    }

    let id = journal::make_id(source);
    let name = sanitized_name(source);
    let parent_name = source
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let staged = PathBuf::from(&parent_name).join(format!(".{name}.dustless-moving"));
    let dest = root.join(&name);
    let dest_staging = root.join(format!(".{name}.dustless-tmp"));
    if util::exists(&dest) {
        return Err(format!(
            "目标已存在同名目录：{}。绝不覆盖，请换名字或先处理它。",
            dest.display()
        ));
    }
    if util::exists(&staged) {
        return Err(format!(
            "源旁边已有残留的暂存目录：{}。可能是上次中断留下的，先确认再删。",
            staged.display()
        ));
    }
    if util::exists(&dest_staging) {
        return Err(format!(
            "目标里已有残留的临时目录：{}。先用 move2 rollback 清理。",
            dest_staging.display()
        ));
    }

    Ok(MovePlan {
        id,
        source: util::long_path(source).to_string_lossy().into_owned(),
        staged: util::long_path(&staged).to_string_lossy().into_owned(),
        dest: util::long_path(&dest).to_string_lossy().into_owned(),
        dest_staging: util::long_path(&dest_staging).to_string_lossy().into_owned(),
        target_root: util::long_path(&root).to_string_lossy().into_owned(),
        bytes,
        files,
        footprint_truncated: truncated,
        browser_guard: guard.in_browser_tree,
        note: if guard.in_browser_tree {
            "浏览器缓存目录：只搬缓存，不碰 Local State / Cookies / Login Data".to_string()
        } else {
            format!("目标根 {}（NTFS，已校验空间）", root.display())
        },
    })
}

// ── 事务执行 ────────────────────────────────────────────────────────────────

fn snapshot_of(plan: &MovePlan, kind: &str) -> Snapshot {
    Snapshot {
        id: plan.id.clone(),
        created_ts: journal::now_text(),
        kind: kind.to_string(),
        source: plan.source.clone(),
        staged: plan.staged.clone(),
        dest_staging: plan.dest_staging.clone(),
        dest: plan.dest.clone(),
        target_root: plan.target_root.clone(),
        files: plan.files,
        bytes: plan.bytes,
        needs_admin_dest: false,
        browser_guard: plan.browser_guard,
        note: plan.note.clone(),
    }
}

fn execute(plan: &MovePlan) -> Result<(), String> {
    let _lock = SourceLock::acquire(Path::new(&plan.source))?;
    let snap = snapshot_of(plan, "app");
    let journal = Journal::create(&plan.id, &snap)?;
    journal.append("reserved", serde_json::json!({"lock": "ok"}))?;
    run_steps(&journal, &snap, "reserved")
}

fn trace(at: &str, source: &Path, staged: &Path, dest: &Path) {
    if std::env::var("DUSTLESS_TRACE").is_err() {
        return;
    }
    eprintln!(
        "trace {at}: source_exists={} staged_exists={} dest_exists={}",
        util::exists(source),
        util::exists(staged),
        util::exists(dest)
    );
}

/// 从 after_stage 的下一步开始跑。resume 与首次执行共用。
fn run_steps(journal: &Journal, snap: &Snapshot, after_stage: &str) -> Result<(), String> {
    if snap.kind == "known_folder" {
        return Err("默认目录事务不能走联接目录恢复；请检查系统路径并执行回滚".into());
    }
    let _pg = ProgressGuard;
    let source = PathBuf::from(&snap.source);
    let staged = PathBuf::from(&snap.staged);
    let dest = PathBuf::from(&snap.dest);
    let dest_staging = PathBuf::from(&snap.dest_staging);
    trace("enter", &source, &staged, &dest);

    // 准备阶段（扫体积、校验空间）按下的取消也要算数：位在入口处已经清过一次，
    // 走到这里还是 true，说明是这一单开始之后按的。
    // 引擎入口不再清位——清了会把这次取消吃掉，界面表现为「点了没反应」。
    if cancel_flag().load(AtOrd::Relaxed) {
        return Err(cancel_cleanup(journal, snap, "prepare", "复制还没开始".into()));
    }

    // 1. 源 → 暂存名（同卷 rename，O(1)）
    if after_stage == "reserved" || after_stage == "plan" {
        if util::exists(&staged) {
            journal.append("renamed", serde_json::json!({"already": true}))?;
        } else {
            rename_long(&source, &staged).map_err(|e| {
                let _ = journal.append("failed", serde_json::json!({"stage": "renamed", "error": e}));
                e
            })?;
            journal.append("renamed", serde_json::json!({"staged": snap.staged}))?;
            trace("after-rename", &source, &staged, &dest);
        }
    }

    // 2. 复制（先清掉可能存在的半截暂存）
    // 分级只看一次：整棵树按 data 还是 install 处理，在复制前定下来，校验用同一个口径。
    let profile = copy::tree_profile(&staged);
    // 复制与校验共用一份跳过清单：复制时记路径，校验时据此放过「明确跳过」的条目。
    let skips: SkipSink = Default::default();
    if matches!(after_stage, "plan" | "reserved" | "renamed" | "copy_start") {
        if util::exists(&dest_staging) {
            remove_tree(&dest_staging)?;
        }
        journal.append("copy_start", serde_json::json!({"dest": snap.dest_staging, "files": snap.files, "bytes": snap.bytes}))?;
        let mut stats = copy::CopyStats::default();
        let started = std::time::Instant::now();
        let opts = copy_options_shared_for(profile, &skips, snap.bytes);
        p_begin(snap.bytes);
        match copy::copy_tree_opts(&staged, &dest_staging, &mut stats, &opts) {
            Ok(()) => {
                journal.append(
                    "copy_done",
                    serde_json::json!({
                        "files": stats.files, "bytes": stats.bytes, "dirs": stats.dirs,
                        "streams": stats.streams, "acl": stats.acl_copied, "acl_failed": stats.acl_failed,
                        "ms": started.elapsed().as_millis(),
                        "profile": profile.text(), "verify": opts.verify.text(), "workers": opts.workers,
                        "big_files": stats.big_files,
                        "skipped": stats.skipped,
                        "skip_sample": stats.skip_sample,
                    }),
                )?;
            }
            Err(e) if e.starts_with("已取消") => {
                return Err(cancel_cleanup(journal, snap, "copy", e));
            }
            Err(e) => {
                return Err(fail(journal, snap, "copy", e));
            }
        }
    }

    trace("after-copy", &source, &staged, &dest);
    // 3. 校验（一遍）
    if matches!(after_stage, "plan" | "reserved" | "renamed" | "copy_start" | "copy_done") {
        P_PHASE.store(2, AtOrd::Relaxed);
        let vmode = verify_mode_for(snap.bytes);
        p_label(&format!("校验：比大小 + {}", vmode.label()));
        let started = std::time::Instant::now();
        let opts2 = copy_options_shared_for(profile, &skips, snap.bytes);
        match copy::verify_tree_opts(&staged, &dest_staging, &opts2) {
            Ok(report) => {
                journal.append(
                    "verify_done",
                    serde_json::json!({
                        "files": report.files_src, "bytes": report.bytes_src,
                        "dirs": report.dirs, "streams": report.streams,
                        "checked_bytes": report.checked_bytes,
                        "mode": report.mode,
                        "ms": started.elapsed().as_millis(),
                        "skipped_ok": report.skipped_ok,
                    }),
                )?;
            }
            Err(e) if opts2.cancelled() => {
                return Err(cancel_cleanup(journal, snap, "verify", e));
            }
            Err(e) => {
                return Err(fail(journal, snap, "verify", e));
            }
        }
    }

    trace("after-verify", &source, &staged, &dest);
    // 4. 暂存名 → 正式名
    if matches!(after_stage, "plan" | "reserved" | "renamed" | "copy_start" | "copy_done" | "verify_done") {
        P_PHASE.store(3, AtOrd::Relaxed);
        p_label("改名、建指针、删旧副本");
        if util::exists(&dest) {
            let e = format!("目标已存在，拒绝覆盖：{}", dest.display());
            return Err(fail(journal, snap, "rename", e));
        }
        if let Err(e) = rename_long(&dest_staging, &dest) {
            return Err(fail(journal, snap, "rename", e));
        }
        journal.append("rename_done", serde_json::json!({"dest": snap.dest}))?;
    }

    // 5. 建指针：源位置变 junction → 目标
    trace("before-link", &source, &staged, &dest);
    if matches!(after_stage, "plan" | "reserved" | "renamed" | "copy_start" | "copy_done" | "verify_done" | "rename_done") {
        if util::is_reparse(&source) {
            // 已存在指针（可能是上次中断后建的），确认指向对不对
            if !link::is_junction_to(&source, &dest) {
                let e = format!("源位置已有指向别处的链接：{}", source.display());
                return Err(fail_only(journal, "link", e));
            }
        } else {
            if util::exists(&source) {
                let e = format!("源位置被占用了，建不了指针：{}", source.display());
                return Err(fail(journal, snap, "link", e));
            }
            if !util::exists(&source) {
                std::fs::create_dir_all(util::long_path(&source)).map_err(|e| format!("建空目录失败：{e}"))?;
            }
            if let Err(e) = link::create_junction(&source, &dest) {
                return Err(fail(journal, snap, "link", e));
            }
        }
        journal.append("link_created", serde_json::json!({"link": snap.source, "target": snap.dest}))?;
    }

    // 6. 删暂存（原目录的旧副本）
    if matches!(after_stage, "plan" | "reserved" | "renamed" | "copy_start" | "copy_done" | "verify_done" | "rename_done" | "link_created") {
        remove_tree(&staged).map_err(|e| {
            let _ = journal.append("failed", serde_json::json!({"stage": "backup_remove", "error": e}));
            e
        })?;
        journal.append("backup_removed", serde_json::json!({"removed": snap.staged}))?;
    }

    journal.append("done", serde_json::json!({"source": snap.source, "dest": snap.dest}))?;
    Ok(())
}

/// 失败收尾：先记账，再回滚。回滚也失败时把两段原因一起返回——
/// 只报「回滚没退干净」会把真正的起因（比如建指针失败）盖掉，用户没法排查。
fn fail(journal: &Journal, snap: &Snapshot, stage: &str, error: String) -> String {
    let _ = journal.append("failed", serde_json::json!({"stage": stage, "error": error}));
    match rollback(journal, snap) {
        Ok(()) => error,
        Err(rb) => format!("{error}；回滚未能退干净：{rb}"),
    }
}

fn fail_only(journal: &Journal, stage: &str, error: String) -> String {
    let _ = journal.append("failed", serde_json::json!({"stage": stage, "error": error}));
    error
}

/// 取消的收尾：半截暂存删掉、源目录改名复原、账上如实记一条 cancelled。
/// 取消不是失败：源一个字节都没少，所以不写 failed、不跑 rollback。
fn cancel_cleanup(journal: &Journal, snap: &Snapshot, stage: &str, why: String) -> String {
    let _ = journal.append("cancelled", serde_json::json!({"stage": stage, "why": why}));
    let source = PathBuf::from(&snap.source);
    let staged = PathBuf::from(&snap.staged);
    let dest_staging = PathBuf::from(&snap.dest_staging);
    let _ = remove_tree(&dest_staging);
    if util::exists(&staged) && !util::exists(&source) {
        if let Err(e) = rename_long(&staged, &source) {
            return format!("已取消，但源目录没改回来：{e}（东西在 {}）", staged.display());
        }
    }
    "已取消（cancel）：半截暂存已清，源目录复原".to_string()
}

fn is_empty_dir(path: &Path) -> bool {
    std::fs::read_dir(util::long_path(path))
        .map(|mut d| d.next().is_none())
        .unwrap_or(false)
}

/// 回滚：按逆序把东西放回去。原则是「宁可留着数据，也别留半截指针」。
pub fn rollback(journal: &Journal, snap: &Snapshot) -> Result<(), String> {
    if snap.kind == "known_folder" {
        return known_txn::rollback(journal, snap);
    }
    let source = PathBuf::from(&snap.source);
    let staged = PathBuf::from(&snap.staged);
    let dest = PathBuf::from(&snap.dest);
    let dest_staging = PathBuf::from(&snap.dest_staging);
    let mut problems = Vec::new();

    // 1. 指针（指向目标的那个空壳）
    if util::is_reparse(&source) {
        if let Err(e) = link::remove_junction(&source) {
            problems.push(format!("拆指针失败：{e}"));
        }
    }

    // 2. 目标副本（只删我们自己建的那一份；源副本还在暂存里）
    for path in [&dest_staging, &dest] {
        if util::exists(path) && !util::is_reparse(path) {
            // 只有暂存存在时才敢删目标：否则目标就是唯一的数据
            if util::exists(&staged) {
                if let Err(e) = remove_tree(path) {
                    problems.push(format!("删目标副本失败（{}）：{e}", path.display()));
                }
            }
        }
    }

    // 3. 源改回来。若源位置被我们建的空壳目录占着，先把它清掉再改回。
    if util::exists(&staged) {
        if util::exists(&source) && !util::is_reparse(&source) && is_empty_dir(&source) {
            let _ = std::fs::remove_dir(util::long_path(&source));
        }
    }
    if util::exists(&staged) && !util::exists(&source) {
        if let Err(e) = rename_long(&staged, &source) {
            problems.push(format!("源目录改回失败：{e}"));
        }
    } else if util::exists(&staged) {
        problems.push(format!("源位置仍被占用，暂存目录保留在 {}", staged.display()));
    }

    // 4. 已经搬完（暂存早被删掉）的情况：数据只在目标那一份，
    //    回退就是把它搬回源位置——不是把目标删掉了事。
    if !util::exists(&staged) && util::exists(&dest) && !util::exists(&source) && !util::is_reparse(&dest) {
        let mut stats = copy::CopyStats::default();
        let skips: SkipSink = Default::default();
        let opts = copy_options_shared(copy::tree_profile(&dest), &skips);
        match copy::copy_tree_opts(&dest, &source, &mut stats, &opts) {
            Ok(()) => {
                let vopts = copy::CopyOptions { legacy: false, verify: copy::Verify::Size, ..opts.clone() };
                match copy::verify_tree_opts(&dest, &source, &vopts) {
                    Ok(_) => {
                        if let Err(e) = remove_tree(&dest) {
                            problems.push(format!("搬回完成但目标没清掉（{}）：{e}", dest.display()));
                        }
                    }
                    Err(e) => problems.push(format!("搬回后校验不过（保留目标）：{e}")),
                }
            }
            Err(e) => problems.push(format!("从目标搬回源位置失败（目标保留）：{e}")),
        }
    }

    if problems.is_empty() {
        journal.append("rolled_back", serde_json::json!({"ok": true}))?;
        Ok(())
    } else {
        let text = problems.join("；");
        let _ = journal.append("rolled_back", serde_json::json!({"ok": false, "problems": text}));
        Err(text)
    }
}

/// 用户主动搬回：目标 → 源。
pub fn move_back(journal: &Journal, snap: &Snapshot) -> Result<(), String> {
    let source = PathBuf::from(&snap.source);
    let dest = PathBuf::from(&snap.dest);
    let staged = PathBuf::from(&snap.staged);
    if !util::exists(&dest) {
        return Err(format!("目标目录不在：{}（可能已经被手动删掉）", dest.display()));
    }
    // 1. 指针改名为 link-backup：先腾出源位置，指针还能当现场证据
    if util::is_reparse(&source) {
        rename_long(&source, &staged)?;
        journal.append("link_backup", serde_json::json!({"path": snap.staged}))?;
    }
    // 2. 目标 → 源
    rename_or_copy(&dest, &source)?;
    journal.append("moved_back", serde_json::json!({"source": snap.source}))?;
    // 3. 拆掉 link-backup
    if util::exists(&staged) {
        link::remove_junction(&staged)?;
    }
    journal.append("done", serde_json::json!({"direction": "back"}))?;
    Ok(())
}

/// 同卷 rename，跨卷才复制再删（跨卷复制同样保留 ACL/ADS/时间）。
///
/// 判卷之前必须先剥 `\\?\`。`util::volume_of` 只认 "X:" 开头，凡以 `\\` 开头的
/// 一律返回 None，而 `canonicalize` 出来的路径正是 `\\?\D:\…`——不剥就直接判成
/// 「认不出卷」，同卷搬迁也静默走成「复制 + 校验 + 删源」，慢几个数量级还看不出来。
pub(crate) fn rename_or_copy(from: &Path, to: &Path) -> Result<(), String> {
    let a = util::volume_of(&plain_path(from));
    let b = util::volume_of(&plain_path(to));
    let same = matches!((a, b), (Some(x), Some(y)) if x.eq_ignore_ascii_case(&y));
    if std::env::var_os("DUSTLESS_TRACE_MOVE").is_some() {
        eprintln!(
            "[move] from={} to={} 卷={:?}/{:?} 同卷={} 路径={}",
            from.display(),
            to.display(),
            a,
            b,
            same,
            if same { "rename" } else { "复制+校验+删源" }
        );
    }
    if same {
        return rename_long(from, to);
    }
    let mut stats = copy::CopyStats::default();
    copy::copy_tree(from, to, &mut stats)?;
    copy::verify_tree(from, to)?;
    remove_tree(from)
}

/// 判卷，只给调用方看「会走哪条路」用。与 `rename_or_copy` 用的是同一份逻辑。
pub(crate) fn same_volume(from: &Path, to: &Path) -> bool {
    matches!(
        (util::volume_of(&plain_path(from)), util::volume_of(&plain_path(to))),
        (Some(a), Some(b)) if a.eq_ignore_ascii_case(&b)
    )
}

/// 去掉 Windows 的 verbatim 前缀（`\\?\`），只为实现「按盘符判卷」这一步。
fn plain_path(path: &Path) -> PathBuf {
    match path.to_string_lossy().strip_prefix("\\\\?\\") {
        Some(text) => PathBuf::from(text),
        None => path.to_path_buf(),
    }
}

// ── CLI ─────────────────────────────────────────────────────────────────────

fn has(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a.eq_ignore_ascii_case(flag))
}

fn value_of(args: &[String], flag: &str) -> Option<String> {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg.eq_ignore_ascii_case(flag) {
            return iter.next().cloned();
        }
    }
    None
}

fn positional(args: &[String]) -> Vec<String> {
    // 只认 --move2 之后的东西，第一个非 flag 是子命令本身，后面的才算参数。
    // 早先把 exe 路径也算进去，导致 `--move2 target-set E:\x` 把 exe 当成了目标根。
    let mut out = Vec::new();
    let mut started = false;
    let mut first_consumed = false;
    let mut skip_next = false;
    for arg in args {
        if skip_next {
            skip_next = false;
            continue;
        }
        if !started {
            if arg.eq_ignore_ascii_case("--move2") {
                started = true;
            }
            continue;
        }
        if arg.starts_with("--") {
            if matches!(arg.as_str(), "--to" | "--id" | "--root") {
                skip_next = true;
            }
            continue;
        }
        if !first_consumed {
            first_consumed = true;
            continue;
        }
        out.push(arg.clone());
    }
    out
}

fn print_plan(plan: &MovePlan) {
    println!("plan id={}", plan.id);
    println!("  源      {}", plan.source);
    println!("  暂存    {}", plan.staged);
    println!("  目标    {}", plan.dest);
    println!("  目标根  {}", plan.target_root);
    println!(
        "  体积    {} / {} 个文件{}{}",
        util::human(plan.bytes),
        plan.files,
        if plan.footprint_truncated { "（体积统计被截断，是下限）" } else { "" },
        if plan.browser_guard { " · 浏览器缓存白名单" } else { "" }
    );
    println!("  说明    {}", plan.note);
}

fn cmd_move(source: &str, to: Option<&str>, dry_run: bool) {
    let source_path = PathBuf::from(source);
    let target_root = to.map(PathBuf::from);
    let plan = match prepare(&source_path, target_root.as_deref()) {
        Ok(p) => p,
        Err(e) => {
            println!("move2 拒绝：{e}");
            return;
        }
    };
    print_plan(&plan);
    if dry_run {
        println!("dry-run：没有动任何文件");
        return;
    }
    let started = std::time::Instant::now();
    match execute(&plan) {
        Ok(()) => {
            println!(
                "done {} ms={} 源已变成 junction，指向 {}",
                plan.id,
                started.elapsed().as_millis(),
                plan.dest
            );
            let _ = target::remember(&app_key(&source_path), Path::new(&plan.target_root));
        }
        Err(e) => println!("failed {}：{e}", plan.id),
    }
}

fn cmd_resume(id: &str) {
    let journal = Journal::for_id(id);
    let Some(snap) = journal.snapshot() else {
        println!("找不到快照：{id}");
        return;
    };
    let records = journal.records();
    let (last, failed) = journal::resume_point(&records);
    println!(
        "resume id={id} 最后阶段={} 上次失败={}",
        last.clone().unwrap_or_else(|| "无".into()),
        if failed { "是" } else { "否" }
    );
    if matches!(last.as_deref(), Some("done") | Some("rolled_back")) {
        println!("这个事务已经结束，不需要恢复");
        return;
    }
    let _lock = match SourceLock::acquire(Path::new(&snap.source)) {
        Ok(l) => l,
        Err(e) => {
            println!("resume 拒绝：{e}");
            return;
        }
    };
    // 从最后一个成功阶段继续。failed 之后的那一步要重做，所以传最后一个非 failed 阶段。
    let after = last.unwrap_or_else(|| "plan".into());
    match run_steps(&journal, &snap, &after) {
        Ok(()) => println!("resume 完成：{} → {}", snap.source, snap.dest),
        Err(e) => println!("resume 失败：{e}"),
    }
}

fn cmd_rollback(id: &str) {
    let journal = Journal::for_id(id);
    let Some(snap) = journal.snapshot() else {
        println!("找不到快照：{id}");
        return;
    };
    match rollback(&journal, &snap) {
        Ok(()) => println!("rolled_back 源目录已复原：{}", snap.source),
        Err(e) => println!("回滚没退干净：{e}"),
    }
}

/// 搬回：目标 → 源。可以给事务 id，也可以只给源目录（取该目录最近一条已完成事务）。
fn cmd_back(id: Option<&str>, source: Option<&str>) {
    let picked = match id {
        Some(id) => {
            let journal = Journal::for_id(id);
            journal.snapshot().map(|s| (journal, s))
        }
        None => {
            let Some(src) = source else {
                println!("用法：--move2 back <源目录> 或 --move2 back --id <事务id>");
                return;
            };
            let mut hits: Vec<(String, Snapshot)> = journal::list_ids()
                .into_iter()
                .filter_map(|id| {
                    let j = Journal::for_id(&id);
                    let s = j.snapshot()?;
                    if util::same_path(Path::new(&s.source), Path::new(src))
                        && j.last_stage().as_deref() == Some("done")
                    {
                        Some((id, s))
                    } else {
                        None
                    }
                })
                .collect();
            hits.sort_by(|a, b| a.0.cmp(&b.0));
            hits.pop().map(|(id, s)| (Journal::for_id(&id), s))
        }
    };
    let Some((journal, snap)) = picked else {
        println!("找不到这个目录的搬迁记录（是不是从没搬过？）");
        return;
    };
    match move_back(&journal, &snap) {
        Ok(()) => println!("搬回完成：{} ← {}，指针已拆", snap.source, snap.dest),
        Err(e) => println!("搬回失败：{e}"),
    }
}


fn cmd_journal(id: Option<&str>) {
    match id {
        Some(id) => {
            let journal = Journal::for_id(id);
            for rec in journal.records() {
                println!("{} {:<14} {}", rec.ts, rec.stage, rec.data);
            }
        }
        None => {
            for id in journal::list_ids() {
                let journal = Journal::for_id(&id);
                let (last, _) = journal::resume_point(&journal.records());
                println!("{id}  最后阶段={}", last.unwrap_or_else(|| "无".into()));
            }
        }
    }
}

fn cmd_check(path: &str) {
    let target = PathBuf::from(path);
    if !util::exists(&target) {
        println!("不存在：{path}");
        return;
    }
    let guard = guard::inspect(&target);
    println!("guard allow={} browser={:?}", guard.allow, guard.browser);
    println!("  {}", guard.reason);
    let hits = busy::detect(&target);
    if hits.is_empty() {
        println!("占用：没有程序在用这个目录");
    } else {
        println!("占用：{} 项", hits.len());
        for hit in hits {
            println!("  [{}] {} :: {}", hit.kind, hit.name, hit.detail);
        }
    }
    let (bytes, files, truncated) = target::footprint(&target, 30_000);
    println!(
        "体积 {} / {} 个文件{}",
        util::human(bytes),
        files,
        if truncated { "（截断，下限）" } else { "" }
    );
}

fn cmd_known(folder_id: &str, to: &str) {
    match known_move(folder_id, to) {
        Ok(msg) => println!("{msg}"),
        Err(e) => println!("{e}"),
    }
}

/// 默认目录搬运动作，界面和 CLI 共用：成功给一句话，失败给原因。
pub fn known_move(folder_id: &str, to: &str) -> Result<String, String> {
    let Some(folder) = known::find(folder_id) else {
        return Err(format!(
            "未知的默认目录：{folder_id}（可用：desktop/downloads/music/pictures/videos/documents）"
        ));
    };
    let root = PathBuf::from(to);
    target::validate(&root)?;
    let Some(current) = known::current_path(folder) else {
        return Err(format!("取不到 {} 的当前路径", folder.name));
    };
    let mut note = String::new();
    if folder.id == "desktop" {
        let verdict = known::desktop_onedrive();
        if verdict.redirected {
            return Err(format!(
                "拒绝：{}。这个目录正被 OneDrive 备份，先去 OneDrive 设置 → 备份 → 管理备份里关掉『桌面』",
                verdict.detail
            ));
        }
        let public = known::public_desktop_items();
        if public > 0 {
            note = format!("；公共桌面还有 {public} 项不会跟着搬（所有账户共享）");
        }
    }
    let dest = root.join(folder.name);
    if util::exists(&dest) {
        return Err(format!("目标已存在：{}，拒绝覆盖", dest.display()));
    }
    let (bytes, files, truncated) = target::footprint(&current, 20_000);
    target::has_room(&root, bytes)?;

    let id = journal::make_id(&current);
    let plan = MovePlan {
        id: id.clone(),
        source: util::long_path(&current).to_string_lossy().into_owned(),
        staged: util::long_path(&current.with_file_name(format!(".{}.dustless-moving", folder.id)))
            .to_string_lossy()
            .into_owned(),
        dest: util::long_path(&dest).to_string_lossy().into_owned(),
        dest_staging: util::long_path(&root.join(format!(".{}.dustless-tmp", folder.id)))
            .to_string_lossy()
            .into_owned(),
        target_root: util::long_path(&root).to_string_lossy().into_owned(),
        bytes,
        files,
        footprint_truncated: truncated,
        browser_guard: false,
        note: format!("SHSetKnownFolderPath：{}", folder.name),
    };
    let snap = snapshot_of(&plan, "known_folder");
    let journal = Journal::create(&id, &snap).map_err(|e| format!("建 journal 失败：{e}"))?;
    journal.append("reserved", serde_json::json!({"known_folder": folder.id}))?;

    // 复制 → 校验 → 指过去 → 通知 → 删旧
    let _pg = ProgressGuard;
    p_begin(plan.bytes);
    let mut stats = copy::CopyStats::default();
    let dest_staging = PathBuf::from(&plan.dest_staging);
    let skips: SkipSink = Default::default();
    let opts = copy_options_shared(copy::tree_profile(&current), &skips);
    if let Err(e) = copy::copy_tree_opts(&current, &dest_staging, &mut stats, &opts) {
        let _ = journal.append("failed", serde_json::json!({"stage": "copy", "error": e}));
        let _ = remove_tree(&dest_staging);
        return Err(format!("复制失败：{e}（原目录未动）"));
    }
    P_PHASE.store(2, AtOrd::Relaxed);
    p_label("校验：比大小 + 首尾 4 KB");
    let _ = journal.append(
        "copy_done",
        serde_json::json!({"files": stats.files, "bytes": stats.bytes, "aсl": 0, "acl": stats.acl_copied,
                           "skipped": stats.skipped, "skip_sample": stats.skip_sample}),
    );
    if let Err(e) = copy::verify_tree_opts(&current, &dest_staging, &opts) {
        let _ = journal.append("failed", serde_json::json!({"stage": "verify", "error": e}));
        let _ = remove_tree(&dest_staging);
        return Err(format!("校验失败：{e}（原目录未动）"));
    }
    let _ = journal.append("verify_done", serde_json::json!({"files": stats.files}));
    if util::exists(&dest) {
        return Err(format!("目标已存在，拒绝覆盖：{}", dest.display()));
    }
    if let Err(e) = rename_long(&dest_staging, &dest) {
        let _ = journal.append("failed", serde_json::json!({"stage": "rename", "error": e}));
        return Err(format!("改名失败：{e}"));
    }
    let _ = journal.append("rename_done", serde_json::json!({"dest": plan.dest}));
    known_txn::finish_move(
        &journal,
        &snap,
        folder.id,
        |path| known::point_to(folder, path),
        remove_tree,
    )?;
    Ok(format!(
                "完成：{} 已指到 {}（{} / {} 个文件{}），旧目录已删",
                folder.name,
                dest.display(),
                util::human(bytes),
                files,
                note
            ))
}

fn cmd_browser_cache(root: &str) {
    let path = PathBuf::from(root);
    let subs = guard::cache_subdirs(&path);
    println!("可搬缓存子目录 {} 个：", subs.len());
    for sub in subs {
        let (bytes, files, _) = target::footprint(&sub, 3_000);
        println!("  {} :: {} / {} 个文件", util::long_path(&sub).display(), util::human(bytes), files);
    }
}

/// 去掉 `\\?\` 前缀：journal 里存的是长路径，落到 Win32 之前要还原。
fn strip_long(text: &str) -> &str {
    for prefix in [r"\\?\", r"\??\"] {
        if let Some(rest) = text.strip_prefix(prefix) {
            return rest;
        }
    }
    text
}

fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        p.to_string_lossy()
            .trim_end_matches('\\')
            .replace('/', "\\")
            .to_lowercase()
    };
    norm(a) == norm(b)
}

/// 默认目录回迁：把副本复制回原位 → 校验 → 指回原位 → 通知系统 → 删副本。
///
/// 与目录联接的回迁不同，这里不能只拆指针：Known Folder 的原位目录在正向搬运时已经被删，
/// 所以必须先把文件复制回来、校验过，再改指向，最后才动副本。任何一步失败都保留现状，
/// 最坏结果也只是「还指向目标盘」，不会丢文件。
pub fn known_back(id: &str) -> Result<String, String> {
    let journal = Journal::for_id(id);
    let Some(snap) = journal.snapshot() else {
        return Err(format!("找不到这条事务的快照：{id}"));
    };
    if snap.kind != "known_folder" {
        return Err("这条不是默认目录事务，请用「搬回」的单项目录回迁".into());
    }
    if journal.last_stage().as_deref() != Some("done") {
        return Err("这条还没走到完成，先接着搬或退干净".into());
    }
    let records = journal.records();
    let moved_back = records
        .iter()
        .rev()
        .find(|r| r.stage == "done")
        .map(|r| r.data.get("direction").and_then(|v| v.as_str()) == Some("back"))
        .unwrap_or(false);
    if moved_back {
        return Err("这条已经搬回去了，不用再来一次".into());
    }
    let folder_id = records
        .iter()
        .find_map(|r| r.data.get("known_folder").and_then(|v| v.as_str()).map(String::from))
        .ok_or_else(|| "这条事务里没记默认目录名，不敢动".to_string())?;
    let Some(folder) = known::find(&folder_id) else {
        return Err(format!("不认识的默认目录：{folder_id}"));
    };
    let dest = PathBuf::from(strip_long(&snap.dest));
    let origin = PathBuf::from(strip_long(&snap.source));
    if !util::exists(&dest) {
        return Err(format!("副本不在了：{}，无从回迁", dest.display()));
    }
    let Some(cur) = known::current_path(folder) else {
        return Err(format!("取不到 {} 的当前路径", folder.name));
    };
    if !same_path(&cur, &dest) {
        return Err(format!(
            "{} 现在指向 {}，不是这次搬去的位置（可能被手动改过），先确认再动",
            folder.name,
            cur.display()
        ));
    }
    if util::exists(&origin) {
        return Err(format!("原位已经有目录：{}，不覆盖", origin.display()));
    }

    let _pg = ProgressGuard;
    p_begin(snap.bytes);
    let mut stats = copy::CopyStats::default();
    copy::copy_tree(&dest, &origin, &mut stats).map_err(|e| format!("复制回来失败：{e}（仍指向目标盘，未动）"))?;
    P_PHASE.store(2, AtOrd::Relaxed);
    p_label("校验：比大小 + 首尾 4 KB");
    let _ = journal.append(
        "back_copy_done",
        serde_json::json!({"files": stats.files, "bytes": stats.bytes, "acl": stats.acl_copied}),
    );
    copy::verify_tree(&dest, &origin).map_err(|e| {
        let _ = remove_tree(&origin);
        format!("校验不一致：{e}（副本删掉了，仍指向目标盘）")
    })?;
    let _ = journal.append("back_verify_done", serde_json::json!({"files": stats.files}));
    if let Err(e) = known::point_to(folder, &origin) {
        let _ = remove_tree(&origin);
        return Err(format!("指回原位失败：{e}（副本删掉了，仍指向目标盘）"));
    }
    let _ = journal.append("back_pointed", serde_json::json!({"known_folder": folder.id, "origin": origin.display().to_string()}));
    match remove_tree(&dest) {
        Ok(()) => {
            let _ = journal.append("back_removed", serde_json::json!({"removed": dest.display().to_string()}));
            let _ = journal.append("done", serde_json::json!({"direction": "back"}));
            Ok(format!(
                "搬回完成：{} 已回到 {}（{} / {} 个文件），目标副本已删",
                folder.name,
                origin.display(),
                util::human(stats.bytes),
                stats.files
            ))
        }
        Err(e) => {
            let _ = journal.append("done", serde_json::json!({"direction": "back"}));
            Ok(format!(
                "已指回 {}，但目标副本没删干净：{e}（手动删 {} 即可）",
                origin.display(),
                dest.display()
            ))
        }
    }
}

pub fn move2_cli(args: &[String]) -> bool {
    // 基准口子不要求带 --move2，主程序把参数原样递过来就行
    if has(args, "--bench-index") {
        crate::move_engine2::index::bench::run(args);
        return true;
    }
    if has(args, "--bench-copy") {
        bench::copy_cli(args);
        return true;
    }
    if has(args, "--bench-delete") {
        bench::delete_cli(args);
        return true;
    }
    if has(args, "--bench-move") {
        bench::move_cli(args);
        return true;
    }
    if has(args, "--bench-clean") {
        bench::clean_cli(args);
        return true;
    }
    if has(args, "--bench-empty") {
        bench::empty_cli(args);
        return true;
    }
    if has(args, "--bench-probe") {
        if let Some(dir) = bench::positional_after(args, "--bench-probe", 1).first() {
            crate::move_engine2::copy::probe_cli(std::path::Path::new(dir));
        } else {
            println!("用法：--bench-probe <目录>");
        }
        return true;
    }
    // 删除探针：不删任何用户文件，只建一个 16 字节小文件再删，
    // 用来回答「这个盘到底删不删得动」。打扫之前想知道值不值得等，就跑它。
    if has(args, "--probe-delete") {
        let dirs = bench::positional_after(args, "--probe-delete", 8);
        if dirs.is_empty() {
            println!("用法：--probe-delete <目录> [目录…]");
            return true;
        }
        for dir in dirs {
            let path = std::path::PathBuf::from(&dir);
            if !path.is_dir() {
                println!("{dir} 跳过：不是目录");
                continue;
            }
            match crate::file_cleanup::probe_volume_delete(&path) {
                Ok(()) => println!("{dir} 删除正常"),
                Err(why) => println!("{dir} 删除无效：{why}"),
            }
        }
        return true;
    }
    if has(args, "--txn-list") {
        for row in txn::txn_all() {
            println!(
                "{} [{}] {} | {} → {} | {} | {} | resume={} rollback={} back={} undo={}",
                row.id,
                row.kind.text(),
                row.name,
                row.from,
                row.to,
                row.stage,
                row.size,
                row.can_resume,
                row.can_rollback,
                row.can_back,
                row.can_undo
            );
        }
        return true;
    }
    if !has(args, "--move2") {
        return false;
    }
    let sub = args
        .iter()
        .skip_while(|a| !a.eq_ignore_ascii_case("--move2"))
        .nth(1)
        .map(|s| s.to_string());
    let rest = positional(args);
    match sub.as_deref().map(|s| s.to_lowercase()).as_deref() {
        Some("scan") => match crate::move_engine::scan_software() {
            Ok(list) => {
                println!("候选 {} 个（来源：卸载表 / App Paths / 常见安装根）", list.len());
                for app in list {
                    println!("  {} :: {}（{} / {} 个文件，已搬={}）", app.display_name, app.source_path, util::human(app.size_bytes), app.file_count, app.is_moved);
                }
            }
            Err(e) => println!("扫描失败：{e}"),
        },
        Some("check") => match rest.first() {
            Some(path) => cmd_check(path),
            None => println!("用法：--move2 check <路径>"),
        },
        Some("move") => match rest.first() {
            Some(path) => cmd_move(path, value_of(args, "--to").as_deref(), has(args, "--dry-run")),
            None => println!("用法：--move2 move <源目录> [--to <目标根>] [--dry-run]"),
        },
        Some("resume") => match value_of(args, "--id").or_else(|| rest.first().cloned()) {
            Some(id) => cmd_resume(&id),
            None => println!("用法：--move2 resume --id <事务id>"),
        },
        Some("rollback") => match value_of(args, "--id").or_else(|| rest.first().cloned()) {
            Some(id) => cmd_rollback(&id),
            None => println!("用法：--move2 rollback --id <事务id>"),
        },
        Some("journal") => cmd_journal(value_of(args, "--id").or_else(|| rest.first().cloned()).as_deref()),
        Some("back") => {
            let id = value_of(args, "--id")
                .or_else(|| rest.first().filter(|s| s.starts_with("2026") || s.contains("-Z-")).cloned());
            cmd_back(id.as_deref(), rest.first().map(|s| s.as_str()))
        }
        Some("target-set") => match rest.first() {
            Some(root) => match target::set_default(Path::new(root)) {
                Ok(()) => println!("默认目标根已设为 {root}"),
                Err(e) => println!("写配置失败：{e}"),
            },
            None => println!("用法：--move2 target-set <目录>"),
        },
        Some("targets") => {
            let cfg = target::load();
            println!("默认根：{}", if cfg.default_root.is_empty() { "（未设置）" } else { &cfg.default_root });
            println!("最近使用：");
            for r in cfg.recent {
                println!("  {r}");
            }
        },
        Some("known") => match (rest.first(), value_of(args, "--to").or_else(|| rest.get(1).cloned())) {
            (Some(id), Some(to)) => cmd_known(id, &to),
            _ => println!("用法：--move2 known <desktop|downloads|...> --to <目标根>"),
        },
        Some("known-back") => match value_of(args, "--id").or_else(|| rest.first().cloned()) {
            Some(id) => match known_back(&id) {
                Ok(msg) => println!("{msg}"),
                Err(e) => println!("{e}"),
            },
            None => println!("用法：--move2 known-back --id <事务id>"),
        },
        Some("browser-cache") => match rest.first() {
            Some(root) => cmd_browser_cache(root),
            None => println!("用法：--move2 browser-cache <浏览器数据目录>"),
        },
        Some("purge") => match (rest.first(), value_of(args, "--mode").and_then(|v| purge::Mode::parse(&v))) {
            (Some(path), Some(mode)) => {
                // posix 与 parallel 都是「真删、不可恢复」，同一道闸门都必须过。
                let permanent = matches!(mode, purge::Mode::Posix | purge::Mode::Parallel);
                if permanent && !has(args, "--i-know-it-is-permanent") {
                    println!("POSIX 删除不可恢复。要真删请再加 --i-know-it-is-permanent，或用 --mode recycle。");
                } else {
                    match purge::delete_tree(Path::new(path), mode, None) {
                        Ok(r) => println!(
                            "purge {}：{} 文件 / {}，{} ms，可恢复={}，去向 {}",
                            mode.text(),
                            r.files,
                            util::human(r.bytes),
                            r.elapsed_ms,
                            r.recoverable,
                            if r.where_to.is_empty() { "—" } else { &r.where_to }
                        ),
                        Err(e) => println!("purge 失败：{e}"),
                    }
                }
            }
            (Some(_), None) => println!("用法：--move2 purge <目录> --mode recycle|posix|parallel|legacy"),
            (None, _) => println!("用法：--move2 purge <目录> --mode recycle|posix|parallel|legacy"),
        },
        Some(other) => println!("未知子命令：{other}。可用：scan check move resume rollback journal target-set targets known known-back browser-cache purge"),
        None => println!("用法：--move2 <scan|check|move|resume|rollback|journal|target-set|targets|known|known-back|browser-cache>"),
    }
    true
}

// ── 回归测试：搬完之后 rollback 必须真的把数据搬回来 ──────────────────────
// 旧实现的 bug：rollback 只看暂存目录在不在。整单搬完之后暂存早被删掉，
// 于是它报「已复原」，实际什么都没动——目标那一份成了唯一数据。
// 这条测试就是钉住这个行为：搬完 → 回滚 → 源必须回来、目标副本必须清掉。
#[cfg(test)]
mod rollback_tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("dustless-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).expect("建临时目录");
        p
    }

    #[test]
    fn rollback_after_done_moves_data_back_from_dest() {
        let base = tmp("rb-done");
        let root = base.join("tgt");
        std::fs::create_dir_all(&root).expect("建目标根");
        let src = base.join("payload");
        std::fs::create_dir_all(src.join("sub")).expect("建源子目录");
        std::fs::write(src.join("a.txt"), b"hello").expect("写文件");
        std::fs::write(src.join("sub").join("b.bin"), vec![7u8; 4096]).expect("写大文件");

        let plan = prepare(&src, Some(&root)).expect("prepare");
        execute(&plan).expect("整单搬完");

        // 搬完之后：源位置是指针、目标在、暂存不在了。
        assert!(util::exists(&PathBuf::from(&plan.dest)), "目标副本应在");
        assert!(
            !util::exists(&PathBuf::from(&plan.staged)),
            "整单搬完后暂存应已删掉（这正是旧实现误判的前提）"
        );

        let snap = snapshot_of(&plan, "app");
        let journal = Journal::for_id(&plan.id);
        rollback(&journal, &snap).expect("rollback 不该报错");

        assert!(util::exists(&src), "回滚后源目录必须真的回来");
        assert!(
            !util::is_reparse(&src),
            "回滚后源必须是真目录，不能还是指向目标的指针"
        );
        assert_eq!(std::fs::read(src.join("a.txt")).unwrap(), b"hello");
        assert_eq!(
            std::fs::metadata(src.join("sub").join("b.bin")).unwrap().len(),
            4096
        );
        assert!(
            !util::exists(&PathBuf::from(&plan.dest)),
            "校验通过之后目标副本应删掉"
        );

        let _ = std::fs::remove_dir_all(&base);
        let _ = std::fs::remove_file(journal::journal_dir().join(format!("{}.jsonl", plan.id)));
        let _ = std::fs::remove_file(journal.snapshot_path());
    }
}
