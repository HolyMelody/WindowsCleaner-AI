use crate::file_cleanup::{CleanupPlan, FileFilter};
use serde::{Deserialize, Serialize};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

#[derive(Serialize, Clone)]
pub struct CleanResult {
    pub bytes_freed: u64,
    pub items_cleaned: u64,
    pub bytes_processed: u64,
    pub errors: Vec<String>,
    /// 被其他进程占用而跳过的条目数
    pub skipped_locked: u64,
    /// 权限不足而跳过的条目数
    pub skipped_denied: u64,
    /// 回收站配额装不下而跳过的条目数（跳过而不是永久删掉）
    pub skipped_full: u64,
    /// 这批里真正经由回收站搬走的条目数。用来判定 channel：配置写着「直接删」也可能
    /// 被外壳/过滤驱动改道进 $R，只有走没走回收站这件事本身是证据。
    #[serde(default)]
    pub recycled_items: u64,
}

#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CleanOption {
    Prefetch,
    UserTemp,
    WindowsTemp,
    SystemLogs,
    SoftwareDistribution,
    BrowserCache,
    TempFilesC,
    RestorePoints,
    Hibernation,
    DeliveryOptimization,
    Thumbnails,
    Defender,
    InetCache,
    WerReports,
    ShaderCache,
    NvidiaDebugLogs,
    WpsBackups,
    AiTools,
    TencentCache,
    Winapp2,
    // Winapp2 的五个大类：`Winapp2` 是「全部」，这五个各清一类。
    // 规则库那 1,130 条命中里，浏览器类占 2.1 GB、工具类只有几十 KB，
    // 全压在一个开关上时用户只能整块吞下。
    Winapp2Windows,
    Winapp2Browser,
    Winapp2Apps,
    Winapp2Tools,
    Winapp2Other,
    /// One detected Winapp2 entry, identified by its stable catalog hash.
    Winapp2Item(u64),
    MspFiles,
    RecycleBin,
    LogFilesC,
    DevCaches,
    SystemLeftovers,
    AiModels,
    AppsCache,
    StoreCache,
}

impl CleanOption {
    /// 目标目录在系统作用域（%SystemRoot% / ProgramData / 系统卷根）里、
    /// 普通权限连删都删不了的项。整批都是这类项、又没提权时，`--ai clean`
    /// 会以退出码 4 明说「需要提权」，而不是混在「部分失败 3」里。
    /// 只列能指到具体系统路径的项：用户级缓存（临时目录、浏览器缓存、缩略图）不算。
    pub(crate) fn needs_admin(self) -> bool {
        matches!(
            self,
            CleanOption::Prefetch
                | CleanOption::WindowsTemp
                | CleanOption::SystemLogs
                | CleanOption::SoftwareDistribution
                | CleanOption::RestorePoints
                | CleanOption::Hibernation
                | CleanOption::DeliveryOptimization
                | CleanOption::Defender
                | CleanOption::WerReports
                | CleanOption::LogFilesC
                | CleanOption::MspFiles
                | CleanOption::SystemLeftovers
        )
    }

    /// 不可自动执行、需要人当场确认的项：自动清理一律跳过。
    pub(crate) fn is_dangerous(self) -> bool {
        matches!(
            self,
            CleanOption::RestorePoints
                | CleanOption::Hibernation
                | CleanOption::RecycleBin
                | CleanOption::SystemLeftovers
        )
    }

    /// 按实际删除通道标注可还原性，系统目录名称本身不代表永久删除。
    pub(crate) fn is_permanent(self) -> bool {
        crate::config::fast_cache()
            || !crate::config::recycle_enabled()
            || matches!(
                self,
                CleanOption::RecycleBin | CleanOption::RestorePoints | CleanOption::Hibernation
            )
    }
}

#[derive(Deserialize)]
pub struct CleanRequest {
    pub options: Vec<CleanOption>,
    /// 危险项必须由用户当场确认后才为 true。缺省视为未确认，服务端会拒绝执行危险项。
    #[serde(default)]
    pub confirmed: bool,
}

impl CleanResult {
    pub(crate) fn new() -> Self {
        CleanResult {
            bytes_freed: 0,
            items_cleaned: 0,
            bytes_processed: 0,
            errors: Vec::new(),
            skipped_locked: 0,
            skipped_denied: 0,
            skipped_full: 0,
            recycled_items: 0,
        }
    }

    /// 记「这一批是经回收站搬走的」。channel 只认这个计数，不认配置。
    pub(crate) fn add_recycled(&mut self, count: u64) {
        self.recycled_items = self.recycled_items.saturating_add(count);
    }

    pub(crate) fn add_freed(&mut self, bytes: u64) {
        self.bytes_freed = self.bytes_freed.saturating_add(bytes);
        self.items_cleaned = self.items_cleaned.saturating_add(1);
        self.bytes_processed = self.bytes_processed.saturating_add(bytes);
    }

    pub(crate) fn add_locked(&mut self) {
        self.skipped_locked += 1;
    }

    pub(crate) fn add_denied(&mut self) {
        self.skipped_denied += 1;
    }

    pub(crate) fn add_full(&mut self) {
        self.skipped_full += 1;
    }

    pub(crate) fn add_error(&mut self, msg: String) {
        self.errors.push(msg);
    }

    pub(crate) fn merge(&mut self, other: CleanResult) {
        self.bytes_freed = self.bytes_freed.saturating_add(other.bytes_freed);
        self.items_cleaned = self.items_cleaned.saturating_add(other.items_cleaned);
        self.bytes_processed = self.bytes_processed.saturating_add(other.bytes_processed);
        self.errors.extend(other.errors);
        self.skipped_locked += other.skipped_locked;
        self.skipped_denied += other.skipped_denied;
        self.skipped_full += other.skipped_full;
        self.recycled_items = self.recycled_items.saturating_add(other.recycled_items);
    }
}

// ── 占用者可见：RestartManager ─────────────────────────────
// 被占用而跳过的文件只报「N 项被拦下」等于没告诉用户该关谁。这里把样本路径
// 交给 RestartManager，换回持有它们的进程，按 exe 名去重后报给界面。

#[repr(C)]
#[derive(Clone, Copy)]
struct RmUniqueProcess {
    process_id: u32,
    start_low: u32,
    start_high: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RmProcessInfo {
    process: RmUniqueProcess,
    app_name: [u16; 256],
    service_name: [u16; 64],
    app_type: i32,
    app_status: u32,
    ts_session_id: u32,
    restartable: i32,
}

#[link(name = "rstrtmgr")]
extern "system" {
    fn RmStartSession(session: *mut u32, flags: u32, key: *mut u16) -> u32;
    fn RmRegisterResources(
        session: u32,
        n_files: u32,
        files: *const *const u16,
        n_apps: u32,
        apps: *const *const u16,
        n_services: u32,
        services: *const *const u16,
    ) -> u32;
    fn RmGetList(
        session: u32,
        needed: *mut u32,
        count: *mut u32,
        info: *mut RmProcessInfo,
        reasons: *mut u32,
    ) -> u32;
    fn RmEndSession(session: u32) -> u32;
}

const ERROR_MORE_DATA: u32 = 234;

fn process_exe(pid: u32) -> Option<String> {
    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut std::ffi::c_void;
        fn QueryFullProcessImageNameW(
            handle: *mut std::ffi::c_void,
            flags: u32,
            buf: *mut u16,
            size: *mut u32,
        ) -> i32;
        fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
    }
    let handle = unsafe { OpenProcess(0x1000, 0, pid) };
    if handle.is_null() {
        return None;
    }
    let mut buf = [0u16; 260];
    let mut size = buf.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size) };
    unsafe { CloseHandle(handle) };
    if ok == 0 {
        return None;
    }
    let path = String::from_utf16_lossy(&buf[..size as usize]);
    path.rsplit('\\').next().map(|name| name.to_string())
}

fn wide_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

fn owners_of(files: &[String]) -> Vec<String> {
    let mut wide: Vec<Vec<u16>> = files
        .iter()
        .map(|f| f.encode_utf16().chain(std::iter::once(0)).collect())
        .collect();
    let pointers: Vec<*const u16> = wide.iter_mut().map(|f| f.as_ptr()).collect();

    let mut session = 0u32;
    let mut key = [0u16; 33];
    if unsafe { RmStartSession(&mut session, 0, key.as_mut_ptr()) } != 0 {
        return Vec::new();
    }
    let registered = unsafe {
        RmRegisterResources(
            session,
            pointers.len() as u32,
            pointers.as_ptr(),
            0,
            std::ptr::null(),
            0,
            std::ptr::null(),
        )
    };
    if registered != 0 {
        unsafe { RmEndSession(session) };
        return Vec::new();
    }

    let mut needed = 0u32;
    let mut count = 0u32;
    let mut reasons = 0u32;
    let code = unsafe {
        RmGetList(
            session,
            &mut needed,
            &mut count,
            std::ptr::null_mut(),
            &mut reasons,
        )
    };
    if code != 0 && code != ERROR_MORE_DATA {
        unsafe { RmEndSession(session) };
        return Vec::new();
    }
    if needed == 0 {
        unsafe { RmEndSession(session) };
        return Vec::new();
    }

    let empty = RmProcessInfo {
        process: RmUniqueProcess {
            process_id: 0,
            start_low: 0,
            start_high: 0,
        },
        app_name: [0; 256],
        service_name: [0; 64],
        app_type: 0,
        app_status: 0,
        ts_session_id: 0,
        restartable: 0,
    };
    let mut infos = vec![empty; needed as usize];
    let mut count = needed;
    let code = unsafe {
        RmGetList(
            session,
            &mut needed,
            &mut count,
            infos.as_mut_ptr(),
            &mut reasons,
        )
    };
    unsafe { RmEndSession(session) };
    if code != 0 {
        return Vec::new();
    }

    let mut names: Vec<String> = Vec::new();
    for info in infos.iter().take(count as usize) {
        let pid = info.process.process_id;
        let name = process_exe(pid)
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| {
                let app = wide_string(&info.app_name);
                if app.is_empty() {
                    format!("PID {pid}")
                } else {
                    app
                }
            });
        if !names.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
            names.push(name);
        }
    }
    names.truncate(3);
    names
}

/// 上一轮清理里被占用的条目现在被哪些进程持有。查不到就返回空，界面不编进程名。
pub(crate) fn locked_owners() -> Vec<String> {
    let files = crate::file_cleanup::locked_sample();
    if files.is_empty() {
        return Vec::new();
    }
    owners_of(&files)
}

fn is_windows_update_active() -> bool {
    std::process::Command::new("sc")
        .args(["query", "wuauserv"])
        .output()
        .map(|out| {
            let text = String::from_utf8_lossy(&out.stdout);
            text.contains("RUNNING")
        })
        .unwrap_or(false)
}

fn clean_restore_points() -> CleanResult {
    let mut result = CleanResult::new();

    let out = std::process::Command::new("vssadmin")
        .args(["delete", "shadows", "/for=C:", "/all", "/quiet"])
        .output();

    match out {
        Ok(o) if !o.status.success() => {
            let stderr = String::from_utf8_lossy(&o.stderr);
            result.add_error(format!("vssadmin: {}", stderr.trim()));
        }
        Err(e) => {
            result.add_error(format!("Cannot run vssadmin: {}", e));
        }
        _ => {}
    }

    result
}

fn disable_hibernation() -> CleanResult {
    let mut result = CleanResult::new();

    match std::process::Command::new("powercfg")
        .args(["/h", "off"])
        .output()
    {
        Ok(out) => {
            if out.status.success() {
                // This changes a system setting; it is not a cleaned file.
            } else {
                let stderr = String::from_utf8_lossy(&out.stderr);
                let msg = stderr.trim();
                if !msg.is_empty() {
                    result.add_error(format!("powercfg: {}", msg));
                }
            }
        }
        Err(e) => {
            result.add_error(format!("Cannot run powercfg: {}", e));
        }
    }

    result
}

const QUICK_CLEAN_OPTIONS: &[CleanOption] = &[
    CleanOption::Prefetch,
    CleanOption::UserTemp,
    CleanOption::WindowsTemp,
    CleanOption::SystemLogs,
    CleanOption::SoftwareDistribution,
    CleanOption::BrowserCache,
    CleanOption::TempFilesC,
    CleanOption::DeliveryOptimization,
    CleanOption::Thumbnails,
    CleanOption::Defender,
    CleanOption::InetCache,
    CleanOption::WerReports,
    CleanOption::ShaderCache,
    CleanOption::NvidiaDebugLogs,
    CleanOption::WpsBackups,
    CleanOption::AiTools,
    CleanOption::TencentCache,
    CleanOption::DevCaches,
    CleanOption::Winapp2,
    CleanOption::AppsCache,
];

// Serialize separate manual/automatic requests; each request uses the shared worker pool.
static CLEAN_RUN: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn windows_dir() -> PathBuf {
    PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into()))
}

fn add_env_folder(plan: &mut CleanupPlan, variable: &str, suffix: &str) {
    if let Some(root) = std::env::var_os(variable).filter(|value| !value.is_empty()) {
        plan.add_folder(&PathBuf::from(root).join(suffix));
    }
}

fn add_option_rules(plan: &mut CleanupPlan, option: CleanOption, result: &mut CleanResult) {
    match option {
        CleanOption::Prefetch => plan.add_rule(
            &windows_dir().join("Prefetch"),
            FileFilter::Extensions(vec!["pf".into()]),
            false,
            false,
            false,
        ),
        CleanOption::UserTemp => add_env_folder(plan, "TEMP", ""),
        CleanOption::WindowsTemp => plan.add_folder(&windows_dir().join("Temp")),
        CleanOption::SystemLogs => plan.add_folder(&windows_dir().join("Logs")),
        CleanOption::SoftwareDistribution => {
            if is_windows_update_active() {
                result.add_error(
                    "Windows Update is active, skipping SoftwareDistribution cleanup".into(),
                );
            } else {
                plan.add_folder(&windows_dir().join("SoftwareDistribution").join("Download"));
            }
        }
        CleanOption::BrowserCache => crate::apps::append_browser_rules(plan),
        CleanOption::TempFilesC | CleanOption::LogFilesC | CleanOption::MspFiles => {
            let extensions = match option {
                CleanOption::TempFilesC => vec!["tmp".into(), "cache".into()],
                CleanOption::LogFilesC => vec!["log".into()],
                _ => vec!["msp".into()],
            };
            plan.add_rule(
                Path::new("C:\\"),
                FileFilter::Extensions(extensions),
                true,
                false,
                false,
            );
        }
        CleanOption::DeliveryOptimization => plan.add_folder(
            &windows_dir()
                .join("SoftwareDistribution")
                .join("DeliveryOptimization"),
        ),
        CleanOption::Thumbnails => {
            if let Some(root) = std::env::var_os("LOCALAPPDATA").filter(|value| !value.is_empty()) {
                plan.add_rule(
                    &PathBuf::from(root).join("Microsoft\\Windows\\Explorer"),
                    FileFilter::Pattern("thumbcache_*.db".into()),
                    false,
                    false,
                    false,
                );
            }
        }
        CleanOption::Defender => plan.add_folder(Path::new(
            "C:\\ProgramData\\Microsoft\\Windows Defender\\Scans\\History",
        )),
        CleanOption::InetCache => {
            add_env_folder(plan, "LOCALAPPDATA", "Microsoft\\Windows\\INetCache")
        }
        CleanOption::WerReports => {
            plan.add_folder(Path::new("C:\\ProgramData\\Microsoft\\Windows\\WER"));
            add_env_folder(plan, "LOCALAPPDATA", "Microsoft\\Windows\\WER");
        }
        CleanOption::ShaderCache => {
            for suffix in [
                "Microsoft\\DirectX Shader Cache",
                "NVIDIA\\DXCache",
                "AMD\\DxCache",
                "Intel\\ShaderCache",
            ] {
                add_env_folder(plan, "LOCALAPPDATA", suffix);
            }
        }
        CleanOption::NvidiaDebugLogs => {
            let mut roots = vec![
                PathBuf::from("C:\\ProgramData\\NVIDIA Corporation"),
                PathBuf::from(
                    std::env::var_os("ProgramFiles").unwrap_or_else(|| "C:\\Program Files".into()),
                )
                .join("NVIDIA Corporation"),
            ];
            if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|value| !value.is_empty())
            {
                roots.push(PathBuf::from(local).join("NVIDIA Corporation"));
            }
            for root in roots {
                plan.add_rule(
                    &root,
                    FileFilter::Pattern("debug.log".into()),
                    true,
                    false,
                    false,
                );
            }
        }
        CleanOption::WpsBackups => {
            for variable in ["LOCALAPPDATA", "APPDATA"] {
                if let Some(root) = std::env::var_os(variable).filter(|value| !value.is_empty()) {
                    plan.add_rule(
                        &PathBuf::from(root).join("Kingsoft"),
                        FileFilter::WpsBackups,
                        true,
                        false,
                        false,
                    );
                }
            }
        }
        CleanOption::AiTools => crate::ai_tools::append_rules(plan),
        CleanOption::DevCaches => crate::dev::append_rules(plan),
        CleanOption::AppsCache => crate::apps::append_app_rules(plan),
        CleanOption::StoreCache => crate::apps::append_store_rules(plan),
        CleanOption::AiModels => crate::ai_models::append_rules(plan),
        CleanOption::SystemLeftovers => crate::system_leftover::append_rules(plan),
        CleanOption::TencentCache => crate::tencent::append_rules(plan),
        // 回收站不挂文件夹规则：它不是普通目录，见 clean_recycle_bins 的说明。
        CleanOption::RecycleBin => {}
        CleanOption::RestorePoints
        | CleanOption::Hibernation
        | CleanOption::Winapp2
        | CleanOption::Winapp2Windows
        | CleanOption::Winapp2Browser
        | CleanOption::Winapp2Apps
        | CleanOption::Winapp2Tools
        | CleanOption::Winapp2Other
        | CleanOption::Winapp2Item(_) => {}
    }
}

/// 只把某一项的规则挂到计划上，不执行。供"导出诊断包"统计体积用。
///
/// Winapp2 系必须在这里单独接一手：它们的规则不经过 `add_option_rules`，
/// 而是由 `winapp2` 模块按类挂载。早前漏了这一手，导致界面量「Winapp2 规则」
/// 永远是 0——体积不可见，等于用户没法判断该不该勾。
pub(crate) fn append_rules_for(plan: &mut CleanupPlan, option: CleanOption) {
    let mut sink = CleanResult::new();
    match winapp2_group(option) {
        Some(group) => {
            let _ = crate::winapp2::append_file_rules_group(plan, group);
        }
        None => match option {
            CleanOption::Winapp2Item(id) => {
                crate::winapp2::append_file_rules_item(plan, id);
            }
            _ => add_option_rules(plan, option, &mut sink),
        },
    }
}

/// `None` = 不是 Winapp2 系；`Some(None)` = 全类；`Some(Some(i))` = 五大类里的第 i 类。
fn winapp2_group(option: CleanOption) -> Option<Option<usize>> {
    match option {
        CleanOption::Winapp2 => Some(None),
        CleanOption::Winapp2Windows => Some(Some(0)),
        CleanOption::Winapp2Browser => Some(Some(1)),
        CleanOption::Winapp2Apps => Some(Some(2)),
        CleanOption::Winapp2Tools => Some(Some(3)),
        CleanOption::Winapp2Other => Some(Some(4)),
        CleanOption::Winapp2Item(_) => None,
        _ => None,
    }
}

pub(crate) fn run_clean_options(options: &[CleanOption]) -> CleanResult {
    run_clean_options_with(options, None, None)
}

/// 同上，但把「删到哪一件了」写进进度总线。worker 线程只动原子量，
/// 不回主线程——几万个文件逐条刷界面会把窗口刷成「未响应」。
/// `cancel` 由界面上的「停止」按钮置位：置位后 worker 不再下探、不再删，
/// 队列自然消费完，已删的部分照常记进清单。
pub(crate) fn run_clean_options_with(
    options: &[CleanOption],
    progress: Option<std::sync::Arc<crate::progress::Progress>>,
    cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
) -> CleanResult {
    let _run = CLEAN_RUN.lock().unwrap_or_else(|error| error.into_inner());
    crate::file_cleanup::clear_locked_sample();
    let started = crate::cleanlog::epoch_secs();
    let before = measure_c_free().ok();
    let mut result = CleanResult::new();
    let mut plan = CleanupPlan::default();
    // 默认走回收站，缓存直接删除需要用户显式启用。
    plan.set_direct(crate::config::fast_cache());
    if let Some(flag) = &cancel {
        plan.set_cancel(flag.clone());
    }
    let is_cancelled = || {
        cancel
            .as_ref()
            .is_some_and(|flag| flag.load(std::sync::atomic::Ordering::SeqCst))
    };
    let mut seen: Vec<CleanOption> = Vec::new();
    let mut registry_keys = Vec::new();
    // Collect all rules before changing files, including Winapp2 detection.
    for option in options {
        if is_cancelled() {
            break;
        }
        if seen.contains(option) {
            continue;
        }
        seen.push(*option);
        match winapp2_group(*option) {
            // 命中多类时累加：勾「全部」又勾「浏览器」不应该把前一批注册表项冲掉。
            Some(group) => {
                registry_keys.extend(crate::winapp2::append_file_rules_group(&mut plan, group))
            }
            None => match option {
                CleanOption::Winapp2Item(id) => {
                    match crate::winapp2::rule_info(*id) {
                        Some(info) if info.enabled => crate::winapp2::append_file_rules_item(&mut plan, *id),
                        Some(info) => result.add_error(format!("规则已停用，未执行：{}；请查看范围中的原因", info.name)),
                        None => result.add_error(format!("未知规则 ID，未执行：winapp2:{id:016x}")),
                    }
                }
                _ => add_option_rules(&mut plan, *option, &mut result),
            },
        }
    }
    result.merge(match &progress {
        Some(p) => {
            let p = p.clone();
            // 大小由删除队列直接带过来（枚举时就已知），不再对每个文件 stat 一次。
            // 两万个小文件上这一步能省掉两万次系统调用。
            plan.run_observed(&|_| {}, &move |path, size| {
                p.tick(path, size);
            })
        }
        None => plan.run(),
    });
    for key in &registry_keys {
        if is_cancelled() {
            break;
        }
        crate::winapp2::clean_registry_keys(std::slice::from_ref(key));
    }
    // 清单是带缓冲写的，跑完必须落一次盘，撤销才读得到
    crate::manifest::flush();
    // 这几项释放的不一定是 C 盘：回收站在各盘各有一份，休眠文件/还原点也不一定在 C 盘。
    // 所以先单独记，最后加回 C 盘差值的口径上，否则清 D 盘回收站会显示 0。
    let mut off_c_freed = 0u64;
    for option in seen {
        if is_cancelled() {
            break;
        }
        match option {
            CleanOption::RestorePoints => result.merge(clean_restore_points()),
            CleanOption::Hibernation => result.merge(disable_hibernation()),
            CleanOption::RecycleBin => {
                let r = clean_recycle_bins(progress.as_ref());
                off_c_freed = off_c_freed.saturating_add(r.bytes_freed);
                result.merge(r);
            }
            _ => {}
        }
    }
    if let (Some(before), Ok(after)) = (before, measure_c_free()) {
        result.bytes_freed = after
            .saturating_sub(before)
            .saturating_add(off_c_freed);
    } else {
        result.bytes_freed = result.bytes_freed.saturating_add(off_c_freed);
    }
    // 日志是证据链，不是可选项：落了盘才算这次清理有据可查。
    // 失败也不能影响清理结果——flush 内部吞掉所有错误，只返回 None。
    let failed = result.skipped_locked
        + result.skipped_denied
        + result.skipped_full
        + result.errors.len() as u64;
    crate::cleanlog::flush(started, result.bytes_freed, failed);
    result
}

fn measure_c_free() -> Result<u64, String> {
    let disks = sysinfo::Disks::new_with_refreshed_list();
    for disk in disks.list() {
        let mount = disk.mount_point().to_string_lossy();
        if mount.starts_with("C:") || mount.starts_with("c:") {
            return Ok(disk.available_space());
        }
    }
    Err("C: drive not found".into())
}


// ── 原生界面入口：同步、无线程库依赖 ───────────────────────
impl CleanOption {
    pub fn danger(self) -> bool {
        self.is_dangerous()
    }
    pub fn permanent(self) -> bool {
        self.is_permanent()
    }
    pub fn label(self) -> &'static str {
        match self {
            CleanOption::Prefetch => "预读取缓存",
            CleanOption::UserTemp => "用户临时文件",
            CleanOption::WindowsTemp => "Windows 临时文件",
            CleanOption::SystemLogs => "系统日志",
            CleanOption::SoftwareDistribution => "更新下载缓存",
            CleanOption::BrowserCache => "浏览器缓存",
            CleanOption::TempFilesC => "C 盘 *.tmp / *.cache",
            CleanOption::LogFilesC => "C 盘 *.log",
            CleanOption::MspFiles => "安装补丁残留 *.msp",
            CleanOption::DeliveryOptimization => "传递优化缓存",
            CleanOption::Thumbnails => "缩略图缓存",
            CleanOption::Defender => "Defender 扫描历史",
            CleanOption::InetCache => "IE / 系统网络缓存",
            CleanOption::WerReports => "错误报告",
            CleanOption::ShaderCache => "着色器缓存",
            CleanOption::NvidiaDebugLogs => "NVIDIA 调试日志",
            CleanOption::WpsBackups => "WPS 备份",
            CleanOption::AiTools => "AI 客户端缓存",
            CleanOption::DevCaches => "开发工具缓存",
            CleanOption::Winapp2 => "Winapp2 规则",
            CleanOption::Winapp2Windows => "规则 · Windows",
            CleanOption::Winapp2Browser => "规则 · 浏览器",
            CleanOption::Winapp2Apps => "规则 · 应用",
            CleanOption::Winapp2Tools => "规则 · 工具",
            CleanOption::Winapp2Other => "规则 · 其他",
            CleanOption::Winapp2Item(_) => "Winapp2 规则",
            CleanOption::AppsCache => "应用缓存",
            CleanOption::StoreCache => "商店缓存",
            CleanOption::AiModels => "本地模型",
            CleanOption::SystemLeftovers => "系统残留",
            CleanOption::TencentCache => "微信 / QQ 缓存",
            CleanOption::RecycleBin => "回收站",
            CleanOption::RestorePoints => "还原点",
            CleanOption::Hibernation => "休眠文件",
        }
    }
}

/// 只量体积，不删。
pub fn measure(option: CleanOption) -> u64 {
    measure_within(option, std::time::Duration::from_secs(6))
}

/// 带时间预算的量体积：界面逐项填行，一项最多占这么久。
pub fn measure_within(option: CleanOption, budget: std::time::Duration) -> u64 {
    measure_within_report(option, budget).0
}

/// 带截止时刻的量体积，并如实报告数字是不是下界：返回 (bytes, complete)。
/// complete=false 的三种来源都算：规则没挂全（Winapp2 规则库挂到一半预算到点）、
/// 目录没走完（预算到点）、或规则本身结构上量不全（整盘规则、受保护目录）。
/// `--ai scan` 用它给每一项标 `truncated`，不再把截断值当完整值静默报出去。
pub fn measure_within_report(option: CleanOption, budget: std::time::Duration) -> (u64, bool) {
    if option == CleanOption::RecycleBin {
        return (recycle_bin_size(), true);
    }
    let deadline = std::time::Instant::now() + budget;
    let mut plan = CleanupPlan::default();
    let built_complete = match winapp2_group(option) {
        Some(group) => crate::winapp2::append_file_rules_group_within(&mut plan, group, deadline).1,
        None => {
            append_rules_for(&mut plan, option);
            true
        }
    };
    let remaining = deadline.saturating_duration_since(std::time::Instant::now());
    let (bytes, walked_complete) = plan.measure_within_report(remaining);
    (bytes, built_complete && walked_complete)
}

pub fn quick_options() -> &'static [CleanOption] {
    QUICK_CLEAN_OPTIONS
}

/// 执行清理。危险项必须由调用方确认，否则在界面层就该被拦住。
pub fn run(options: &[CleanOption]) -> CleanResult {
    run_clean_options(options)
}

/// 带进度总线的清理：界面每 100 ms 读一次快照，不逐件回主线程。
pub fn run_with(
    options: &[CleanOption],
    progress: std::sync::Arc<crate::progress::Progress>,
) -> CleanResult {
    run_clean_options_with(options, Some(progress), None)
}

/// 同上，但允许中途停：返回时已删的部分已入清单，未删的原样留下。
pub fn run_with_cancel(
    options: &[CleanOption],
    progress: std::sync::Arc<crate::progress::Progress>,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> CleanResult {
    run_clean_options_with(options, Some(progress), Some(cancel))
}

/// 这一组选项大概能清多少：给首页那行「可清」小字用，带预算，量不完就少报。
pub fn measure_options(options: &[CleanOption], budget: std::time::Duration) -> u64 {
    let mut plan = CleanupPlan::default();
    let mut sink = CleanResult::new();
    let mut recycle = false;
    for option in options {
        if *option == CleanOption::RecycleBin {
            recycle = true;
            continue;
        }
        add_option_rules(&mut plan, *option, &mut sink);
    }
    let total = plan.measure_within(budget);
    if recycle {
        total.saturating_add(recycle_bin_size())
    } else {
        total
    }
}

// ── 回收站 ─────────────────────────────────────────────
// 回收站不是文件夹。每个条目是 `$I`（索引，记原始路径与删除时间）与 `$R`（数据本体）
// 成对存在，中间还隔着 ACL：`$R` 继承的是原文件的权限，`C:\Windows` 下删过来的东西
// 普通权限连碰都碰不到。
//
// 用递归删有两个后果，都真发生过：
// 1. 按扩展名匹配时，只删掉名字碰巧以 `.tmp`/`.log`/`.cache` 结尾的那一部分，
//    索引还在、数据没了 —— 界面上「怎么没清干净」，用户点还原还会报错。
// 2. 拆散配对之后，剩下的条目在资源管理器里显示异常。
//
// 系统给了专门入口：一次一个盘，普通权限即可，不需要遍历文件名。

#[repr(C)]
struct ShQueryRbInfo {
    cb_size: u32,
    size: i64,
    items: i64,
}

#[link(name = "shell32")]
extern "system" {
    fn SHEmptyRecycleBinW(hwnd: *mut std::ffi::c_void, root: *const u16, flags: u32) -> i32;
    fn SHQueryRecycleBinW(root: *const u16, info: *mut ShQueryRbInfo) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetDriveTypeW(root: *const u16) -> u32;
}

const SHERB_NOCONFIRMATION: u32 = 0x1;
const SHERB_NOPROGRESSUI: u32 = 0x2;
const SHERB_NOSOUND: u32 = 0x4;
const DRIVE_FIXED: u32 = 3;

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 所有固定盘。回收站按盘各存一份，只清 C 盘等于只做了三分之一。
pub(crate) fn fixed_drives() -> Vec<String> {
    let mut drives = Vec::new();
    for letter in b'A'..=b'Z' {
        let root = format!("{}:\\", letter as char);
        let path = wide(&root);
        let kind = unsafe { GetDriveTypeW(path.as_ptr()) };
        if kind == DRIVE_FIXED {
            drives.push(root);
        }
    }
    drives
}

#[allow(dead_code)]
fn query_recycle_bin(root: &str) -> Option<(u64, u64)> {
    let path = wide(root);
    let mut info = ShQueryRbInfo {
        cb_size: std::mem::size_of::<ShQueryRbInfo>() as u32,
        size: 0,
        items: 0,
    };
    let hr = unsafe { SHQueryRecycleBinW(path.as_ptr(), &mut info) };
    if hr != 0 {
        return None;
    }
    Some((info.size.max(0) as u64, info.items.max(0) as u64))
}

/// 单个盘回收站占多少。
/// 所有盘回收站加起来占多少字节。
///
/// 不用 `SHQueryRecycleBinW`：在这台机器的 D 盘（1.7 万个条目、含 3 千多个
/// `$R` 已丢、`$I` 还挂着的孤儿）上，它一次查询要几十秒到几分钟，能把界面卡死；
/// 而且它只统计「有 `$I` 配对」的条目，C 盘明明有 464 个残留文件，它报 0 件 0 字节。
/// 直接读一层目录再递归 `$R` 目录，一万多件不到一秒。
pub(crate) fn recycle_bin_size() -> u64 {
    let mut total = 0u64;
    for root in fixed_drives() {
        total = total.saturating_add(recycle_bin_size_of(&root));
    }
    total
}

/// 单个盘的回收站占多少。
fn recycle_bin_size_of(root: &str) -> u64 {
    let base = PathBuf::from(format!("{}$Recycle.Bin", root));
    // read_dir/metadata did a stat for every entry and followed directory
    // reparse points. Use the batched native enumerator and only descend into
    // ordinary directories. Keep the old accounting rule: count each SID's
    // payload tree, and silently skip entries/directories that cannot be read.
    let mut total = 0u64;
    let Ok(base_meta) = std::fs::symlink_metadata(&base) else {
        return 0;
    };
    if !base_meta.is_dir() || base_meta.file_attributes() & crate::scan::ATTR_REPARSE_POINT != 0 {
        return 0;
    }

    let _ = crate::scan::for_each_entry(&base, |name, attrs, _size| {
        if is_scan_dot_entry(name) {
            return;
        }
        if attrs & crate::scan::ATTR_DIRECTORY == 0
            || attrs & crate::scan::ATTR_REPARSE_POINT != 0
        {
            return;
        }
        let sid = base.join(std::ffi::OsString::from_wide(name));
        recycle_payload_size(&sid, &mut total);
    });
    total
}

/// Count a SID's payload tree without following junctions, symlinks, or other
/// reparse points. Directory entries come with their sizes from the same
/// 64 KB `NtQueryDirectoryFile` batches used by the cleanup scanner.
fn recycle_payload_size(root: &Path, total: &mut u64) {
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let Ok(meta) = std::fs::symlink_metadata(&dir) else {
            continue;
        };
        if !meta.is_dir() || meta.file_attributes() & crate::scan::ATTR_REPARSE_POINT != 0 {
            continue;
        }
        let _ = crate::scan::for_each_entry(&dir, |name, attrs, size| {
            if is_scan_dot_entry(name) {
                return;
            }
            if attrs & crate::scan::ATTR_DIRECTORY != 0 {
                if attrs & crate::scan::ATTR_REPARSE_POINT == 0 {
                    pending.push(dir.join(std::ffi::OsString::from_wide(name)));
                }
            } else {
                // A reparse-point file contributes its own recorded size, but
                // its target is never opened or traversed.
                *total = (*total).saturating_add(size);
            }
        });
    }
}

fn is_scan_dot_entry(name: &[u16]) -> bool {
    (name.len() == 1 && name[0] == b'.' as u16)
        || (name.len() == 2 && name[0] == b'.' as u16 && name[1] == b'.' as u16)
}

/// 清空所有固定盘的回收站。
///
/// 走过的三条路都不通，记在这里免得下次再踩：
/// 1. `SHEmptyRecycleBinW` 返回 S_OK 却一件都不删（实测 D 盘 3.9 GB / 7092 件、
///    E 盘 78 MB / 780 件，各跑 61 秒 / 8 秒后大小与件数一模一样）。
/// 2. 给它先 `CoInitializeEx(STA)`：gui 进程这个线程没有消息泵，直接把进程挂死
///    （实测 526 秒不动，CPU 只吃了 50 秒）。
/// 3. 非管理员直接删：`Access is denied`。回收站里的 `$R` 继承的是原文件的 ACL，
///    原文件在 Program Files / Windows 下的，普通令牌删不动。
///
/// 所以：提权了自己删；没提权就拉一个提权实例来删（UAC 弹一次，用户点了才动）。
/// 用户没同意就明说没清、不硬来——实测普通权限逐条试删 350 秒只从 8.1 GB 里
/// 抠出 66 MB，剩下全是 Access denied，那只是干耗。
fn clean_recycle_bins(
    progress: Option<&std::sync::Arc<crate::progress::Progress>>,
) -> CleanResult {
    let mut result = CleanResult::new();
    let hint = |text: &str| {
        if let Some(p) = progress {
            p.set_stage(text);
        }
    };

    let mut pending: Vec<(String, u64)> = Vec::new();
    hint("正在核实各盘回收站容量");
    for root in fixed_drives() {
        let size = recycle_bin_size_of(&root);
        if size > 0 {
            pending.push((root, size));
        }
    }
    if pending.is_empty() {
        return result;
    }

    let skip_uac = std::env::var_os("OMNI_NO_UAC").is_some();
    if is_elevated() {
        for (root, size_before) in &pending {
            hint(&format!("正在清空 {root} 回收站"));
            let out = purge_recycle_dir_observed(root, progress.map(|p| p.as_ref()));
            // 先给一句人话：删了多少、跳过多少、第一个原因是什么。用户的原话是
            // 「删半天、全部跳过、不知道为什么」，所以这句话必须在这里出现。
            hint(&recycle_report_line(root, &out));
            result.items_cleaned = result.items_cleaned.saturating_add(out.removed);
            if out.skipped > 0 {
                result.add_error(format!(
                    "{root} 有 {} 条没删掉（首因：{}）",
                    out.skipped,
                    out.reasons.first().cloned().unwrap_or_else(|| "原因没取到".into())
                ));
            }
            let deleted = out.bytes;
            let left = recycle_bin_size_of(root);
            result.bytes_freed = result
                .bytes_freed
                .saturating_add(size_before.saturating_sub(left).max(deleted.min(*size_before)));
            if left > 0 {
                // 剩下了就别猜「被占用」：探一下到底是占用还是目录权限坏了，
                // 这两种在用户那儿看到的都是「删不掉」，处置方式完全不同。
                let (writable, code) = probe_bin_writable(root);
                if writable {
                    result.add_error(format!(
                        "{} 回收站还剩 {:.1} MB 删不掉，多半是被占用",
                        root,
                        left as f64 / (1024.0 * 1024.0)
                    ));
                } else {
                    result.add_error(format!(
                        "{} 回收站还剩 {:.1} MB：{}（os error {})",
                        root,
                        left as f64 / (1024.0 * 1024.0),
                        bin_repair_hint(root),
                        code.map(|c| c.to_string()).unwrap_or_else(|| "?".into())
                    ));
                }
            }
        }
        return result;
    }

    let total: u64 = pending.iter().map(|(_, s)| *s).fold(0u64, u64::saturating_add);
    if skip_uac {
        // 自动测试用：不碰安全桌面，直接走「用户没同意」这条分支
        let _ = hint;
        result.add_error(format!(
            "（测试模式跳过提权），回收站这次没清（{:.1} MB）",
            total as f64 / (1024.0 * 1024.0)
        ));
        return result;
    }

    // 先打招呼再弹窗，不然用户看见一个凭空的「要允许此应用更改」会以为中毒
    hint("独立权限任务：等待回收站清空结果，速度暂不可用");
    match elevate_purge_recycle() {
        Ok(freed) => {
            result.bytes_freed = freed;
            if let Some(p) = progress {
                p.finish_item(freed, "回收站权限任务完成");
            }
        }
        Err(why) => {
            result.add_error(format!(
                "{}，回收站这次没清（{:.1} MB）。想清就再点一次清理，弹窗里点「是」",
                why,
                total as f64 / (1024.0 * 1024.0)
            ));
        }
    }
    result
}

/// 一个盘回收站的健康状态。
pub(crate) struct BinHealth {
    pub root: String,
    pub items: u64,
    pub bytes: u64,
    pub writable: bool,
    /// 探针删除失败时的 os error 码（5 = 拒绝访问），能拿到才有。
    pub code: Option<u32>,
}

impl BinHealth {
    /// 项数不为 0 但删不动：这就是「清空后项数降、字节不减」的那个现场。
    pub fn broken(&self) -> bool {
        self.items > 0 && !self.writable
    }
}

/// 取当前用户在那个盘上的回收站目录。
///
/// `$Recycle.Bin\` 下通常有 `S-1-5-18`（SYSTEM）和本用户 SID 两个目录；
/// SYSTEM 那个普通身份读不了，因此以「能否读出条目」来挑。
fn user_bin_dir(root: &str) -> Option<PathBuf> {
    let base = PathBuf::from(format!("{}$Recycle.Bin", root));
    let entries = std::fs::read_dir(&base).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if std::fs::read_dir(&path).is_ok() {
            return Some(path);
        }
    }
    None
}

/// 探针：在回收站目录里建一个几字节的文件再删掉。
///
/// 为什么值得一测：回收站的 DACL 对普通用户在 `$Recycle.Bin` 上只给「追加」，
/// 每个 SID 子目录给了完全控制，所以正常机器上删得掉；一旦第三方清理工具
/// 改过 ACL、或把目录打上低完整性标签，Medium 进程连「自己刚建的文件」都删不掉
/// （实测 os error 5），而 `SHQueryRecycleBinW` 照样报有 N 件。
pub(crate) fn probe_bin_writable(root: &str) -> (bool, Option<u32>) {
    let Some(dir) = user_bin_dir(root) else {
        return (false, None);
    };
    let probe = dir.join(format!("dustless-probe-{}.tmp", std::process::id()));
    if let Err(e) = std::fs::write(&probe, b"probe") {
        return (false, e.raw_os_error().map(|code| code as u32));
    }
    match std::fs::remove_file(&probe) {
        Ok(()) => (true, None),
        Err(e) => (false, e.raw_os_error().map(|code| code as u32)),
    }
}

/// 逐盘体检：件数、字节、能不能删。
pub(crate) fn diagnose_bins() -> Vec<BinHealth> {
    let mut out = Vec::new();
    for root in fixed_drives() {
        let bytes = recycle_bin_size_of(&root);
        let items = user_bin_dir(&root)
            .and_then(|dir| std::fs::read_dir(dir).ok())
            .map(|entries| {
                entries
                    .flatten()
                    .filter(|e| e.file_name().to_string_lossy().starts_with("$I"))
                    .count() as u64
            })
            .unwrap_or(0);
        if items == 0 && bytes == 0 {
            continue;
        }
        // 只有真有条目时才落探针文件，空回收站不折腾
        let (writable, code) = if items > 0 {
            probe_bin_writable(&root)
        } else {
            (true, None)
        };
        out.push(BinHealth { root, items, bytes, writable, code });
    }
    out
}

/// 回收站体检的修复建议，CLI 与界面共用一段文案。
pub(crate) fn bin_repair_hint(root: &str) -> String {
    format!(
        "回收站目录权限异常（删除被拒），需管理员修复：takeown /f \"{root}$Recycle.Bin\" /r /d y 然后 icacls \"{root}$Recycle.Bin\" /reset /T /C /Q"
    )
}

/// 一句人话的回收站小结，界面提示与 CLI 共用。
pub(crate) fn recycle_report_line(root: &str, out: &PurgeOutcome) -> String {
    use crate::health::util::human;
    if out.removed == 0 && out.skipped == 0 {
        // 「一件都没删」有两种完全不同的原因：桶确实空，或者根本没列出来。
        // 后者以前被写成了前者，看起来像成功 —— 这里必须分开说。
        return match out.notes.first() {
            Some(note) => format!("{root} 一件都没删：{note}"),
            None => format!("{root} 回收站本来就是空的"),
        };
    }
    let per_sec = out.removed as f64 / (out.ms.max(1) as f64 / 1000.0);
    let mut line = format!(
        "{root} 已删 {} 条（{} 文件 / {} 目录）· {:.0} 条/秒",
        out.removed, out.files, out.dirs, per_sec
    );
    if out.bytes > 0 {
        line.push_str(&format!(" · {}", human(out.bytes)));
    }
    if out.skipped > 0 {
        line.push_str(&format!(
            " · 跳过 {} 条（首因：{}）",
            out.skipped,
            out.reasons.first().cloned().unwrap_or_else(|| "原因没取到".into())
        ));
    }
    if let Some(note) = out.notes.first() {
        line.push_str(&format!(" · 说明：{note}"));
    }
    line
}

/// 提权实例要干的活：把所有固定盘的回收站删干净，返回释放的字节数。
/// 由 `--clean-recycle <日志路径>` 调用。
/// 记账走同一套目录遍历的前后差值：回收站里有一堆 `$R` 已经没了、`$I` 还挂着的
/// 孤儿条目，逐条文件累加会把这部分算成「释放了」，差值不会。
pub(crate) fn purge_all_recycle_bins() -> u64 {
    let before = recycle_bin_size();
    for root in fixed_drives() {
        purge_recycle_dir(&root);
    }
    let after = recycle_bin_size();
    before.saturating_sub(after)
}

/// 以管理员身份重新拉起自己，只做「清回收站」这一件事。
fn elevate_purge_recycle() -> Result<u64, String> {
    let exe = std::env::current_exe().map_err(|e| format!("拿不到自身路径：{e}"))?;
    let log = std::env::temp_dir().join("dustless-recycle.log");
    let _ = std::fs::remove_file(&log);

    #[repr(C)]
    struct ShellExecuteInfoW {
        cb_size: u32,
        f_mask: u32,
        hwnd: *mut std::ffi::c_void,
        lp_verb: *const u16,
        lp_file: *const u16,
        lp_parameters: *const u16,
        lp_directory: *const u16,
        n_show: i32,
        h_inst_app: *mut std::ffi::c_void,
        lp_id_list: *mut std::ffi::c_void,
        lp_class: *const u16,
        hkey_class: *mut std::ffi::c_void,
        dw_hot_key: u32,
        h_icon: *mut std::ffi::c_void,
        h_process: *mut std::ffi::c_void,
    }

    extern "system" {
        fn ShellExecuteExW(info: *mut ShellExecuteInfoW) -> i32;
        fn WaitForSingleObject(h: *mut std::ffi::c_void, ms: u32) -> u32;
        fn CloseHandle(h: *mut std::ffi::c_void) -> i32;
        fn GetLastError() -> u32;
    }

    const SEE_MASK_NOCLOSEPROCESS: u32 = 0x0000_0040;
    const SW_HIDE: i32 = 0;
    const INFINITE: u32 = 0xFFFF_FFFF;

    let verb: Vec<u16> = "runas\0".encode_utf16().collect();
    let file: Vec<u16> = exe
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let params: Vec<u16> = format!("--clean-recycle \"{}\"", log.display())
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    let mut info = ShellExecuteInfoW {
        cb_size: std::mem::size_of::<ShellExecuteInfoW>() as u32,
        f_mask: SEE_MASK_NOCLOSEPROCESS,
        hwnd: std::ptr::null_mut(),
        lp_verb: verb.as_ptr(),
        lp_file: file.as_ptr(),
        lp_parameters: params.as_ptr(),
        lp_directory: std::ptr::null(),
        n_show: SW_HIDE,
        h_inst_app: std::ptr::null_mut(),
        lp_id_list: std::ptr::null_mut(),
        lp_class: std::ptr::null(),
        hkey_class: std::ptr::null_mut(),
        dw_hot_key: 0,
        h_icon: std::ptr::null_mut(),
        h_process: std::ptr::null_mut(),
    };

    let ok = unsafe { ShellExecuteExW(&mut info) };
    if ok == 0 {
        let code = unsafe { GetLastError() };
        return Err(if code == 1223 {
            "回收站要清空得用管理员权限，刚才那下取消掉了".to_string()
        } else {
            format!("提权失败（错误码 {code}），回收站没动")
        });
    }
    if !info.h_process.is_null() {
        unsafe {
            WaitForSingleObject(info.h_process, INFINITE);
            CloseHandle(info.h_process);
        }
    }
    // 提权实例把释放量写进日志，主进程读回来记账
    let text = std::fs::read_to_string(&log).unwrap_or_default();
    let freed = text
        .trim()
        .strip_prefix("freed=")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    let _ = std::fs::remove_file(&log);
    if freed == 0 {
        return Err("回收站没能清空：提权实例一件也没删掉".to_string());
    }
    Ok(freed)
}

/// 当前进程是不是提权管理员。
pub fn is_elevated() -> bool {
    #[link(name = "shell32")]
    extern "system" {
        fn IsUserAnAdmin() -> i32;
    }
    unsafe { IsUserAnAdmin() != 0 }
}

/// 一次回收站清空的完整账。CLI、界面、基准三处共用这一份，不再各算各的：
/// 以前 `--bench-empty` 量和界面在用的根本不是同一条实现，基准数字对不上产品。
#[derive(Debug, Default, Clone)]
pub struct PurgeOutcome {
    /// 条目数：删掉的 `$R` 数据本体 + `$I` 侧车 + 目录，与旧账一致（一项算一条）
    pub removed: u64,
    /// 真正删掉的文件数。条目/秒会把每条 `$I` 也算成一项，文件/秒才是磁盘上的活
    pub files: u64,
    pub dirs: u64,
    pub skipped: u64,
    pub bytes: u64,
    /// 前 `PURGE_REASON_KEEP` 条跳过原因（路径：原因），再多的只计数不存
    pub reasons: Vec<String>,
    /// 过程说明：枚举失败、SID 桶列不出来、桶根不是普通目录 —— 一律记账。
    /// 2026-12-24 踩过的坑：枚举静默失败被当成「回收站本来就是空的」，
    /// CLI 打出 0 条 0 ms 还退出 0，看起来像成功。以后任何「看着空」都要先看这里。
    pub notes: Vec<String>,
    pub ms: u64,
}

/// 跳过原因只留前四条：界面上放不下更多，CLI 也没人看第五条之后的同一句话。
pub const PURGE_REASON_KEEP: usize = 4;

/// 把一次删除失败翻成人话。`os error 5` 是权限，`os error 32` 是被占用，
/// 这两个占了回收站里失败项的绝大多数，其余原样带出。
fn skip_reason(err: &std::io::Error) -> String {
    match err.raw_os_error() {
        Some(5) => "拒绝访问（os error 5）".to_string(),
        Some(32) => "被占用（os error 32）".to_string(),
        Some(code) => format!("os error {code}"),
        None => err.to_string(),
    }
}

fn note_skip(out: &mut PurgeOutcome, path: &std::path::Path, err: &std::io::Error) {
    out.skipped += 1;
    if out.reasons.len() < PURGE_REASON_KEEP {
        out.reasons.push(format!("{}：{}", path.display(), skip_reason(err)));
    }
}

/// 记账一句过程说明（最多留前四条）。用于「枚举/开目录失败」这类不该被当成
/// 「没有东西可删」的情况。
fn note_stop(out: &mut PurgeOutcome, note: String) {
    if out.notes.len() < PURGE_REASON_KEEP {
        out.notes.push(note);
    }
}

/// 回收站里的数据本体是 `$R<id>.<ext>`，`$I<id>.<ext>` 只是侧车元数据。
/// 逻辑字节只算 `$R`，否则会把侧车的几十字节也算成「释放」。
fn is_recycle_payload(name: &[u16]) -> bool {
    name.len() >= 2 && name[0] == b'$' as u16 && name[1] == b'R' as u16
}

/// 把调用方给的「卷」规整成 `X:\`。只认第一个 ASCII 字母当盘符：
/// 传 `C`、`C:`、`C:\` 都得到 `C:\`，传 `::` 这种拿不出盘符的返回 `None`。
fn volume_root_of(root: &str) -> Option<String> {
    root.chars()
        .find(|c| c.is_ascii_alphabetic())
        .map(|c| format!("{}:\\", c.to_ascii_uppercase()))
}

/// 直接删 `X:\$Recycle.Bin\<SID>\` 下的全部条目，返回真正释放的字节数。
/// 只在管理员身份下走这条路：普通权限删 `$R` 会被 ACL 挡住。
///
/// 先枚举顶层条目，再逐项删除平铺的 `$R`/`$I` 文件，以便取得逐项结果并报告进度。
/// 本机旧基准中，30,000 个 1 KB 小文件用串行删除约 301 件/秒，
/// 8 线程约 182 件/秒；这些是单机历史数据，不能代表其他磁盘或系统。
/// `rd /s /q` 只返回整体退出码，无法指出具体失败项，因此这里保留逐项删除。
pub(crate) fn purge_recycle_dir(root: &str) -> u64 {
    purge_recycle_dir_observed(root, None).bytes
}

/// 清一卷的回收站，带完整账：条目/文件/目录/跳过/字节/前四条原因/耗时。
/// 界面、CLI 的 `--bench-empty`、提权实例都走这一条，不许再各写一份。
pub(crate) fn purge_recycle_volume(
    root: &str,
    progress: Option<&crate::progress::Progress>,
) -> PurgeOutcome {
    purge_recycle_dir_observed(root, progress)
}

fn purge_recycle_dir_observed(root: &str, progress: Option<&crate::progress::Progress>) -> PurgeOutcome {
    let started = std::time::Instant::now();
    let mut out = PurgeOutcome::default();
    // 只接受「一卷的根」。调用方传 `C`、`C:`、`C:\`、`D:\` 都规整成 `X:\`；
    // 以前 bench 传了 `C\`（冒号被 trim 掉），拼出 `C\$Recycle.Bin` 这种非法路径，
    // symlink_metadata 直接 os error 3，函数静默返回 0，CLI 打「回收站本来就是空的」。
    // 这里自愈并留痕，让同类拼写错误下一次直接现形。
    let root_norm = match volume_root_of(root) {
        Some(r) => r,
        None => {
            note_stop(&mut out, format!("卷根不像盘符：{root:?}"));
            out.ms = started.elapsed().as_millis() as u64;
            return out;
        }
    };
    let base = PathBuf::from(format!("{root_norm}$Recycle.Bin"));

    // 枚举一律走 scan::for_each_entry（NtQueryDirectoryFile 批量读），不用
    // std::fs::read_dir。2026-12-24 的实测教训：换成 read_dir 之后本进程里这一层
    // 静默返回空，`--bench-empty C:` / `D:` 都打「回收站本来就是空的 / 0 条目 / 0 ms」
    // 并以退出码 0 结束，而 PowerShell 数到 C 桶 294,406 条、D 桶 20,950 条，
    // 一段独立探针用同样的 read_dir 也能数到 268,105 个文件 —— 即失败是静默的，
    // 不是桶真的空。read_dir 那版到处 `let Ok(..) else { continue }`，把枚举失败
    // 和「目录确实是空的」写成了同一个结果。现在换回 rb-doctor 已在用的批量枚举，
    // 并且任何一层列不出来都记进 out.notes，绝不再假装空。
    let base_meta = match std::fs::symlink_metadata(&base) {
        Ok(m) => m,
        Err(e) => {
            note_stop(&mut out, format!("{} 读不到属性：{e}", base.display()));
            out.ms = started.elapsed().as_millis() as u64;
            return out;
        }
    };
    if !base_meta.is_dir() || base_meta.file_attributes() & crate::scan::ATTR_REPARSE_POINT != 0 {
        note_stop(
            &mut out,
            format!("{} 不是普通目录（或是指向别处的链接），没进去", base.display()),
        );
        out.ms = started.elapsed().as_millis() as u64;
        return out;
    }

    let mut files: Vec<(PathBuf, u64)> = Vec::new();
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut sid_count = 0u64;

    let top = crate::scan::for_each_entry(&base, |name, attrs, _size| {
        if is_scan_dot_entry(name) {
            return;
        }
        if attrs & crate::scan::ATTR_DIRECTORY == 0
            || attrs & crate::scan::ATTR_REPARSE_POINT != 0
        {
            return;
        }
        sid_count += 1;
        let sid = base.join(std::ffi::OsString::from_wide(name));
        let listed = crate::scan::for_each_entry(&sid, |name, attrs, size| {
            if is_scan_dot_entry(name) {
                return;
            }
            // 指向别处的链接一律不碰：删链接本身会把目标带走。
            if attrs & crate::scan::ATTR_REPARSE_POINT != 0 {
                return;
            }
            let path = sid.join(std::ffi::OsString::from_wide(name));
            if attrs & crate::scan::ATTR_DIRECTORY != 0 {
                dirs.push(path);
            } else {
                let bytes = if is_recycle_payload(name) { size } else { 0 };
                files.push((path, bytes));
            }
        });
        if let Err(e) = listed {
            // 别的用户的 SID 桶在非管理员下就是这个结果（os error 5），记账但继续。
            note_stop(&mut out, format!("{} 列不出来：{e}", sid.display()));
        }
    });
    if let Err(e) = top {
        note_stop(&mut out, format!("{} 列不出来：{e}", base.display()));
    }
    if sid_count == 0 {
        note_stop(&mut out, format!("{} 下一个可读的 SID 桶都没有", base.display()));
        out.ms = started.elapsed().as_millis() as u64;
        return out;
    }

    // 回收站里绝大数是平铺的 `$R`/`$I`，一个目录下上万个很常见。
    // 顺序删除避免争抢同一目录的元数据锁，并保留每个条目的成功/失败状态。
    // 本机实测（2026-12-24，提权，C 盘 6,000×1KB）：串行逐文件 1,281 文件/秒，
    // 多线程 1,141 文件/秒 —— 小文件删除是元数据与逐项回调主导，抢锁反而慢，
    // 所以这里坚持串行，不为「看起来更快」去开线程。
    remove_sized_files(&files, progress, &mut out);

    // 目录（原来整个文件夹被删进回收站的那种）只能自底向上逐个清，数量少，串行够用。
    for dir in dirs {
        match std::fs::remove_dir_all(&dir) {
            Ok(()) => {
                out.removed += 1;
                out.dirs += 1;
            }
            Err(e) => note_skip(&mut out, &dir, &e),
        }
        if let Some(p) = progress { p.tick(&dir, 0); }
    }
    out.ms = started.elapsed().as_millis() as u64;
    out
}

/// 删一批文件，返回（成功删除的逻辑字节数, 失败件数）。
///
/// 故意串行。本机实测 3 万个 1 KB 平铺文件（Defender 实时保护开着）：
/// 8 线程 182 件/秒、单线程 301 件/秒、`cmd /c rd /s /q` 308 件/秒。
/// 小文件删除是「元数据更新 + 杀软逐文件回调」主导，多线程只是在抢目录锁，
/// 反而比串行慢四成。串行还有个好处：哪一件被锁、哪一件没权限，逐条都能记下来，
/// `rd` 只回一个退出码。
pub(crate) fn parallel_remove_files(files: &[std::path::PathBuf]) -> (u64, usize) {
    let sized: Vec<_> = files
        .iter()
        .map(|path| (path.clone(), std::fs::symlink_metadata(path).ok()
            .filter(|m| m.file_attributes() & 0x400 == 0)
            .map(|m| m.len()).unwrap_or(0)))
        .collect();
    let mut out = PurgeOutcome::default();
    remove_sized_files(&sized, None, &mut out);
    (out.bytes, out.skipped as usize)
}

/// 删一批文件，把结果记进 `out`，返回成功删除的逻辑字节数。
///
/// 故意串行，见调用点旁的实测注记：多线程在小文件删除上只会抢目录锁。
/// 串行的另一个好处是「哪一件被锁、哪一件没权限」能逐条记下来，`rd /s /q` 只回一个退出码。
fn remove_sized_files(
    files: &[(PathBuf, u64)],
    progress: Option<&crate::progress::Progress>,
    out: &mut PurgeOutcome,
) -> u64 {
    for (path, size) in files {
        let removed = match std::fs::remove_file(path) {
            Ok(()) => {
                out.bytes = out.bytes.saturating_add(*size);
                out.removed += 1;
                out.files += 1;
                *size
            }
            Err(e) => {
                note_skip(out, path, &e);
                0
            }
        };
        if let Some(p) = progress { p.tick(path, removed); }
    }
    out.bytes
}

/// 目录里所有文件加起来多大。回收站清理使用成功字节与前后差值记账，
/// 这里留着给别处量单个目录用。
#[allow(dead_code)]
fn dir_size(path: &std::path::Path) -> u64 {
    let mut total = 0u64;
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        total = total.saturating_add(if meta.is_dir() {
            dir_size(&entry.path())
        } else {
            meta.len()
        });
    }
    total
}

#[cfg(test)]
mod recycle_progress_tests {
    use super::*;

    #[test]
    fn recycle_file_progress_counts_only_successful_bytes() {
        let root = std::env::temp_dir().join(format!("dustless-progress-test-{}-{}",
            std::process::id(), std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&root).unwrap();
        struct Fixture(PathBuf);
        impl Drop for Fixture {
            fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
        }
        let fixture = Fixture(root);
        let success = fixture.0.join("success");
        let missing = fixture.0.join("missing");
        std::fs::write(&success, [1u8; 128]).unwrap();
        let p = crate::progress::Progress::new();
        let mut track = PurgeOutcome::default();
        remove_sized_files(&[(success.clone(), 128), (missing, 999)], Some(&p), &mut track);
        assert_eq!((track.bytes, track.skipped), (128, 1));
        assert_eq!(track.removed, 1);
        assert_eq!(track.reasons.len(), 1, "跳过的原因必须留下，界面/CLI 要能说人话");
        let snap = p.snapshot();
        assert_eq!((snap.done_bytes, snap.done_items), (128, 2));
        assert!(!success.exists());
    }

    /// 2026-12-24 事故的回归门：跑空是因为枚举失败，不是桶真的空。
    /// 当时 CLI 打「回收站本来就是空的 / 0 条目 / 0 ms」并以退出码 0 结束，
    /// 用户看到的是「成功」，实际一件没删。现在两者必须分开说。
    #[test]
    fn empty_bucket_and_failed_enumeration_read_differently() {
        let mut empty = PurgeOutcome::default();
        empty.ms = 3;
        assert!(recycle_report_line("C:\\", &empty).contains("本来就是空的"));

        let mut failed = PurgeOutcome::default();
        failed.ms = 3;
        note_stop(&mut failed, "C:\\$Recycle.Bin 读不到属性：系统找不到指定的路径。(os error 3)".into());
        let line = recycle_report_line("C:\\", &failed);
        assert!(
            !line.contains("本来就是空的"),
            "枚举失败绝不能被说成桶是空的：{line}"
        );
        assert!(line.contains("一件都没删"), "要说清没删：{line}");
        assert!(line.contains("os error 3"), "要带上首因：{line}");
    }

    /// 卷根自愈：`C` / `C:` / `C:\` 都要归到 `C:\`，拿不到盘符就明确拒绝。
    #[test]
    fn volume_root_normalizes_letter_only() {
        assert_eq!(volume_root_of("C").as_deref(), Some("C:\\"));
        assert_eq!(volume_root_of("c:").as_deref(), Some("C:\\"));
        assert_eq!(volume_root_of("D:\\").as_deref(), Some("D:\\"));
        assert_eq!(volume_root_of("E:").as_deref(), Some("E:\\"));
        assert_eq!(volume_root_of("::"), None);
    }

    /// 逻辑字节只认 `$R` 数据本体，`$I` 侧车不算。
    #[test]
    fn payload_gate_counts_only_dollar_r() {
        let r: Vec<u16> = "$R1A2B3.pdf".encode_utf16().collect();
        let i: Vec<u16> = "$I1A2B3.pdf".encode_utf16().collect();
        assert!(is_recycle_payload(&r));
        assert!(!is_recycle_payload(&i));
    }

    /// 拿不到盘符时必须是「记账 + 一件没删」，不能报成功。
    #[test]
    fn bad_volume_root_reports_instead_of_succeeding() {
        let out = purge_recycle_volume("::", None);
        assert_eq!(out.removed, 0);
        assert_eq!(out.skipped, 0);
        assert!(!out.notes.is_empty(), "拒绝的原因必须留下：{:?}", out.notes);
        assert!(recycle_report_line("::", &out).contains("一件都没删"));
    }
}
