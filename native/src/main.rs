#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

slint::include_modules!();

/// 写一行到 stdout：管道读端提前关闭（如 `| head`）时不 panic、不中断任务。
/// 机器接口（--ai/--zidu 等）靠它保证「读端走了，写端安静收场」。
macro_rules! out_line {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stdout().lock(), $($arg)*);
    }};
}


mod ai_models;
mod ai_tools;
mod app_inventory;
mod apps;
mod bench_tax;
mod clean;
mod cleanlog;
mod config;
mod custom_paths;
mod dev;
mod design_preview;
mod disk;
mod file_cleanup;
mod gauge;
mod health;
mod logger;
mod manifest;
mod move_engine;
mod move_engine2;
mod paths;
mod progress;
mod product_check;
mod recycle;
mod recycle_sink;
mod rule_metadata;
mod rule_library;
mod scan;
mod system_leftover;
mod tencent;
mod tray;
mod undo;
mod update;
mod winapp2;

use clean::{CleanOption, CleanResult};
use slint::{Model, ModelRc, VecModel};
use std::cell::Cell;
use std::os::windows::ffi::OsStrExt;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[link(name = "kernel32")]
extern "system" {
    fn GetLogicalDrives() -> u32;
    fn GetDriveTypeW(root: *const u16) -> u32;
    fn GetDiskFreeSpaceExW(
        dir: *const u16,
        free_to_caller: *mut u64,
        total: *mut u64,
        free: *mut u64,
    ) -> i32;
}

const DRIVE_FIXED: u32 = 3;
const MB: f64 = 1024.0 * 1024.0;
const GB: f64 = MB * 1024.0;

/// 左侧栏的七页：0 虚室 / 1 黄庭 / 2 自度 / 3 徙 / 4 归藏 / 5 守静 / 6 玄同
const PAGE_HOME: i32 = 0;
const PAGE_DISK: i32 = 1;
const PAGE_ZIDU: i32 = 2;
const PAGE_MOVE: i32 = 3;
const PAGE_GUIZANG: i32 = 4;
const PAGE_SETTINGS: i32 = 5;
const PAGE_ABOUT: i32 = 6;
const PAGE_HEALTH: i32 = 7;
const PAGE_MOVE2: i32 = 8;

fn wide(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

struct Disk {
    letter: String,
    used: f64,
    total: f64,
}

fn read_disks() -> Vec<Disk> {
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let letter = format!("{}:", (b'A' + i as u8) as char);
        let root = wide(&format!("{}\\", letter));
        if unsafe { GetDriveTypeW(root.as_ptr()) } != DRIVE_FIXED {
            continue;
        }
        let (mut free_to_caller, mut total, mut free) = (0u64, 0u64, 0u64);
        let ok = unsafe {
            GetDiskFreeSpaceExW(root.as_ptr(), &mut free_to_caller, &mut total, &mut free)
        };
        if ok == 0 || total == 0 {
            continue;
        }
        out.push(Disk {
            letter,
            used: (total - free) as f64 / GB,
            total: total as f64 / GB,
        });
    }
    out
}

/// 以管理员身份重新拉起自己（走 UAC 的标准 runas）。
///
/// 行为约定：函数返回 Ok 就说明用户已经点过「是」、新进程已起来（ShellExecuteExW 会阻塞等到
/// 用户在安全桌面上作答）；返回 Err 可能是点了「否」（错误码 1223），也可能是策略禁提权。
/// 调用方拿到 Ok 之后要立刻退出当前进程，否则两个实例会抢同一个界面。
fn relaunch_elevated(params: Option<&str>) -> Result<(), String> {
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
        fn GetLastError() -> u32;
    }

    let exe = std::env::current_exe().map_err(|e| format!("拿不到自身路径：{e}"))?;
    // 自检用：不弹真 UAC 也能把「用户点了否」这条分支跑一遍
    if std::env::var("OMNI_FAKE_UAC_DENY").is_ok() {
        return Err("提权被取消：你在 UAC 窗口点了「否」（自检模拟）".to_string());
    }
    let verb: Vec<u16> = "runas\0".encode_utf16().collect();
    let file: Vec<u16> = exe
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    let params: Vec<u16> = params
        .unwrap_or("")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    let mut info = ShellExecuteInfoW {
        cb_size: std::mem::size_of::<ShellExecuteInfoW>() as u32,
        f_mask: 0,
        hwnd: std::ptr::null_mut(),
        lp_verb: verb.as_ptr(),
        lp_file: file.as_ptr(),
        lp_parameters: params.as_ptr(),
        lp_directory: std::ptr::null(),
        n_show: 1,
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
        let err = unsafe { GetLastError() };
        return Err(match err {
            1223 => "提权被取消：你在 UAC 窗口点了「否」".to_string(),
            5 => "提权被系统策略挡住（错误码 5）".to_string(),
            e => format!("提权请求失败（错误码 {e}）"),
        });
    }
    Ok(())
}

/// 盘容量缓存。查卷要问系统，机械盘刚唤醒时能卡住一两秒；
/// 点了侧栏还去同步问一次，就是用户说的「一卡一卡」。所以只在后台量，界面读缓存。
static DISK_SNAP: std::sync::OnceLock<std::sync::Mutex<Vec<(String, f64, f64)>>> =
    std::sync::OnceLock::new();

fn disks_cached() -> Vec<Disk> {
    let slot = DISK_SNAP.get_or_init(|| std::sync::Mutex::new(Vec::new()));
    let hit = slot.lock().map(|g| g.clone()).unwrap_or_default();
    if !hit.is_empty() {
        return hit
            .into_iter()
            .map(|(letter, used, total)| Disk { letter, used, total })
            .collect();
    }
    // Cold starts render unknown values immediately; the worker fills them later.
    Vec::new()
}

/// 后台重量一遍盘容量，回来再刷概览与黄庭。绝不占 UI 线程。
fn refresh_disks_bg(weak: slint::Weak<Shell>) {
    static BUSY: AtomicBool = AtomicBool::new(false);
    if BUSY.swap(true, Ordering::AcqRel) { return; }
    std::thread::spawn(move || {
        let fresh: Vec<(String, f64, f64)> = read_disks()
            .iter()
            .map(|d| (d.letter.clone(), d.used, d.total))
            .collect();
        let slot = DISK_SNAP.get_or_init(|| Mutex::new(Vec::new()));
        if let Ok(mut g) = slot.lock() {
            *g = fresh;
        }
        BUSY.store(false, Ordering::Release);
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = weak.upgrade() {
                fill_home(&ui);
                fill_disk_usage(&ui);
                set_home_hint_auto(&ui, "磁盘容量已更新 · 点击太极重新读取");
            }
        });
    });
}

fn human(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1000.0 * MB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.0} MB", b / MB)
    } else if b >= 1024.0 {
        format!("{:.0} KB", b / 1024.0)
    } else if b > 0.0 {
        format!("{bytes} B")
    } else {
        "0 B".into()
    }
}

/// 估一行文字在 9.5px 下的宽度，只为判断「这一行是否超宽，要不要走马灯」。
/// 精确到 1px 没有意义，宽了就往左挪，窄了就不动。
fn text_width_px(s: &str) -> f32 {
    const CJK: f32 = 9.6;
    const ASCII: f32 = 5.4;
    s.chars()
        .map(|c| if (c as u32) > 0x2E80 { CJK } else { ASCII })
        .sum()
}

/// 黄庭这一轮量到的体积，按选项下标存。首页那行「可清」小字直接复用，
/// 免得为了一行数字再把整个 C 盘扫一遍。
static SCAN_CACHE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<i32, u64>>> =
    std::sync::OnceLock::new();

fn scan_cache() -> &'static std::sync::Mutex<std::collections::HashMap<i32, u64>> {
    SCAN_CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

static SWEEP_CACHE: std::sync::OnceLock<std::sync::Mutex<Option<u64>>> = std::sync::OnceLock::new();
fn sweep_cache() -> &'static std::sync::Mutex<Option<u64>> {
    SWEEP_CACHE.get_or_init(|| std::sync::Mutex::new(None))
}

/// 拂拭到底会清哪些：快捷项里推荐清、且不是只读的那些。
fn sweep_options() -> Vec<CleanOption> {
    clean::quick_options()
        .iter()
        .copied()
        .filter(|o| !read_only(*o) && default_checked(*o))
        .collect()
}

/// 首页拂拭右边那行小字：可清多少。没扫过就给「—」，绝不假装知道。
fn sweep_cleanable() -> Option<u64> {
    *sweep_cache().lock().ok()?
}

fn update_sweep_cache_from_scan() {
    let all = all_options();
    let Ok(cache) = scan_cache().lock() else { return };
    let mut total = 0u64;
    for option in sweep_options() {
        let Some(index) = all.iter().position(|candidate| *candidate == option) else { return };
        let Some(bytes) = cache.get(&(index as i32)) else { return };
        total = total.saturating_add(*bytes);
    }
    drop(cache);
    if let Ok(mut cached) = sweep_cache().lock() { *cached = Some(total); }
}

fn refresh_cleanable(ui: &Shell) {
    // 拂拭右边就一串短数字，别占意境
    let short = |b: u64| human(b).replace(" GB", " G").replace(" MB", " M").replace(" KB", " K");
    ui.set_home_cleanable(
        match sweep_cleanable() {
            Some(b) if b > 0 => short(b),
            Some(_) => "0 G".to_string(),
            None => "—".to_string(),
        }
        .into(),
    );
}

/// 进度泵：每 100 ms 读一次原子快照推给界面。清理线程从不直接碰模型，
/// 几万个文件也只是几万次原子加，主线程始终有空处理点击。
fn start_pump(
    weak: slint::Weak<Shell>,
    progress: Arc<progress::Progress>,
    done: Arc<AtomicBool>,
    apply: impl Fn(&Shell, &progress::Snapshot) + 'static,
) -> Rc<slint::Timer> {
    let timer = Rc::new(slint::Timer::default());
    let timer_in = timer.clone();
    let apply = Rc::new(apply);
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(100), move || {
        let finished = done.load(Ordering::SeqCst);
        let snap = progress.snapshot();
        if let Some(ui) = weak.upgrade() {
            apply(&ui, &snap);
        }
        if finished {
            timer_in.stop();
        }
    });
    timer
}

/// 机器接口：一事件一行，写完立即 flush，管道读端才能实时收到。
fn emit_json_line(value: serde_json::Value) {
    use std::io::Write;
    out_line!("{value}");
    let _ = std::io::stdout().flush();
}

fn progress_json(snap: &progress::Snapshot, elapsed_ms: u128) -> serde_json::Value {
    serde_json::json!({
        "event": "progress",
        "t_ms": elapsed_ms,
        "stage": snap.stage,
        "current": snap.current,
        "done_items": snap.done_items,
        "total_items": snap.total_items,
        "done_bytes": snap.done_bytes,
        "total_bytes": snap.total_bytes,
        "bytes_per_sec": snap.bytes_per_sec,
        "items_per_sec": snap.items_per_sec,
        "frac": snap.frac,
        "estimating": snap.estimating,
        "eta_low_s": snap.eta_low,
        "eta_high_s": snap.eta_high,
    })
}

/// 剩余时间文案：有区间报区间，样本不足或速率突变只报「正在估算」。
fn eta_text(snap: &progress::Snapshot) -> String {
    if snap.estimating {
        return " · 正在估算".to_string();
    }
    match (snap.eta_low, snap.eta_high) {
        (Some(low), Some(high)) if high > 0 => {
            if low == high {
                format!(" · 约剩 {high} 秒")
            } else {
                format!(" · 约剩 {low}–{high} 秒")
            }
        }
        _ => String::new(),
    }
}

fn speed_text(snap: &progress::Snapshot) -> String {
    if snap.stage.starts_with("独立权限任务") { return "权限任务中 · 速度暂不可用".into(); }
    match (snap.bytes_per_sec, snap.items_per_sec) {
        (Some(bytes), Some(items)) => {
            let amount = if bytes < 1.0 { "0 MB".to_string() } else { human(bytes as u64) };
            format!("{amount}/s · {items:.0} 项/s")
        }
        _ => "正在测量速度".to_string(),
    }
}
fn apply_gauge(ui: &Shell, frac: f32, spin: f32) {
    ui.set_home_spin(spin);
    let f = gauge::frame(ui.get_home_mode(), frac, 0.0);
    ui.set_home_black(f.black.into());
    ui.set_home_light(f.light.into());
    ui.set_home_eye_a(f.eye_a.into());
    ui.set_home_eye_b(f.eye_b.into());
    ui.set_home_marker(f.marker.into());
    ui.set_home_tris(ModelRc::new(VecModel::from(f.tris)));
}

/// 概览页：主数字是「剩余」，不是「已用」；他盘排在底下一行。
fn fill_home(ui: &Shell) {
    let disks = disks_cached();
    let mut frac = 0.0f32;
    if let Some(c) = disks.iter().find(|d| d.letter == "C:") {
        let used = c.used.min(c.total);
        let left = c.total - used;
        let share = if c.total > 0.0 { used / c.total } else { 0.0 };
        ui.set_home_used(format!("{:.1}", used).into());
        ui.set_home_total(format!("{:.1}", c.total).into());
        ui.set_home_left(format!("{:.1}", left).into());
        ui.set_home_used_share(format!("{:.0}%", share * 100.0).into());
        ui.set_home_free_share(format!("{:.0}%", (1.0 - share) * 100.0).into());
        ui.set_home_capacity_valid(c.total > 0.0);
        frac = share as f32;
    } else {
        ui.set_home_used_share("—".into());
        ui.set_home_free_share("—".into());
        ui.set_home_capacity_valid(false);
    }
    ui.set_home_frac(frac);
    apply_gauge(ui, frac, 0.0);

    let others: Vec<&Disk> = disks.iter().filter(|d| d.letter != "C:").collect();
    let mut lotuses: Vec<LotusRow> = Vec::new();
    for d in others.iter().take(5) {
        let ratio = (d.used / d.total) as f32;
        let (live, dead) = gauge::lotus(ratio);
        lotuses.push(LotusRow {
            letter: d.letter.clone().into(),
            live: live.into(),
            dead: dead.into(),
            used: format!("{:.0}%", ratio * 100.0).into(),
        });
    }
    if others.len() > 5 {
        lotuses.push(LotusRow {
            letter: format!("＋{}", others.len() - 5).into(),
            live: "".into(),
            dead: "".into(),
            used: "".into(),
        });
    }
    ui.set_home_lotuses(ModelRc::new(VecModel::from(lotuses)));
    refresh_cleanable(ui);
    start_sweep_estimate(ui);
}

/// 首页「预计可清理」不再永远显示「—」：启动后自己在后台量一次，给硬预算，量到多少算多少。
///
/// 旧行为（审计第 2 条，判定「半真」）：`sweep_cleanable()` 只从扫描缓存里取数，
/// 没点过扫描就是 `None`，界面长期挂一个「—」占着位置。
/// 新行为：最多量 2.5 秒，先把下界摆出来；真扫描跑过之后由
/// `update_sweep_cache_from_scan()` 用完整值覆盖，估算不会反过来盖掉实测。
fn start_sweep_estimate(ui: &Shell) {
    if sweep_cleanable().is_some() {
        return;
    }
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let options = sweep_options();
        let bytes = clean::measure_options(&options, std::time::Duration::from_millis(2500));
        match sweep_cache().lock() {
            Ok(mut cache) => {
                if cache.is_some() {
                    // 已经有实测值了，估算让位
                    return;
                }
                *cache = Some(bytes);
            }
            Err(_) => return,
        }
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = weak.upgrade() {
                refresh_cleanable(&ui);
            }
        });
    });
}

/// C 盘专清这一页拿到的全部条目，下标即界面的 key。
fn all_options() -> Vec<CleanOption> {
    let mut v: Vec<CleanOption> = clean::quick_options().iter().copied()
        .filter(|option| *option != CleanOption::Winapp2 && winapp2_cat(*option) == 0).collect();
    // Put the explicit, permanent Recycle Bin action at the top so it is visible
    // immediately after scanning instead of being buried among the extra options.
    v.retain(|option| *option != CleanOption::RecycleBin);
    v.insert(0, CleanOption::RecycleBin);
    for extra in [
        CleanOption::StoreCache,
        CleanOption::AiModels,
        CleanOption::SystemLeftovers,
        CleanOption::LogFilesC,
        CleanOption::MspFiles,
        CleanOption::RecycleBin,
        CleanOption::RestorePoints,
        CleanOption::Hibernation,
    ] {
        if !v.contains(&extra) {
            v.push(extra);
        }
    }
    v
}

// Built-in cleanup options have their own DiskPane; the library contains only
// individually inspectable Winapp2 rules, with no hidden default selection.
fn zidu_options() -> Vec<CleanOption> {
    winapp2::cached_catalog().iter().map(|item| CleanOption::Winapp2Item(item.id)).collect()
}

/// 默认勾选：常规缓存推荐清；回收站、模型、聊天缓存默认不动。
/// Winapp2 规则默认不勾，分类与总项仅保留给兼容入口。
fn default_checked(o: CleanOption) -> bool {
    !o.danger() && !matches!(
        o,
        CleanOption::RecycleBin
            | CleanOption::AiModels
            | CleanOption::TencentCache
            | CleanOption::Winapp2
            | CleanOption::Winapp2Item(_)
            | CleanOption::Winapp2Windows
            | CleanOption::Winapp2Browser
            | CleanOption::Winapp2Apps
            | CleanOption::Winapp2Tools
            | CleanOption::Winapp2Other
    )
}

/// 只展示、不可勾选（要靠系统工具或需单独确认）。
fn read_only(o: CleanOption) -> bool {
    matches!(o, CleanOption::RestorePoints | CleanOption::Hibernation)
}

// 批选不包含永久清空回收站，也不重复选择 Winapp2 总项与五个分类。
fn zidu_bulk_selectable(o: CleanOption) -> bool {
    !o.danger() && !read_only(o) && !matches!(o, CleanOption::RecycleBin | CleanOption::Winapp2)
        && !matches!(o, CleanOption::Winapp2Item(_) if rule_tier(o) != 0)
}

/// Winapp2 卡片所属大类：1 Windows / 2 浏览器 / 3 应用 / 4 工具 / 5 其他；0 表示非 Winapp2。
fn winapp2_cat(o: CleanOption) -> i32 {
    match o {
        CleanOption::Winapp2Windows => 1,
        CleanOption::Winapp2Browser => 2,
        CleanOption::Winapp2Apps => 3,
        CleanOption::Winapp2Tools => 4,
        CleanOption::Winapp2Other => 5,
        CleanOption::Winapp2Item(id) => winapp2::rule_group(id).map(|group| group as i32 + 1).unwrap_or(0),
        _ => 0,
    }
}

fn rule_is_visible(o: CleanOption, category: i32) -> bool {
    category == 0 || winapp2_cat(o) == category
}

fn visible_rule_keys(all: &[CleanOption], category: i32) -> Vec<i32> {
    all.iter()
        .enumerate()
        .filter(|(_, option)| rule_is_visible(**option, category))
        .map(|(key, _)| key as i32)
        .collect()
}

fn toggle_rule_key(
    all: &[CleanOption],
    checks: &mut std::collections::HashMap<String, bool>,
    key: &str,
) {
    let Some(selected) = parse_option(key) else { return };
    if !all.contains(&selected) || read_only(selected) || matches!(selected, CleanOption::Winapp2Item(id) if !winapp2::rule_info(id).is_some_and(|item| item.enabled)) { return; }
    let now = !*checks.get(key).unwrap_or(&default_checked(selected));
    checks.insert(key.to_string(), now);
    if now {
        for other in all {
            if (selected == CleanOption::Winapp2 && winapp2_cat(*other) > 0)
                || (winapp2_cat(selected) > 0 && *other == CleanOption::Winapp2)
            {
                checks.insert(option_id(*other), false);
            }
        }
    }
}

fn select_visible_rule_keys(
    all: &[CleanOption],
    checks: &mut std::collections::HashMap<String, bool>,
    category: i32,
    selected_only: bool,
) {
    let selectable: Vec<i32> = visible_rule_keys(all, category)
        .into_iter()
        .filter(|key| all.get(*key as usize).is_some_and(|option| zidu_bulk_selectable(*option) && (!selected_only || *checks.get(&option_id(*option)).unwrap_or(&default_checked(*option)))))
        .collect();
    let all_selected = !selectable.is_empty() && selectable.iter().all(|key| {
        let Some(option) = all.get(*key as usize) else { return false };
        *checks.get(&option_id(*option)).unwrap_or(&default_checked(*option))
    });
    for key in selectable {
        if let Some(option) = all.get(key as usize) {
            checks.insert(option_id(*option), !all_selected);
        }
    }
    if !all_selected {
        if let Some(option) = all.iter().find(|option| **option == CleanOption::Winapp2) {
            checks.insert(option_id(*option), false);
        }
    }
}

/// 规则卡片的分级：0 推荐（绿）、1 可选、2 谨慎（黄）、3 危险（红）。
/// 「推荐」= 默认勾选又确实只是缓存垃圾；「谨慎」= 默认勾但删了有代价（要重下、要重登）。
fn rule_tier(o: CleanOption) -> i32 {
    if read_only(o) {
        return 3;
    }
    match o {
        CleanOption::AiModels | CleanOption::TencentCache | CleanOption::RecycleBin => 2,
        CleanOption::Winapp2Item(id) => winapp2::rule_tier_by_id(id).unwrap_or(1) as i32,
        _ if default_checked(o) => 0,
        _ => 1,
    }
}

fn note_of(o: CleanOption) -> &'static str {
    match o {
        CleanOption::RecycleBin => "永久删除，不进回收站",
        CleanOption::RestorePoints => "系统保护里管理",
        CleanOption::Hibernation => "powercfg 里关",
        CleanOption::AiModels => "删了要重新下",
        CleanOption::TencentCache => "含聊天图片",
        CleanOption::SoftwareDistribution => "更新时自动跳过",
        _ => "",
    }
}

/// 黄庭页的容量口径：主数字同样是「剩余」。
fn fill_disk_usage(ui: &Shell) {
    if let Some(c) = disks_cached().into_iter().find(|d| d.letter == "C:") {
        let left = c.total - c.used;
        ui.set_disk_left(format!("{:.1}", left).into());
        ui.set_disk_sub(
            format!(
                "共 {:.1} GB · 已用 {:.1} GB（{:.0}%）",
                c.total,
                c.used,
                c.used / c.total * 100.0
            )
            .into(),
        );
        ui.set_disk_pct((c.used / c.total * 100.0) as f32);
    }
}

// ── 自定义清理页（自度）──────────────────────────────
// 上：我的路径（目录/文件/通配，逐条勾选）；中：AI 专清（按工具一家一行）；
// 下：规则库（卡片式，带说明）。三块合起来才是"自定义清理"的完整口径。

static ZIDU_RULES: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, bool>>> =
    std::sync::OnceLock::new();
static ZIDU_RULE_SIZES: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, u64>>> =
    std::sync::OnceLock::new();
static ZIDU_RULE_SCAN_COMPLETE: AtomicBool = AtomicBool::new(false);
static ZIDU_RULE_SCANNING: AtomicBool = AtomicBool::new(false);
static ZIDU_PATH_CHECKS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, bool>>> =
    std::sync::OnceLock::new();
static ZIDU_TOOLS: std::sync::OnceLock<std::sync::Mutex<Vec<ai_tools::Tool>>> =
    std::sync::OnceLock::new();
static ZIDU_AI_CHECK: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<usize, bool>>> =
    std::sync::OnceLock::new();
static ZIDU_AI_STARTED: AtomicBool = AtomicBool::new(false);
// 正在跑的旧引擎搬迁（软件搬家）的进度句柄：界面上的「取消」要能拿到它才能置位。
// 新引擎的取消是 move_engine2 里的一个全局位，不需要在这里持有。
static CUR_MOVE_JOB: Mutex<Option<move_engine::Progress>> = Mutex::new(None);
static ZIDU_MEASURED: AtomicBool = AtomicBool::new(false);
/// 规则库第二层筛选：0 全部，1 Windows，2 浏览器，3 应用，4 工具，5 其他。
static ZIDU_RULE_CAT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

static ZIDU_SIZES: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, u64>>> =
    std::sync::OnceLock::new();

fn zidu_sizes() -> &'static std::sync::Mutex<std::collections::HashMap<String, u64>> {
    ZIDU_SIZES.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn zidu_rules_state() -> &'static std::sync::Mutex<std::collections::HashMap<String, bool>> {
    ZIDU_RULES.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn zidu_rule_sizes() -> &'static std::sync::Mutex<std::collections::HashMap<String, u64>> {
    ZIDU_RULE_SIZES.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn zidu_path_checks() -> &'static std::sync::Mutex<std::collections::HashMap<String, bool>> {
    ZIDU_PATH_CHECKS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn zidu_tools_state() -> &'static std::sync::Mutex<Vec<ai_tools::Tool>> {
    ZIDU_TOOLS.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}

fn zidu_ai_check() -> &'static std::sync::Mutex<std::collections::HashMap<usize, bool>> {
    ZIDU_AI_CHECK.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// 规则库的说明：写在卡片上，别让人对着一个名字猜它会动哪里。
fn rule_desc(o: CleanOption) -> &'static str {
    match o {
        CleanOption::Prefetch => "开机预读缓存。删了下次开机会慢一点，之后自己长回来",
        CleanOption::UserTemp => "%TEMP% 下的临时文件，安装包解压残留、程序中间产物",
        CleanOption::WindowsTemp => "系统临时目录。被占用的文件会自动跳过",
        CleanOption::SystemLogs => "系统日志。排障用的，平时只增不减",
        CleanOption::SoftwareDistribution => "Windows 更新下载的安装包，更新时自动跳过",
        CleanOption::BrowserCache => "Edge / Chrome / Firefox 的网页缓存，不含书签与密码",
        CleanOption::TempFilesC => "C 盘各处的 *.tmp 与 *.cache，按扩展名匹配",
        CleanOption::LogFilesC => "C 盘各处的 *.log，按扩展名匹配",
        CleanOption::MspFiles => "安装补丁留下的 *.msp，装完就没用了",
        CleanOption::DeliveryOptimization => "传递优化的分发缓存，删了会自动重建",
        CleanOption::Thumbnails => "缩略图缓存。删了资源管理器会重新生成",
        CleanOption::Defender => "Defender 扫描历史记录，不影响防护本身",
        CleanOption::InetCache => "IE / 系统组件的网络缓存",
        CleanOption::WerReports => "错误报告转储，崩过才有",
        CleanOption::ShaderCache => "DirectX / NVIDIA / AMD 的着色器缓存，游戏会重建",
        CleanOption::NvidiaDebugLogs => "NVIDIA 的 debug.log，纯日志，没有配置",
        CleanOption::WpsBackups => "WPS 的自动备份副本，本体文档不动",
        CleanOption::AiTools => "AI 客户端的缓存、日志、更新包，不碰会话与登录态",
        CleanOption::DevCaches => "npm / pip / cargo 等开发工具的缓存，重装依赖会变慢一次",
        CleanOption::Winapp2 => "Winapp2.ini 里定义的应用规则，按文件里的条目走",
        CleanOption::Winapp2Windows => "规则库里的 Windows 类（LangSecRef 3024），系统缓存与日志",
        CleanOption::Winapp2Browser => "规则库里的浏览器类，命中最多的一类，通常也是体积最大的一类",
        CleanOption::Winapp2Apps => "规则库里的应用类：游戏、通讯、办公软件的缓存",
        CleanOption::Winapp2Tools => "规则库里的工具类：压缩、驱动、运行库的临时文件",
        CleanOption::Winapp2Other => "规则库里的其他类：没有分类字段、按 Section 归来的条目",
        CleanOption::Winapp2Item(_) => "Winapp2 文件规则；不修改注册表",
        CleanOption::AppsCache => "常见桌面应用的缓存目录，不碰用户数据",
        CleanOption::StoreCache => "微软商店应用的缓存",
        CleanOption::AiModels => "本地模型权重。删了要重新下载，默认不勾",
        CleanOption::SystemLeftovers => "系统升级留下的残留目录，需要单独确认",
        CleanOption::TencentCache => "微信 / QQ 的图片与文件缓存，含聊天记录里的图",
        CleanOption::RecycleBin => "回收站。这一项是永久删除，不进撤销清单",
        CleanOption::RestorePoints => "系统还原点，得在系统保护里管，本程序不动",
        CleanOption::Hibernation => "休眠文件，得用 powercfg 关，本程序不动",
    }
}

fn fill_zidu(ui: &Shell) {
    let list = rule_library::cached_paths();
    let sizes = zidu_sizes().lock().map(|g| g.clone()).unwrap_or_default();
    let checks = zidu_path_checks().lock().map(|g| g.clone()).unwrap_or_default();
    let mut rows: Vec<ZPath> = Vec::with_capacity(list.len());
    let mut path_total = 0u64;
    let mut selected_partial_measurement = false;
    for cp in &list {
        let b = sizes.get(&cp.id).copied().unwrap_or(0);
        if *checks.get(&cp.id).unwrap_or(&true) {
            path_total = path_total.saturating_add(b);
            selected_partial_measurement = true;
        }
        rows.push(ZPath {
            id: cp.id.clone().into(),
            path: cp.path.clone().into(),
            size: if b > 0 { format!("≥ {}", human(b)) } else { "—".to_string() }.into(),
            note: cp.note.clone().into(),
            is_file: cp.kind == "file",
            checked: *checks.get(&cp.id).unwrap_or(&true),
        });
    }
    // 底下那行「N 项已勾选」数的是三个页里真正勾上的条数，不是路径条数
    let mut checked_n = rows.iter().filter(|r| r.checked).count() as i32;
    ui.set_zidu_paths(ModelRc::new(VecModel::from(rows)));

    // ── AI 专清 ──
    // 进页面只列「装了哪几个」，不量体积；点「量体积」才动硬盘。
    let measured = ZIDU_MEASURED.load(Ordering::SeqCst);
    let tools = if measured {
        zidu_tools_state().lock().map(|g| g.clone()).unwrap_or_default()
    } else {
        zidu_tools_state().lock().map(|g| g.clone()).unwrap_or_default()
    };
    let ai_checks = zidu_ai_check().lock().map(|g| g.clone()).unwrap_or_default();
    let mut ai_total = 0u64;
    let ai_rows: Vec<CleanRow> = tools
        .iter()
        .map(|t| {
            let on = *ai_checks.get(&t.id).unwrap_or(&false);
            if on {
                ai_total = ai_total.saturating_add(t.bytes);
                selected_partial_measurement = true;
            }
            CleanRow {
                title: t.name.into(),
                size: if t.bytes > 0 {
                    format!("≥ {}", human(t.bytes)).into()
                } else {
                    "—".into()
                },
                note: format!("{} · 限时扫描", t.note).into(),
                checked: on,
                danger: false,
                tier: 0,
                key: t.id as i32,
                bytes: t.bytes as f32,
            }
        })
        .collect();
    // AI choices are counted once in the unified application model.
    ui.set_zidu_ai_rows(ModelRc::new(VecModel::from(ai_rows)));

    rule_library::render(ui, path_total, ai_total, checked_n, selected_partial_measurement);
}

fn paths_hint_empty(ui: &Shell) -> bool {
    ui.get_zidu_paths().row_count() == 0
        && ui.get_zidu_ai_rows().row_count() == 0
        && ui.get_zidu_rules().row_count() == 0
}

/// 加一条路径：目录、文件、通配都走这里，只是 kind / patterns 不同。
fn add_custom_path(ui: &Shell, cp: custom_paths::CustomPath) {
    if let Err(e) = custom_paths::validate_path(&cp) {
        ui.set_zidu_hint(format!("不能加：{e}").into());
        return;
    }
    let mut list = custom_paths::load();
    if !custom_paths::push_unique(&mut list, cp) {
        ui.set_zidu_hint("这条路径已经在列表里了".into());
        return;
    }
    let label = list
        .last()
        .map(|item| item.path.clone())
        .unwrap_or_default();
    match custom_paths::save(&list) {
        Ok(()) => {
            ui.set_zidu_hint(format!("已加入 {label}").into());
            rule_library::reload_paths();
            fill_zidu(ui);
        }
        Err(e) => ui.set_zidu_hint(format!("写入失败：{e}").into()),
    }
}

fn wire_zidu(ui: &Shell) {
    rule_library::wire(ui);
    fill_zidu(ui);

    // ＋ 目录
    {
        let weak = ui.as_weak();
        ui.on_zidu_add_dir(move || {
            let Some(ui) = weak.upgrade() else { return };
            let Some(dir) = pick_folder("选一个要清理的目录", false) else {
                return;
            };
            add_custom_path(&ui, custom_paths::CustomPath::new(dir, "dir"));
        });
    }

    // ＋ 文件
    {
        let weak = ui.as_weak();
        ui.on_zidu_add_file(move || {
            let Some(ui) = weak.upgrade() else { return };
            let Some(file) = pick_folder("选一个要清理的文件", true) else {
                return;
            };
            let p = std::path::Path::new(&file);
            if p.is_dir() {
                ui.set_zidu_hint("刚才选的是目录，用「＋ 目录」加".into());
                return;
            }
            add_custom_path(&ui, custom_paths::CustomPath::new(file, "file"));
        });
    }

    // ＋ 通配：输入一条带 * 或 ? 的完整路径
    {
        let weak = ui.as_weak();
        ui.on_zidu_add_pattern(move |text| {
            let Some(ui) = weak.upgrade() else { return };
            let raw = text.trim().to_string();
            if raw.is_empty() {
                return;
            }
            let path = std::path::Path::new(&raw);
            let parent = match path.parent() {
                Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
                _ => {
                    ui.set_zidu_hint("通配要写成完整路径，例如 D:\\logs\\*.log".into());
                    return;
                }
            };
            let name = path
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            if !name.contains('*') && !name.contains('?') {
                ui.set_zidu_hint("最后一段要带 * 或 ?，例如 *.log".into());
                return;
            }
            let mut cp = custom_paths::CustomPath::new(parent.to_string_lossy().to_string(), "dir");
            cp.patterns = vec![name];
            cp.note = "只删命中的文件".to_string();
            add_custom_path(&ui, cp);
            ui.set_zidu_pattern_on(false);
        });
    }

    // 导入 AI 建议：AI 写一份 {"drop":[..],"keep":[..],"reason":".."}，这里只认 drop/keep 里的 id
    {
        let weak = ui.as_weak();
        ui.on_zidu_import_ai(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut file = std::env::var_os("USERPROFILE")
                .map(std::path::PathBuf::from)
                .map(|h| h.join("Desktop").join("wc-ai-suggestion.json"));
            if !file.as_ref().is_some_and(|p| p.is_file()) {
                file = pick_folder("选一份 AI 建议 JSON（wc-ai-suggestion.json）", true)
                    .map(std::path::PathBuf::from);
            }
            let Some(path) = file else {
                ui.set_zidu_hint("没找到 AI 建议文件".into());
                return;
            };
            let text = match std::fs::read_to_string(&path) {
                Ok(t) => t,
                Err(e) => {
                    ui.set_zidu_hint(format!("读不到 {}：{e}", path.display()).into());
                    return;
                }
            };
            let value: serde_json::Value = match serde_json::from_str(&text) {
                Ok(v) => v,
                Err(e) => {
                    ui.set_zidu_hint(format!("不是合法 JSON：{e}").into());
                    return;
                }
            };
            let mut ids: Vec<String> = Vec::new();
            for key in ["drop", "keep"] {
                if let Some(list) = value.get(key).and_then(|v| v.as_array()) {
                    for item in list {
                        if let Some(id) = item.as_str() {
                            ids.push(id.to_string());
                        }
                    }
                }
            }
            if ids.is_empty() && value.get("drop").is_none() {
                ui.set_zidu_hint("这份建议里没有 drop / keep 列表".into());
                return;
            }
            let all = zidu_options();
            let mut hit = 0usize;
            let mut refused = 0usize;
            let mut unknown = 0usize;
            if let Ok(mut guard) = zidu_rules_state().lock() {
                for id in &ids {
                    let opt: Option<CleanOption> =
                        parse_option(id);
                    match opt {
                        None => unknown += 1,
                        Some(o) if read_only(o) || matches!(o, CleanOption::Winapp2Item(id) if !winapp2::rule_info(id).is_some_and(|item| item.enabled)) => refused += 1,
                        Some(o) => {
                            let matched: Vec<CleanOption> = match o {
                                CleanOption::Winapp2 => winapp2::catalog().iter().map(|item| CleanOption::Winapp2Item(item.id)).collect(),
                                CleanOption::Winapp2Windows | CleanOption::Winapp2Browser | CleanOption::Winapp2Apps | CleanOption::Winapp2Tools | CleanOption::Winapp2Other => {
                                    all.iter().copied().filter(|item| winapp2_cat(*item) == winapp2_cat(o)).collect()
                                }
                                _ if all.contains(&o) => vec![o],
                                _ => Vec::new(),
                            };
                            if matched.is_empty() { unknown += 1; }
                            else {
                                for item in matched {
                                    if !zidu_bulk_selectable(item) { refused += 1; continue; }
                                    guard.insert(option_id(item), true); hit += 1;
                                }
                            }
                        }
                    }
                }
            }
            fill_zidu(&ui);
            ui.set_zidu_tab(2);
            let mut msg = format!("AI 建议：勾上 {hit} 条");
            if refused > 0 {
                msg.push_str(&format!("，谨慎或停用项保留 {refused} 条"));
            }
            if unknown > 0 {
                msg.push_str(&format!("，{unknown} 条认不出"));
            }
            ui.set_zidu_hint(msg.into());
        });
    }

    // 规则库大类切换：只改展示，不动勾选状态与体积数。
    {
        let weak = ui.as_weak();
        ui.on_zidu_pick_cat(move |cat| {
            let Some(ui) = weak.upgrade() else { return };
            ZIDU_RULE_CAT.store(cat.clamp(0, 6), Ordering::Relaxed);
            rule_library::refresh(&ui);
        });
    }

    // 勾选 / 取消
    {
        let weak = ui.as_weak();
        ui.on_zidu_toggle_path(move |idx| {
            let Some(ui) = weak.upgrade() else { return };
            let rows: Vec<ZPath> = ui.get_zidu_paths().iter().collect();
            let Some(row) = rows.get(idx as usize) else { return };
            let id = row.id.to_string();
            if let Ok(mut guard) = zidu_path_checks().lock() {
                let now = !*guard.get(&id).unwrap_or(&true);
                guard.insert(id, now);
            }
            fill_zidu(&ui);
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_zidu_toggle_ai(move |idx| {
            let Some(ui) = weak.upgrade() else { return };
            let key = idx as usize;
            if let Ok(mut guard) = zidu_ai_check().lock() {
                let now = !*guard.get(&key).unwrap_or(&false);
                guard.insert(key, now);
            }
            fill_zidu(&ui);
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_zidu_toggle_rule(move |id| {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_zidu_busy() { return; }
            rule_library::toggle_key(id.as_str());
            fill_zidu(&ui);
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_zidu_select_visible_rules(move || {
            let Some(ui) = weak.upgrade() else { return };
            rule_library::select_filtered(&ui);
            rule_library::refresh(&ui);
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_zidu_select_all_recommended(move || {
            let Some(ui) = weak.upgrade() else { return };
            rule_library::select_all_recommended(&ui);
            rule_library::refresh(&ui);
        });
    }

    // 移除一条
    {
        let weak = ui.as_weak();
        ui.on_zidu_remove(move |idx| {
            let Some(ui) = weak.upgrade() else { return };
            let mut list = custom_paths::load();
            let i = idx as usize;
            if i >= list.len() {
                return;
            }
            let gone = list.remove(i);
            if let Ok(mut g) = zidu_sizes().lock() {
                g.remove(&gone.id);
            }
            if let Ok(mut g) = zidu_path_checks().lock() {
                g.remove(&gone.id);
            }
            match custom_paths::save(&list) {
                Ok(()) => {
                    rule_library::reload_paths();
                    ui.set_zidu_hint(format!("已移除 {}", gone.path).into());
                    fill_zidu(&ui);
                }
                Err(e) => ui.set_zidu_hint(format!("写入失败：{e}").into()),
            }
        });
    }

    // One cancellable worker; view changes never restart this task.
    {
        let weak = ui.as_weak();
        ui.on_zidu_scan(move || {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_zidu_busy() || !ui.get_zidu_ready() { return; }
            let list = rule_library::cached_paths();
            let cancel = rule_library::cancel_flag();
            cancel.store(false, Ordering::Relaxed);
            rule_library::clear_timestamp();
            zidu_rule_sizes().lock().unwrap_or_else(|e| e.into_inner()).clear();
            rule_library::clear_aggregate();
            zidu_sizes().lock().unwrap_or_else(|e| e.into_inner()).clear();
            ZIDU_RULE_SCAN_COMPLETE.store(false, Ordering::Relaxed);
            ZIDU_RULE_SCANNING.store(true, Ordering::Relaxed);
            ZIDU_MEASURED.store(false, Ordering::Relaxed);
            ui.set_zidu_busy(true);
            ui.set_zidu_measuring(true);
            ui.set_zidu_progress(0.0);
            ui.set_zidu_hint("正在构建应用清理范围；后台完整扫描，可随时停止".into());
            rule_library::refresh(&ui);
            let weak2 = ui.as_weak();
            std::thread::spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let plan = rule_library::measurement_plan(cancel.clone());
                    let report = plan.measure_owners_complete(|report| {
                        rule_library::publish_measurement(report);
                        rule_library::queue_refresh(weak2.clone(), format!("已发现 {} · {} 个文件 · 范围 {}/{}", human(report.total), report.files, report.roots_done, report.roots_total), 0.25);
                    });
                    rule_library::publish_measurement(&report);
                    rule_library::queue_refresh(weak2.clone(), "正在测量自定义路径", 0.65);
                    if !list.is_empty() && !cancel.load(Ordering::Relaxed) {
                        let report = custom_paths::scan_with_cancel(&list, Duration::from_secs(45), Some(&cancel));
                        let mut sizes = zidu_sizes().lock().unwrap_or_else(|e| e.into_inner());
                        for item in report.items {
                            if let Some(cp) = list.iter().find(|cp| cp.path.eq_ignore_ascii_case(&item.path)) { sizes.insert(cp.id.clone(), item.bytes); }
                        }
                    }
                    // AI directories were measured in the same owner-aware traversal.
                }));
                if result.is_err() { ZIDU_RULE_SCAN_COMPLETE.store(false, Ordering::Relaxed); }
                ZIDU_RULE_SCANNING.store(false, Ordering::Relaxed);
                ZIDU_MEASURED.store(true, Ordering::Relaxed);
                rule_library::mark_measured();
                let stopped = cancel.load(Ordering::Relaxed);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak2.upgrade() {
                        ui.set_zidu_busy(false);
                        ui.set_zidu_measuring(false);
                        ui.set_zidu_progress(1.0);
                        ui.set_zidu_hint(if result.is_err() { "测量中断；结果未完整" }
                            else if stopped { "已停止；保留已找到的文件，未测部分仍未知" }
                            else if !ZIDU_RULE_SCAN_COMPLETE.load(Ordering::Relaxed) { "扫描结束但部分位置未读完；发现量仍为下限" }
                            else { "应用范围扫描完成；自定义路径另计，实际释放以执行结果为准" }.into());
                        fill_zidu(&ui);
                    }
                });
            });
        });
    }

    {
        let weak = ui.as_weak();
        ui.on_zidu_pick_selected_only(move |selected_only| {
            if let Some(ui) = weak.upgrade() {
                ui.set_zidu_rules_selected_only(selected_only);
                rule_library::refresh(&ui);
            }
        });
    }

    // 清理：路径 + AI 工具 + 规则，一个批次，一份清单，一个进度
    {
        let weak = ui.as_weak();
        ui.on_zidu_run(move || {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_zidu_busy() || !ui.get_zidu_ready() {
                return;
            }
            if !ui.get_zidu_review_on() { ui.set_zidu_review_on(true); rule_library::refresh(&ui); return; }
            ui.set_zidu_review_on(false);
            let all = zidu_options();
            let checks = zidu_path_checks().lock().map(|g| g.clone()).unwrap_or_default();
            let paths: Vec<custom_paths::CustomPath> = rule_library::cached_paths()
                .into_iter()
                .filter(|p| *checks.get(&p.id).unwrap_or(&true))
                .collect();
            let ai_checks = zidu_ai_check().lock().map(|g| g.clone()).unwrap_or_default();
            let mut tools: Vec<ai_tools::Tool> = zidu_tools_state()
                .lock()
                .map(|g| g.clone())
                .unwrap_or_default()
                .into_iter()
                .filter(|t| *ai_checks.get(&t.id).unwrap_or(&false))
                .collect();
            tools.extend(rule_library::selected_builtin_tools());
            let rule_checks = zidu_rules_state().lock().map(|g| g.clone()).unwrap_or_default();
            let rules: Vec<CleanOption> = all
                .iter()
                .filter(|o| {
                    **o != CleanOption::Winapp2 && !read_only(**o) && !matches!(**o, CleanOption::Winapp2Item(id) if !winapp2::rule_info(id).is_some_and(|item| item.enabled)) && *rule_checks.get(&option_id(**o)).unwrap_or(&default_checked(**o))
                })
                .copied()
                .collect();
            if paths.is_empty() && tools.is_empty() && rules.is_empty() {
                ui.set_zidu_hint("没有勾选任何东西".into());
                return;
            }
            let path_bytes: u64 = {
                let sizes = zidu_sizes().lock().map(|g| g.clone()).unwrap_or_default();
                paths
                    .iter()
                    .map(|p| sizes.get(&p.id).copied().unwrap_or(0))
                    .sum()
            };
            let total = path_bytes.saturating_add(rule_library::selected_bytes());

            ui.set_zidu_busy(true);
            ui.set_zidu_progress(0.0);
            ui.set_zidu_hint("正在清到回收站…".into());

            let cancel = rule_library::cancel_flag();
            cancel.store(false, Ordering::Relaxed);
            let p = progress::Progress::new();
            rule_library::set_progress(Some(p.clone()));
            p.set_total(total);
            // 配置条数与逐文件 tick 的单位不同，不能用作件数分母。
            p.set_total_items(0);
            p.set_stage("删除");
            let done = Arc::new(AtomicBool::new(false));
            {
                let p2 = p.clone();
                let d2 = done.clone();
                start_pump(ui.as_weak(), p2, d2, |ui, snap| {
                    ui.set_zidu_progress(snap.frac.unwrap_or(0.0));
                    ui.set_zidu_hint(
                        format!(
                            "{} · {}{}",
                            if snap.current.is_empty() {
                                "清理中…".to_string()
                            } else {
                                snap.current.clone()
                            },
                            speed_text(snap), eta_text(snap)
                        )
                        .into(),
                    );
                });
            }

            let weak2 = ui.as_weak();
            std::thread::spawn(move || {
                let started_at = std::time::Instant::now();
                manifest::set_source("自度");
                file_cleanup::clear_locked_sample();
                let mut moved = 0u64;
                let mut bytes = 0u64;
                let mut failed = 0usize;
                let mut locked = 0u64;
                // 规则先跑：clean::run_with 会重置占用样本，之后跑自定路径才能把
                // 两边的占用者都留在同一份样本里。
                if !rules.is_empty() {
                    let r = clean::run_with_cancel(&rules, p.clone(), cancel.clone());
                    moved = moved.saturating_add(r.items_cleaned);
                    bytes = bytes.saturating_add(r.bytes_processed);
                    failed += r.errors.len() + r.skipped_denied as usize + r.skipped_full as usize;
                    locked += r.skipped_locked;
                }
                if !paths.is_empty() && !p.is_cancelled() {
                    match custom_paths::clean_with(&paths, Some(p.clone())) {
                        Ok(r) => {
                            moved += r.moved;
                            bytes = bytes.saturating_add(r.bytes);
                            failed += r.failed.len();
                            locked += r.locked;
                        }
                        Err(_) => failed += 1,
                    }
                }
                if !tools.is_empty() && !p.is_cancelled() {
                    let (m, b, f) = ai_tools::clean_tools(&tools, Some(p.clone()));
                    moved += m;
                    bytes = bytes.saturating_add(b);
                    failed += f.len();
                }
                // 自定路径/工具走的不是 clean::run，收尾必须自己把清单落到盘上。
                manifest::flush();
                // RestartManager 放在 worker 里查，不让收尾那一下卡界面。
                let owners = if locked > 0 {
                    clean::locked_owners()
                } else {
                    Vec::new()
                };
                done.store(true, Ordering::SeqCst);
                if let Ok(mut g) = zidu_sizes().lock() {
                    g.clear();
                }
                if let Ok(mut g) = zidu_rule_sizes().lock() {
                    g.clear();
                }
                rule_library::clear_aggregate();
                ZIDU_RULE_SCAN_COMPLETE.store(false, Ordering::Relaxed);
                ZIDU_MEASURED.store(false, Ordering::Relaxed);
                for tool in zidu_tools_state().lock().unwrap_or_else(|e| e.into_inner()).iter_mut() { tool.bytes = 0; }
                rule_library::set_progress(None);
                let spent = started_at.elapsed().as_secs();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak2.upgrade() {
                        ui.set_zidu_busy(false);
                        ui.set_zidu_progress(1.0);
                        // 慢到 20 秒以上才提这个建议：几百件的事不值得为它改还原路径。
                        let advice = if spent >= 20 && !config::temp_subtree_enabled() {
                            format!(
                                "\n这次逐件删用了 {spent} 秒。打开「设置 · 大批量走临时子树」\
                                 可以压到秒级——代价是还原后文件落在 ~dltmp 目录里，不是原位。"
                            )
                        } else {
                            String::new()
                        };
                        let blocked = if locked > 0 {
                            if owners.is_empty() {
                                format!("{locked} 项被占用（查不到进程名）")
                            } else {
                                format!("{locked} 项被 {} 占用", owners.join("、"))
                            }
                        } else if failed > 0 {
                            format!("{failed} 项被拦下")
                        } else {
                            String::new()
                        };
                        ui.set_zidu_hint(
                            if blocked.is_empty() {
                                format!("已清 {moved} 项 · {}{advice}", human(bytes))
                            } else {
                                format!(
                                    "已清 {moved} 项 · {} · {blocked}{advice}",
                                    human(bytes)
                                )
                            }
                            .into(),
                        );
                        fill_zidu(&ui);
                        fill_home(&ui);
                        fill_disk_usage(&ui);
                    }
                });
            });
        });
    }
}
// ── 清理记录（归藏）──────────────────────────────────
// 进页面什么都不读：留白、一句古语、一把剑，点「翻开」才去核回收站。
// 一次只喂 200 行，翻到底再取 200——行数跟清过多少文件无关，滑动才不会卡。

const GZ_PAGE: usize = 200;

struct GzState {
    all: Vec<GzRow>,
    model: Rc<VecModel<GzRow>>,
}

thread_local! {
    static GZ_STATE: std::cell::RefCell<Option<GzState>> = const { std::cell::RefCell::new(None) };
}

fn guizang_scope(tab: i32) -> Option<&'static str> {
    match tab {
        1 => Some("涤除"),
        2 => Some("自度"),
        _ => None,
    }
}

fn wire_guizang(ui: &Shell) {
    // 翻开：读一次清单 + 核一次回收站
    {
        let weak = ui.as_weak();
        ui.on_gz_load(move || {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_gz_busy() {
                return;
            }
            load_guizang(ui.as_weak(), ui.get_gz_tab());
        });
    }
    // 再取 200
    {
        let weak = ui.as_weak();
        ui.on_gz_more(move || {
            let Some(ui) = weak.upgrade() else { return };
            GZ_STATE.with(|s| {
                let mut guard = s.borrow_mut();
                let Some(state) = guard.as_mut() else { return };
                let shown = state.model.row_count();
                if shown >= state.all.len() {
                    ui.set_gz_can_more(false);
                    return;
                }
                let end = (shown + GZ_PAGE).min(state.all.len());
                for row in &state.all[shown..end] {
                    state.model.push(row.clone());
                }
                let total = state.all.len();
                ui.set_gz_can_more(end < total);
                ui.set_gz_more_hint(format!("已显示 {end} / {total} 条").into());
            });
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_gz_tab_pick(move |i| {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_gz_tab(i);
            if ui.get_gz_open() {
                load_guizang(ui.as_weak(), i);
            }
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_gz_restore(move || {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_gz_busy() {
                return;
            }
            let scope = guizang_scope(ui.get_gz_tab());
            ui.set_gz_busy(true);
            ui.set_gz_hint("正在从回收站复生…".into());
            let weak2 = ui.as_weak();
            std::thread::spawn(move || {
                let report = std::panic::catch_unwind(|| undo::restore_scope(scope)).ok();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak2.upgrade() {
                        ui.set_gz_busy(false);
                        let note = match report {
                            Some(r) if r.empty => "这个范围里没有记录".to_string(),
                            Some(r) => format!(
                                "已复生 {} 项 · {}　跳过 {} 项",
                                r.restored,
                                human(r.bytes),
                                r.skipped
                            ),
                            None => "复生过程出错，详见日志".to_string(),
                        };
                        ui.set_gz_hint(note.into());
                        fill_home(&ui);
                        fill_disk_usage(&ui);
                        load_guizang(ui.as_weak(), ui.get_gz_tab());
                    }
                });
            });
        });
    }
}

fn load_guizang(weak: slint::Weak<Shell>, tab: i32) {
    let Some(ui) = weak.upgrade() else { return };
    if ui.get_gz_busy() {
        return;
    }
    let scope = guizang_scope(tab);
    ui.set_gz_busy(true);
    ui.set_gz_hint("正在核对回收站…".into());
    ui.set_gz_rows(ModelRc::new(VecModel::from(Vec::<GzRow>::new())));
    ui.set_gz_can_more(false);
    ui.set_gz_more_hint("".into());
    std::thread::spawn(move || {
        let list = std::panic::catch_unwind(|| undo::audit(scope)).unwrap_or_default();
        let mut total = 0u64;
        let mut rows: Vec<GzRow> = Vec::with_capacity(list.len());
        let mut live_bytes = 0u64;
        for (path, size, source, live) in list {
            if live {
                total += size;
                live_bytes = live_bytes.saturating_add(size);
            }
            rows.push(GzRow {
                path: path.into(),
                size: human(size).into(),
                source: source.into(),
                live,
            });
        }
        rows.reverse();
        let count = rows.len();
        let live_count = rows.iter().filter(|r| r.live).count();
        let head: Vec<GzRow> = rows.iter().take(GZ_PAGE).cloned().collect();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = weak.upgrade() {
                let model = Rc::new(VecModel::from(head));
                ui.set_gz_rows(ModelRc::from(model.clone()));
                ui.set_gz_busy(false);
                ui.set_gz_open(true);
                ui.set_gz_can_more(count > GZ_PAGE);
                ui.set_gz_more_hint(if count > GZ_PAGE {
                    format!("已显示 {} / {count} 条", GZ_PAGE.min(count))
                } else {
                    format!("共 {count} 条")
                }
                .into());
                ui.set_gz_total(if total > 0 {
                    format!("共 {live_count} 项可复生 · {}", human(live_bytes))
                } else if count > 0 {
                    "记录都在，回收站里已经找不到了".to_string()
                } else {
                    "没有可复生的记录".into()
                }
                .into());
                GZ_STATE.with(|s| {
                    *s.borrow_mut() = Some(GzState { all: rows, model });
                });
            }
        });
    });
}
/// 首页建议量使用统一规则计划一次遍历去重，预算耗尽时只显示下界。
fn seed_cache(opts: &[CleanOption]) -> u64 {
    let total = clean::measure_options(opts, Duration::from_secs(2));
    if let Ok(mut cache) = sweep_cache().lock() { *cache = Some(total); }
    total
}

/// 清理期间那点动静：墨面按进度往上浸，八卦环一直转，水脉按相位真的在流。
fn start_sweep_motion(
    weak: slint::Weak<Shell>,
    p: Arc<progress::Progress>,
    done: Arc<AtomicBool>,
) {
    let timer = Rc::new(slint::Timer::default());
    let started = Instant::now();
    let timer_in = timer.clone();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(66), move || {
        let finished = done.load(Ordering::SeqCst);
        let snap = p.snapshot();
        if let Some(ui) = weak.upgrade() {
            if finished {
                ui.set_home_water(0.0);
                ui.set_home_phase(0.0);
                ui.set_home_spin(0.0);
            } else if ui.get_page() == PAGE_HOME {
                // 总量未知时也给一点水位，让人知道在动
                let denom = snap.total_bytes.max(snap.done_bytes);
                let level = if denom > 0 {
                    0.12 + 0.86 * (snap.done_bytes as f32 / denom as f32).clamp(0.0, 1.0)
                } else {
                    0.30
                };
                ui.set_home_water(level);
                // 旋转（9 秒一圈）与跑马灯（3 秒一程）原挂在 Slint 的 animation-tick() 上。
                // Slint 的依赖分析是静态的：绑定里只要出现 animation-tick()，整条绑定每帧失效
                // →整窗重绘，空闲也一样。改由这个 66 ms 定时器直接推 spin / phase，
                // ui 里不再留任何 animation-tick()。
                if ui.get_reduce_motion() {
                    ui.set_home_spin(0.0);
                    ui.set_home_phase(0.0);
                } else {
                    let t = started.elapsed().as_secs_f32();
                    ui.set_home_spin((t / 9.0 % 1.0) * 360.0);
                    ui.set_home_phase((t % 3.0) / 3.0);
                }

                // 水脉只给甲：别的读法不画，省一份几何
                if ui.get_home_mode() == 0 && !ui.get_reduce_motion() {
                    let flows = gauge::water(started.elapsed().as_secs_f32());
                    ui.set_home_flows(ModelRc::new(VecModel::from(flows)));
                } else if ui.get_home_flows().row_count() != 0 {
                    let empty: Vec<Flow> = Vec::new();
                    ui.set_home_flows(ModelRc::new(VecModel::from(empty)));
                }
            }
        }
        if finished {
            timer_in.stop();
        }
    });
}

// 呼吸：太极盘在 0.96–1.00 之间微颤，六秒一轮。只在首页跑，别的页不白烧 CPU。
// 步长 1 s（六息一轮）：0.96→1.00 只挪 4% 的透明度，6 步每步不到 1.3%，肉眼无阶梯感，
// 整窗重绘只要 1 Hz；空闲 CPU 从 250 ms 版的 5% 单核降到 ~1% 量级。
fn start_breath(weak: slint::Weak<Shell>) {
    const STEP_MS: u64 = 1000;
    const STEP_S: f32 = STEP_MS as f32 / 1000.0;
    let timer = Rc::new(slint::Timer::default());
    let tick = Rc::new(Cell::new(0.0f32));
    let timer_in = timer.clone();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(STEP_MS), move || {
        let _alive = &timer_in;
        tick.set(tick.get() + STEP_S);
        if let Some(ui) = weak.upgrade() {
            if ui.get_page() != 0 || ui.get_reduce_motion() {
                return;
            }
            let phase = (tick.get() / 6.0) % 1.0;
            let s = (phase * std::f32::consts::TAU).sin() * 0.5 + 0.5;
            ui.set_home_breath(0.96 + 0.04 * s);
        }
    });
}

// 托盘在别的线程上，拿不到窗口句柄；把弱引用挂在 UI 线程的 thread-local 里，
// 由托盘发一条「切到第几页」的请求，闭包回到 UI 线程再取。
thread_local! {
    static UI_HANDLE: std::cell::RefCell<Option<slint::Weak<Shell>>> =
        std::cell::RefCell::new(None);
    // 正在跑的那次拂拭的取消旗；点了「停止」就置 true，工作线程自己退场
    static CANCEL_FLAG: std::cell::RefCell<Option<Arc<AtomicBool>>> =
        std::cell::RefCell::new(None);
}

pub(crate) fn request_page(page: i32) {
    let _ = slint::invoke_from_event_loop(move || {
        UI_HANDLE.with(|h| {
            if let Some(w) = h.borrow().as_ref() {
                if let Some(ui) = w.upgrade() {
                    goto(&ui, page);
                    // 窗口可能已经被收进托盘，切页之后必须重新叫出来
                    let _ = ui.show();
                }
            }
        });
        // 再走一遍和托盘左键相同的还原路径，确保从隐藏状态也能显出来
        tray::show_main();
    });
}

fn option_id(option: CleanOption) -> String {
    if let CleanOption::Winapp2Item(id) = option { return format!("winapp2:{id:016x}"); }
    serde_json::to_value(option)
        .ok()
        .and_then(|value| value.as_str().map(str::to_string))
        .unwrap_or_default()
}

fn parse_option(name: &str) -> Option<CleanOption> {
    if let Some(raw) = name.strip_prefix("winapp2:") {
        let id = u64::from_str_radix(raw, 16).ok()?;
        return winapp2::rule_name(id).map(|_| CleanOption::Winapp2Item(id));
    }
    serde_json::from_value::<CleanOption>(serde_json::Value::String(name.to_string())).ok()
}

fn parse_ai_budget_ms(args: &[String]) -> Result<u64, String> {
    let Some(position) = args.iter().position(|arg| arg == "--budget-ms") else {
        return Ok(400);
    };
    let Some(raw) = args.get(position + 1).filter(|value| !value.starts_with("--")) else {
        return Err("--budget-ms requires a positive integer".to_string());
    };
    let budget = raw
        .parse::<u64>()
        .map_err(|_| "--budget-ms must be a positive integer".to_string())?;
    if budget == 0 {
        return Err("--budget-ms must be greater than zero".to_string());
    }
    Ok(budget)
}

/// Reject unknown flags before any command dispatch: a misspelled --dry-run
/// must never turn a preview request into a real cleanup.
fn validate_ai_arguments(args: &[String]) -> Result<(), String> {
    let Some(position) = args.iter().position(|arg| arg == "--ai") else {
        return Ok(());
    };
    if position != 1 {
        return Err("--ai cannot be combined with other commands".into());
    }
    let verb = args.get(2).map(String::as_str).unwrap_or("list");
    if !matches!(verb, "list" | "scan" | "clean") {
        return Err(format!("unknown verb: {verb}"));
    }
    let mut seen = std::collections::HashSet::new();
    let mut index = 3;
    while index < args.len() {
        let flag = args[index].as_str();
        let takes_value = match (verb, flag) {
            ("scan" | "clean", "--budget-ms") | ("clean", "--items") => true,
            ("clean", "--dry-run" | "--progress") => false,
            _ => return Err(format!("unexpected argument for {verb}: {flag}")),
        };
        if !seen.insert(flag) {
            return Err(format!("duplicate argument: {flag}"));
        }
        if takes_value {
            index += 1;
            if args.get(index).is_none_or(|value| value.starts_with('-')) {
                return Err(format!("{flag} requires a value"));
            }
        }
        index += 1;
    }
    Ok(())
}

/// 退出码：0 全清 / 3 部分失败 / 4 需要提权。
/// 4 的判定是「整批都是系统级项 + 没提权 + 一个字节都没清走」——
/// 这不是部分失败，调用方应当换提权方式重跑，而不是当成有进展重试。
fn ai_clean_exit_code(result: &clean::CleanResult, admin_batch: bool) -> i32 {
    let nothing_done = result.items_cleaned == 0 && result.bytes_freed == 0;
    if admin_batch && !clean::is_elevated() && nothing_done {
        return 4;
    }
    if result.skipped_locked > 0 || result.skipped_denied > 0
        || result.skipped_full > 0 || !result.errors.is_empty()
    {
        3
    } else {
        0
    }
}

fn ai_progress_json(snap: &progress::Snapshot, elapsed_ms: u128) -> serde_json::Value {
    let mut event = progress_json(snap, elapsed_ms);
    event["total_is_lower_bound"] = serde_json::Value::Bool(true);
    event
}

fn ai_argument_error(message: impl Into<String>) -> ! {
    emit_json_line(serde_json::json!({
        "event": "error",
        "error": message.into(),
    }));
    std::process::exit(2)
}

#[cfg(test)]
mod ai_protocol_tests {
    use super::{ai_clean_exit_code, clean, validate_ai_arguments};

    fn argv(arguments: &[&str]) -> Vec<String> {
        std::iter::once("dustless").chain(arguments.iter().copied())
            .map(str::to_owned).collect()
    }

    #[test]
    fn invalid_preview_flags_and_mixed_commands_are_rejected_before_dispatch() {
        for arguments in [
            vec!["--ai", "clean", "--items", "user_temp", "--dryrun"],
            vec!["--ai", "clean", "--items", "--dry-run"],
            vec!["--ai", "clean", "--items", "user_temp", "--items", "prefetch"],
            vec!["--ai", "scan", "--dry-run"],
            vec!["--ai", "list", "--progress"],
            vec!["--zidu-clean", "--ai", "list"],
        ] {
            assert!(validate_ai_arguments(&argv(&arguments)).is_err(), "{arguments:?}");
        }
    }

    #[test]
    fn documented_ai_commands_pass_argument_validation() {
        for arguments in [
            vec!["--ai"],
            vec!["--ai", "list"],
            vec!["--ai", "scan", "--budget-ms", "300"],
            vec!["--ai", "clean", "--items", "user_temp", "--dry-run"],
            vec!["--ai", "clean", "--items", "user_temp", "--progress"],
        ] {
            assert!(validate_ai_arguments(&argv(&arguments)).is_ok(), "{arguments:?}");
        }
    }

    #[test]
    fn scan_measurement_reports_truncation_instead_of_silently_smaller_numbers() {
        // 零预算 = 截止时刻就是现在：一项都不能量，结果必须是 0 且 complete=false（→ truncated:true）。
        let (bytes, complete) =
            clean::measure_within_report(clean::CleanOption::UserTemp, std::time::Duration::ZERO);
        assert_eq!(bytes, 0);
        assert!(!complete);
        // 危险项清单不允许被 --ai clean 放行：这里锁死哪些项属于「必须人工确认」。
        for option in [clean::CleanOption::RecycleBin, clean::CleanOption::RestorePoints, clean::CleanOption::Hibernation, clean::CleanOption::SystemLeftovers] {
            assert!(option.danger(), "{option:?}");
        }
        for option in [clean::CleanOption::UserTemp, clean::CleanOption::Prefetch, clean::CleanOption::Defender] {
            assert!(!option.danger(), "{option:?}");
        }
    }

    #[test]
    fn skipped_cleanup_items_are_partial_failure() {
        let mut result = clean::CleanResult::new();
        assert_eq!(ai_clean_exit_code(&result, false), 0);
        result.skipped_denied = 1;
        // Access denied alone does not prove that elevation will solve it.
        assert_eq!(ai_clean_exit_code(&result, false), 3);
        result.skipped_denied = 0;
        result.skipped_locked = 1;
        assert_eq!(ai_clean_exit_code(&result, false), 3);
        result.skipped_locked = 0;
        result.skipped_full = 1;
        assert_eq!(ai_clean_exit_code(&result, false), 3);
    }

    #[test]
    fn admin_batch_that_cleaned_nothing_reports_needs_elevation() {
        // 整批系统级项 + 没清走任何字节 = 需要提权，而不是部分失败。
        let mut result = clean::CleanResult::new();
        result.skipped_denied = 7;
        let admin_batch = true;
        let expected = if clean::is_elevated() { 3 } else { 4 };
        assert_eq!(ai_clean_exit_code(&result, admin_batch), expected);
        // 清走了一部分就不改判：部分成功仍然是 3。
        result.bytes_freed = 1;
        result.items_cleaned = 1;
        assert_eq!(ai_clean_exit_code(&result, admin_batch), 3);
        // 混合批次（含用户级项）即便全被拒也只是部分失败。
        result.bytes_freed = 0;
        result.items_cleaned = 0;
        assert_eq!(ai_clean_exit_code(&result, false), 3);
    }
}

#[cfg(test)]
mod zidu_rule_selection_tests {
    use super::{
        all_options, select_visible_rule_keys, toggle_rule_key, visible_rule_keys, winapp2_cat,
        CleanOption,
    };
    use std::collections::HashMap;

    fn options() -> Vec<CleanOption> {
        vec![
            CleanOption::Prefetch,
            CleanOption::Winapp2,
            CleanOption::Winapp2Windows,
            CleanOption::Winapp2Browser,
            CleanOption::RecycleBin,
            CleanOption::RestorePoints,
            CleanOption::Hibernation,
            CleanOption::Winapp2Apps,
            CleanOption::Winapp2Tools,
            CleanOption::Winapp2Other,
        ]
    }

    #[test]
    fn changing_category_keeps_global_selection_keys() {
        let all = options();
        let windows_id = super::option_id(all[2]);
        let browser_id = super::option_id(all[3]);
        let mut checks = HashMap::from([(windows_id.clone(), true), (browser_id.clone(), false)]);
        let windows = visible_rule_keys(&all, 1);
        assert_eq!(windows, vec![2]);
        assert_eq!(checks.get(&windows_id), Some(&true));

        let browser = visible_rule_keys(&all, 2);
        assert_eq!(browser, vec![3]);
        assert_eq!(checks.get(&windows_id), Some(&true));
        assert_eq!(checks.get(&browser_id), Some(&false));

        assert_eq!(visible_rule_keys(&all, 0), (0..all.len() as i32).collect::<Vec<_>>());
        assert_eq!(checks.get(&windows_id), Some(&true));
    }

    #[test]
    fn all_five_real_categories_filter_to_their_own_stable_keys() {
        let all = options();
        let category_options = [
            CleanOption::Winapp2Windows,
            CleanOption::Winapp2Browser,
            CleanOption::Winapp2Apps,
            CleanOption::Winapp2Tools,
            CleanOption::Winapp2Other,
        ];
        let mut seen = std::collections::HashSet::new();
        for (category, expected) in (1..=5).zip(category_options) {
            let keys = visible_rule_keys(&all, category);
            assert!(!keys.is_empty(), "category {category} has no entries");
            for key in &keys {
                let option = all.get(*key as usize).expect("visible key is in all_options");
                assert_eq!(winapp2_cat(*option), category, "category key {key}");
                assert_eq!(*option, expected, "category {category} maps to its expected option");
                assert!(seen.insert(*key), "key {key} appears in more than one category");
            }
            assert!(all.iter().any(|option| *option == expected));
        }
        assert_eq!(seen.len(), category_options.len());
        assert_eq!(visible_rule_keys(&all, 0), (0..all.len() as i32).collect::<Vec<_>>());
    }

    #[test]
    fn category_changes_keep_real_global_selection_state() {
        let all = options();
        let windows = visible_rule_keys(&all, 1);
        let browser = visible_rule_keys(&all, 2);
        let window_key = *windows.first().expect("Windows category key");
        let browser_key = *browser.first().expect("Browser category key");
        let window_id = super::option_id(all[window_key as usize]);
        let browser_id = super::option_id(all[browser_key as usize]);
        let mut checks = HashMap::from([(window_id.clone(), true), (browser_id.clone(), false)]);

        assert!(visible_rule_keys(&all, 4)
            .iter()
            .all(|key| winapp2_cat(all[*key as usize]) == 4));
        assert_eq!(checks.get(&window_id), Some(&true));
        assert_eq!(checks.get(&browser_id), Some(&false));
        assert_ne!(window_key, browser_key);
        assert_eq!(winapp2_cat(all[window_key as usize]), 1);
        assert_eq!(winapp2_cat(all[browser_key as usize]), 2);
    }

    #[test]
    fn toggling_aggregate_and_a_category_is_mutually_exclusive() {
        let all = options();
        let mut checks = HashMap::new();
        let category_id = super::option_id(all[3]);
        let aggregate_id = super::option_id(all[1]);
        toggle_rule_key(&all, &mut checks, &category_id);
        assert_eq!(checks.get(&category_id), Some(&true));
        assert_eq!(checks.get(&aggregate_id), Some(&false));

        toggle_rule_key(&all, &mut checks, &aggregate_id);
        assert_eq!(checks.get(&aggregate_id), Some(&true));
        assert_eq!(checks.get(&super::option_id(all[2])), Some(&false));
        assert_eq!(checks.get(&category_id), Some(&false));
    }

    #[test]
    fn desktop_rules_exclude_legacy_aggregate_and_reject_stale_selection() {
        let all = super::zidu_options();
        assert!(!all.contains(&CleanOption::Winapp2));
        assert!(!super::all_options().contains(&CleanOption::Winapp2));
        assert!(!super::default_checked(CleanOption::Winapp2));
        let mut checks = HashMap::new();
        toggle_rule_key(&all, &mut checks, &super::option_id(CleanOption::Winapp2));
        assert!(checks.is_empty());
        let mut ids = std::collections::HashSet::new();
        for option in &all {
            assert!(ids.insert(super::option_id(*option)));
        }
    }

    #[test]
    fn invalid_rule_keys_do_not_panic_or_change_selection_state() {
        let all = all_options();
        let mut checks = HashMap::from([("windows".to_string(), true), ("browser".to_string(), false)]);
        let before = checks.clone();
        toggle_rule_key(&all, &mut checks, "bad-id");
        assert_eq!(checks, before);
    }

    #[test]
    fn visible_bulk_toggle_preserves_hidden_and_nonselectable_items() {
        let all = options();
        let mut checks = all.iter().copied().map(|o| (super::option_id(o), false)).collect::<HashMap<_, _>>();
        checks.insert(super::option_id(all[3]), true);
        checks.insert(super::option_id(all[4]), true);

        select_visible_rule_keys(&all, &mut checks, 1, false);
        assert_eq!(checks.get(&super::option_id(all[0])), Some(&false));
        assert_eq!(checks.get(&super::option_id(all[1])), Some(&false));
        assert_eq!(checks.get(&super::option_id(all[2])), Some(&true));
        assert_eq!(checks.get(&super::option_id(all[3])), Some(&true));
        assert_eq!(checks.get(&super::option_id(all[4])), Some(&true));

        select_visible_rule_keys(&all, &mut checks, 1, false);
        assert_eq!(checks.get(&super::option_id(all[2])), Some(&false));
        assert_eq!(checks.get(&super::option_id(all[3])), Some(&true));
        assert_eq!(checks.get(&super::option_id(all[4])), Some(&true));
    }
}

/// 用 Slint 的软件渲染器，而不是默认的 femtovg/GL 后端。
/// 实测（本机 release-fast，同尺寸）：GL 后端的工作集随窗口尺寸涨——960×620 132MB、1200×800 148MB、
/// 1600×1000 169MB（私有 67MB）；软件渲染只要 35–42MB（私有 17–21MB）、线程 14–15、句柄 265–279。
/// 必须在第一次创建窗口（Shell::new）之前调；只能选一次。
fn select_software_renderer() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if let Err(error) = slint::BackendSelector::new().renderer_name("software".into()).select() {
            eprintln!("software renderer unavailable, falling back to default: {error}");
        }
    });
}

fn main() -> Result<(), slint::PlatformError> {
    let args: Vec<String> = std::env::args().collect();
    // --version / -V：必须开窗之前就答话并退出。
    // 旧版没有这个分支，参数被忽略，进程照样进事件循环 → 一条 `--version` 能卡住十秒
    // 还被外部当成超时（实测 E:\zz-bench\b-version.log 0 字节 + TIMEOUT(10s)）。
    if args.iter().any(|a| a == "--version" || a == "-V" || a == "-v") {
        if args.iter().any(|a| a == "--json") {
            emit_json_line(serde_json::json!({
                "event": "version",
                "ok": true,
                "name": "Dustless",
                "channel": "native",
                "version": env!("CARGO_PKG_VERSION"),
            }));
        } else {
            println!("Dustless {} · native", env!("CARGO_PKG_VERSION"));
        }
        return Ok(());
    }
    // --move-check <目录> [--move-root <根>]：把搬迁页「检查」这一步搬进命令行。
    // 界面上的检查是开线程 + 回填三格，看不见结论；这里给同一份 check() 一个能进日志的答案。
    if let Some(pos) = args.iter().position(|a| a == "--move-check") {
        let Some(raw) = args.get(pos + 1).filter(|p| !p.starts_with("--")) else {
            emit_json_line(
                serde_json::json!({"event": "move-check", "ok": false, "error": "missing source"}),
            );
            std::process::exit(2);
        };
        let root = args
            .iter()
            .position(|a| a == "--move-root")
            .and_then(|j| args.get(j + 1))
            .cloned()
            .unwrap_or_default();
        let chk = move_engine2::ui::check(raw, &root);
        emit_json_line(serde_json::json!({
            "event": "move-check",
            "ok": chk.ok,
            "name": chk.name,
            "path": chk.path,
            "size": chk.size,
            "busy": chk.busy,
            "hint": chk.hint,
            "verify": chk.verify,
        }));
        return Ok(());
    }
    validate_ai_arguments(&args).unwrap_or_else(|error| ai_argument_error(error));
    if let Some(code) = product_check::cli(&args) {
        std::process::exit(code);
    }
    // 自更新：--update-check 只查（输出 JSON）；--update-apply 下载、校验后原地替换自身。
    if args.iter().any(|a| a == "--update-check") {
        match update::check() {
            Ok(info) => {
                emit_json_line(info.to_json());
                return Ok(());
            }
            Err(error) => {
                emit_json_line(
                    serde_json::json!({"event": "update", "ok": false, "error": error}),
                );
                std::process::exit(3);
            }
        }
    }
    // 首页那行「预计可清理」的估算口径，单开一个入口给机器验：
    // 界面里是后台线程跑同一个函数（start_sweep_estimate），这里只是把它变成可复跑的命令。
    if args.iter().any(|a| a == "--sweep-estimate") {
        let budget = args
            .iter()
            .position(|a| a == "--budget-ms")
            .and_then(|i| args.get(i + 1))
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(2500);
        let options = sweep_options();
        let started = std::time::Instant::now();
        let bytes = clean::measure_options(&options, std::time::Duration::from_millis(budget));
        emit_json_line(serde_json::json!({
            "event": "sweep-estimate",
            "ok": true,
            "bytes": bytes,
            "human": human(bytes),
            "budget_ms": budget,
            "elapsed_ms": started.elapsed().as_millis() as u64,
            "options": options.iter().map(|o| format!("{o:?}")).collect::<Vec<_>>(),
            "note": "预算到点就是下界，不是完整值",
        }));
        return Ok(());
    }
    if args.iter().any(|a| a == "--update-apply") {
        match update::apply() {
            Ok(applied) => {
                emit_json_line(serde_json::json!({
                    "event": "update",
                    "ok": true,
                    "applied": true,
                    "from": applied.from,
                    "to": applied.to,
                    "exe": applied.exe.to_string_lossy(),
                    "bytes": applied.bytes,
                    "proxy_used": applied.proxy_used,
                }));
                return Ok(());
            }
            Err(error) => {
                emit_json_line(serde_json::json!({
                    "event": "update",
                    "ok": false,
                    "applied": false,
                    "error": error
                }));
                std::process::exit(3);
            }
        }
    }
    if let Some(pos) = args.iter().position(|a| a == "--restore-i") {
        let Some(raw) = args.get(pos + 1).filter(|p| !p.starts_with("--")) else {
            emit_json_line(serde_json::json!({"event": "restore", "ok": false, "error": "missing path"}));
            std::process::exit(2);
        };
        match undo::restore_record(std::path::Path::new(raw)) {
            Ok((path, bytes)) => {
                emit_json_line(serde_json::json!({"event": "restore", "ok": true, "path": path, "bytes": bytes}));
                return Ok(());
            }
            Err(error) => {
                emit_json_line(serde_json::json!({"event": "restore", "ok": false, "error": error}));
                std::process::exit(3);
            }
        }
    }
    // 自检入口：--zidu-add <dir> / --zidu-scan / --zidu-clean 走一遍自定路径
    if std::env::args().any(|a| a == "--zidu-add") {
        let args: Vec<String> = std::env::args().collect();
        if let Some(pos) = args.iter().position(|a| a == "--zidu-add") {
            if let Some(dir) = args.get(pos + 1) {
                let mut list = custom_paths::load();
                let cp = custom_paths::CustomPath::new(dir.clone(), "dir");
                match custom_paths::validate_path(&cp) {
                    Ok(()) => {
                        if !custom_paths::push_unique(&mut list, cp) {
                            out_line!("zidu-add dup {} total={}", dir, list.len());
                        } else {
                            let _ = custom_paths::save(&list);
                            out_line!("zidu-add ok {} total={}", dir, list.len());
                        }
                    }
                    Err(e) => out_line!("zidu-add reject {e}"),
                }
                return Ok(());
            }
        }
    }
    if std::env::args().any(|a| a == "--zidu-scan") {
        let list = custom_paths::load();
        let r = custom_paths::scan(&list, Duration::from_secs(60));
        out_line!(
            "zidu-scan paths={} items={} bytes={} skipped={:?}",
            list.len(),
            r.items.len(),
            r.total_bytes,
            r.skipped
        );
        for it in r.items.iter().take(12) {
            out_line!("  {} {}", it.bytes, it.path);
        }
        return Ok(());
    }
    if std::env::args().any(|a| a == "--zidu-clean") {
        let args: Vec<String> = std::env::args().collect();
        let show_progress = args.iter().any(|a| a == "--progress");
        let list = custom_paths::load();
        manifest::set_source("自度");
        file_cleanup::clear_locked_sample();
        // 先量一遍给分母：校准脚本要拿 done/total 判 30% 那一刻。
        let report = if show_progress {
            Some(custom_paths::scan(&list, Duration::from_secs(60)))
        } else {
            None
        };
        let started = Instant::now();
        let bus = progress::Progress::new();
        if let Some(report) = &report {
            bus.set_total(report.total_bytes);
            // 整目录回收是一次动作，通配路径才逐文件计数。
            let actions = if report.skipped.is_empty() {
                list.iter().zip(&report.items).map(|(cp, item)| {
                    if cp.kind == "dir" && cp.patterns.is_empty() { 1 } else { item.files }
                }).sum()
            } else { 0 };
            bus.set_total_items(actions);
            bus.set_stage("删除");
        }
        let writer = if show_progress {
            let stop = Arc::new(AtomicBool::new(false));
            let stop_writer = stop.clone();
            let bus_writer = bus.clone();
            Some((
                std::thread::spawn(move || {
                    while !stop_writer.load(Ordering::SeqCst) {
                        emit_json_line(progress_json(
                            &bus_writer.snapshot(),
                            started.elapsed().as_millis(),
                        ));
                        std::thread::sleep(Duration::from_millis(250));
                    }
                }),
                stop,
            ))
        } else {
            None
        };
        let progress = Some(bus.clone());
        // 挂死兜底：实测出现过清理卡在系统调用里、6 分钟没有任何进展也没有输出。
        // 看门狗只在「连续 N 秒没有一次进展 + 进程 CPU 时间也不涨」时才动手，
        // 慢盘上的长单步不会被误杀；命中时已完成的条目都已写进 last-clean.tsv。
        // 阈值默认 180 s，可用 DUSTLESS_STALL_SECS 覆盖（实测与排障时不必等三分钟）。
        let stall_limit = std::env::var("DUSTLESS_STALL_SECS")
            .ok()
            .and_then(|value| value.trim().parse::<u64>().ok())
            .filter(|secs| *secs > 0)
            .map(Duration::from_secs)
            .unwrap_or(Duration::from_secs(180));
        let stall_watch = bus.spawn_stall_watch(stall_limit, |stalled| {
            eprintln!(
                "zidu-clean stall: 连续 {} 秒没有任何进展，进程 CPU 时间也不再增长；\
                 清理卡在系统调用里（多半是回收站的模态等待）。已完成的条目已写入清单，退出码 3。",
                stalled.as_secs()
            );
            std::process::exit(3);
        });
        // 仅测试用钩子：模拟「清理卡在系统调用里」——不产生 tick、也不吃 CPU，
        // 用来验证看门狗在真的挂死时会动手（否则只能证明它不误杀）。
        // 不设该变量即完全不生效；用法见 docs/DESTRUCTIVE-20261221.md 的 K5 轮次。
        if let Some(ms) = std::env::var("DUSTLESS_TEST_STALL_MS")
            .ok()
            .and_then(|value| value.trim().parse::<u64>().ok())
        {
            std::thread::sleep(Duration::from_millis(ms));
        }
        let outcome = custom_paths::clean_with(&list, progress);
        drop(stall_watch);
        manifest::flush();
        if let Some((writer, stop)) = writer {
            stop.store(true, Ordering::SeqCst);
            let _ = writer.join();
        }
        match outcome {
            Ok(r) => {
                let owners = if r.locked > 0 {
                    clean::locked_owners()
                } else {
                    Vec::new()
                };
                if show_progress {
                    let scanned = report
                        .as_ref()
                        .map(|s| (s.total_bytes, s.total_files))
                        .unwrap_or((0, 0));
                    emit_json_line(serde_json::json!({
                        "event": "done",
                        "t_ms": started.elapsed().as_millis() as u64,
                        "moved": r.moved,
                        "bytes": r.bytes,
                        "failed": r.failed.len(),
                        "locked": r.locked,
                        "locked_owners": owners,
                        "scanned_bytes": scanned.0,
                        "scanned_files": scanned.1,
                    }));
                } else {
                    out_line!(
                        "zidu-clean moved={} bytes={} locked={} locked_owners={:?} failed={:?}",
                        r.moved,
                        r.bytes,
                        r.locked,
                        owners,
                        r.failed
                    );
                }
            }
            Err(e) => {
                if show_progress {
                    emit_json_line(serde_json::json!({"event": "error", "error": e}));
                } else {
                    out_line!("zidu-clean error {e}");
                }
            }
        }
        return Ok(());
    }
    // 体检 / 搬迁 2 的命令行入口。同样要放在单实例检查之前：
    // 主程序开着时这两条命令拿不到锁，会静默什么都不做。
    {
        let argv: Vec<String> = std::env::args().collect();
        if bench_tax::cli(&argv) {
            return Ok(());
        }
        if health::health_cli(&argv) {
            return Ok(());
        }
        if health::move2_cli(&argv) {
            return Ok(());
        }
    }

    // ── AI 接口：机器可读、固定退出码、能报预计时间 ──
    // 退出码约定：0 成功 / 2 参数错 / 3 部分失败（有占用或拒绝）/ 4 需要提权。
    // 4 的触发：--ai clean 的整批项都属系统级目录（CleanOption::needs_admin）、当前进程未提权
    // → 在动任何目录之前直接产出唯一一条
    // {"event":"error","code":4,"reason":"elevation_required",...}，进程退出 4，不试删（见 clean 分支）。
    // 混合批（含用户级项）照常执行，删掉一部分或全部失败都走 3 / 0，不提权也不改判。
    // 危险项（danger()：还原点 / 休眠文件 / 回收站 / 系统残留）在 clean 分支一律 exit 2 拒绝。
    // 只输出 JSON 到 stdout，不输出人类寒暄——调用方是程序，不是人。
    if let Some(position) = std::env::args().position(|a| a == "--ai") {
        let args: Vec<String> = std::env::args().collect();
        let verb = args.get(position + 1).map(String::as_str).unwrap_or("list");
        let flag = |name: &str| -> Option<String> {
            args.iter()
                .position(|a| a == name)
                .and_then(|p| args.get(p + 1))
                .cloned()
        };
        match verb {
            "list" => {
                let _ = winapp2::catalog();
                let options: Vec<_> = all_options().into_iter().chain(zidu_options()).collect();
                let items: Vec<serde_json::Value> = options
                    .iter()
                    .map(|option| {
                        serde_json::json!({
                            "id": option_id(*option),
                            "label": match option {
                                CleanOption::Winapp2Item(id) => winapp2::rule_name(*id).unwrap_or(option.label()),
                                _ => option.label(),
                            },
                            "danger": option.danger(),
                            "permanent": option.permanent(),
                        })
                    })
                    .collect();
                out_line!(
                    "{}",
                    serde_json::json!({
                        "tool": "dustless",
                        "version": env!("CARGO_PKG_VERSION"),
                        "verbs": ["list", "scan", "clean"],
                        "items": items,
                    })
                );
            }
            "scan" => {
                // --budget-ms 现在是整条 scan 的总墙钟预算：所有项共享同一个截止时刻。
                // 以前的写法是每项各拿一份完整预算（20 项 × 200 ms + Winapp2 规则挂载 ≈ 26 s），
                // 调用方按 budget_ms 设超时会被误杀。量不完的项 bytes 只是下界，逐项标 truncated。
                let budget = parse_ai_budget_ms(&args).unwrap_or_else(|error| ai_argument_error(error));
                let started = std::time::Instant::now();
                let deadline = started + std::time::Duration::from_millis(budget);
                let mut rows = Vec::new();
                let mut total = 0u64;
                let mut budget_exhausted = false;
                let mut any_truncated = false;
                for option in clean::quick_options() {
                    let remaining = deadline.saturating_duration_since(std::time::Instant::now());
                    let (bytes, complete) = if remaining.is_zero() {
                        // 预算已用尽：不再进这一项（不进目录、也不挂规则库），如实报 0 + truncated。
                        budget_exhausted = true;
                        (0, false)
                    } else {
                        clean::measure_within_report(*option, remaining)
                    };
                    if !complete {
                        any_truncated = true;
                    }
                    if std::time::Instant::now() >= deadline {
                        budget_exhausted = true;
                    }
                    total += bytes;
                    // 件数这时还不知道，按 64 KB 中位估。预测一律标低置信并写明依据，
                    // 不把实验室系数伪装成实测值（论文 7.7 的条件二）。
                    let est_files = bytes / 65_536;
                    rows.push(serde_json::json!({
                        "id": option_id(*option),
                        "label": option.label(),
                        "bytes": bytes,
                        "est_files": est_files,
                        "predicted_ms": (est_files as f64 * 3.1).round() as u64,
                        "confidence": "low",
                        "basis": "3.1 ms/件（逐件进回收站，4000 件实测中位）",
                        "truncated": !complete,
                    }));
                }
                out_line!(
                    "{}",
                    serde_json::json!({
                        "event": "scan",
                        "total_bytes": total,
                        "budget_ms": budget,
                        "elapsed_ms": started.elapsed().as_millis() as u64,
                        "budget_exhausted": budget_exhausted,
                        "truncated": any_truncated,
                        "items": rows,
                    })
                );
            }
            "clean" => {
                let Some(list) = flag("--items") else {
                    ai_argument_error("missing --items");
                };
                let mut options = Vec::new();
                for name in list.split(',').filter(|part| !part.is_empty()) {
                    match parse_option(name) {
                        Some(option) if !options.contains(&option) => options.push(option),
                        Some(_) => {}
                        None => ai_argument_error(format!("unknown item: {name}")),
                    }
                }
                if options.is_empty() {
                    ai_argument_error("--items is empty");
                }
                if options.contains(&CleanOption::Winapp2)
                    && options.iter().any(|option| winapp2_cat(*option) > 0)
                {
                    ai_argument_error("winapp2 cannot be combined with its categories");
                }
                // 危险项（还原点 / 休眠文件 / 回收站 / 系统残留）在图形界面里必须由人当场确认，
                // `clean.rs` 的 is_dangerous() 也写明「自动清理一律跳过」。命令行没有确认通道，
                // 一律拒绝（exit 2），--dry-run 也不放行，免得调用方把「预览」当擦边通道。
                let dangerous: Vec<String> = options
                    .iter()
                    .copied()
                    .filter(|option| option.danger())
                    .map(option_id)
                    .collect();
                if !dangerous.is_empty() {
                    ai_argument_error(format!(
                        "refused: dangerous item requires interactive confirmation: {}",
                        dangerous.join(",")
                    ));
                }
                let dry_run = args.iter().any(|a| a == "--dry-run");
                let dry_budget = parse_ai_budget_ms(&args).unwrap_or_else(|error| ai_argument_error(error));
                if dry_run {
                    let rows: Vec<serde_json::Value> = options
                        .iter()
                        .map(|option| {
                            let bytes = clean::measure_within(
                                *option,
                                std::time::Duration::from_millis(dry_budget),
                            );
                            serde_json::json!({
                                "id": option_id(*option),
                                "would_free": bytes,
                            })
                        })
                        .collect();
                    out_line!(
                        "{}",
                        serde_json::json!({"event": "dry-run", "items": rows})
                    );
                    return Ok(());
                }
                let show_progress = args.iter().any(|a| a == "--progress");
                // 整批都是系统级项、当前又没提权：在动任何目录之前就报 exit 4。
                // 以前是「先试着删，删到 0 字节才算需要提权」——非提权下个别项其实删得掉一部分
                // （实测 defender 历史 77,824 B、prefetch 4,096 B，都会静默「部分成功」），
                // 调用方拿不到「请提权」的信号，系统目录还被动过了。现在直接告诉调用方去提权，
                // 整批原样重跑，不留半截。
                let admin_batch = options.iter().all(|option| option.needs_admin());
                if admin_batch && !clean::is_elevated() {
                    emit_json_line(serde_json::json!({
                        "event": "error",
                        "code": 4,
                        "reason": "elevation_required",
                        "error": "整批项都是系统级目录、当前未提权，没有清理任何内容",
                        "items": options.iter().map(|option| option_id(*option)).collect::<Vec<_>>(),
                        "elevated": false,
                        "skipped_denied": 0,
                        "skipped_locked": 0,
                        "errors": 0,
                    }));
                    std::process::exit(4);
                }
                let started = std::time::Instant::now();
                let result = if show_progress {
                    // 分母只能先预算一遍；量不完就按已清字节走，NDJSON 里标明这是下限。
                    let bus = progress::Progress::new();
                    let total = clean::measure_options(
                        &options,
                        std::time::Duration::from_millis(dry_budget),
                    );
                    bus.set_total(total);
                    bus.set_stage("删除");
                    let stop = std::sync::Arc::new(AtomicBool::new(false));
                    let stop_writer = stop.clone();
                    let bus_writer = bus.clone();
                    let writer = std::thread::spawn(move || {
                        while !stop_writer.load(Ordering::SeqCst) {
                            emit_json_line(ai_progress_json(
                                &bus_writer.snapshot(),
                                started.elapsed().as_millis(),
                            ));
                            std::thread::sleep(Duration::from_millis(250));
                        }
                    });
                    let result = clean::run_with(&options, bus.clone());
                    stop.store(true, Ordering::SeqCst);
                    let _ = writer.join();
                    emit_json_line(ai_progress_json(&bus.snapshot(), started.elapsed().as_millis()));
                    result
                } else {
                    clean::run(&options)
                };
                let exit_code = ai_clean_exit_code(&result, admin_batch);
                // 走回收站时盘面差是 0：文件只是搬进 $R，没释放。只报 freed_bytes 会让调用方
                // 以为「一件没清」。所以三栏分开：processable_bytes 是成功处理的体积，
                // freed_bytes 是盘面实测释放，channel 说明这批实际走了哪条通道。
                // channel 只认实况计数：配置写着「缓存直接删」，外壳或过滤驱动仍可能把 unlink
                // 改道进 $R（本机实测：Explorer 目录里删 24 MB，回收站 +25.1 MB、盘面 0）。
                let cleaned_items = result.items_cleaned;
                let recycled = result.recycled_items;
                let channel = if recycled == 0 {
                    "direct"
                } else if recycled >= cleaned_items {
                    "recycle"
                } else {
                    "mixed"
                };
                emit_json_line(serde_json::json!({
                    "event": "done",
                    "freed_bytes": result.bytes_freed,
                    "processable_bytes": result.bytes_processed,
                    "items_cleaned": result.items_cleaned,
                    "recycled_items": result.recycled_items,
                    "channel": channel,
                    "elapsed_ms": started.elapsed().as_millis() as u64,
                    "errors": result.errors.len(),
                    "skipped_locked": result.skipped_locked,
                    "locked_owners": if result.skipped_locked > 0 {
                        clean::locked_owners()
                    } else {
                        Vec::new()
                    },
                    "skipped_denied": result.skipped_denied,
                    "skipped_full": result.skipped_full,
                    "total_is_lower_bound": show_progress,
                    "exit_code": exit_code,
                }));
                std::process::exit(exit_code);
            }
            _ => {
                emit_json_line(serde_json::json!({"error": format!("unknown verb {verb}"), "verbs": ["list", "scan", "clean"]}));
                std::process::exit(2);
            }
        }
        return Ok(());
    }

    // 规则库分类报告：--winapp2-report [--measure] [--json]
    // 只读，不删任何东西。--measure 才会真遍历目录量体积（每类 30 秒预算）。
    if std::env::args().any(|a| a == "--winapp2-report") {
        let args: Vec<String> = std::env::args().collect();
        let score = args.iter().any(|a| a == "--measure");
        let as_json = args.iter().any(|a| a == "--json");
        let stats = winapp2::report(score, std::time::Duration::from_secs(30));
        let mut total_rules = 0usize;
        let mut total_bytes = 0u64;
        if as_json {
            let rows: Vec<String> = stats
                .iter()
                .map(|s| {
                    total_rules += s.rules;
                    total_bytes += s.bytes;
                    format!(
                        "{{\"group\":{},\"name\":\"{}\",\"entries\":{},\"detected\":{},\"rules\":{},\"usable\":{},\"bytes\":{},\"safe\":{},\"optional\":{},\"caution\":{}}}",
                        s.group, s.name, s.entries, s.detected, s.rules, s.usable, s.bytes,
                        s.tier_counts[0], s.tier_counts[1], s.tier_counts[2]
                    )
                })
                .collect();
            out_line!(
                "{{\"measured\":{},\"total_rules\":{},\"total_bytes\":{},\"groups\":[{}]}}",
                score,
                total_rules,
                total_bytes,
                rows.join(",")
            );
        } else {
            out_line!(
                "{:<8} {:>6} {:>6} {:>6} {:>6} {:>12} {:>10}",
                "大类", "条目", "本机", "规则", "可挂", "可清", "安全/可选/慎"
            );
            for s in &stats {
                total_rules += s.rules;
                total_bytes += s.bytes;
                let size = if score {
                    format!("{:.1} MB", s.bytes as f64 / 1_048_576.0)
                } else {
                    "—".to_string()
                };
                out_line!(
                    "{:<8} {:>6} {:>6} {:>6} {:>6} {:>12} {:>10}",
                    s.name,
                    s.entries,
                    s.detected,
                    s.rules,
                    s.usable,
                    size,
                    format!(
                        "{}/{}/{}",
                        s.tier_counts[0], s.tier_counts[1], s.tier_counts[2]
                    )
                );
            }
            out_line!(
                "合计 {} 条规则{}",
                total_rules,
                if score {
                    format!("，{:.1} MB", total_bytes as f64 / 1_048_576.0)
                } else {
                    String::new()
                }
            );
        }
        return Ok(());
    }

    // 清理日志自检：--cleanlog-test <目录> 把该目录整个清掉，并落一份日志。
    // 只用于验证「删除 → 记账 → 落盘」这条链，目标目录由调用方给，不碰系统缓存。
    if let Some(position) = std::env::args().position(|a| a == "--cleanlog-test") {
        let args: Vec<String> = std::env::args().collect();
        let Some(target) = args.get(position + 1) else {
            // 缺参是参数错，按契约 exit 2。原来这里 return Ok(()) → exit 0，
            // 于是脚本把「用法提示」当成「跑成功了」。2026-12-25 自检表里就是这么误导的。
            out_line!("用法: --cleanlog-test <目录>");
            std::process::exit(2);
        };
        let started = cleanlog::epoch_secs();
        // 自检也是一次清理，必须自己开一批。不写 `#batch` 的话，「最后一批」会横跨
        // 上一次真实清理与本轮自检，撤回时把历史条目一起算进去（0.25.9 实测：
        // irrecoverable=36 全是几小时前临时夹具的残留）。来源写「自检」，不冒充涤除/自度。
        manifest::set_source("自检");
        let pattern = args
            .iter()
            .position(|a| a == "--pattern")
            .and_then(|p| args.get(p + 1))
            .cloned();
        let mut plan = file_cleanup::CleanupPlan::default();
        match pattern {
            // 给 pattern 时走「部分命中」：目录里没命中的文件必须原样留着，
            // 这条路径用逐件删除，正好验证 recycle / direct 两种通道的记账。
            Some(pattern) => plan.add_rule(
                std::path::Path::new(target),
                file_cleanup::FileFilter::Pattern(pattern),
                true,
                false,
                false,
            ),
            None => plan.add_folder(std::path::Path::new(target)),
        }
        let result = plan.run();
        let failed = result.skipped_locked
            + result.skipped_denied
            + result.skipped_full
            + result.errors.len() as u64;
        let items = cleanlog::len();
        match cleanlog::flush(started, result.bytes_freed, failed) {
            Some(path) => out_line!(
                "日志 {} freed={} errors={} items={}",
                path.display(),
                result.bytes_freed,
                result.errors.len(),
                items
            ),
            None => out_line!(
                "日志未落盘 freed={} errors={}",
                result.bytes_freed,
                result.errors.len()
            ),
        }
        return Ok(());
    }

    // 自检入口：--rb-test <日志> 只清回收站，验证「量」与「清」是同一个数。
    // 放在单实例检查之前，否则主实例开着时这条命令拿不到锁、什么都不做。
    if std::env::args().any(|a| a == "--rb-test") {
        let args: Vec<String> = std::env::args().collect();
        let log = args
            .iter()
            .position(|a| a == "--rb-test")
            .and_then(|p| args.get(p + 1).cloned())
            .unwrap_or_else(|| "rb-test.log".to_string());
        let before = clean::recycle_bin_size();
        let r = clean::run(&[CleanOption::RecycleBin]);
        let after = clean::recycle_bin_size();
        let out = format!(
            "before={} freed={} after={} errors={:?} locked={} denied={}\n",
            before, r.bytes_freed, after, r.errors, r.skipped_locked, r.skipped_denied
        );
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log)
        {
            use std::io::Write;
            let _ = f.write_all(out.as_bytes());
        }
        return Ok(());
    }

    // 自检入口：--purge-test <目录> [日志文件] 只测并行删除的吞吐。
    // 以前缺参时安静地 exit 0、一个字都不打（目录是空串，read_dir 失败被 `continue` 吞掉），
    // 自动化会把「什么都没测」当成通过。现在缺参 exit 2 并打用法，结果同时打 stdout。
    if std::env::args().any(|a| a == "--purge-test") {
        let args: Vec<String> = std::env::args().collect();
        let pos = args.iter().position(|a| a == "--purge-test").unwrap();
        let dir = args.get(pos + 1).cloned().unwrap_or_default();
        if dir.trim().is_empty() {
            out_line!("用法: --purge-test <目录> [日志文件]");
            std::process::exit(2);
        }
        let log = args.get(pos + 2).cloned().unwrap_or_else(|| "purge-test.log".to_string());
        let mut files = Vec::new();
        let mut stack = vec![std::path::PathBuf::from(&dir)];
        while let Some(d) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&d) else { continue };
            for e in rd.flatten() {
                match e.file_type() {
                    Ok(t) if t.is_dir() => stack.push(e.path()),
                    Ok(_) => files.push(e.path()),
                    _ => {}
                }
            }
        }
        let n = files.len();
        let started = std::time::Instant::now();
        let (bytes, failed) = clean::parallel_remove_files(&files);
        let secs = started.elapsed().as_secs_f64();
        let out = format!(
            "files={n} freed={bytes} failed={failed} secs={secs:.2} rate={:.0}/s\n",
            if secs > 0.0 { n as f64 / secs } else { 0.0 }
        );
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&log) {
            use std::io::Write;
            let _ = f.write_all(out.as_bytes());
        }
        out_line!("purge-test {}", out.trim_end());
        return Ok(());
    }

    // 回收站体检：只读，不删任何东西。只回答一个问题——这些条目删得掉吗。
    // 放在单实例检查之前，主实例开着也能跑。
    if args.iter().any(|arg| arg == "--rb-doctor") {
        let health = clean::diagnose_bins();
        if health.is_empty() {
            out_line!("回收站体检：三个盘都是空的，没什么可修");
            std::process::exit(0);
        }
        out_line!("回收站体检：{} 个盘有条目", health.len());
        let mut broken = 0;
        let mut shells = 0;
        for item in &health {
            let verdict = if item.writable {
                "可删".to_string()
            } else if item.bytes == 0 {
                // 只剩 0 字节空壳：删不动但不占空间，不该当成故障吓人
                "删不动（os error 5），仅剩空壳不占空间".to_string()
            } else {
                match item.code {
                    Some(code) => format!("删不动（os error {code}）"),
                    None => "删不动（连目录都读不到）".to_string(),
                }
            };
            if !item.writable && item.bytes == 0 {
                shells += 1;
            } else if item.broken() {
                broken += 1;
            }
            out_line!(
                "  {:<4} 件={:<7} 字节={:>7.2} GB   {}",
                item.root,
                item.items,
                item.bytes as f64 / (1024.0 * 1024.0 * 1024.0),
                verdict
            );
        }
        if broken == 0 {
            if shells == 0 {
                out_line!("结论：{} 个盘都能正常删除", health.len());
            } else {
                out_line!(
                    "结论：没有盘还占着空间；{shells} 个盘只剩空壳条目，删它们要管理员权限"
                );
            }
            std::process::exit(0);
        }
        out_line!("结论：{broken} 个盘异常，清空回收站会「项数降、字节不减」");
        for item in health.iter().filter(|i| i.broken()) {
            out_line!("  {}", clean::bin_repair_hint(&item.root));
        }
        std::process::exit(2);
    }

    // 提权实例的入口：--clean-recycle <日志> 只做「删干净所有盘的回收站」，
    // 把释放量写进日志给主进程读。放在单实例检查之前，否则主实例开着时它拿不到锁。
    if std::env::args().any(|a| a == "--clean-recycle") {
        let args: Vec<String> = std::env::args().collect();
        let log = args
            .iter()
            .position(|a| a == "--clean-recycle")
            .and_then(|p| args.get(p + 1).cloned())
            .unwrap_or_else(|| "dustless-recycle.log".to_string());
        let freed = clean::purge_all_recycle_bins();
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&log)
        {
            use std::io::Write;
            let _ = f.write_all(format!("freed={freed}\n").as_bytes());
        }
        return Ok(());
    }

    // 第二个实例不做任何事：把已有窗口顶到前台后退出
    // Isolated, read-only home design preview. It has no cleaning/navigation callbacks.
    if args.iter().any(|arg| arg == "--home-preview") {
        select_software_renderer();
        let ui = Shell::new()?;
        design_preview::configure_motion(&ui);
        ui.set_rules_preview(true);
        ui.set_design_preview(true);
        design_preview::wire_navigation(&ui, &args);
        install_min_window();
        ui.set_page_name("概览 · 只读设计预览".into());
        ui.set_page(PAGE_HOME);
        fill_home(&ui);
        refresh_cleanable(&ui);
        let mode = args.iter().position(|arg| arg == "--preview-mode")
            .and_then(|i| args.get(i + 1)).and_then(|value| value.parse::<i32>().ok()).unwrap_or(1).clamp(0, 2);
        ui.set_home_mode(mode);
        apply_gauge(&ui, 0.58, 0.0);
        design_preview::home_fixture(&ui);
        // 预览里也放真实版本号，好核对这一行的字号、颜色和位置
        ui.set_home_update(format!("v{} · 检查更新", env!("CARGO_PKG_VERSION")).into());
        design_preview::schedule_capture(&ui, &args);
        if args.iter().any(|arg| arg == "--preview-motion") {
            ui.set_home_busy(true);
            set_home_hint_auto(&ui, "动画预览 · 不执行清理");
            let p = progress::Progress::new();
            let done = Arc::new(AtomicBool::new(false));
            start_sweep_motion(ui.as_weak(), p, done.clone());
            let weak = ui.as_weak();
            slint::Timer::single_shot(Duration::from_secs(12), move || {
                done.store(true, Ordering::SeqCst);
                if let Some(ui) = weak.upgrade() { ui.set_home_busy(false); }
            });
        }
        let weak = ui.as_weak();
        ui.on_win_cmd(move |command| {
            if command == "close" {
                if let Some(ui) = weak.upgrade() { let _ = ui.hide(); }
                let _ = slint::quit_event_loop();
            }
        });
        return design_preview::finish(ui.run());
    }
    // Isolated, read-only UI review. It has no scan/run/file-mutation callbacks
    // and does not contend with the user's running production instance.
    if args.iter().any(|arg| arg == "--rules-preview" || arg == "--disk-preview") {
        select_software_renderer();
        let ui = Shell::new()?;
        design_preview::configure_motion(&ui);
        ui.set_rules_preview(true);
        ui.set_design_preview(true);
        design_preview::wire_navigation(&ui, &args);
        install_min_window();
        ui.set_page_name("规则库 · 只读预览".into());
        ui.set_page(PAGE_ZIDU);
        ui.set_zidu_tab(2);
        design_preview::rules_fixture(&ui);
        if args.iter().any(|arg| arg == "--disk-preview") {
            ui.set_page(PAGE_DISK);
            ui.set_page_name("文件与空间 · 只读预览".into());
            design_preview::disk_fixture(&ui, args.iter().any(|arg| arg == "--preview-busy"));
        }
        design_preview::schedule_capture(&ui, &args);
        let weak = ui.as_weak();
        ui.on_win_cmd(move |command| {
            if command == "close" {
                if let Some(ui) = weak.upgrade() { let _ = ui.hide(); }
                let _ = slint::quit_event_loop();
            }
        });
        return design_preview::finish(ui.run());
    }

    if !tray::acquire_single_instance() {
        // 第二个实例现在会**立刻退出 0**。原来是完全静默的，于是自动化（和用户）
        // 都以为「我传的 --disk / --checkup / --move-src … 生效了」，其实一个都没做：
        // 2026-12-25 的自检就吃过这个亏——一个 `--about` 留下的孤儿窗口把后面十几个
        // 页切入口全吞了，日志全是「exit 0 + 0 字节」。静默失败比报错更坏，这里至少吭一声。
        let asked = std::env::args().skip(1).collect::<Vec<_>>();
        if !asked.is_empty() {
            println!(
                "already running: 另有一个 Dustless 正在运行，本次请求（{}）没有执行（exit 0）",
                asked.join(" ")
            );
        }
        return Ok(());
    }

    select_software_renderer();
    let ui = Shell::new()?;
    design_preview::configure_motion(&ui);
    UI_HANDLE.with(|h| *h.borrow_mut() = Some(ui.as_weak()));
    ui.on_win_cmd(|c| window_cmd(c.as_str()));
    install_min_window();
    setup_update_entry(&ui);

    // 提权：标题栏那颗胶囊。普通权限时点它 → 放掉单实例锁 → runas 重开自己 → 本进程退出。
    // 用户点「否」时 ShellExecuteExW 返回 1223，我们把锁抢回来、在原位提示，什么都不改。
    ui.set_admin(clean::is_elevated());
    {
        let weak = ui.as_weak();
        ui.on_request_admin(move || {
            let Some(ui) = weak.upgrade() else { return };
            if clean::is_elevated() {
                ui.set_admin(true);
                return;
            }
            if ui.get_admin_asking() {
                return;
            }
            ui.set_admin_asking(true);
            ui.set_admin_note("".into());
            // 记住当前页号，提权后还停在这一页
            let page = ui.get_page();
            let weak2 = weak.clone();
            std::thread::spawn(move || {
                // 先把「请求中…」这一帧画出来，否则 UAC 一弹整窗停在那儿看不出反应
                std::thread::sleep(std::time::Duration::from_millis(150));
                tray::release_single_instance();
                match relaunch_elevated(Some(&format!("--page {page}"))) {
                    Ok(()) => {
                        let _ = slint::invoke_from_event_loop(|| {
                            // 管理员实例已经起来了，这个普通权限的先走
                            std::process::exit(0);
                        });
                    }
                    Err(msg) => {
                        // 没提成：把锁抢回来，继续以普通权限跑
                        let back = tray::acquire_single_instance();
                        let weak3 = weak2.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = weak2.upgrade() {
                                ui.set_admin_asking(false);
                                ui.set_admin_note(msg.clone().into());
                                if ui.get_page() == PAGE_HEALTH {
                                    ui.set_health_hint(msg.clone().into());
                                }
                            }
                        });
                        let _ = back;
                        // 6 秒后把胶囊恢复成「普通权限 · 提权」，别一直红着
                        std::thread::spawn(move || {
                            std::thread::sleep(std::time::Duration::from_secs(6));
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(ui) = weak3.upgrade() {
                                    ui.set_admin_note("".into());
                                }
                            });
                        });
                    }
                }
            });
        });
    }

    // 左栏折叠：状态存进配置，下次开窗还是上次的样子
    {
        let weak = ui.as_weak();
        ui.on_rail_toggle(move || {
            let Some(ui) = weak.upgrade() else { return };
            let open = !ui.get_rail_open();
            ui.set_rail_open(open);
            set_cfg_bool("rail_collapsed", !open);
        });
    }
    tray::set_close_to_tray(cfg_bool(&read_cfg(), "tray_on_close", true));
    tray::start_tray();

    // 左栏是展开还是收起，认上次关窗时的样子
    let cfg_now = read_cfg();
    ui.set_rail_open(!cfg_bool(&cfg_now, "rail_collapsed", false));
    ui.set_home_mode(cfg_int(&cfg_now, "home_mode", 1).clamp(0, 2));

    // 开局就是收起状态时，Slint 的第一遍布局按旧的 200px 栏宽算过了，
    // 之后只重画不重排，内容会整体右移一栏。这里在窗口出来后把尺寸轻推 1px 再推回，
    // 逼它重新走一遍布局——肉眼看不出来。
    if cfg_bool(&cfg_now, "rail_collapsed", false) {
        let weak = ui.as_weak();
        slint::Timer::single_shot(Duration::from_millis(60), move || {
            if let Some(ui) = weak.upgrade() {
                let win = ui.window();
                let size = win.size();
                win.set_size(slint::PhysicalSize::new(size.width + 1, size.height));
                let weak2 = ui.as_weak();
                slint::Timer::single_shot(Duration::from_millis(50), move || {
                    if let Some(ui) = weak2.upgrade() {
                        let win = ui.window();
                        let size = win.size();
                        win.set_size(slint::PhysicalSize::new(size.width - 1, size.height));
                    }
                });
            }
        });
    }

    let started = Instant::now();
    fill_home(&ui);
    fill_disk_usage(&ui);
    ui.set_set_version(VERSION.into());
    ui.set_about_version(VERSION.into());
    set_home_hint_auto(
        &ui,
        &format!(
            "启动不扫盘 · 用时 {} ms · 点太极重观测",
            started.elapsed().as_millis().max(1)
        ),
    );

    {
        let weak = ui.as_weak();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            refresh_disks_bg(weak);
        });
    }

    // ── 导航：只切页，不开窗口 ──
    {
        let weak = ui.as_weak();
        ui.on_goto(move |p| {
            if let Some(ui) = weak.upgrade() {
                goto(&ui, p);
            }
        });
    }

    // ── 概览：拂拭（真清一遍推荐项，墨从盘底流进左栏）──
    {
        let weak = ui.as_weak();
        ui.on_home_clean(move || {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_home_busy() {
                return;
            }
            let opts = sweep_options();
            if opts.is_empty() {
                set_home_hint_auto(&ui, "没有可清的项");
                return;
            }
            ui.set_home_busy(true);
            set_home_hint_auto(&ui, "正在拂拭…");
            ui.set_home_progress_on(true);
            ui.set_home_clean_state(1);
            ui.set_home_stopping(false);
            ui.set_home_progress(0.0);
            ui.set_home_progress_text("正在数…".into());
            ui.set_home_progress_item("".into());

            let cancel = Arc::new(AtomicBool::new(false));
            CANCEL_FLAG.with(|c| *c.borrow_mut() = Some(cancel.clone()));

            // 不在清理前估算：直接进入清理队列，未知总量显示「正在估算」。
            let cached_total = sweep_cleanable();
            let p = progress::Progress::new();
            p.set_total(cached_total.unwrap_or(0));
            p.set_total_items(0);

            let done = Arc::new(AtomicBool::new(false));
            let weak_pump = ui.as_weak();
            let p2 = p.clone();
            let d2 = done.clone();
            start_pump(weak_pump, p2, d2, |ui, snap| {
                // 分母取 max(估算, 已清)：总量本来就是预算估算，估少了不能让它倒灌
                let denom = snap.total_bytes.max(snap.done_bytes);
                let frac = if denom > 0 {
                    (snap.done_bytes as f32 / denom as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                ui.set_home_progress(frac);
                // human(0) 给空串，前面就只剩「已清 · 约剩」，补一个 0 MB
                let done_txt = if snap.done_bytes == 0 {
                    "0 MB".to_string()
                } else {
                    human(snap.done_bytes)
                };
                // 有校准区间就报秒数；没有就退回按兆的粗口径，不编时间。
                let rest = if snap.estimating {
                    "正在估算".to_string()
                } else if let (Some(low), Some(high)) = (snap.eta_low, snap.eta_high) {
                    if low == high {
                        format!("约剩 {high} 秒")
                    } else {
                        format!("约剩 {low}–{high} 秒")
                    }
                } else {
                    let left_b = denom.saturating_sub(snap.done_bytes);
                    format!("约剩 {}", human(left_b.max(1024 * 1024)))
                };
                ui.set_home_progress_text(format!("已清 {} · {} · {rest}", done_txt, speed_text(snap)).into());
                ui.set_home_progress_item(snap.current.clone().into());
                ui.set_home_item_w(text_width_px(&snap.current).into());
            });

            // 墨面：水脉在「甲」里才流；这里先给一帧，之后由动画定时器每 66ms 重算
            if ui.get_home_mode() == 0 {
                ui.set_home_flows(ModelRc::new(VecModel::from(gauge::water(0.0))));
            }
            start_sweep_motion(ui.as_weak(), p.clone(), done.clone());

            let weak2 = ui.as_weak();
            let cancel_run = cancel.clone();
            std::thread::spawn(move || {
                manifest::set_source("涤除");
                let r = clean::run_with_cancel(&opts, p.clone(), cancel_run.clone());
                let done_b = p.snapshot().done_bytes;
                let stopped = cancel_run.load(Ordering::SeqCst);
                done.store(true, Ordering::SeqCst);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak2.upgrade() {
                        dbg_log(&format!("[clean] stopped={stopped} done_bytes={done_b}"));
                        ui.set_home_busy(false);
                        ui.set_home_progress_on(false);
                        // 收尾那一滴：条走满，墨滴落下去，停 4.5 秒再回到闲态
                        ui.set_home_progress(1.0);
                        ui.set_home_progress_text(
                            if stopped {
                                "已停".to_string()
                            } else {
                                format!("已清 {} · 全部完成", human(done_b))
                            }
                            .into(),
                        );
                        ui.set_home_progress_item("".into());
                        ui.set_home_clean_state(2);
                        ui.set_home_stopping(false);
                        CANCEL_FLAG.with(|c| *c.borrow_mut() = None);
                        ui.set_home_water(0.0);
                        let empty: Vec<Flow> = Vec::new();
                        ui.set_home_flows(ModelRc::new(VecModel::from(empty)));
                        apply_gauge(&ui, ui.get_home_frac(), 0.0);
                        let result_text = if stopped {
                            "已停 · 清掉的部分不回滚".to_string()
                        } else {
                            summary(&r)
                        };
                        set_home_hint_auto(&ui, &result_text);

                        let weak_after = ui.as_weak();
                        let msg = if stopped {
                            "已停 · 清掉的部分不回滚".to_string()
                        } else {
                            ui.get_home_hint().to_string()
                        };
                        std::thread::spawn(move || {
                            std::thread::sleep(Duration::from_millis(4500));
                            let msg = msg;
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(u) = weak_after.upgrade() {
                                    if !u.get_home_busy() {
                                        u.set_home_clean_state(0);
                                        set_home_hint_auto(&u, &msg);
                                    }
                                }
                            });
                        });
                        fill_home(&ui);
                        refresh_disks_bg(ui.as_weak());
                        // 清过的项体积归零，别再拿旧数字骗人
                        if let Ok(mut cache) = scan_cache().lock() {
                            cache.clear();
                        }
                        if let Ok(mut cache) = sweep_cache().lock() { *cache = None; }
                        refresh_cleanable(&ui);
                        // 清完再悄悄量一遍，拂拭右边那串数字跟着落到新的值
                        let weak3 = ui.as_weak();
                        std::thread::spawn(move || {
                            std::thread::sleep(Duration::from_millis(900));
                            let _ = seed_cache(&sweep_options());
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(ui) = weak3.upgrade() {
                                    refresh_cleanable(&ui);
                                }
                            });
                        });
                    }
                });
            });
        });
    }

    // ── 概览：停止 / 收进托盘 / 关窗 ──
    {
        let weak = ui.as_weak();
        ui.on_home_stop(move || {
            if let Some(ui) = weak.upgrade() {
                dbg_log("[stop] flag set");
                CANCEL_FLAG.with(|c| {
                    if let Some(f) = c.borrow().as_ref() {
                        f.store(true, Ordering::SeqCst);
                    }
                });
                ui.set_home_stopping(true);
                set_home_hint_auto(&ui, "正在停…");
            }
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_home_tray(move || {
            if weak.upgrade().is_some() {
                window_cmd("tray");
            }
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_home_dismiss(move || {
            if weak.upgrade().is_some() {
                window_cmd("close");
            }
        });
    }

    // ── 概览：甲乙丙 三种读法 ──
    {
        let weak = ui.as_weak();
        ui.on_home_pick(move |m| {
            if let Some(ui) = weak.upgrade() {
                ui.set_home_mode(m);
                apply_gauge(&ui, ui.get_home_frac(), 0.0);
                set_cfg_int("home_mode", m);
            }
        });
    }

    // ── 概览：点太极重新观测 ──
    {
        let weak = ui.as_weak();
        ui.on_home_observe(move || {
            let Some(ui) = weak.upgrade() else { return };
            set_home_hint_auto(&ui, "正在观测各盘…");
            refresh_disks_bg(ui.as_weak());
        });
    }

    // ── 概览：他盘直接开资源管理器 ──
    {
        let weak = ui.as_weak();
        ui.on_home_drive(move |letter| {
            let Some(ui) = weak.upgrade() else { return };
            let letter = letter.split(' ').next().unwrap_or("").to_string();
            let target = format!("{}\\", letter.trim_end_matches('\\'));
            shell_open(&target);
            set_home_hint_auto(&ui, &format!("已打开 {target}"));
        });
    }

    // 截图/排障入口：DUSTLESS_RULE_CAT=0..5 直接落到规则库对应分类。
    if let Ok(raw) = std::env::var("DUSTLESS_RULE_CAT") {
        if let Ok(n) = raw.parse::<i32>() {
            let n = n.clamp(0, 5);
            ZIDU_RULE_CAT.store(n, Ordering::Relaxed);
            ui.set_zidu_rule_cat(n);
            ui.set_zidu_tab(2);
        }
    }

    wire_disk(&ui);
    wire_zidu(&ui);
    wire_move(&ui);
    wire_guizang(&ui);
    wire_settings(&ui);
    start_breath(ui.as_weak());

    // ── 玄同：仓库地址与规则库来源 ──
    ui.on_about_open_url(|kind| {
        let url = match kind.as_str() {
            "upstream" => "https://github.com/darkmatter2048/WindowsCleaner",
            "winapp2" => "https://github.com/MoscaDotTo/Winapp2",
            _ => "https://github.com/HolyMelody/WindowsCleaner-AI",
        };
        shell_open(url);
    });

    // 自检入口：--progress-test 验证进度总线在真实清理时是否吐数（只动预读/缩略图）
    if std::env::args().any(|a| a == "--progress-test") {
        use std::sync::atomic::{AtomicBool, Ordering as AOrd};
        let bus = progress::Progress::new();
        let reader_bus = bus.clone();
        let done = std::sync::Arc::new(AtomicBool::new(false));
        let reader_done = done.clone();
        let reader = std::thread::spawn(move || {
            let start = std::time::Instant::now();
            while !reader_done.load(AOrd::SeqCst) {
                let s = reader_bus.snapshot();
                out_line!(
                    "tick frac={:?} bytes={}/{} items={}/{} stage={} cur={} eta={:?}",
                    s.frac,
                    s.done_bytes,
                    s.total_bytes,
                    s.done_items,
                    s.total_items,
                    s.stage,
                    s.current,
                    s.eta_secs(start.elapsed().as_secs_f32())
                );
                std::thread::sleep(Duration::from_millis(250));
            }
        });
        let opts = [CleanOption::Prefetch, CleanOption::Thumbnails];
        let measured = clean::measure_options(&opts, Duration::from_millis(1500));
        bus.set_total(measured);
        bus.set_total_items(0);
        out_line!("measured={measured}");
        let r = clean::run_with(&opts, bus);
        done.store(true, AOrd::SeqCst);
        let _ = reader.join();
        out_line!("progress-test freed={} errors={:?}", r.bytes_freed, r.errors);
        return Ok(());
    }
    // 自检入口：--clean-test 走一遍清理引擎（只动可再生的缓存）
    if std::env::args().any(|a| a == "--clean-test") {
        let opts = [CleanOption::Prefetch, CleanOption::Thumbnails];
        let r = clean::run(&opts);
        out_line!(
            "clean-test freed={} errors={:?} locked={} denied={}",
            r.bytes_freed, r.errors, r.skipped_locked, r.skipped_denied
        );
        return Ok(());
    }
    // 自检入口：--clean-test-cancel <日志> 跑一遍拂拭，400ms 后按「停」，把结果写文件
    // （GUI 子系统没有控制台，println 收不到，只能落盘）
    if std::env::args().any(|a| a == "--clean-test-cancel") {
        let args: Vec<String> = std::env::args().collect();
        let log = args
            .iter()
            .position(|a| a == "--clean-test-cancel")
            .and_then(|p| args.get(p + 1).cloned())
            .unwrap_or_else(|| "clean-cancel.log".to_string());
        let opts = sweep_options();
        let p = progress::Progress::new();
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        let c2 = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            c2.store(true, Ordering::SeqCst);
        });
        let r = clean::run_with_cancel(&opts, p.clone(), cancel.clone());
        let stopped = cancel.load(Ordering::SeqCst);
        let mut out = format!(
            "stopped={stopped} freed={} errors={:?} locked={} denied={}\n",
            r.bytes_freed, r.errors, r.skipped_locked, r.skipped_denied
        );
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log)
        {
            use std::io::Write;
            let _ = f.write_all(out.as_bytes());
        }
        out.clear();
        return Ok(());
    }
    // 自检入口：--undo-scope 涤除|自度 只复生某一来源
    if std::env::args().any(|a| a == "--undo-scope") {
        let args: Vec<String> = std::env::args().collect();
        let tag = args
            .iter()
            .position(|a| a == "--undo-scope")
            .and_then(|p| args.get(p + 1).cloned())
            .unwrap_or_default();
        let report = undo::restore_scope(Some(tag.as_str()));
        out_line!(
            "undo-scope tag={} empty={} restored={} bytes={} skipped={} scanned={}",
            tag, report.empty, report.restored, report.bytes, report.skipped, report.scanned
        );
        return Ok(());
    }
    // 自检入口：--undo-test 走一遍「撤销上一次清理」
    if std::env::args().any(|a| a == "--undo-test") {
        let report = undo::restore_last_clean();
        out_line!(
            "undo-test empty={} restored={} bytes={} skipped={} scanned={} irrecoverable={} dirs={} older={}",
            report.empty,
            report.restored,
            report.bytes,
            report.skipped,
            report.scanned,
            report.irrecoverable,
            report.dirs,
            report.older
        );
        return Ok(());
    }
    // 自检入口：--move-scan 只跑搬家扫描，打印条数与耗时
    if std::env::args().any(|a| a == "--move-scan") {
        let started = Instant::now();
        let list = move_engine::scan_software().unwrap_or_default();
        out_line!(
            "move-scan count={} ms={}",
            list.len(),
            started.elapsed().as_millis()
        );
        return Ok(());
    }
    // 自检入口：--mode N 直接看第 N 种太极读法
    {
        let args: Vec<String> = std::env::args().collect();
        if let Some(pos) = args.iter().position(|a| a == "--mode") {
            if let Some(n) = args.get(pos + 1).and_then(|v| v.parse::<i32>().ok()) {
                ui.set_home_mode(n.clamp(0, 2));
                fill_home(&ui);
            }
        }
    }

    // 提权重启时带过来的页号：不然提完权会退回概览，用户还得自己再点一次
    {
        let argv: Vec<String> = std::env::args().collect();
        if let Some(i) = argv.iter().position(|a| a == "--page") {
            if let Some(n) = argv.get(i + 1).and_then(|v| v.parse::<i32>().ok()) {
                let page = n.clamp(0, 8);
                let weak = ui.as_weak();
                slint::Timer::single_shot(Duration::from_millis(400), move || {
                    if let Some(ui) = weak.upgrade() {
                        goto(&ui, page);
                    }
                });
            }
        }
    }

    // 自检入口：--disk / --custom / --move / --settings / --about 直接切到对应页
    for arg in std::env::args().skip(1) {
        let page = match arg.as_str() {
            "--disk" => PAGE_DISK,
            "--zidu" | "--custom" => PAGE_ZIDU,
            "--move" => PAGE_MOVE,
            "--guizang" | "--undo" => PAGE_GUIZANG,
            "--settings" => PAGE_SETTINGS,
            "--about" => PAGE_ABOUT,
            // 注意不能叫 --health / --health-xxx：那两个前缀会被
            // health_cli 当成命令行体检入口先截走。
            "--checkup" => PAGE_HEALTH,
            "--move-page" => PAGE_MOVE2,
            _ => continue,
        };
        let weak = ui.as_weak();
        slint::Timer::single_shot(Duration::from_millis(400), move || {
            if let Some(ui) = weak.upgrade() {
                goto(&ui, page);
            }
        });
    }

    // 自检入口：--demo-progress / --demo-gz 用假数据看排版，不碰磁盘
    if std::env::args().any(|a| a == "--demo-progress") {
        ui.set_home_clean_state(1);
        ui.set_home_progress_on(true);
        ui.set_home_progress(0.62);
        ui.set_home_progress_text("已清 6.1 GB · 约剩 3.7 GB".into());
        let demo_item = r"C:\Users\xyh\AppData\Local\Temp\chrome_cache\Default\Cache\f_00a1.dat";
        ui.set_home_progress_item(demo_item.into());
        ui.set_home_item_w(text_width_px(demo_item).into());
        ui.set_home_cleanable("9.8 G".into());
        ui.set_home_busy(true);
        // 顺带把黑水点亮，方便看水脉落位
        if ui.get_home_mode() == 0 {
            ui.set_home_flows(ModelRc::new(VecModel::from(gauge::water(0.0))));
        }
        ui.set_home_water(0.72);
        // 自检时也让水真的走起来、让那一行路径真的滚起来：66ms 一帧
        {
            let weak = ui.as_weak();
            let timer = Rc::new(slint::Timer::default());
            let tick = Rc::new(Cell::new(0.0f32));
            let timer_in = timer.clone();
            timer.start(slint::TimerMode::Repeated, Duration::from_millis(66), move || {
                tick.set(tick.get() + 1.0);
                if let Some(ui) = weak.upgrade() {
                    ui.set_home_phase((tick.get() * 66.0 / 3000.0) % 1.0);
                    if ui.get_home_mode() == 0 {
                        let phase = tick.get() * 66.0 / 1000.0;
                        ui.set_home_flows(ModelRc::new(VecModel::from(gauge::water(phase))));
                    }
                }
                let _ = &timer_in;
            });
            std::mem::forget(timer);
        }
    }
    if std::env::args().any(|a| a == "--demo-done") {
        ui.set_home_clean_state(2);
        ui.set_home_progress_on(true);
        ui.set_home_progress(1.0);
        ui.set_home_progress_text("已清 9.4 GB · 约剩 0 MB".into());
        ui.set_home_progress_item("".into());
        ui.set_home_cleanable("9.8 G".into());
    }
    if std::env::args().any(|a| a == "--demo-gz") {
        use slint::Model;
        let mut rows: Vec<GzRow> = Vec::new();
        for i in 0..9 {
            rows.push(GzRow {
                path: slint::format!(r"C:\Users\xyh\AppData\Local\Temp\pkg_{i}\cache.dat"),
                size: slint::format!("{} MB", 12 + i * 7),
                source: if i % 3 == 0 { "涤除" } else { "自度" }.into(),
                live: i % 4 != 0,
            });
        }
        ui.set_gz_rows(slint::ModelRc::new(slint::VecModel::from(rows)));
        ui.set_gz_open(true);
        ui.set_gz_can_more(true);
        ui.set_gz_more_hint("已显示 200 / 1483 条".into());
        ui.set_gz_total("可复生 1483 条 · 6.2 GB".into());
        let _ = ui.get_gz_rows().row_count();
    }

    // ── 体检：扫描、改策略、单条修复、导出 ──
    {
        // 最近一轮的条目原文，按行号索引——slint 侧只传 index，
        // 而 policy/fix 都要 id、risk、fix 定义这些东西。
        let items_store: Arc<Mutex<Vec<health::model::Item>>> = Arc::new(Mutex::new(Vec::new()));
        let truncated_store = Arc::new(Mutex::new(false));
        // 全量行（不筛）。界面只拿当前分类 + 当前风险筛的子集。
        // 为什么不在 Slint 里用 visible 过滤：visible=false 的行仍然占着布局位置，
        // 翻到「软件」时前 33 行的位置就是一片空白，看起来像没扫出来。
        let all_rows: Arc<Mutex<Vec<HealthRow>>> = Arc::new(Mutex::new(Vec::new()));

        let weak = ui.as_weak();
        let items_store_rescan = Arc::clone(&items_store);
        let truncated_store_rescan = Arc::clone(&truncated_store);
        let all_rows_rescan = Arc::clone(&all_rows);
        // 两档：默认先看 30 分钟内的结果（毫秒级），要实时值按「深度重扫」。
        // 首轮没有缓存，就走深度——半份数据比没有数据更坏。
        let rescan = move |deep: bool| {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_health_busy() {
                return;
            }
            if !deep {
                if let Some((items, truncated, age)) = health::ui_scan_cached() {
                    let rows = build_health_rows(&items);
                    let count = rows.len();
                    *items_store_rescan.lock().unwrap_or_else(|e| e.into_inner()) = items;
                    *truncated_store_rescan.lock().unwrap_or_else(|e| e.into_inner()) = truncated;
                    *all_rows_rescan.lock().unwrap_or_else(|e| e.into_inner()) = rows;
                    health_view(&ui, &all_rows_rescan);
                    ui.set_health_busy(false);
                    ui.set_health_progress(1.0);
                    ui.set_health_status("".into());
                    ui.set_health_hint(
                        slint::format!(
                            "{} 项 · 快速档：用的是 {}前那一轮（要实时值按「深度重扫」）",
                            count,
                            age_text(age)
                        )
                        .into(),
                    );
                    if std::env::var_os("DUSTLESS_HEALTH_SELECT_ALL").is_some() {
                        ui.invoke_health_select_cat_all();
                    }
                    return;
                }
            }
            ui.set_health_busy(true);
            ui.set_health_progress(0.0);
            // 进度由标题行那句「正在扫 磁盘 · 第 1/5 块 · 已用 8.4 秒」交代，
            // 这里不再写一遍「正在扫…」，两句话说同一件事只会互相打架。
            ui.set_health_hint("".into());
            let weak2 = ui.as_weak();
            let items_store = Arc::clone(&items_store_rescan);
            let truncated_store = Arc::clone(&truncated_store_rescan);
            let all_rows = Arc::clone(&all_rows_rescan);
            std::thread::spawn(move || {
                let fresh = true;
                let got = std::panic::catch_unwind(|| health::ui_scan(fresh));
                let (items, truncated) = got.unwrap_or_else(|_| (Vec::new(), false));
                let rows = build_health_rows(&items);
                *items_store.lock().unwrap_or_else(|e| e.into_inner()) = items;
                *truncated_store.lock().unwrap_or_else(|e| e.into_inner()) = truncated;
                *all_rows.lock().unwrap_or_else(|e| e.into_inner()) = rows;
                let count = all_rows.lock().unwrap_or_else(|e| e.into_inner()).len();
                let all_rows2 = Arc::clone(&all_rows);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak2.upgrade() {
                        health_view(&ui, &all_rows2);
                        ui.set_health_busy(false);
                        ui.set_health_progress(1.0);
                        ui.set_health_scanned_at(now_hhmm());
                        ui.set_health_status("".into());
                        ui.set_health_hint(slint::format!(
                            "{} 项 · 已按归属分 6 类{}",
                            count,
                            if truncated { "（有两块到时间上限，数字只是下限）" } else { "" }
                        ));
                        // 自检口子：批量选择是纯界面动作，用环境变量触发，
                        // 免得为了截一张「已选 N 条」去赌鼠标能不能点中。
                        if std::env::var_os("DUSTLESS_HEALTH_SELECT_ALL").is_some() {
                            ui.invoke_health_select_cat_all();
                        }
                    }
                });
            });
        };
        let rescan_fast = rescan.clone();
        ui.on_health_rescan(move || rescan_fast(false));
        let rescan_deep = rescan.clone();
        ui.on_health_deep_scan(move || rescan_deep(true));

        let weak = ui.as_weak();
        let items_store2 = Arc::clone(&items_store);
        let all_rows_pol = Arc::clone(&all_rows);
        ui.on_health_set_policy(move |index, wanted| {
            let Some(ui) = weak.upgrade() else { return };
            // index 是「当前视野里的行号」，不是条目序号：先按行拿到 idx
            let view: Vec<HealthRow> = ui.get_health_rows().iter().collect();
            let Some(row) = view.get(index as usize) else { return };
            let item_idx = row.idx as usize;
            let items = items_store2.lock().unwrap_or_else(|e| e.into_inner());
            let Some(item) = items.get(item_idx) else { return };
            let id = item.id.clone();
            let risk = item.risk;
            drop(items);
            let wanted = match wanted {
                0 => health::model::Policy::Auto,
                1 => health::model::Policy::Ask,
                _ => health::model::Policy::Off,
            };
            let effective = health::ui_set_policy(&id, risk, wanted);
            {
                let mut all = all_rows_pol.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(r) = all.get_mut(item_idx) {
                    r.policy = match effective {
                        health::model::Policy::Auto => 0,
                        health::model::Policy::Ask => 1,
                        health::model::Policy::Off => 2,
                    };
                }
            }
            health_view(&ui, &all_rows_pol);
            ui.set_health_hint(slint::format!(
                "{} → {}",
                id,
                if effective == wanted {
                    "已改"
                } else {
                    "已按上限夹回（禁止自动的项不能到「自动」）"
                }
            ).into());
        });

        let weak = ui.as_weak();
        let items_store3 = Arc::clone(&items_store);
        let all_rows_fix = Arc::clone(&all_rows);
        ui.on_health_fix(move |index| {
            let Some(ui) = weak.upgrade() else { return };
            // index 是视野行号；idx 才是条目序号
            let view: Vec<HealthRow> = ui.get_health_rows().iter().collect();
            let Some(row) = view.get(index as usize) else { return };
            let item_idx = row.idx as usize;
            let mut items = items_store3.lock().unwrap_or_else(|e| e.into_inner());
            let Some(item) = items.get_mut(item_idx) else { return };
            let mut store = health::policy::Store::load();
            // 点了按钮就是明确要修这一条；Never 项按钮本身不出现，
            // 后端 gate 还会再挡一次。
            let report = health::fix::apply(item, true, &mut store);
            let _ = store.save();
            // 修完重扫这一项的状态：能就地改的先把行更新掉，
            // 免得让人以为没生效。
            let refreshed = report.applied.then(|| health::ui_scan(false));
            if let Some((new_items, _)) = &refreshed {
                *items = new_items.clone();
            }
            drop(items);
            if let Some((new_items, _)) = &refreshed {
                let fresh_rows = build_health_rows(new_items);
                let mut all = all_rows_fix.lock().unwrap_or_else(|e| e.into_inner());
                if fresh_rows.len() == all.len() {
                    *all = fresh_rows;
                }
            }
            health_view(&ui, &all_rows_fix);
            let message = report.message.clone();
            ui.set_health_hint(message.into());
            if let Some(backup) = report.backup {
                ui.set_health_hint(slint::format!(
                    "{}　（备份在 {}）",
                    report.message,
                    backup.display()
                ).into());
            }
        });

        let weak = ui.as_weak();
        let items_store4 = Arc::clone(&items_store);
        let truncated_store2 = Arc::clone(&truncated_store);
        ui.on_health_export(move || {
            let Some(ui) = weak.upgrade() else { return };
            let items = items_store4.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if items.is_empty() {
                ui.set_health_hint("还没有可导出的结果，先扫一次".into());
                return;
            }
            let truncated = *truncated_store2.lock().unwrap_or_else(|e| e.into_inner());
            match health::ui_export(&items, truncated) {
                Ok(dir) => ui.set_health_hint(
                    slint::format!("导出完成：{}（health.json / health.tsv / health.md）", dir.display())
                        .into(),
                ),
                Err(e) => ui.set_health_hint(slint::format!("导出失败：{e}").into()),
            }
        });

        let weak = ui.as_weak();
        let all_rows_filter = Arc::clone(&all_rows);
        ui.on_health_filter_risk(move |risk| {
            if let Some(ui) = weak.upgrade() {
                ui.set_health_risk_filter(risk);
                health_view(&ui, &all_rows_filter);
            }
        });

        // ── 一级分类 ──
        let weak = ui.as_weak();
        let all_rows_cat = Arc::clone(&all_rows);
        ui.on_health_select_cat(move |cat| {
            if let Some(ui) = weak.upgrade() {
                ui.set_health_cat(cat.clamp(0, 5));
                health_view(&ui, &all_rows_cat);
            }
        });

        // ── 行内勾选 ──
        let weak = ui.as_weak();
        let all_rows_toggle = Arc::clone(&all_rows);
        ui.on_health_toggle_row(move |index| {
            let Some(ui) = weak.upgrade() else { return };
            let view: Vec<HealthRow> = ui.get_health_rows().iter().collect();
            let Some(row) = view.get(index as usize) else { return };
            let item_idx = row.idx as usize;
            {
                let mut all = all_rows_toggle.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(r) = all.get_mut(item_idx) {
                    if r.fixable && r.risk != 2 {
                        r.selected = !r.selected;
                    }
                }
            }
            health_view(&ui, &all_rows_toggle);
        });

        // 全选本类：只看当前 Tab + 当前风险筛选；全都选上了再点就全取消（一个键当两个用）
        let weak = ui.as_weak();
        let all_rows_all = Arc::clone(&all_rows);
        ui.on_health_select_cat_all(move || {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_health_busy() {
                return;
            }
            let cat = ui.get_health_cat();
            let filter = ui.get_health_risk_filter();
            {
                let mut all = all_rows_all.lock().unwrap_or_else(|e| e.into_inner());
                let hit = |r: &HealthRow| {
                    r.cat == cat && (filter == -1 || r.risk == filter) && r.fixable && r.risk != 2
                };
                let n = all.iter().filter(|r| hit(r)).count();
                if n == 0 {
                    drop(all);
                    ui.set_health_hint(
                        "这一类没有可批量修的项（「只能人工」不参与批量）".into(),
                    );
                    return;
                }
                let turn_off = all.iter().filter(|r| hit(r)).all(|r| r.selected);
                for row in all.iter_mut() {
                    if hit(row) {
                        row.selected = !turn_off;
                    }
                }
            }
            health_view(&ui, &all_rows_all);
        });

        let weak = ui.as_weak();
        let all_rows_clear = Arc::clone(&all_rows);
        ui.on_health_clear_selection(move || {
            let Some(ui) = weak.upgrade() else { return };
            {
                let mut all = all_rows_clear.lock().unwrap_or_else(|e| e.into_inner());
                for row in all.iter_mut() {
                    row.selected = false;
                }
            }
            health_view(&ui, &all_rows_clear);
        });

        // 修复安全项：只动当前 Tab 里「安全 + 可修 + 不是正常状态」的项。
        // 状态正常的项不进来——清一个健康的东西不叫修复。
        let weak = ui.as_weak();
        let items_store_safe = Arc::clone(&items_store);
        let all_rows_safe = Arc::clone(&all_rows);
        ui.on_health_fix_safe(move || {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_health_busy() {
                return;
            }
            let cat = ui.get_health_cat();
            let idx: Vec<usize> = {
                let all = all_rows_safe.lock().unwrap_or_else(|e| e.into_inner());
                all.iter()
                    .filter(|r| r.cat == cat && r.risk == 0 && r.fixable && r.status != 0)
                    .map(|r| r.idx as usize)
                    .collect()
            };
            if idx.is_empty() {
                ui.set_health_hint("这一类没有「安全 + 能修 + 不正常」的项：状态正常的不用修，剩下的只能人工".into());
                return;
            }
            ui.set_health_busy(true);
            ui.set_health_hint(slint::format!("正在修 0/{}…", idx.len()).into());
            health_apply_batch(ui.as_weak(), Arc::clone(&items_store_safe), Arc::clone(&all_rows_safe), idx);
        });

        let weak = ui.as_weak();
        let items_store_sel = Arc::clone(&items_store);
        let all_rows_selected = Arc::clone(&all_rows);
        ui.on_health_fix_selected(move || {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_health_busy() {
                return;
            }
            let idx: Vec<usize> = {
                let all = all_rows_selected.lock().unwrap_or_else(|e| e.into_inner());
                all.iter()
                    .filter(|r| r.selected && r.fixable && r.risk != 2)
                    .map(|r| r.idx as usize)
                    .collect()
            };
            if idx.is_empty() {
                ui.set_health_hint("没勾选可修的项（「永不动」与「只能人工」不参与批量）".into());
                return;
            }
            ui.set_health_busy(true);
            ui.set_health_hint(slint::format!("正在修 0/{}…", idx.len()).into());
            health_apply_batch(ui.as_weak(), Arc::clone(&items_store_sel), Arc::clone(&all_rows_selected), idx);
        });

        // 扫描期间每 250 ms 更新标题行那句话与墨线进度。
        // 文案是「正在扫 通信 · 第 3/5 块 · 已用 12.4 秒」，慢的时候后端会补一句慢在哪。
        let weak_tick = ui.as_weak();
        let tick = Rc::new(slint::Timer::default());
        let keep = tick.clone();
        tick.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(250),
            move || {
                // 让闭包持有定时器的 Rc：Slint 的 Timer 被 drop 就停
                let _ = &keep;
                let Some(ui) = weak_tick.upgrade() else { return };
                let status = health::ui_scan_status().unwrap_or_default();
                if ui.get_health_status().as_str() != status.as_str() {
                    ui.set_health_status(status.into());
                }
                if ui.get_health_busy() {
                    ui.set_health_progress(health::ui_scan_ratio());
                }
            },
        );
    }

    // ── 事务搬迁（引擎 2）：目标根、单项搬家、单项回迁、默认目录 ──
    {
        // This page is prepared on first visit, not while starting the app.

        let weak = ui.as_weak();
        ui.on_move2_select_tab(move |tab| {
            if let Some(ui) = weak.upgrade() {
                ui.set_move2_tab(tab.clamp(0, 3));
            }
        });

        // 「取消」：只置位，不在这里等收尾。
        // 旧引擎（软件搬家）把位放在它自己的 Progress 上，复制循环每个文件前查一次；
        // 新引擎（目录搬迁）查的是 move_engine2 的全局位，查到就整单回滚。
        // 所以按下去之后源不会半搬，目标半成品会被清掉，事务里留一条可续的记录。
        let weak = ui.as_weak();
        ui.on_move2_cancel(move || {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_move_busy() {
                if let Ok(slot) = CUR_MOVE_JOB.lock() {
                    if let Some(job) = slot.as_ref() {
                        job.cancel();
                    }
                }
                ui.set_move_hint("正在取消：当前这个文件写完就停，源目录不动".into());
            }
            if ui.get_move2_busy() {
                move_engine2::request_cancel();
                ui.set_move2_progress_text("正在取消：当前这一项做完就停".into());
            }
        });

        let weak = ui.as_weak();
        ui.on_move2_rescan(move || {
            if let Some(ui) = weak.upgrade() {
                // 重新检查 = 连体积也重新量一轮：清楚缓存，放行后台。
                move_engine2::ui::clear_sizes();
                KNOWN_SIZES_STARTED.store(false, std::sync::atomic::Ordering::SeqCst);
                fill_move2(&ui);
                kick_known_sizes(&ui);
                ui.set_move2_hint("正在后台测量个人文件夹，可继续操作".into());
                ui.set_move2_busy_procs(ModelRc::new(VecModel::from(
                    Vec::<slint::SharedString>::new(),
                )));
            }
        });

        let weak = ui.as_weak();
        ui.on_move2_pick_root(move |root| {
            if let Some(ui) = weak.upgrade() {
                ui.set_move2_picked_root(root.clone());
                // 换根就等于换落点：两页的"搬到哪"当场重算，不用等下一次刷新。
                ui.set_move2_pick_dest(dest_of(&ui.get_move2_sel_path(), &root).into());
                fill_known_pick(&ui);
            }
        });

        // 个人文件夹：点哪一行，右卡就讲哪一行（含已在别的盘时反向搬回）。
        let weak = ui.as_weak();
        ui.on_move2_pick_known(move |i| {
            if let Some(ui) = weak.upgrade() {
                ui.set_move2_known_picked(i);
                fill_known_pick(&ui);
            }
        });

        // 选目标根：选完就记住（每盘记忆由 target::remember 在搬迁时写）
        let weak = ui.as_weak();
        ui.on_move2_choose_root(move || {
            let Some(ui) = weak.upgrade() else { return };
            let Some(dir) = pick_folder("选一个搬迁目标根（本地 NTFS 盘）", false) else {
                return;
            };
            match move_engine2::ui::set_default(&dir) {
                Ok(()) => {
                    // 先落新根再刷新，否则"搬到哪"那一行还会指着旧根。
                    ui.set_move2_picked_root(dir.clone().into());
                    fill_move2(&ui);
                    ui.set_move2_hint(slint::format!("目标根已记住：{dir}").into());
                }
                Err(e) => ui.set_move2_hint(slint::format!("这个目录不能用：{e}").into()),
            }
        });

        // 检查：没选源就顺手挑一个；结果回填三格 + 占用列表
        let weak = ui.as_weak();
        ui.on_move2_check_source(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut path = ui.get_move2_sel_path().to_string();
            if path.is_empty() {
                let Some(dir) = pick_folder("选要搬的目录（一次一个）", false) else {
                    return;
                };
                path = dir;
            }
            let picked = ui.get_move2_picked_root().to_string();
            let root = if picked.is_empty() {
                ui.get_move2_default_root().to_string()
            } else {
                picked
            };
            ui.set_move2_hint("在查占用与体积…".into());
            let weak2 = ui.as_weak();
            std::thread::spawn(move || {
                let got = std::panic::catch_unwind(|| move_engine2::ui::check(&path, &root));
                let chk = match got {
                    Ok(chk) => chk,
                    // 以前这里 `let Ok(chk) = got else { return }`——检查一崩就什么都不说，
                    // 界面停在上一次的样子，用户以为「没反应」。崩了也要把话写在提示行上。
                    Err(_) => {
                        let weak3 = weak2.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = weak3.upgrade() {
                                ui.set_move2_hint(
                                    "检查这一步自己出错了（已经拦下，什么都没动）。换一个目录，或重开应用再试"
                                        .into(),
                                );
                            }
                        });
                        return;
                    }
                };
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak2.upgrade() {
                        // 检查是慢活（数体积、查占用要几秒），期间用户可能已经点了「搬这一条」。
                        // 这种情况只回填名字/路径/体积，不动那句提示——否则「源旁边有残留
                        // 暂存目录」这种过时结论会盖掉「正在搬」，看着像搬失败了。
                        let busy_now = ui.get_move2_busy();
                        dbg_log(&format!(
                            "[move-check] ok={} name={:?} size={:?} path={:?} hint={:?}",
                            chk.ok, chk.name, chk.size, chk.path, chk.hint
                        ));
                        ui.set_move2_sel_name(chk.name.clone().into());
                        ui.set_move2_sel_path(chk.path.clone().into());
                        ui.set_move2_sel_size(chk.size.clone().into());
                        ui.set_move2_sel_ok(chk.ok);
                        // 重新检查过就把「已搬完」擦掉：这是另一条待搬的目录了。
                        ui.set_move2_sel_moved(false);
                        let busy: Vec<slint::SharedString> =
                            chk.busy.iter().map(|s| s.as_str().into()).collect();
                        ui.set_move2_busy_procs(ModelRc::new(VecModel::from(busy)));
                        if !busy_now {
                            // 校验方式写在结论同一行：用户看到「可以搬」时，必须同时看到
                            // 「搬完凭什么算搬对了」。
                            let line = if chk.verify.is_empty() {
                                chk.hint.clone()
                            } else {
                                format!("{}（校验：{}）", chk.hint, chk.verify)
                            };
                            ui.set_move2_hint(line.into());
                        }
                    }
                });
            });
        });

        let weak = ui.as_weak();
        ui.on_move2_start(move || {
            let Some(ui) = weak.upgrade() else { return };
            let source = ui.get_move2_sel_path().to_string();
            if source.is_empty() {
                ui.set_move2_hint("先点「检查」挑一个目录".into());
                return;
            }
            // 检查没过就别按下去：跑了也是复制→失败→回滚，用户只会觉得程序抽风。
            if !ui.get_move2_sel_ok() {
                ui.set_move2_hint("这一步没过检查：有文件打不开，搬了也校验不了。先修权限，或把那几个文件挪走再来".into());
                return;
            }
            let picked = ui.get_move2_picked_root().to_string();
            let root = if picked.is_empty() {
                ui.get_move2_default_root().to_string()
            } else {
                picked
            };
            move2_async(&ui, "正在搬：先复制、再校验、最后建指针…", true, move || {
                move_engine2::ui::run_move(&source, &root)
            });
        });

        let weak = ui.as_weak();
        ui.on_move2_resume(move |id| {
            if let Some(ui) = weak.upgrade() {
                let id = id.to_string();
                move2_async(&ui, "从上一个成功阶段接着搬…", true, move || {
                    move_engine2::ui::run_resume(&id)
                });
            }
        });

        let weak = ui.as_weak();
        ui.on_move2_rollback(move |id| {
            if let Some(ui) = weak.upgrade() {
                let id = id.to_string();
                move2_async(&ui, "把半截暂存退干净…", false, move || {
                    move_engine2::ui::run_rollback(&id)
                });
            }
        });

        let weak = ui.as_weak();
        ui.on_move2_back(move |id| {
            if let Some(ui) = weak.upgrade() {
                let id = id.to_string();
                move2_async(&ui, "把这一条搬回原位…", false, move || move_engine2::ui::run_back(&id));
            }
        });

        let weak = ui.as_weak();
        ui.on_move2_move_known(move |folder| {
            let Some(ui) = weak.upgrade() else { return };
            let picked = ui.get_move2_picked_root().to_string();
            let root = if picked.is_empty() {
                ui.get_move2_default_root().to_string()
            } else {
                picked
            };
            if root.is_empty() {
                ui.set_move2_hint("先选目标根（右上「选目标根」或下面任一按钮）".into());
                return;
            }
            let folder = folder.to_string();
            move2_async(&ui, "复制 → 校验 → 改指向 → 通知系统 → 删旧目录…", true, move || {
                move_engine2::ui::run_known(&folder, &root)
            });
        });
    }

    // 自检：--admin-ask 进来 1.5 秒后自己按一下标题栏那颗「提权」，
// 用来验证 UAC 那条路真的会被拉起（而不是只改了界面颜色）。
    if std::env::args().any(|a| a == "--admin-ask") {
        let weak = ui.as_weak();
        slint::Timer::single_shot(Duration::from_millis(1500), move || {
            if let Some(ui) = weak.upgrade() {
                ui.invoke_request_admin();
            }
        });
    }

    // 自检：--move-page 之外再给 --move-src <目录>，进页后自动跑一次「检查」，
// 用来看体积/占用/提示这一串在真数据上的排版。
    if std::env::args().any(|a| a == "--move-page") {
        let argv: Vec<String> = std::env::args().collect();
        if let Some(i) = argv.iter().position(|a| a == "--move-src") {
            if let Some(src) = argv.get(i + 1).cloned() {
                let weak = ui.as_weak();
                slint::Timer::single_shot(Duration::from_millis(1600), move || {
                    if let Some(ui) = weak.upgrade() {
                        ui.set_move2_sel_path(src.clone().into());
                        ui.set_move2_sel_ok(false);
                        // 检查的是「一个目录」，结论只画在「任意目录」那一页上。
                        // 不切页的话自检看上去就是「检查没反应」——实测 20 s 时右栏还写着
                        // 「还没选软件」，其实 check() 早就成功了（--move-check 同目录 1.38 s 出结论）。
                        ui.set_move2_tab(1);
                        ui.invoke_move2_check_source();
                    }
                });
                // --move-act：检查完直接真搬这一条，用来看事务列表的变化
                if argv.iter().any(|a| a == "--move-act") {
                    // --move-root <目录>：自检时把目标根钉死，不依赖配置文件里的默认根。
                    // 真实 GUI 点击走的是同一个 on_move2_start 回调，所以这条口子
                    // 能端到端跑「复制→校验→指针→删旧」整条链。
                    if let Some(j) = argv.iter().position(|a| a == "--move-root") {
                        if let Some(root) = argv.get(j + 1).cloned() {
                            ui.set_move2_picked_root(root.into());
                        }
                    }
                    let weak = ui.as_weak();
                    // 定死一个时刻去按「开始搬移」会踩空：检查是异步的（开线程 + 回填三格），
                    // 而且「开始」现在有闸门（sel_ok 必须为真）。这里改成等检查回来再按，
                    // 最多等 16 s，等不到就什么都不做——那就是真实的失败现场。
                    let tries = std::rc::Rc::new(std::cell::Cell::new(0u32));
                    let wait = std::rc::Rc::new(slint::Timer::default());
                    {
                        let wait2 = wait.clone();
                        let tries2 = tries.clone();
                        wait.start(
                            slint::TimerMode::Repeated,
                            Duration::from_millis(400),
                            move || {
                                let Some(ui) = weak.upgrade() else {
                                    wait2.stop();
                                    return;
                                };
                                let n = tries2.get() + 1;
                                tries2.set(n);
                                if ui.get_move2_sel_ok() {
                                    wait2.stop();
                                    ui.invoke_move2_start();
                                    return;
                                }
                                if n >= 40 {
                                    wait2.stop();
                                }
                            },
                        );
                    }
                }
            }
        }
        // --move-back：把最新一条事务搬回去，验证单项回迁这条链路
        if argv.iter().any(|a| a == "--move-back") {
            let weak = ui.as_weak();
            slint::Timer::single_shot(Duration::from_millis(2600), move || {
                if let Some(ui) = weak.upgrade() {
                    use slint::Model;
                    if let Some(row) = ui.get_move2_txns().row_data(0) {
                        ui.invoke_move2_back(row.id);
                    }
                }
            });
        }
    }

    // 主窗口出现后接管 WM_CLOSE：关窗 = 收进托盘
    // 自检：--checkup-scan 进体检页并自动跑一轮，用来看大量行的排版。
    // 放在回调注册之后才有意义——invoke_health_rescan 走的就是注册进去的那个闭包。
    if std::env::args().any(|a| a == "--checkup-scan") {
        let weak = ui.as_weak();
        slint::Timer::single_shot(Duration::from_millis(1200), move || {
            if let Some(ui) = weak.upgrade() {
                goto(&ui, PAGE_HEALTH);
                // 自检口子：直接落到某一类，看分类页的行与列宽（不点鼠标）
                if let Ok(cat) = std::env::var("DUSTLESS_HEALTH_CAT") {
                    if let Ok(n) = cat.parse::<i32>() {
                        ui.set_health_cat(n.clamp(0, 5));
                    }
                }
                ui.invoke_health_rescan();
                // 自检口子：DUSTLESS_HEALTH_DEEP=1 走深度档，否则走快速档（看缓存年龄）
                if std::env::var_os("DUSTLESS_HEALTH_DEEP").is_some() {
                    ui.invoke_health_deep_scan();
                }
            }
        });
    }

    slint::Timer::single_shot(Duration::from_millis(700), || {
        tray::hook_close_to_tray();
    });

    ui.run()
}

/// 搬迁页的数据：事务、目标根快捷、六个默认目录。全是本地小文件，读起来很快。
fn fill_move2(ui: &Shell) {
    let rows: Vec<Move2Txn> = move_engine2::ui::txns()
        .into_iter()
        .map(|t| Move2Txn {
            id: t.id.into(),
            name: t.name.into(),
            stage: t.stage.into(),
            detail: t.detail.into(),
            can_resume: t.can_resume,
            can_rollback: t.can_rollback,
            can_back: t.can_back,
        })
        .collect();
    ui.set_move2_txns(ModelRc::new(VecModel::from(rows)));

    // 芯片只认盘：同一盘有好几个记住的根时留第一个，五个方块并排不打架。
    let mut seen = std::collections::HashSet::new();
    let roots: Vec<RootChip> = move_engine2::ui::roots()
        .into_iter()
        .filter(|(label, _)| seen.insert(chip_text(label)))
        .map(|(label, wide)| RootChip {
            text: chip_text(&label).into(),
            label: label.into(),
            wide,
        })
        .collect();
    ui.set_move2_roots(ModelRc::new(VecModel::from(roots)));

    let folders: Vec<KnownFolderRow> = move_engine2::ui::known_rows()
        .into_iter()
        .map(|r| KnownFolderRow {
            id: r.id.into(),
            name: r.name.into(),
            current: r.current.into(),
            back_id: r.back.into(),
            sub: r.sub.into(),
            size: r.size.into(),
            status: r.status.into(),
            on_other: r.on_other,
            drive: r.drive.into(),
            home: r.home.into(),
        })
        .collect();
    ui.set_move2_folders(ModelRc::new(VecModel::from(folders)));

    ui.set_move2_default_root(move_engine2::ui::default_root().into());
    let note = move_engine2::ui::onedrive_note();
    if !note.is_empty() {
        ui.set_move2_hint(note.into());
    }

    // 两页的"搬到哪"都由这里算：根 + 名字。界面只负责摆，不自己拼路径。
    let root = move2_root(ui);
    ui.set_move2_pick_dest(dest_of(&ui.get_move2_sel_path(), &root).into());
    fill_known_pick(ui);

    // Measuring personal folders is explicitly requested by the rescan action.
}

/// 眼下生效的目标根：手选过的优先，否则用记住的那个。
fn move2_root(ui: &Shell) -> String {
    let picked = ui.get_move2_picked_root().to_string();
    if picked.is_empty() {
        ui.get_move2_default_root().to_string()
    } else {
        picked
    }
}

/// 目标根芯片上只写盘符：E:\_cx 写成 E:，五个壳子并排也放得下。
fn chip_text(label: &str) -> String {
    let mut it = label.chars();
    match (it.next(), it.next()) {
        (Some(d), Some(':')) => format!("{}:", d.to_ascii_uppercase()),
        _ => label.to_string(),
    }
}

/// 根 + 源目录末段名 = 最终落点。缺一样就返回空，界面自己会说"还没设"。
fn dest_of(src: &str, root: &str) -> String {
    let root = root.trim();
    if root.is_empty() {
        return String::new();
    }
    let leaf = std::path::Path::new(src)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if leaf.is_empty() {
        return String::new();
    }
    format!("{}\\{}", root.trim_end_matches('\\'), leaf)
}

/// 个人文件夹右卡：选中的那一项、它从哪到哪、搬回的话回到哪。
fn fill_known_pick(ui: &Shell) {
    use slint::Model;
    let folders = ui.get_move2_folders();
    let total = folders.row_count();
    if total == 0 {
        ui.set_move2_pick_row(Default::default());
        ui.set_move2_known_dest("".into());
        ui.set_move2_known_summary("".into());
        return;
    }
    let moved = (0..total)
        .filter(|i| folders.row_data(*i).map(|r| r.on_other).unwrap_or(false))
        .count();
    ui.set_move2_known_summary(if moved > 0 {
        slint::format!("已搬走 {moved} 项").into()
    } else {
        "都在本机".into()
    });

    let mut idx = ui.get_move2_known_picked();
    if idx < 0 || idx as usize >= total {
        idx = 0;
        ui.set_move2_known_picked(0);
    }
    let Some(row) = folders.row_data(idx as usize) else {
        ui.set_move2_pick_row(Default::default());
        ui.set_move2_known_dest("".into());
        return;
    };
    // 能搬回就显示原位（事务里记的那个），否则显示"根 + 名字"。
    let dest = if !row.back_id.is_empty() && !row.home.is_empty() {
        row.home.to_string()
    } else {
        dest_of(&row.current, &move2_root(ui))
    };
    ui.set_move2_known_dest(dest.into());
    ui.set_move2_pick_row(KnownPick {
        id: row.id.clone(),
        name: row.name.clone(),
        current: row.current.clone(),
        back_id: row.back_id.clone(),
        drive: row.drive.clone(),
        size: row.size.clone(),
        on_other: row.on_other,
        home: row.home.clone(),
    });
}

/// 六项体积：进页先显示「—」，后台一项一项量，量好一项刷一次。
/// 只开一次；点「重新检查」会清缓存并允许再量一轮。
static KNOWN_SIZES_STARTED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

fn kick_known_sizes(ui: &Shell) {
    use std::sync::atomic::Ordering;
    use slint::Model;
    let folders = ui.get_move2_folders();
    let pending = (0..folders.row_count())
        .any(|i| folders.row_data(i).map(|r| r.size.is_empty()).unwrap_or(false));
    if !pending || KNOWN_SIZES_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        for id in move_engine2::ui::known_ids() {
            let got = std::panic::catch_unwind(|| move_engine2::ui::measure_known(id));
            if !matches!(got, Ok(Some(_))) {
                continue;
            }
            let weak2 = weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak2.upgrade() {
                    fill_move2(&ui);
                }
            });
        }
    });
}

/// 搬一次可能是几十秒，扔后台线程；回来先刷事务列表，再报结果。
fn move2_async<F>(ui: &Shell, label: &'static str, mark_done: bool, work: F)
where
    F: FnOnce() -> Result<String, String> + Send + 'static,
{
    if ui.get_move2_busy() {
        return;
    }
    // 取消位每次开跑清一次：清的时机在这里（按钮按下的那一瞬），
    // 不在引擎入口——引擎入口再清一次会把"准备阶段就按取消"吃掉。
    move_engine2::clear_cancel();
    ui.set_move2_busy(true);
    ui.set_move2_hint(label.into());
    ui.set_move2_progress(0.0);
    // 每 300ms 把引擎里那几个计数搬到界面；搬完（phase=0）自然变回 0 与空串，
    // 进度条整条收掉，不留一行空白。
    let poll = std::rc::Rc::new(slint::Timer::default());
    {
        let weak_poll = ui.as_weak();
        let poll2 = poll.clone();
        poll.start(
            slint::TimerMode::Repeated,
            std::time::Duration::from_millis(300),
            move || {
                let Some(ui) = weak_poll.upgrade() else {
                    poll2.stop();
                    return;
                };
                let (ratio, text) = move_engine2::ui::progress();
                ui.set_move2_progress(ratio);
                if !text.is_empty() {
                    ui.set_move2_progress_text(text.into());
                }
                if !ui.get_move2_busy() {
                    ui.set_move2_progress(0.0);
                    ui.set_move2_progress_text("".into());
                    poll2.stop();
                }
            },
        );
    }
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
        let succeeded = matches!(&got, Ok(Ok(_)));
        let msg = match got {
            Ok(Ok(m)) => m,
            Ok(Err(e)) => e,
            Err(_) => "操作异常中止，事务记录还在，可以接着搬".to_string(),
        };
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_move2_busy(false);
                ui.set_move2_busy_procs(ModelRc::new(VecModel::from(
                    Vec::<slint::SharedString>::new(),
                )));
                fill_move2(&ui);
                // 搬完（或失败）之后这一条的「检查」结论就过期了：源可能已变成联接、
                // 目标可能已有残留。把勾重新打回未检查，别让按钮继续亮着骗人。
                ui.set_move2_sel_ok(false);
                // 但「过期」不等于「没搬成」：真搬成了就让按钮写「已搬完」，
                // 否则会出现「刚搬完，按钮却写检查没过，不能搬」这种自相矛盾。
                ui.set_move2_sel_moved(mark_done && succeeded);
                ui.set_move2_hint(msg.into());
            }
        });
    });
}

/// 体检结果 → 界面行。策略取当前生效值（可能被上限夹过）。
fn build_health_rows(items: &[health::model::Item]) -> Vec<HealthRow> {
    use health::model::{Policy, Risk, Status};
    let store = health::policy::Store::load();
    items
        .iter()
        .enumerate()
        .map(|(idx, item)| {
            let risk = match item.risk {
                Risk::Safe => 0,
                Risk::Confirm => 1,
                Risk::Never => 2,
            };
            let fixable = match &item.fix {
                // 只认 fix.rs 真能执行的那几种；别的类型点了也只会回一句「未知修复类型」，
                // 那就别给它一个能点的按钮。
                Some(f) => matches!(
                    f.kind.as_str(),
                    "delete_file"
                        | "delete_dir"
                        | "temp_cleanup"
                        | "empty_recycle"
                        | "reg_delete_value"
                        | "reg_delete_key"
                        | "path_entry_remove"
                ),
                None => false,
            };
            HealthRow {
                id: item.id.clone().into(),
                idx: idx as i32,
                title: item.name.clone().into(),
                detail: item.detail.clone().into(),
                evidence: item.evidence.len() as i32,
                risk,
                status: match item.status {
                    Status::Ok => 0,
                    Status::Warn => 1,
                    Status::Bad => 2,
                    Status::Unknown => 3,
                },
                policy: match store.get(&item.id, item.risk) {
                    Policy::Auto => 0,
                    Policy::Ask => 1,
                    Policy::Off => 2,
                },
                // 禁止自动的项一律不给修复按钮：不是界面藏一下就算完，
                // fix::apply 的 gate 同样会拒。
                fixable: fixable && risk != 2,
                fix_label: match item.fix.as_ref().map(|f| f.kind.as_str()) {
                    Some("delete_dir") | Some("delete_file") => "删除",
                    Some("empty_recycle") => "清空",
                    Some("reg_delete") | Some("reg_set") => "改注册表",
                    Some("reg_delete_value") => "删注册表值",
                    Some("reg_delete_key") => "删注册表项",
                    Some("temp_cleanup") => "清临时文件",
                    Some("path_entry_remove") => "整理 PATH",
                    _ => "",
                }
                .into(),
                cat: health::category(&item.id) as i32,
                selected: false,
            }
        })
        .collect()
}

/// 把「当前分类 + 当前风险筛」的子集推到界面，并顺带刷新计数。
/// 筛在 Rust 里做，不在 Slint 里做：Slint 的 visible=false 仍然占布局高度，
/// 翻到后面几个分类时会先空出一大片。
fn health_view(ui: &Shell, all_rows: &Arc<Mutex<Vec<HealthRow>>>) {
    let cat = ui.get_health_cat();
    let filter = ui.get_health_risk_filter();
    let view: Vec<HealthRow> = {
        let all = all_rows.lock().unwrap_or_else(|e| e.into_inner());
        all.iter()
            .filter(|r| r.cat == cat && (filter == -1 || r.risk == filter))
            .cloned()
            .collect()
    };
    ui.set_health_rows(ModelRc::new(VecModel::from(view)));
    health_refresh_meta(ui, all_rows);
}

/// 体检顶部与底部那几个数字的统一来源：分类计数、类内风险计数、已选条数与可读体积。
/// 计数永远按全量行算（不是当前视野），否则切一个 Tab 数字就变，看着像丢东西。
fn health_refresh_meta(ui: &Shell, all_rows: &Arc<Mutex<Vec<HealthRow>>>) {
    let rows = all_rows.lock().unwrap_or_else(|e| e.into_inner());
    let cat = ui.get_health_cat().clamp(0, 5);
    let mut counts = [0i32; 6];
    let mut risk = [0i32; 3];
    let mut sel = 0i32;
    let mut bytes: u64 = 0;
    // 本类里「能真修 + 安全」的条数：为 0 时「修复安全项」按钮该是灰的，
    // 亮着却修不动比按钮不好看更糟。
    let mut fixable_safe = 0i32;
    for r in rows.iter() {
        let c = r.cat.clamp(0, 5) as usize;
        counts[c] += 1;
        if r.cat == cat {
            risk[r.risk.clamp(0, 2) as usize] += 1;
            if r.fixable && r.risk == 0 && r.status != 0 {
                fixable_safe += 1;
            }
        }
        if r.selected {
            sel += 1;
            // 体积只按文案里真有的数字加；没有数字的项不加，也不猜
            bytes = bytes.saturating_add(parse_size_in(&r.detail).unwrap_or(0));
        }
    }
    ui.set_health_cat_counts(ModelRc::new(VecModel::from(counts.to_vec())));
    ui.set_health_risk_counts(ModelRc::new(VecModel::from(risk.to_vec())));
    ui.set_health_sel_count(sel);
    ui.set_health_fix_safe_count(fixable_safe);
    ui.set_health_sel_size(if bytes > 0 {
        human_bytes(bytes).into()
    } else {
        "".into()
    });
}

/// 从一句中文里抠出第一个「数字 + 单位」，用于估算已选体积。
/// 只认 KB/MB/GB/TB，抠不到就返回 None——不猜、不按条目数拍脑袋。
fn parse_size_in(text: &str) -> Option<u64> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                i += 1;
            }
            let num: f64 = text[start..i].parse().ok()?;
            let rest = &text[i..];
            let scale: f64 = if rest.starts_with("TB") || rest.starts_with("T ") {
                1e12
            } else if rest.starts_with("GB") || rest.starts_with("G ") {
                1e9
            } else if rest.starts_with("MB") || rest.starts_with("M ") {
                1e6
            } else if rest.starts_with("KB") || rest.starts_with("K ") {
                1e3
            } else {
                continue;
            };
            return Some((num * scale) as u64);
        }
        i += 1;
    }
    None
}

fn human_bytes(n: u64) -> String {
    if n >= 1_000_000_000 {
        format!("{:.1} GB", n as f64 / 1e9)
    } else if n >= 1_000_000 {
        format!("{:.1} MB", n as f64 / 1e6)
    } else if n >= 1_000 {
        format!("{:.0} KB", n as f64 / 1e3)
    } else {
        format!("{n} B")
    }
}

/// 批量修复：逐条走同一套 gate（Never 在 fix::apply 里还会再挡一次）。
/// 修完不假装重扫——行里的状态仍是上一轮扫描的结论，提示里把这点说清楚。
///
/// 放在后台线程里跑：删目录、清缓动辄几秒一条，62 条压在主线程上
/// 就是整窗卡住、进度条不动，看着像死了。
fn health_apply_batch(
    weak: slint::Weak<Shell>,
    items_store: Arc<Mutex<Vec<health::model::Item>>>,
    all_rows: Arc<Mutex<Vec<HealthRow>>>,
    indices: Vec<usize>,
) {
    if indices.is_empty() {
        if let Some(ui) = weak.upgrade() {
            ui.set_health_hint("没有可批量修的项（「永不动」与「只能人工」不参与批量）".into());
        }
        return;
    }
    let total = indices.len();
    std::thread::spawn(move || {
        let mut store = health::policy::Store::load();
        let mut ok = 0usize;
        let mut no = 0usize;
        let mut first_reason: Option<String> = None;
        let mut done = Vec::new();
        for (k, idx) in indices.into_iter().enumerate() {
            let name = items_store
                .lock()
                .unwrap()
                .get(idx)
                .map(|i| i.name.clone())
                .unwrap_or_default();
            // 一条一句话：现在修到第几条、修的是哪一个。慢的时候不至于像卡死。
            // Weak 只在事件循环闭包里 upgrade：跨线程直接拿组件会编译不过（组件本身不是 Send）。
            {
                let w = weak.clone();
                let text = format!("正在修 {}/{} · {}", k + 1, total, name);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = w.upgrade() {
                        ui.set_health_hint(text.into());
                    }
                });
            }
            let mut items = items_store.lock().unwrap_or_else(|e| e.into_inner());
            let Some(item) = items.get_mut(idx) else { continue };
            let rep = health::fix::apply(item, true, &mut store);
            if rep.applied {
                ok += 1;
                done.push(idx);
            } else {
                no += 1;
                if first_reason.is_none() {
                    first_reason = Some(rep.message);
                }
            }
        }
        let _ = store.save();
        {
            let mut all = all_rows.lock().unwrap_or_else(|e| e.into_inner());
            for idx in &done {
                if let Some(r) = all.get_mut(*idx) {
                    r.selected = false;
                }
            }
        }

        let mut msg = format!("批量修复：成功 {ok} 条");
        if no > 0 {
            msg.push_str(&format!(" · 没动 {no} 条"));
        }
        if let Some(reason) = first_reason {
            msg.push_str(&format!("（{reason}）"));
        }
        msg.push_str("；行内状态仍是上一轮扫描的结论，点「重新扫描」核验");

        let rows2 = Arc::clone(&all_rows);
        let weak2 = weak.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = weak2.upgrade() {
                ui.set_health_busy(false);
                health_view(&ui, &rows2);
                ui.set_health_hint(msg.into());
            }
        });
    });
}

/// 扫完盖上「几点几分」。没有时间库，直接问系统。
// 「多久以前」只说到能办事的精度：真要知道第几秒，看导出的时间戳。
fn age_text(secs: u64) -> String {
    if secs < 60 {
        format!("{secs} 秒")
    } else if secs < 3_600 {
        format!("{} 分钟", secs / 60)
    } else {
        format!("{} 小时", secs / 3_600)
    }
}

fn now_hhmm() -> slint::SharedString {
    #[repr(C)]
    struct SystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLocalTime(st: *mut SystemTime);
    }
    let mut st = SystemTime {
        year: 0,
        month: 0,
        day_of_week: 0,
        day: 0,
        hour: 0,
        minute: 0,
        second: 0,
        milliseconds: 0,
    };
    unsafe { GetLocalTime(&mut st) };
    slint::format!("{:02}:{:02}", st.hour, st.minute)
}

/// 切页。只换右侧内容，左栏和标题栏都不动。
/// 进页面一律不干活：扫盘、读清单都得人点一下，点击才不会排队。
fn goto(ui: &Shell, page: i32) {
    match page {
        PAGE_HOME => {
            fill_home(ui);
            fill_disk_usage(ui);
            ui.set_page_name("概览".into());
        }
        PAGE_DISK => {
            ui.set_page_name("文件与空间".into());
            fill_disk_usage(ui);
            refresh_selection(ui);
        }
        PAGE_ZIDU => {
            ui.set_page_name("应用与自定义".into());
            fill_zidu(ui);
        }
        PAGE_MOVE => {
            ui.set_page_name("搬迁（旧引擎）".into());
            if ui.get_move_drives().row_count() == 0 {
                load_move_drives(ui);
            }
            if ui.get_move_apps().row_count() == 0 && !ui.get_move_busy() {
                ui.set_move_hint("点「扫描」找 C 盘里能搬的软件".into());
            }
            if ui.get_move_records().row_count() == 0 {
                // 已迁移清单是本地一条小文件，读它不贵，但也不在建页时同步读
                refresh_move_records(ui.as_weak());
            }
        }
        PAGE_GUIZANG => {
            ui.set_page_name("清理记录".into());
        }
        PAGE_SETTINGS => {
            ui.set_page_name("设置".into());
            load_settings(ui);
        }
        PAGE_ABOUT => {
            ui.set_page_name("关于".into());
            ui.set_about_version(VERSION.into());
        }
        PAGE_HEALTH => {
            ui.set_page_name("体检".into());
            // 同样不自动扫：47 秒的事不能挂在切页上。
            if ui.get_health_rows().row_count() == 0 && !ui.get_health_busy() {
                ui.set_health_hint(
                    if clean::is_elevated() {
                        "点「重新扫描」跑一轮（首轮约 45 秒，之后 10 分钟内复用缓存）"
                    } else {
                        "点「重新扫描」跑一轮；现在是普通权限，卷脏标记、系统还原这几项读不到，点右上角「提权」再扫一次"
                    }
                    .into(),
                );
            }
        }
        PAGE_MOVE2 => {
            ui.set_page_name("搬迁".into());
            fill_move2(ui);
            // Opening this page never starts an installed-app scan.
            if ui.get_move_drives().row_count() == 0 {
                load_move_drives(ui);
            }
            if ui.get_move_apps().row_count() == 0 && !ui.get_move_busy() {
                ui.set_move_hint("点击重新读取，识别可以搬迁的应用".into());
            }
            if ui.get_move_records().row_count() == 0 {
                refresh_move_records(ui.as_weak());
            }
            // 自检口子：DUSTLESS_MOVE_TAB=0..3 直接落到对应二级页，用来看排版
            if let Ok(tab) = std::env::var("DUSTLESS_MOVE_TAB") {
                if let Ok(n) = tab.parse::<i32>() {
                    ui.set_move2_tab(n.clamp(0, 3));
                }
            }
            if ui.get_move2_hint().is_empty() && ui.get_move2_sel_path().is_empty() {
                ui.set_move2_hint("选一个目录，先看它能不能搬".into());
            }
        }
        _ => return,
    }
    ui.set_page(page);
}

/// 首页那行提示的宽度只装得下约 34 个汉字。超过就给它第二行——
///
/// 宁可多占 14 像素，也不要把「这个盘删不动」的结论裁成半句。
pub(crate) fn set_home_hint_auto(ui: &Shell, text: &str) {
    ui.set_home_hint(text.into());
    ui.set_home_hint_two_line(text.chars().count() > 34);
}

fn brief_reason(text: &str) -> String {
    let mut brief = text.trim().to_string();
    // 错误串里常带完整路径，界面上只放得下一行，截到 42 个字
    if brief.chars().count() > 42 {
        brief = brief.chars().take(42).collect::<String>();
        brief.push('…');
    }
    brief
}

fn summary(r: &CleanResult) -> String {
    // 一件都没清掉时，「已释放 0 MB · 240 项没删掉」这种话最劝退。
    // 先把结论说成人话：这不是慢，是这个盘删不动。
    let blocked = r
        .errors
        .iter()
        .any(|e| e.contains("整盘跳过") || e.contains("卷级删除被拦截"));
    if blocked && r.bytes_freed == 0 {
        let first = brief_reason(&r.errors[0]);
        return format!("这次一件都没清掉 · {first}");
    }
    let mut s = format!("已释放 {}", human(r.bytes_freed));
    if !r.errors.is_empty() {
        // 只说「N 项被跳过」等于什么都没说：用户看不出是占用、权限还是这个盘根本删不动。
        // 一条就直接报原因；多条报最前那条 + 总数。
        let brief = brief_reason(&r.errors[0]);
        if r.errors.len() == 1 {
            s.push_str(&format!(" · {brief}"));
        } else {
            s.push_str(&format!(" · {} 项没删掉（首因：{brief}）", r.errors.len()));
        }
    }
    if r.skipped_locked > 0 {
        let owners = clean::locked_owners();
        if owners.is_empty() {
            s.push_str(&format!(" · {} 项被占用（查不到进程名）", r.skipped_locked));
        } else {
            s.push_str(&format!(
                " · {} 项被 {} 占用",
                r.skipped_locked,
                owners.join("、")
            ));
        }
    }
    if r.skipped_denied > 0 {
        s.push_str(&format!(" · 无权限 {}", r.skipped_denied));
        // 明确给出下一步，而不是让用户看着一堆数字发愣
        s.push_str(if clean::is_elevated() {
            "（已是管理员，剩下的属系统自保护）"
        } else {
            "（点右上角「提权」可再清一批）"
        });
    }
    if r.skipped_full > 0 {
        s.push_str(&format!(" · 回收站装不下 {}", r.skipped_full));
    }
    // 清单关掉时，这一批在做之前就注定不可还原。不写这句，用户会以为「回收站里有、总能找回来」。
    // 2026-12-26 实测：manifest=false 走整树通道，目录整个没了、也不写清单。
    if !crate::config::manifest_enabled() && r.bytes_freed > 0 {
        s.push_str(" · 清单已关，本批不可还原");
    }
    s
}

// ── 涤除页 ───────────────────────────────────────────
fn wire_disk(ui: &Shell) {
    let all = Arc::new(all_options());

    // 勾选：直接改模型里的 checked，勾选状态以界面为准
    {
        let weak = ui.as_weak();
        let all = all.clone();
        ui.on_disk_toggle(move |idx| {
            let Some(ui) = weak.upgrade() else { return };
            let i = idx as usize;
            if i >= all.len() || read_only(all[i]) {
                return;
            }
            let mut rows: Vec<CleanRow> = ui.get_disk_rows().iter().collect();
            if let Some(r) = rows.get_mut(i) {
                r.checked = !r.checked;
            }
            ui.set_disk_rows(ModelRc::new(VecModel::from(rows)));
            refresh_selection(&ui);
        });
    }

    // 清理所选
    {
        let weak = ui.as_weak();
        let all = all.clone();
        ui.on_disk_run(move || {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_disk_busy() {
                return;
            }
            let opts: Vec<CleanOption> = ui
                .get_disk_rows()
                .iter()
                .filter(|r| r.checked && !r.danger && r.key >= 0)
                .filter_map(|r| all.get(r.key as usize).copied())
                .collect();
            if opts.is_empty() {
                ui.set_disk_hint("没有勾选任何条目".into());
                return;
            }
            ui.set_disk_busy(true);
            ui.set_disk_hint(format!("正在清理 {} 项…", opts.len()).into());
            ui.set_disk_progress(0.0);
            ui.set_disk_progress_text("正在数…".into());
            ui.set_disk_speed("正在测量速度".into());
            ui.set_disk_current("".into());

            let total: u64 = ui
                .get_disk_rows()
                .iter()
                .filter(|r| r.checked && !r.danger)
                .map(|r| r.bytes as u64)
                .sum();
            let p = progress::Progress::new();
            p.set_total(total);
            p.set_total_items(0);
            let done = Arc::new(AtomicBool::new(false));
            {
                let p2 = p.clone();
                let d2 = done.clone();
                start_pump(ui.as_weak(), p2, d2, |ui, snap| {
                    ui.set_disk_progress(snap.frac.unwrap_or(0.0));
                    ui.set_disk_progress_text(format!(
                        "{} / {}{}",
                        human(snap.done_bytes),
                        if snap.total_bytes > 0 {
                            human(snap.total_bytes)
                        } else {
                            "?".to_string()
                        },
                        eta_text(snap)
                    )
                    .into());
                    ui.set_disk_speed(speed_text(snap).into());
                    ui.set_disk_current(if snap.stage.is_empty() { snap.current.clone() }
                        else { format!("{} · {}", snap.stage, snap.current) }.into());
                });
            }
            let weak2 = ui.as_weak();
            std::thread::spawn(move || {
                manifest::set_source("涤除");
                let r = clean::run_with(&opts, p);
                done.store(true, Ordering::SeqCst);
                let r2 = r.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak2.upgrade() {
                        // A partial failure cannot prove that every selected range is empty.
                        let incomplete = !r2.errors.is_empty() || r2.skipped_locked > 0
                            || r2.skipped_denied > 0 || r2.skipped_full > 0;
                        let keys: Vec<i32> = ui
                            .get_disk_rows()
                            .iter()
                            .filter(|row| row.checked)
                            .map(|row| row.key)
                            .collect();
                        let mut rows: Vec<CleanRow> = ui.get_disk_rows().iter().collect();
                        for row in rows.iter_mut() {
                            if keys.contains(&row.key) {
                                row.size = if incomplete { "待复查" } else { "已处理" }.into();
                                if !incomplete { row.bytes = 0.0; }
                                row.checked = false;
                            }
                        }
                        ui.set_disk_rows(ModelRc::new(VecModel::from(rows)));
                        ui.set_disk_busy(false);
                        ui.set_disk_hint(format!("{}{}", summary(&r2),
                            if incomplete { " · 请重新扫描确认剩余项目" } else { "" }).into());
                        // 收尾必须把「进行中」的两行清掉。夜班实测（观察项 O5）：
                        // 清理跑完后状态栏还挂着「正在测量速度 · 正在估算」，看着像没结束，
                        // 而真正该看的「已释放 X MB」挤在下面的提示行里。
                        ui.set_disk_speed("".into());
                        ui.set_disk_current("".into());
                        ui.set_disk_progress(1.0);
                        ui.set_disk_progress_text(
                            format!("完成 {}", human(r2.bytes_freed)).into(),
                        );
                        fill_disk_usage(&ui);
                        fill_home(&ui);
                        refresh_selection(&ui);
                    }
                });
            });
        });
    }

    // 重新扫描
    {
        let weak = ui.as_weak();
        let all = all.clone();
        ui.on_disk_rescan(move || {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_disk_busy() {
                return;
            }
            ui.set_disk_rows(ModelRc::new(VecModel::from(Vec::<CleanRow>::new())));
            ui.set_disk_areas(ModelRc::new(VecModel::from(Vec::<CleanRow>::new())));
            ui.set_disk_scanned(false);
            ui.set_disk_progress(0.0);
            ui.set_disk_current("".into());
            ui.set_disk_progress_text("".into());
            ui.set_disk_speed("".into());
            ui.set_disk_hint("正在扫描…".into());
            if let Ok(mut cache) = scan_cache().lock() {
                cache.clear();
            }
            fill_disk_usage(&ui);
            refresh_selection(&ui);
            start_scan(ui.as_weak(), all.clone(), true);
        });
    }
}

/// 扫描线程：先空间分布，再逐项量体积，边扫边填。
fn start_scan(weak: slint::Weak<Shell>, all: Arc<Vec<CleanOption>>, show_areas: bool) {
    std::thread::spawn(move || {
        let weak_areas = weak.clone();
        if show_areas {
            if let Ok(rep) = std::panic::catch_unwind(|| disk::report(false)) {
                let areas: Vec<CleanRow> = rep
                    .top
                    .iter()
                    .take(5)
                    .map(|n| CleanRow {
                        title: n.name.clone().into(),
                        size: human(n.bytes).into(),
                        note: if n.partial { "抽样".into() } else { "".into() },
                        checked: false,
                        danger: true,
                        tier: 3,
                        key: -1,
                        bytes: n.bytes as f32,
                    })
                    .collect();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak_areas.upgrade() {
                        ui.set_disk_areas(ModelRc::new(VecModel::from(areas)));
                    }
                });
            }
        }

        let total = all.len();
        // 进页面就要有数字：整轮最多 9 秒，单项最多 900ms，量不完的标「未量」，
        // 不为了一个 %TEMP% 把整张表拖住。
        let scan_deadline = Instant::now() + Duration::from_millis(9000);
        for (i, opt) in all.iter().enumerate() {
            let left = scan_deadline.saturating_duration_since(Instant::now());
            let budget = left.min(Duration::from_millis(900));
            let skipped = budget.is_zero();
            let bytes = if read_only(*opt) || skipped {
                0
            } else {
                clean::measure_within(*opt, budget)
            };
            let row = CleanRow {
                title: opt.label().into(),
                size: if skipped { "—".into() } else { human(bytes).into() },
                note: if skipped { "未量".into() } else { note_of(*opt).into() },
                checked: !skipped && default_checked(*opt) && bytes > 0 && !read_only(*opt),
                danger: read_only(*opt),
                tier: rule_tier(*opt),
                key: i as i32,
                bytes: bytes as f32,
            };
            if !skipped {
                if let Ok(mut cache) = scan_cache().lock() {
                    cache.insert(i as i32, bytes);
                }
            }
            let weak2 = weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak2.upgrade() {
                    let mut rows: Vec<CleanRow> = ui.get_disk_rows().iter().collect();
                    if rows.len() == i {
                        rows.push(row);
                    } else if let Some(slot) = rows.get_mut(i) {
                        *slot = row;
                    }
                    ui.set_disk_rows(ModelRc::new(VecModel::from(rows)));
                    ui.set_disk_progress((i as f32 + 1.0) / total as f32);
                    ui.set_disk_hint(format!("已扫 {}/{} 项 · 可继续勾选", i + 1, total).into());
                    refresh_selection(&ui);
                }
            });
        }
        update_sweep_cache_from_scan();

        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_disk_busy(false);
                ui.set_disk_scanned(true);
                ui.set_disk_hint("扫描完成 · 勾选后清理".into());
                ui.set_disk_progress(1.0);
                refresh_selection(&ui);
                refresh_cleanable(&ui);
            }
        });
    });
}

fn refresh_selection(ui: &Shell) {
    let mut n = 0i32;
    let mut bytes = 0f64;
    for row in ui.get_disk_rows().iter() {
        if row.checked && !row.danger {
            n += 1;
            bytes += row.bytes as f64;
        }
    }
    ui.set_disk_count(n);
    ui.set_disk_selection(if n == 0 {
        "没有勾选".into()
    } else {
        format!("已选 {} 项 · 约 {}", n, human(bytes as u64)).into()
    });
}

// ── 配置读写 ─────────────────────────────────────────
fn config_path() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("APPDATA")?;
    Some(std::path::PathBuf::from(base).join("wc.dyblog.online").join("config.json"))
}

fn read_cfg() -> serde_json::Value {
    let Some(path) = config_path() else {
        return serde_json::json!({});
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return serde_json::json!({});
    };
    serde_json::from_str(&text).unwrap_or_else(|_| serde_json::json!({}))
}

fn write_cfg(value: &serde_json::Value) {
    let Some(path) = config_path() else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_string_pretty(value) {
        let _ = std::fs::write(&path, text);
    }
}

fn cfg_bool(cfg: &serde_json::Value, key: &str, fallback: bool) -> bool {
    cfg.get(key).and_then(|v| v.as_bool()).unwrap_or(fallback)
}

fn set_cfg_bool(key: &str, value: bool) {
    let mut cfg = read_cfg();
    if !cfg.is_object() {
        cfg = serde_json::json!({});
    }
    cfg[key] = serde_json::Value::Bool(value);
    write_cfg(&cfg);
}

fn cfg_int(cfg: &serde_json::Value, key: &str, fallback: i32) -> i32 {
    cfg.get(key)
        .and_then(|v| v.as_i64())
        .map(|v| v as i32)
        .unwrap_or(fallback)
}

fn set_cfg_int(key: &str, value: i32) {
    let mut cfg = read_cfg();
    if !cfg.is_object() {
        cfg = serde_json::json!({});
    }
    cfg[key] = serde_json::Value::from(value);
    write_cfg(&cfg);
}

const VERSION: &str = concat!("Dustless ", env!("CARGO_PKG_VERSION"), " · native");

#[link(name = "shell32")]
extern "system" {
    fn ShellExecuteW(
        hwnd: *mut std::ffi::c_void,
        op: *const u16,
        file: *const u16,
        params: *const u16,
        dir: *const u16,
        show: i32,
    ) -> usize;
}

fn shell_open(target: &str) {
    let op = wide("open");
    let file = wide(target);
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        );
    }
}

// ── 守静页 ───────────────────────────────────────────
fn load_settings(ui: &Shell) {
    let cfg = read_cfg();
    ui.set_set_version(VERSION.into());
    ui.set_set_recycle(cfg_bool(&cfg, "recycle", true));
    ui.set_set_fast_cache(cfg_bool(&cfg, "fast_cache", false));
    ui.set_set_temp_subtree(config::temp_subtree_enabled());
    ui.set_set_manifest(cfg_bool(&cfg, "manifest", true));
    ui.set_set_tray(cfg_bool(&cfg, "tray_on_close", true));
    ui.set_set_exclusions(ModelRc::new(VecModel::from(
        config::exclusions()
            .into_iter()
            .map(|p| p.into())
            .collect::<Vec<slint::SharedString>>(),
    )));
}

fn wire_settings(ui: &Shell) {
    {
        let weak = ui.as_weak();
        ui.on_set_temp_subtree_toggle(move || {
            let Some(ui) = weak.upgrade() else { return };
            let v = !ui.get_set_temp_subtree();
            ui.set_set_temp_subtree(v);
            config::set_temp_subtree(v);
            ui.set_set_hint(
                if v {
                    "大批量走临时子树：开（下次清理生效）。还原后文件落在 ~dltmp 目录里，不是原位。"
                } else {
                    "大批量走临时子树：关（下次清理生效）。逐件删，还原回原位，慢一些。"
                }
                .into(),
            );
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_set_fast_cache_toggle(move || {
            let Some(ui) = weak.upgrade() else { return };
            let v = !ui.get_set_fast_cache();
            ui.set_set_fast_cache(v);
            set_cfg_bool("fast_cache", v);
            ui.set_set_hint(
                format!("缓存永久删除：{}（重启后生效；失败时不会降级删除）", if v { "开" } else { "关" }).into(),
            );
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_set_recycle_toggle(move || {
            let Some(ui) = weak.upgrade() else { return };
            let v = !ui.get_set_recycle();
            ui.set_set_recycle(v);
            set_cfg_bool("recycle", v);
            ui.set_set_hint(format!("删除到回收站：{}（重启生效）", if v { "开" } else { "关" }).into());
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_set_manifest_toggle(move || {
            let Some(ui) = weak.upgrade() else { return };
            let v = !ui.get_set_manifest();
            ui.set_set_manifest(v);
            set_cfg_bool("manifest", v);
            // 关掉清单不是「少写一个文件」，是「以后清掉的东西说不清在哪」。
            // 2026-12-26 实测：manifest=false 时清理走整树通道，目录整个没了、清单也不写，
            // 回收站里有副本但工具不再记路径，等于「不可还原」。这句话必须在这里说。
            ui.set_set_hint(
                if v {
                    "清理清单：开（重启生效）。清掉的文件会记路径，可在清理记录里还原".to_string()
                } else {
                    "清理清单：关（重启生效）。关掉之后清理不再记路径，清掉的东西找不回来——只留一个「不可还原」的空账".to_string()
                }
                .into(),
            );
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_set_tray_toggle(move || {
            let Some(ui) = weak.upgrade() else { return };
            let v = !ui.get_set_tray();
            ui.set_set_tray(v);
            set_cfg_bool("tray_on_close", v);
            tray::set_close_to_tray(v);
            ui.set_set_hint(format!("关窗收托盘：{}（重启生效）", if v { "开" } else { "关" }).into());
        });
    }
    ui.on_set_open_path(move |kind| {
        if kind == "config" {
            if let Some(dir) = config_path().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
                let _ = std::fs::create_dir_all(&dir);
                shell_open(&dir.to_string_lossy());
            }
        }
    });
    {
        let weak = ui.as_weak();
        ui.on_set_add_exclusion(move || {
            let Some(ui) = weak.upgrade() else { return };
            let Some(folder) = pick_folder("选一个永远不要清理的目录", false) else {
                return;
            };
            let mut list: Vec<String> = ui.get_set_exclusions().iter().map(|p| p.to_string()).collect();
            if list.iter().any(|p| p.eq_ignore_ascii_case(&folder)) {
                ui.set_set_hint("这个目录已经在列表里了".into());
                return;
            }
            list.push(folder);
            ui.set_set_exclusions(ModelRc::new(VecModel::from(
                list.iter()
                    .map(|p| p.as_str().into())
                    .collect::<Vec<slint::SharedString>>(),
            )));
            let ok = config::set_exclusions(list);
            if ok { rule_library::invalidate_measurement(); fill_zidu(&ui); }
            ui.set_set_hint(if ok { "已保存，马上生效".into() } else { "写入配置失败".into() });
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_set_remove_exclusion(move |idx| {
            let Some(ui) = weak.upgrade() else { return };
            let mut list: Vec<String> = ui.get_set_exclusions().iter().map(|p| p.to_string()).collect();
            let i = idx as usize;
            if i < list.len() {
                list.remove(i);
            }
            ui.set_set_exclusions(ModelRc::new(VecModel::from(
                list.iter()
                    .map(|p| p.as_str().into())
                    .collect::<Vec<slint::SharedString>>(),
            )));
            let ok = config::set_exclusions(list);
            if ok { rule_library::invalidate_measurement(); fill_zidu(&ui); }
            ui.set_set_hint(if ok { "已移除，马上生效".into() } else { "写入配置失败".into() });
        });
    }

    // ── 清除缓存：只碰能再生的东西 ──
    {
        let weak = ui.as_weak();
        ui.on_set_clear_cache(move || {
            let Some(ui) = weak.upgrade() else { return };
            if let Ok(mut c) = scan_cache().lock() {
                c.clear();
            }
            set_cfg_int("home_mode", 0);
            set_cfg_bool("rail_collapsed", false);
            ui.set_home_mode(0);
            ui.set_rail_open(true);
            ui.set_page(0);
            ui.set_set_hint("已清 · 扫描记忆、窗口与折叠状态、导入历史都归零".into());
        });
    }

    // ── 重置全部数据：连账本一起清，第二次才真动手 ──
    {
        let weak = ui.as_weak();
        ui.on_set_reset_all(move || {
            let Some(ui) = weak.upgrade() else { return };
            if !ui.get_set_confirm_reset() {
                ui.set_set_confirm_reset(true);
                ui.set_set_hint("再点一次才真清 · 搬迁记录会一起没".into());
                std::thread::spawn({
                    let weak = ui.as_weak();
                    move || {
                        std::thread::sleep(Duration::from_millis(4000));
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(u) = weak.upgrade() {
                                if u.get_set_confirm_reset() {
                                    u.set_set_confirm_reset(false);
                                    u.set_set_hint("".into());
                                }
                            }
                        });
                    }
                });
                return;
            }
            let Some(cfg) = config_path() else { return };
            let dir = cfg.parent().map(|d| d.to_path_buf());
            let _ = std::fs::remove_file(&cfg);
            if let Some(d) = &dir {
                let _ = std::fs::remove_file(d.join("last-clean.tsv"));
                let _ = std::fs::remove_file(d.join("config.json.bak"));
                // 搬迁账本：指针还在，账本没了就搬不回来
                if let Ok(rd) = std::fs::read_dir(d) {
                    for e in rd.flatten() {
                        let n = e.file_name().to_string_lossy().to_lowercase();
                        if n.contains("journal") || n.ends_with(".moved") {
                            let _ = std::fs::remove_file(e.path());
                        }
                    }
                }
            }
            if let Ok(mut c) = scan_cache().lock() {
                c.clear();
            }
            ui.set_set_confirm_reset(false);
            ui.set_set_hint("已重置 · 搬迁记录已清，剩下的只能手搬".into());
        });
    }
}

// ── 徙页 ─────────────────────────────────────────────
fn load_move_drives(ui: &Shell) {
    static LOADING: AtomicBool = AtomicBool::new(false);
    if LOADING.swap(true, Ordering::AcqRel) { return; }
    ui.set_move_hint("正在后台读取目标磁盘…".into());
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let drives: Vec<String> = move_engine::get_available_drives()
            .unwrap_or_default().into_iter().map(|d| d.letter).collect();
        let _ = slint::invoke_from_event_loop(move || {
            LOADING.store(false, Ordering::Release);
            if let Some(ui) = weak.upgrade() {
                let empty = drives.is_empty();
                ui.set_move_drives(ModelRc::new(VecModel::from(
                    drives.into_iter().map(slint::SharedString::from).collect::<Vec<_>>()
                )));
                ui.set_move_drive(0);
                ui.set_move_hint(if empty { "没有其他固定磁盘可搬" } else { "先选一项，再挑目标盘" }.into());
            }
        });
    });
}

fn wire_move(ui: &Shell) {
    {
        let weak = ui.as_weak();
        ui.on_move_pick(move |idx| {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_move_picked(idx);
            let rows: Vec<AppRow> = ui.get_move_apps().iter().collect();
            if let Some(r) = rows.get(idx as usize) {
                ui.set_move_name(r.name.clone());
                ui.set_move_path(r.path.clone());
                ui.set_move_size(r.size.clone());
                ui.set_move_moved(r.moved);
            }
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_move_drive_index(move |idx| {
            if let Some(ui) = weak.upgrade() {
                ui.set_move_drive(idx);
            }
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_move_start(move || {
            let Some(ui) = weak.upgrade() else { return };
            let idx = ui.get_move_picked();
            if idx < 0 {
                ui.set_move_hint("先选一项".into());
                return;
            }
            let rows: Vec<AppRow> = ui.get_move_apps().iter().collect();
            let Some(row) = rows.get(idx as usize) else { return };
            if row.moved {
                return;
            }
            let drives: Vec<String> = ui.get_move_drives().iter().map(|d| d.to_string()).collect();
            let Some(target) = drives.get(ui.get_move_drive() as usize) else {
                ui.set_move_hint("先挑一个目标盘".into());
                return;
            };
            run_move_job(
                ui.as_weak(),
                row.key.to_string(),
                row.src.to_string(),
                row.name.to_string(),
                target.clone(),
            );
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_move_undo(move |key| {
            let Some(ui) = weak.upgrade() else { return };
            let rows: Vec<RecRow> = ui.get_move_records().iter().collect();
            let Some(rec) = rows.iter().find(|r| r.key.as_str() == key.as_str()) else { return };
            run_undo_job(ui.as_weak(), key.to_string(), rec.from.to_string());
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_move_rescan(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_move_picked(-1);
                ui.set_move_name("".into());
                ui.set_move_path("".into());
                ui.set_move_size("".into());
                start_move_scan(ui.as_weak());
            }
        });
    }
}

fn start_move_scan(weak: slint::Weak<Shell>) {
    if let Some(ui) = weak.upgrade() {
        ui.set_move_busy(true);
        ui.set_move_progress(0.0);
        ui.set_move_hint("正在扫已安装的软件…".into());
    }
    std::thread::spawn(move || {
        let list = move_engine::scan_software().unwrap_or_default();
        let rows: Vec<AppRow> = list
            .iter()
            .filter(|item| item.exists && !item.source_path.is_empty())
            .map(|item| AppRow {
                key: item.key.clone().into(),
                name: item.display_name.clone().into(),
                path: item.display_path.clone().into(),
                size: human(item.size_bytes).into(),
                state: if item.is_moved {
                    // 只写「已搬移」等于没说清搬去了哪儿。源路径此时是 junction，
                    // 读一次链接目标就能把盘符带上；读不到就退回三个字，不编。
                    let raw = std::fs::read_link(format!("\\\\?\\{}", item.source_path))
                        .ok()
                        .map(|p| p.to_string_lossy().trim_start_matches("\\\\?\\").to_string());
                    match raw.and_then(|p| p.split('\\').next().map(|s| s.to_string())) {
                        Some(drive) if !drive.is_empty() => format!("已搬移 · {drive}").into(),
                        _ => "已搬移".into(),
                    }
                } else {
                    "".into()
                },
                moved: item.is_moved,
                src: item.source_path.clone().into(),
            })
            .collect();
        let count = rows.len();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_move_apps(ModelRc::new(VecModel::from(rows)));
                ui.set_move_busy(false);
                ui.set_move_hint(format!("共 {count} 项 · 按占用排序").into());
            }
        });
    });
}

fn refresh_move_records(weak: slint::Weak<Shell>) {
    std::thread::spawn(move || {
        let recs = move_engine::list_move_records().unwrap_or_default();
        let rows: Vec<RecRow> = recs
            .iter()
            .map(|item| RecRow {
                key: item.key.clone().into(),
                name: item.display_name.clone().into(),
                from: item.source_path.clone().into(),
                to: item.target_path.clone().into(),
                size: human(item.size_bytes).into(),
            })
            .collect();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_move_records(ModelRc::new(VecModel::from(rows)));
            }
        });
    });
}

fn run_move_job(
    weak: slint::Weak<Shell>,
    key: String,
    src: String,
    name: String,
    drive: String,
) {
    let Some(ui) = weak.upgrade() else { return };
    if ui.get_move_busy() {
        return;
    }
    ui.set_move_busy(true);
    ui.set_move_progress(0.0);
    ui.set_move_hint(format!("搬到 {drive} 中，别关窗口…").into());

    let progress = move_engine::Progress::default();
    if let Ok(mut slot) = CUR_MOVE_JOB.lock() {
        *slot = Some(progress.clone());
    }
    let done = Arc::new(AtomicBool::new(false));
    let p2 = progress.clone();
    let done2 = done.clone();
    let weak2 = weak.clone();
    std::thread::spawn(move || {
        let result = move_engine::move_software(&p2, key, src, drive, name, None);
        done2.store(true, Ordering::SeqCst);
        let _ = slint::invoke_from_event_loop(move || {
            if let Ok(mut slot) = CUR_MOVE_JOB.lock() {
                *slot = None;
            }
            if let Some(ui) = weak2.upgrade() {
                ui.set_move_busy(false);
                ui.set_move_progress(1.0);
                let note = match result {
                    Ok(r) if r.recovery_required => {
                        "搬完了，但旧目录没清干净，可以手动删".to_string()
                    }
                    Ok(_) => "搬完了，原位已留目录联接".to_string(),
                    Err(error) => error,
                };
                ui.set_move_hint(note.into());
                start_move_scan(ui.as_weak());
                refresh_move_records(ui.as_weak());
            }
        });
    });

    // 进度轮询：搬到一半时让进度条动起来
    let weak3 = weak.clone();
    let progress3 = progress.clone();
    let done3 = done.clone();
    std::thread::spawn(move || {
        while !done3.load(Ordering::SeqCst) {
            let pct = progress3.percent();
            let status = progress3.status();
            let weak4 = weak3.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak4.upgrade() {
                    ui.set_move_progress(pct);
                    if !status.is_empty() {
                        ui.set_move_hint(describe_move_status(&status).into());
                    }
                }
            });
            std::thread::sleep(Duration::from_millis(250));
        }
    });
}

fn describe_move_status(status: &str) -> &'static str {
    match status {
        "copying" => "正在复制并逐个文件校验…",
        "switching" => "复制完了，正在切换目录…",
        "restoring" => "正在搬回原位…",
        "cleaning_up" => "正在清理旧的副本…",
        "done" => "完成",
        _ => "处理中…",
    }
}

fn run_undo_job(weak: slint::Weak<Shell>, key: String, source: String) {
    let Some(ui) = weak.upgrade() else { return };
    if ui.get_move_busy() {
        return;
    }
    ui.set_move_busy(true);
    ui.set_move_progress(0.0);
    ui.set_move_hint("正在搬回原位…".into());
    let progress = move_engine::Progress::default();
    if let Ok(mut slot) = CUR_MOVE_JOB.lock() {
        *slot = Some(progress.clone());
    }
    let p2 = progress.clone();
    let weak2 = weak.clone();
    std::thread::spawn(move || {
        let result = move_engine::undo_software_move(&p2, key, source);
        let _ = slint::invoke_from_event_loop(move || {
            if let Ok(mut slot) = CUR_MOVE_JOB.lock() {
                *slot = None;
            }
            if let Some(ui) = weak2.upgrade() {
                ui.set_move_busy(false);
                ui.set_move_progress(1.0);
                ui.set_move_hint(
                    match result {
                        Ok(()) => "已经搬回原位".to_string(),
                        Err(error) => error,
                    }
                    .into(),
                );
                start_move_scan(ui.as_weak());
                refresh_move_records(ui.as_weak());
            }
        });
    });
}

// ── 系统目录选择器 ───────────────────────────────────
#[repr(C)]
struct BrowseInfoW {
    hwnd_owner: isize,
    pidl_root: *const std::ffi::c_void,
    display_name: *const u16,
    title: *const u16,
    flags: u32,
    callback: isize,
    lparam: isize,
    image: i32,
}

#[link(name = "shell32")]
extern "system" {
    fn SHBrowseForFolderW(info: *mut BrowseInfoW) -> *const std::ffi::c_void;
    fn SHGetPathFromIDListW(pidl: *const std::ffi::c_void, path: *mut u16) -> i32;
}

#[link(name = "ole32")]
extern "system" {
    fn CoTaskMemFree(ptr: *const std::ffi::c_void);
    fn CoInitializeEx(reserved: *const std::ffi::c_void, mode: u32) -> i32;
}

fn pick_folder(title: &str, include_files: bool) -> Option<String> {
    const BIF_RETURNONLYFSDIRS: u32 = 0x0001;
    const BIF_NEWDIALOGSTYLE: u32 = 0x0040;
    // 允许在目录对话框里点中文件：比另写一套 GetOpenFileNameW 的结构体省事得多
    const BIF_BROWSEINCLUDEFILES: u32 = 0x4000;
    let caption = wide(title);
    let display = [0u16; 260];
    unsafe {
        // 0x2 = COINIT_APARTMENTTHREADED，重复调用返回 RPC_E_CHANGED_MODE 也无妨
        CoInitializeEx(std::ptr::null(), 0x2);
        let mut info = BrowseInfoW {
            hwnd_owner: 0,
            pidl_root: std::ptr::null(),
            display_name: display.as_ptr(),
            title: caption.as_ptr(),
            flags: BIF_RETURNONLYFSDIRS
                | BIF_NEWDIALOGSTYLE
                | if include_files { BIF_BROWSEINCLUDEFILES } else { 0 },
            callback: 0,
            lparam: 0,
            image: 0,
        };
        let pidl = SHBrowseForFolderW(&mut info);
        if pidl.is_null() {
            return None;
        }
        let mut buf = [0u16; 260];
        let ok = SHGetPathFromIDListW(pidl, buf.as_mut_ptr());
        CoTaskMemFree(pidl);
        if ok == 0 {
            return None;
        }
        let len = buf.iter().position(|c| *c == 0).unwrap_or(0);
        Some(String::from_utf16_lossy(&buf[..len]))
    }
}

// ── 窗口按钮 ─────────────────────────────────────────
#[link(name = "user32")]
extern "system" {
    fn GetForegroundWindow() -> isize;
    fn ShowWindow(hwnd: isize, cmd: i32) -> i32;
    fn PostMessageW(hwnd: isize, msg: u32, w: usize, l: isize) -> i32;
    fn ReleaseCapture() -> i32;
    fn SendMessageW(hwnd: isize, msg: u32, w: usize, l: isize) -> isize;
    fn IsZoomed(hwnd: isize) -> i32;
    fn SetWindowPos(hwnd: isize, after: isize, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    fn MonitorFromWindow(hwnd: isize, flags: u32) -> isize;
    fn GetMonitorInfoW(monitor: isize, info: *mut MonitorInfo) -> i32;
    fn GetWindowRect(hwnd: isize, rect: *mut Rect) -> i32;
    fn GetDpiForWindow(hwnd: isize) -> u32;
    fn EnumWindows(cb: unsafe extern "system" fn(isize, isize) -> i32, param: isize) -> i32;
    fn GetWindowThreadProcessId(hwnd: isize, pid: *mut u32) -> u32;
    fn GetWindowTextW(hwnd: isize, buf: *mut u16, max: i32) -> i32;
    fn IsWindowVisible(hwnd: isize) -> i32;
}

#[repr(C)]
#[derive(Debug)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
struct MonitorInfo {
    size: u32,
    monitor: Rect,
    work: Rect,
    flags: u32,
}

const SWP_NOZORDER: u32 = 0x0004;
const SWP_NOACTIVATE: u32 = 0x0010;

/// 窗口现在是铺满状态还是常规尺寸。自绘标题栏没法问系统（这窗口本来就没有最大化框）。
static MAXED: AtomicBool = AtomicBool::new(false);

/// 临时诊断：把窗口动作写到 OMNI_DEBUG_LOG 指定的文件里（不设环境变量就什么都不做）。
fn dbg_log(msg: &str) {
    static DBG_PATH: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
    let path = DBG_PATH.get_or_init(|| {
        // 环境变量优先；其次是命令行 --dbg-log <路径>（GUI 进程拿不到控制台，只能落文件）
        if let Some(p) = std::env::var_os("OMNI_DEBUG_LOG") {
            return Some(std::path::PathBuf::from(p));
        }
        let args: Vec<String> = std::env::args().collect();
        args.iter()
            .position(|a| a == "--dbg-log")
            .and_then(|i| args.get(i + 1).cloned())
            .map(std::path::PathBuf::from)
    });
    if let Some(path) = path {
        use std::io::Write;
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(file, "{msg}");
        }
    }
}


fn dpi_scale(hwnd: isize) -> f32 {
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 {
        1.0
    } else {
        dpi as f32 / 96.0
    }
}

fn work_area(hwnd: isize) -> Rect {
    unsafe {
        let monitor = MonitorFromWindow(hwnd, 2); // MONITOR_DEFAULTTONEAREST
        let mut info = MonitorInfo {
            size: std::mem::size_of::<MonitorInfo>() as u32,
            monitor: Rect { left: 0, top: 0, right: 0, bottom: 0 },
            work: Rect { left: 0, top: 0, right: 1920, bottom: 1080 },
            flags: 0,
        };
        if monitor != 0 && GetMonitorInfoW(monitor, &mut info) != 0 {
            return info.work;
        }
        Rect { left: 0, top: 0, right: 1920, bottom: 1080 }
    }
}

/// 铺满工作区 / 回到 1040×680 居中。
/// 不用 SW_MAXIMIZE：这窗口是无边框的 WS_POPUP，系统根本不认最大化，发了也是白发。
fn toggle_max(hwnd: isize) {
    unsafe {
        let work = work_area(hwnd);
        let (wx, wy) = (work.left, work.top);
        let (ww, wh) = (work.right - work.left, work.bottom - work.top);
        // 不靠内存里那个开关，直接量当前窗口：已经铺满就还原，否则铺满。
        // 这样哪怕中途手动拖过边、换过 DPI，按一下也一定对。
        let mut rc = Rect { left: 0, top: 0, right: 0, bottom: 0 };
        let got = GetWindowRect(hwnd, &mut rc) != 0;
        let filled = got
            && (rc.left - wx).abs() <= 2
            && (rc.top - wy).abs() <= 2
            && ((rc.right - rc.left) - ww).abs() <= 2
            && ((rc.bottom - rc.top) - wh).abs() <= 2;
        dbg_log(&format!(
            "[max] work={work:?} rect={rc:?} filled={filled}"
        ));
        if filled {
            let s = dpi_scale(hwnd);
            let (w, h) = ((1040.0 * s) as i32, (680.0 * s) as i32);
            SetWindowPos(
                hwnd,
                0,
                wx + (ww - w) / 2,
                wy + (wh - h) / 2,
                w,
                h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            MAXED.store(false, Ordering::SeqCst);
        } else {
            SetWindowPos(hwnd, 0, wx, wy, ww, wh, SWP_NOZORDER | SWP_NOACTIVATE);
            MAXED.store(true, Ordering::SeqCst);
        }
    }
}

// ── 最小窗口尺寸：逻辑 960×620 ────────────────────────
// Slint 1.16 的 Window 只暴露 set_size，winit 后端也没把 min-size 透出来；
// 这里用 200 ms 一次的夹回把窗口按在下限之上（拖边框时会短暂变小，松手前就回位）。
const MIN_WINDOW_W: f32 = 960.0;
const MIN_WINDOW_H: f32 = 620.0;

static OWN_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
static OWN_PID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// 按 pid + 标题前缀找自己的主窗。
/// 不能用 tray::main_hwnd()：那里要求标题**等于** "Dustless"，只读预览窗的标题是
/// "Dustless · 只读设计预览"，等号匹配会一个都找不到，最小尺寸就形同没装。
unsafe extern "system" fn own_window_cb(hwnd: isize, _param: isize) -> i32 {
    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if pid != OWN_PID.load(Ordering::SeqCst) || IsWindowVisible(hwnd) == 0 {
        return 1;
    }
    let mut buf = [0u16; 96];
    let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), 95);
    if n > 0 {
        let title = String::from_utf16_lossy(&buf[..n as usize]);
        if title.starts_with("Dustless") {
            OWN_HWND.store(hwnd, Ordering::SeqCst);
            return 0;
        }
    }
    1
}

fn own_window_hwnd() -> isize {
    OWN_PID.store(std::process::id(), Ordering::SeqCst);
    OWN_HWND.store(0, Ordering::SeqCst);
    unsafe {
        EnumWindows(own_window_cb, 0);
    }
    OWN_HWND.load(Ordering::SeqCst)
}

fn clamp_min_window() {
    static HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
    // 上一次按 DPI 算出的物理下限；0 表示还没算过。稳态每 tick 只问一次 GetWindowRect，
    // 不碰 DPI、不碰 SetWindowPos（200 ms 永久定时器，能省的 API 都省掉）。
    static MIN_W: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
    static MIN_H: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
    let mut hwnd = HWND.load(Ordering::SeqCst);
    if hwnd == 0 {
        hwnd = own_window_hwnd();
        if hwnd == 0 {
            return;
        }
        HWND.store(hwnd, Ordering::SeqCst);
    }
    unsafe {
        let mut rc = Rect { left: 0, top: 0, right: 0, bottom: 0 };
        if GetWindowRect(hwnd, &mut rc) == 0 {
            return;
        }
        let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
        let (cw, ch) = (MIN_W.load(Ordering::Relaxed), MIN_H.load(Ordering::Relaxed));
        if cw > 0 && w >= cw && h >= ch {
            return;
        }
        // 只有首次、被拖小、或换了显示器才会走到这里：按当前 DPI 重算下限。
        let s = dpi_scale(hwnd);
        let min_w = (MIN_WINDOW_W * s).round() as i32;
        let min_h = (MIN_WINDOW_H * s).round() as i32;
        MIN_W.store(min_w, Ordering::Relaxed);
        MIN_H.store(min_h, Ordering::Relaxed);
        if w >= min_w && h >= min_h {
            return;
        }
        let (nw, nh) = (w.max(min_w), h.max(min_h));
        dbg_log(&format!("[min] {w}x{h} -> {nw}x{nh} (scale {s})"));
        SetWindowPos(hwnd, 0, rc.left, rc.top, nw, nh, SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

/// 概览页底部那行「版本 · 检查更新」。
/// 一次点击按当前状态分流：空闲 → 查；已查到新版 → 下载并替换；查/下载中 → 忽略；已升级完 → 忽略。
fn setup_update_entry(ui: &Shell) {
    use std::sync::atomic::AtomicU8;

    const IDLE: u8 = 0;
    const CHECKING: u8 = 1;
    const HAS_UPDATE: u8 = 2;
    const DOWNLOADING: u8 = 3;
    const DONE: u8 = 4;

    /// 界面只有一行字，失败原因得掐短；完整原因 CLI 会原样打出来。
    fn shorten(raw: &str, limit: usize) -> String {
        let cleaned = raw.replace('\n', " ");
        if cleaned.chars().count() <= limit {
            return cleaned;
        }
        let mut out: String = cleaned.chars().take(limit).collect();
        out.push('…');
        out
    }

    let version = env!("CARGO_PKG_VERSION");
    ui.set_home_update(format!("v{version} · 检查更新").into());
    ui.set_home_update_busy(false);

    let phase = std::sync::Arc::new(AtomicU8::new(IDLE));
    let found = std::sync::Arc::new(Mutex::new(None::<update::Info>));

    let weak = ui.as_weak();
    let version_owned = version.to_string();
    ui.on_home_update_check(move || {
        let state = phase.load(Ordering::SeqCst);
        if state == CHECKING || state == DOWNLOADING || state == DONE {
            return;
        }
        if state == HAS_UPDATE {
            let Some(info) = found.lock().ok().and_then(|slot| slot.clone()) else {
                return;
            };
            phase.store(DOWNLOADING, Ordering::SeqCst);
            if let Some(ui) = weak.upgrade() {
                ui.set_home_update_busy(true);
                ui.set_home_update(format!("正在下载 {} · 0%", info.latest).into());
            }
            let weak_dl = weak.clone();
            let phase_dl = phase.clone();
            std::thread::spawn(move || {
                // 进度：直接读暂存文件涨到多少，比起解析 curl 的输出稳。
                let stop = std::sync::Arc::new(AtomicBool::new(false));
                if let (Some(staged), Some(total)) = (update::staged_path(), info.size) {
                    if total > 0 {
                        let weak_p = weak_dl.clone();
                        let stop_p = stop.clone();
                        let latest = info.latest.clone();
                        std::thread::spawn(move || {
                            while !stop_p.load(Ordering::SeqCst) {
                                std::thread::sleep(Duration::from_millis(400));
                                let done = std::fs::metadata(&staged).map(|m| m.len()).unwrap_or(0);
                                let pct = (done.min(total) * 100 / total);
                                let text = format!("正在下载 {latest} · {pct}%");
                                let weak_pp = weak_p.clone();
                                let _ = slint::invoke_from_event_loop(move || {
                                    if let Some(ui) = weak_pp.upgrade() {
                                        if ui.get_home_update_busy() {
                                            ui.set_home_update(text.into());
                                        }
                                    }
                                });
                            }
                        });
                    }
                }
                let result = update::apply();
                stop.store(true, Ordering::SeqCst);
                match result {
                    Ok(applied) => {
                        phase_dl.store(DONE, Ordering::SeqCst);
                        let latest = applied.to.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = weak_dl.upgrade() {
                                ui.set_home_update_busy(false);
                                ui.set_home_update(
                                    format!("已升级到 {latest} · 关掉重开即生效").into(),
                                );
                            }
                        });
                    }
                    Err(error) => {
                        phase_dl.store(HAS_UPDATE, Ordering::SeqCst);
                        let text = format!("没升成 · {}（点此重试）", shorten(&error, 44));
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = weak_dl.upgrade() {
                                ui.set_home_update_busy(false);
                                ui.set_home_update(text.into());
                            }
                        });
                    }
                }
            });
            return;
        }

        phase.store(CHECKING, Ordering::SeqCst);
        if let Some(ui) = weak.upgrade() {
            ui.set_home_update_busy(true);
            ui.set_home_update(format!("v{version_owned} · 正在查…").into());
        }
        let weak_c = weak.clone();
        let phase_c = phase.clone();
        let found_c = found.clone();
        std::thread::spawn(move || match update::check() {
            Ok(info) => {
                let current = info.current.clone();
                let latest = info.latest.clone();
                let newer = info.newer;
                if newer {
                    phase_c.store(HAS_UPDATE, Ordering::SeqCst);
                    if let Ok(mut slot) = found_c.lock() {
                        *slot = Some(info);
                    }
                } else {
                    phase_c.store(IDLE, Ordering::SeqCst);
                }
                let text = if newer {
                    format!("v{current} → {latest} · 点此升级")
                } else {
                    format!("v{current} · 已是最新")
                };
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak_c.upgrade() {
                        ui.set_home_update_busy(false);
                        ui.set_home_update(text.into());
                    }
                });
            }
            Err(error) => {
                phase_c.store(IDLE, Ordering::SeqCst);
                let text = format!("检查没成 · {}（点此重试）", shorten(&error, 40));
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak_c.upgrade() {
                        ui.set_home_update_busy(false);
                        ui.set_home_update(text.into());
                    }
                });
            }
        });
    });
}

/// 装一次就够了：第一次量到 HWND 立刻夹一次，之后每 200 ms 兜一次。
/// 拖边框、程序化 SetWindowPos、--preview-width 之外的任何入口都会被这一层按住。
pub(crate) fn install_min_window() {
    let timer = slint::Timer::default();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(200),
        clamp_min_window,
    );
    // Timer 一旦析构就不再触发；这个定时器要活到进程结束。
    Box::leak(Box::new(timer));
}

/// 自绘标题栏上的三个动作：拖动 / 最小化 / 关闭。
/// 都作用在当前前台窗口上——点标题栏时它一定已经是前台。
pub(crate) fn window_cmd(cmd: &str) {
    static LAST_DRAG: std::sync::OnceLock<std::sync::Mutex<Option<Instant>>> =
        std::sync::OnceLock::new();
    dbg_log(&format!("[cmd] {cmd}"));
    unsafe {
        // 先按「自己的 pid + 标题」找主窗；找不到才退回前台窗口。
        // 只认前台窗口会出事：窗口没被激活时前台是别人的，按一下会去量别人的窗口。
        let mut hwnd = crate::tray::main_hwnd();
        if hwnd == 0 {
            hwnd = GetForegroundWindow();
        }
        dbg_log(&format!("[cmd] hwnd={hwnd}"));
        if hwnd == 0 {
            return;
        }
        match cmd {
            "min" => {
                ShowWindow(hwnd, 6); // SW_MINIMIZE
            }
            "tray" => {
                // 收进托盘：隐藏窗口，托盘左键仍能叫回来
                ShowWindow(hwnd, 0); // SW_HIDE
            }
            "max" => {
                toggle_max(hwnd);
            }
            "restore" => {
                if MAXED.load(Ordering::SeqCst) {
                    toggle_max(hwnd);
                }
            }
            "close" => {
                // 走 WM_CLOSE，那条“关窗 = 收进托盘”的钩子照样生效
                PostMessageW(hwnd, 0x0010, 0, 0);
            }
            "drag" => {
                // 双击标题栏 = 铺满 / 还原；单击才是拖窗口
                let now = Instant::now();
                let double = {
                    let store = LAST_DRAG.get_or_init(|| std::sync::Mutex::new(None));
                    let mut guard = store.lock().unwrap_or_else(|e| e.into_inner());
                    let is_double = guard
                        .map(|t| now.duration_since(t) < Duration::from_millis(380))
                        .unwrap_or(false);
                    *guard = if is_double { None } else { Some(now) };
                    is_double
                };
                if double {
                    toggle_max(hwnd);
                } else {
                    // 交给系统的非客户区拖拽，贴边吸附还是原生的
                    ReleaseCapture();
                    SendMessageW(hwnd, 0x00A1, 2, 0); // WM_NCLBUTTONDOWN / HTCAPTION
                }
            }
            _ => {}
        }
    }
}
