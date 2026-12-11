use crate::file_cleanup::{CleanupPlan, FileFilter};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Serialize, Clone)]
pub struct CleanResult {
    pub bytes_freed: u64,
    pub errors: Vec<String>,
    /// 被其他进程占用而跳过的条目数
    pub skipped_locked: u64,
    /// 权限不足而跳过的条目数
    pub skipped_denied: u64,
    /// 回收站配额装不下而跳过的条目数（跳过而不是永久删掉）
    pub skipped_full: u64,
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

    /// 删除目标是 `%WINDIR%` / `%ProgramData%` / 整盘这类回收站接不住的位置。
    /// 这一类删了就是删了，界面必须如实标注，撤销清单也要把它们分开记。
    pub(crate) fn is_permanent(self) -> bool {
        matches!(
            self,
            CleanOption::WindowsTemp
                | CleanOption::SystemLogs
                | CleanOption::SoftwareDistribution
                | CleanOption::DeliveryOptimization
                | CleanOption::Defender
                | CleanOption::WerReports
                | CleanOption::NvidiaDebugLogs
                | CleanOption::RecycleBin
                | CleanOption::SystemLeftovers
                | CleanOption::Prefetch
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
            errors: Vec::new(),
            skipped_locked: 0,
            skipped_denied: 0,
            skipped_full: 0,
        }
    }

    pub(crate) fn add_freed(&mut self, bytes: u64) {
        self.bytes_freed += bytes;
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
        self.bytes_freed += other.bytes_freed;
        self.errors.extend(other.errors);
        self.skipped_locked += other.skipped_locked;
        self.skipped_denied += other.skipped_denied;
        self.skipped_full += other.skipped_full;
    }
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
                result.add_freed(0);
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
        CleanOption::RecycleBin => plan.add_folder(Path::new("C:\\$Recycle.Bin")),
        CleanOption::RestorePoints | CleanOption::Hibernation | CleanOption::Winapp2 => {}
    }
}

/// 只把某一项的规则挂到计划上，不执行。供"导出诊断包"统计体积用。
pub(crate) fn append_rules_for(plan: &mut CleanupPlan, option: CleanOption) {
    let mut sink = CleanResult::new();
    add_option_rules(plan, option, &mut sink);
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
    let before = measure_c_free().ok();
    let mut result = CleanResult::new();
    let mut plan = CleanupPlan::default();
    // 缓存/临时文件走直接删；回收站留给用户在「自度」里自己指定的路径
    plan.set_direct(crate::config::fast_cache());
    if let Some(flag) = cancel {
        plan.set_cancel(flag);
    }
    let mut seen: Vec<CleanOption> = Vec::new();
    let mut registry_keys = Vec::new();
    // Collect all rules before changing files, including Winapp2 detection.
    for option in options {
        if seen.contains(option) {
            continue;
        }
        seen.push(*option);
        if *option == CleanOption::Winapp2 {
            registry_keys = crate::winapp2::append_file_rules(&mut plan);
        } else {
            add_option_rules(&mut plan, *option, &mut result);
        }
    }
    result.merge(match &progress {
        Some(p) => {
            let p = p.clone();
            plan.run_observed(&|_| {}, &move |path| {
                let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                p.tick(path, size);
            })
        }
        None => plan.run(),
    });
    crate::winapp2::clean_registry_keys(&registry_keys);
    // 清单是带缓冲写的，跑完必须落一次盘，撤销才读得到
    crate::manifest::flush();
    for option in seen {
        match option {
            CleanOption::RestorePoints => result.merge(clean_restore_points()),
            CleanOption::Hibernation => result.merge(disable_hibernation()),
            _ => {}
        }
    }
    if let (Some(before), Ok(after)) = (before, measure_c_free()) {
        result.bytes_freed = after.saturating_sub(before);
    }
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
    let mut plan = CleanupPlan::default();
    append_rules_for(&mut plan, option);
    plan.measure_within(budget)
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
    for option in options {
        add_option_rules(&mut plan, *option, &mut sink);
    }
    plan.measure_within(budget)
}