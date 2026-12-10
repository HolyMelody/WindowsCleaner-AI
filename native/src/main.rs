#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

slint::include_modules!();

mod ai_models;
mod ai_tools;
mod apps;
mod clean;
mod config;
mod dev;
mod disk;
mod file_cleanup;
mod logger;
mod manifest;
mod move_engine;
mod paths;
mod recycle;
mod system_leftover;
mod tencent;
mod tray;
mod undo;
mod winapp2;

use clean::{CleanOption, CleanResult};
use slint::{Model, ModelRc, VecModel};
use std::os::windows::ffi::OsStrExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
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

/// 左侧栏的五个页：0 概览 / 1 涤除 / 2 徙 / 3 守静 / 4 玄同
const PAGE_HOME: i32 = 0;
const PAGE_DISK: i32 = 1;
const PAGE_MOVE: i32 = 2;
const PAGE_SETTINGS: i32 = 3;
const PAGE_ABOUT: i32 = 4;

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
        String::new()
    }
}

/// 量环那段弧：从正上方顺时针画 frac 圈。传的是 SVG path，直接喂给 Slint 的 Path。
fn arc_path(frac: f64) -> String {
    let f = frac.clamp(0.0005, 0.9995);
    let (cx, cy, r) = (120.0f64, 120.0f64, 104.0f64);
    let a = f * std::f64::consts::TAU - std::f64::consts::FRAC_PI_2;
    let x = cx + r * a.cos();
    let y = cy + r * a.sin();
    let large = if f > 0.5 { 1 } else { 0 };
    format!("M 120 16 A 104 104 0 {large} 1 {x:.2} {y:.2}")
}

/// C 盘专清这一页拿到的全部条目，下标即界面的 key。
fn all_options() -> Vec<CleanOption> {
    let mut v: Vec<CleanOption> = clean::quick_options().to_vec();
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

/// 默认勾选：常规缓存推荐清；回收站、模型、聊天缓存默认不动。
fn default_checked(o: CleanOption) -> bool {
    !matches!(
        o,
        CleanOption::RecycleBin | CleanOption::AiModels | CleanOption::TencentCache
    )
}

/// 只展示、不可勾选（要靠系统工具或需单独确认）。
fn read_only(o: CleanOption) -> bool {
    matches!(o, CleanOption::RestorePoints | CleanOption::Hibernation)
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

/// 概览页的全部数字：主数字是「剩余」，不是「已用」。
fn fill_home(ui: &Shell) {
    let disks = read_disks();
    if let Some(c) = disks.iter().find(|d| d.letter == "C:") {
        let left = c.total - c.used;
        ui.set_home_used(format!("{:.1}", c.used).into());
        ui.set_home_total(format!("{:.1}", c.total).into());
        ui.set_home_left(format!("{:.1}", left).into());
        ui.set_home_arc(arc_path(left / c.total).into());
    }
    let others: Vec<DriveRow> = disks
        .iter()
        .filter(|d| d.letter != "C:")
        .map(|d| DriveRow {
            letter: d.letter.clone().into(),
            used: format!("{:.1}", d.used).into(),
            total: format!("{:.1}", d.total).into(),
            left: format!("{:.1}", d.total - d.used).into(),
        })
        .collect();
    ui.set_home_others(ModelRc::new(VecModel::from(others)));
}

/// 涤除页的容量口径：主数字同样是「剩余」。
fn fill_disk_usage(ui: &Shell) {
    if let Some(c) = read_disks().into_iter().find(|d| d.letter == "C:") {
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

// 托盘在别的线程上，拿不到窗口句柄；把弱引用挂在 UI 线程的 thread-local 里，
// 由托盘发一条「切到第几页」的请求，闭包回到 UI 线程再取。
thread_local! {
    static UI_HANDLE: std::cell::RefCell<Option<slint::Weak<Shell>>> =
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

fn main() -> Result<(), slint::PlatformError> {
    // 第二个实例不做任何事：把已有窗口顶到前台后退出
    if !tray::acquire_single_instance() {
        return Ok(());
    }

    let ui = Shell::new()?;
    UI_HANDLE.with(|h| *h.borrow_mut() = Some(ui.as_weak()));
    ui.on_win_cmd(|c| window_cmd(c.as_str()));
    tray::set_close_to_tray(cfg_bool(&read_cfg(), "tray_on_close", true));
    tray::start_tray();

    let started = Instant::now();
    fill_home(&ui);
    fill_disk_usage(&ui);
    ui.set_set_version(VERSION.into());
    ui.set_about_version(VERSION.into());
    ui.set_home_foot(
        format!(
            "本地运行，不联网 · 用时 {} ms",
            started.elapsed().as_millis().max(1)
        )
        .into(),
    );

    // ── 导航：只切页，不开窗口 ──
    {
        let weak = ui.as_weak();
        ui.on_goto(move |p| {
            if let Some(ui) = weak.upgrade() {
                goto(&ui, p);
            }
        });
    }

    // ── 概览：拂拭 ──
    {
        let weak = ui.as_weak();
        ui.on_home_clean(move || {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_home_busy() {
                return;
            }
            ui.set_home_busy(true);
            ui.set_home_foot("正在拂拭推荐项…".into());
            let weak2 = ui.as_weak();
            std::thread::spawn(move || {
                let opts: Vec<CleanOption> = clean::quick_options()
                    .iter()
                    .copied()
                    .filter(|o| !read_only(*o) && default_checked(*o))
                    .collect();
                let r = clean::run(&opts);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak2.upgrade() {
                        ui.set_home_busy(false);
                        ui.set_home_foot(summary(&r).into());
                        fill_home(&ui);
                        fill_disk_usage(&ui);
                    }
                });
            });
        });
    }

    // ── 概览：复归（从回收站捞回上一次删的）──
    {
        let weak = ui.as_weak();
        ui.on_home_undo(move || {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_home_busy() {
                return;
            }
            ui.set_home_busy(true);
            ui.set_home_foot("正在从回收站找回上一次删掉的东西…".into());
            let weak2 = ui.as_weak();
            std::thread::spawn(move || {
                let report = std::panic::catch_unwind(undo::restore_last_clean).ok();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak2.upgrade() {
                        ui.set_home_busy(false);
                        let note = match report {
                            Some(r) if r.empty => "没有可撤销的清单".to_string(),
                            Some(r) => format!(
                                "已找回 {} 项 · {}　跳过 {} 项",
                                r.restored,
                                human(r.bytes),
                                r.skipped
                            ),
                            None => "撤销过程出错，详见日志".to_string(),
                        };
                        ui.set_home_foot(note.into());
                        fill_home(&ui);
                    }
                });
            });
        });
    }

    // ── 概览：进专清页 ──
    {
        let weak = ui.as_weak();
        ui.on_home_open(move |_| {
            if let Some(ui) = weak.upgrade() {
                goto(&ui, PAGE_DISK);
            }
        });
    }

    // ── 概览：其他盘直接开资源管理器 ──
    {
        let weak = ui.as_weak();
        ui.on_home_drive(move |letter| {
            let Some(ui) = weak.upgrade() else { return };
            let target = format!("{}\\", letter.trim_end_matches('\\'));
            shell_open(&target);
            ui.set_home_foot(format!("已打开 {target}").into());
        });
    }

    wire_disk(&ui);
    wire_move(&ui);
    wire_settings(&ui);

    // ── 玄同：两个仓库地址 ──
    ui.on_about_open_url(|kind| {
        let url = if kind == "upstream" {
            "https://github.com/darkmatter2048/WindowsCleaner"
        } else {
            "https://github.com/HolyMelody/WindowsCleaner-AI"
        };
        shell_open(url);
    });

    // 自检入口：--clean-test 走一遍清理引擎（只动可再生的缓存）
    if std::env::args().any(|a| a == "--clean-test") {
        let opts = [CleanOption::Prefetch, CleanOption::Thumbnails];
        let r = clean::run(&opts);
        println!(
            "clean-test freed={} errors={:?} locked={} denied={}",
            r.bytes_freed, r.errors, r.skipped_locked, r.skipped_denied
        );
        return Ok(());
    }
    // 自检入口：--undo-test 走一遍「撤销上一次清理」
    if std::env::args().any(|a| a == "--undo-test") {
        let report = undo::restore_last_clean();
        println!(
            "undo-test empty={} restored={} bytes={} skipped={} scanned={}",
            report.empty, report.restored, report.bytes, report.skipped, report.scanned
        );
        return Ok(());
    }
    // 自检入口：--move-scan 只跑搬家扫描，打印条数与耗时
    if std::env::args().any(|a| a == "--move-scan") {
        let started = Instant::now();
        let list = move_engine::scan_software().unwrap_or_default();
        println!(
            "move-scan count={} ms={}",
            list.len(),
            started.elapsed().as_millis()
        );
        return Ok(());
    }
    // 自检入口：--disk / --custom / --move / --settings / --about 直接切到对应页
    for arg in std::env::args().skip(1) {
        let page = match arg.as_str() {
            "--disk" | "--custom" => PAGE_DISK,
            "--move" => PAGE_MOVE,
            "--settings" => PAGE_SETTINGS,
            "--about" => PAGE_ABOUT,
            _ => continue,
        };
        let weak = ui.as_weak();
        slint::Timer::single_shot(Duration::from_millis(400), move || {
            if let Some(ui) = weak.upgrade() {
                goto(&ui, page);
            }
        });
    }

    // 主窗口出现后接管 WM_CLOSE：关窗 = 收进托盘
    slint::Timer::single_shot(Duration::from_millis(700), || {
        tray::hook_close_to_tray();
    });

    ui.run()
}

/// 切页。只换右侧内容，左栏和标题栏都不动。
fn goto(ui: &Shell, page: i32) {
    match page {
        PAGE_HOME => {
            fill_home(ui);
            fill_disk_usage(ui);
            ui.set_page_name("概览".into());
        }
        PAGE_DISK => {
            ui.set_page_name("涤除".into());
            fill_disk_usage(ui);
            if ui.get_disk_rows().row_count() == 0 && !ui.get_disk_busy() {
                ui.set_disk_progress(0.0);
                ui.set_disk_hint("正在扫描…".into());
                start_scan(ui.as_weak(), Arc::new(all_options()), true);
            }
        }
        PAGE_MOVE => {
            ui.set_page_name("徙".into());
            if ui.get_move_drives().row_count() == 0 {
                load_move_drives(ui);
            }
            if ui.get_move_apps().row_count() == 0 && !ui.get_move_busy() {
                start_move_scan(ui.as_weak());
            }
            refresh_move_records(ui.as_weak());
        }
        PAGE_SETTINGS => {
            ui.set_page_name("守静".into());
            load_settings(ui);
        }
        PAGE_ABOUT => {
            ui.set_page_name("玄同".into());
            ui.set_about_version(VERSION.into());
        }
        _ => return,
    }
    ui.set_page(page);
}

fn summary(r: &CleanResult) -> String {
    let mut s = format!("已释放 {}", human(r.bytes_freed));
    if !r.errors.is_empty() {
        s.push_str(&format!(" · {} 项被跳过", r.errors.len()));
    }
    if r.skipped_locked + r.skipped_denied > 0 {
        s.push_str(&format!(
            " · 占用中 {} / 无权限 {}",
            r.skipped_locked, r.skipped_denied
        ));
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
            let weak2 = ui.as_weak();
            std::thread::spawn(move || {
                let r = clean::run(&opts);
                let r2 = r.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak2.upgrade() {
                        // 清完把已清的行归零
                        let keys: Vec<i32> = ui
                            .get_disk_rows()
                            .iter()
                            .filter(|row| row.checked)
                            .map(|row| row.key)
                            .collect();
                        let mut rows: Vec<CleanRow> = ui.get_disk_rows().iter().collect();
                        for row in rows.iter_mut() {
                            if keys.contains(&row.key) {
                                row.size = "".into();
                                row.bytes = 0.0;
                                row.checked = false;
                            }
                        }
                        ui.set_disk_rows(ModelRc::new(VecModel::from(rows)));
                        ui.set_disk_busy(false);
                        ui.set_disk_hint(summary(&r2).into());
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
            ui.set_disk_progress(0.0);
            ui.set_disk_hint("正在扫描…".into());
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
        for (i, opt) in all.iter().enumerate() {
            let bytes = if read_only(*opt) {
                0
            } else {
                clean::measure(*opt)
            };
            let row = CleanRow {
                title: opt.label().into(),
                size: human(bytes).into(),
                note: note_of(*opt).into(),
                checked: default_checked(*opt) && bytes > 0 && !read_only(*opt),
                danger: read_only(*opt),
                key: i as i32,
                bytes: bytes as f32,
            };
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

        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_disk_busy(false);
                ui.set_disk_hint("扫描完成 · 勾选后清理".into());
                ui.set_disk_progress(1.0);
                refresh_selection(&ui);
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

const VERSION: &str = concat!("OmniSweep ", env!("CARGO_PKG_VERSION"), " · native");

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
            ui.set_set_hint("清理清单开关已保存（重启生效）".into());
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
            let Some(folder) = pick_folder("选一个永远不要清理的目录") else {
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
            ui.set_set_hint(if ok { "已移除，马上生效".into() } else { "写入配置失败".into() });
        });
    }
}

// ── 徙页 ─────────────────────────────────────────────
fn load_move_drives(ui: &Shell) {
    let drives: Vec<String> = move_engine::get_available_drives()
        .unwrap_or_default()
        .into_iter()
        .map(|d| d.letter)
        .collect();
    let empty = drives.is_empty();
    ui.set_move_drives(ModelRc::new(VecModel::from(
        drives
            .iter()
            .map(|d| d.as_str().into())
            .collect::<Vec<slint::SharedString>>(),
    )));
    ui.set_move_drive(0);
    if empty {
        ui.set_move_hint("没有其他固定磁盘可搬".into());
    } else {
        ui.set_move_hint("先选一项，再挑目标盘".into());
    }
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
                state: if item.is_moved { "已搬移".into() } else { "".into() },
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
    let done = Arc::new(AtomicBool::new(false));
    let p2 = progress.clone();
    let done2 = done.clone();
    let weak2 = weak.clone();
    std::thread::spawn(move || {
        let result = move_engine::move_software(&p2, key, src, drive, name, None);
        done2.store(true, Ordering::SeqCst);
        let _ = slint::invoke_from_event_loop(move || {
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
    let p2 = progress.clone();
    let weak2 = weak.clone();
    std::thread::spawn(move || {
        let result = move_engine::undo_software_move(&p2, key, source);
        let _ = slint::invoke_from_event_loop(move || {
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

fn pick_folder(title: &str) -> Option<String> {
    const BIF_RETURNONLYFSDIRS: u32 = 0x0001;
    const BIF_NEWDIALOGSTYLE: u32 = 0x0040;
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
            flags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE,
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
}

/// 自绘标题栏上的三个动作：拖动 / 最小化 / 关闭。
/// 都作用在当前前台窗口上——点标题栏时它一定已经是前台。
pub(crate) fn window_cmd(cmd: &str) {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd == 0 {
            return;
        }
        match cmd {
            "min" => {
                ShowWindow(hwnd, 6); // SW_MINIMIZE
            }
            "close" => {
                // 走 WM_CLOSE，那条“关窗 = 收进托盘”的钩子照样生效
                PostMessageW(hwnd, 0x0010, 0, 0);
            }
            "drag" => {
                // 交给系统的非客户区拖拽，贴边吸附、双击最大化都还是原生的
                ReleaseCapture();
                SendMessageW(hwnd, 0x00A1, 2, 0); // WM_NCLBUTTONDOWN / HTCAPTION
            }
            _ => {}
        }
    }
}