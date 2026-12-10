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

fn fill_c_usage(ui: &MainWindow) {
    if let Some(c) = read_disks().into_iter().find(|d| d.letter == "C:") {
        ui.set_c_used(format!("{:.1}", c.used).into());
        ui.set_c_total(format!("{:.1}", c.total).into());
        ui.set_c_pct((c.used / c.total * 100.0) as f32);
        ui.set_c_pct_label(format!("{:.0}%", c.used / c.total * 100.0).into());
    }
}

fn main() -> Result<(), slint::PlatformError> {
    // 第二个实例不做任何事：把已有窗口顶到前台后退出
    if !tray::acquire_single_instance() {
        return Ok(());
    }

    let ui = MainWindow::new()?;
    ui.on_win_cmd(|c| window_cmd(c.as_str()));
    tray::set_close_to_tray(cfg_bool(&read_cfg(), "tray_on_close", true));
    tray::start_tray();

    let disks = read_disks();
    let system = disks
        .iter()
        .find(|d| d.letter == "C:")
        .or_else(|| disks.first());
    let others: Vec<DriveRow> = disks
        .iter()
        .filter(|d| Some(d.letter.as_str()) != system.map(|s| s.letter.as_str()))
        .map(|d| DriveRow {
            letter: d.letter.clone().into(),
            used: format!("{:.0}", d.used).into(),
            total: format!("{:.0}", d.total).into(),
            pct: (d.used / d.total * 100.0) as f32,
        })
        .collect();

    fill_c_usage(&ui);
    ui.set_others(ModelRc::new(VecModel::from(others)));

    let started = Instant::now();
    ui.set_foot_note(
        format!(
            "原生版 {} · 盘符实时读取，用时 {} ms",
            env!("CARGO_PKG_VERSION"),
            started.elapsed().as_millis().max(1)
        )
        .into(),
    );

    // 一键清理：勾推荐项直接清
    {
        let weak = ui.as_weak();
        ui.on_clean_clicked(move || {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_busy() {
                return;
            }
            ui.set_busy(true);
            ui.set_foot_note("正在清理推荐项…".into());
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
                        ui.set_busy(false);
                        ui.set_foot_note(summary(&r).into());
                        fill_c_usage(&ui);
                    }
                });
            });
        });
    }

    // 入口：C 盘体检 → 专清页
    {
        let weak = ui.as_weak();
        ui.on_open_pane(move |pane| {
            let Some(ui) = weak.upgrade() else { return };
            match pane.as_str() {
                "disk" => open_disk("C 盘专清", true),
                "custom" => open_disk("自定义清理", false),
                "move" => open_move(),
                "settings" => open_settings(),
                "about" => open_about(),
                other => ui.set_foot_note(format!("{other}：这一页还没做").into()),
            }
        });
    }

    // 其他盘：点一下直接开资源管理器
    {
        let weak = ui.as_weak();
        ui.on_open_drive(move |letter| {
            let Some(ui) = weak.upgrade() else { return };
            let target = format!("{}\\", letter.trim_end_matches('\\'));
            shell_open(&target);
            ui.set_foot_note(format!("已打开 {target}").into());
        });
    }

    // 撤销上一次清理：从回收站按清单捞回来
    {
        let weak = ui.as_weak();
        ui.on_undo_clicked(move || {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_busy() {
                return;
            }
            ui.set_busy(true);
            ui.set_foot_note("正在从回收站找回上一次删掉的东西…".into());
            let weak2 = ui.as_weak();
            std::thread::spawn(move || {
                let report = std::panic::catch_unwind(undo::restore_last_clean).ok();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak2.upgrade() {
                        ui.set_busy(false);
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
                        ui.set_foot_note(note.into());
                        fill_c_usage(&ui);
                    }
                });
            });
        });
    }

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
    // 自检入口：--disk / --custom / --move / --settings / --about 直接开对应窗口
    for arg in std::env::args().skip(1) {
        let launch: fn() = match arg.as_str() {
            "--disk" => || open_disk("C 盘专清", true),
            "--custom" => || open_disk("自定义清理", false),
            "--move" => open_move,
            "--settings" => open_settings,
            "--about" => open_about,
            _ => continue,
        };
        slint::Timer::single_shot(std::time::Duration::from_millis(400), launch);
    }

    // 主窗口出现后接管 WM_CLOSE：关窗 = 收进托盘
    slint::Timer::single_shot(std::time::Duration::from_millis(700), || {
        tray::hook_close_to_tray();
    });

    // 深色标题栏：系统那条白边和深色界面之间太跳，统一刷一遍
    // Slint 的窗口是后建的，一次性刷会漏，所以挂一个 2 秒的循环兜住
    let dark = slint::Timer::default();
    dark.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(2000),
        dark_title_bars,
    );
    // 同一个调用在事件循环线程上试过没效果，换独立线程再补一次
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(2500));
        dark_title_bars();
    });

    ui.run()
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

/// 打开 C 盘专清窗口：先出占用，再逐项量体积。
pub(crate) fn open_disk(title: &str, show_areas: bool) {
    let Ok(win) = DiskWindow::new() else { return };
    win.on_win_cmd(|c| window_cmd(c.as_str()));
    let all = Arc::new(all_options());
    win.set_page_title(title.into());
    win.set_show_areas(show_areas);

    if let Some(c) = read_disks().into_iter().find(|d| d.letter == "C:") {
        win.set_headline(format!("{:.1} GB / {:.1} GB", c.used, c.total).into());
        win.set_pct((c.used / c.total * 100.0) as f32);
        win.set_pct_label(
            format!(
                "{:.0}% 已用 · 剩 {:.1} GB",
                c.used / c.total * 100.0,
                c.total - c.used
            )
            .into(),
        );
    }

    // 勾选：直接改模型里的 checked，勾选状态以界面为准
    {
        let weak = win.as_weak();
        let all = all.clone();
        win.on_toggle(move |idx| {
            let Some(ui) = weak.upgrade() else { return };
            let i = idx as usize;
            if i >= all.len() || read_only(all[i]) {
                return;
            }
            let mut rows: Vec<CleanRow> = ui.get_rows().iter().collect();
            if let Some(r) = rows.get_mut(i) {
                r.checked = !r.checked;
            }
            ui.set_rows(ModelRc::new(VecModel::from(rows)));
            refresh_selection(&ui);
        });
    }

    // 清理所选
    {
        let weak = win.as_weak();
        let all = all.clone();
        win.on_run(move || {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_busy() {
                return;
            }
            let opts: Vec<CleanOption> = ui
                .get_rows()
                .iter()
                .filter(|r| r.checked && !r.danger && r.key >= 0)
                .filter_map(|r| all.get(r.key as usize).copied())
                .collect();
            if opts.is_empty() {
                ui.set_hint("没有勾选任何条目".into());
                return;
            }
            ui.set_busy(true);
            ui.set_hint(format!("正在清理 {} 项…", opts.len()).into());
            let weak2 = ui.as_weak();
            std::thread::spawn(move || {
                let r = clean::run(&opts);
                let r2 = r.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak2.upgrade() {
                        // 清完把已清的行归零
                        let keys: Vec<i32> = ui
                            .get_rows()
                            .iter()
                            .filter(|row| row.checked)
                            .map(|row| row.key)
                            .collect();
                        let mut rows: Vec<CleanRow> = ui.get_rows().iter().collect();
                        for row in rows.iter_mut() {
                            if keys.contains(&row.key) {
                                row.size = "".into();
                                row.bytes = 0.0;
                                row.checked = false;
                            }
                        }
                        ui.set_rows(ModelRc::new(VecModel::from(rows)));
                        ui.set_busy(false);
                        ui.set_hint(summary(&r2).into());
                        if let Some(c) = read_disks().into_iter().find(|d| d.letter == "C:") {
                            ui.set_headline(format!("{:.1} GB / {:.1} GB", c.used, c.total).into());
                            ui.set_pct((c.used / c.total * 100.0) as f32);
                            ui.set_pct_label(
                                format!(
                                    "{:.0}% 已用 · 剩 {:.1} GB",
                                    c.used / c.total * 100.0,
                                    c.total - c.used
                                )
                                .into(),
                            );
                        }
                        refresh_selection(&ui);
                    }
                });
            });
        });
    }

    // 重新扫描
    {
        let weak = win.as_weak();
        let all = all.clone();
        win.on_rescan(move || {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_busy() {
                return;
            }
            ui.set_rows(ModelRc::new(VecModel::from(Vec::<CleanRow>::new())));
            ui.set_progress(0.0);
            ui.set_hint("正在扫描…".into());
            refresh_selection(&ui);
            start_scan(ui.as_weak(), all.clone(), show_areas);
        });
    }

    win.show().ok();
    refresh_dark_title_bars();
    refresh_selection(&win);
    start_scan(win.as_weak(), all.clone(), show_areas);
}

/// 扫描线程：先空间分布，再逐项量体积，边扫边填。
fn start_scan(weak: slint::Weak<DiskWindow>, all: Arc<Vec<CleanOption>>, show_areas: bool) {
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
                    ui.set_areas(ModelRc::new(VecModel::from(areas)));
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
                    let mut rows: Vec<CleanRow> = ui.get_rows().iter().collect();
                    if rows.len() == i {
                        rows.push(row);
                    } else if let Some(slot) = rows.get_mut(i) {
                        *slot = row;
                    }
                    ui.set_rows(ModelRc::new(VecModel::from(rows)));
                    ui.set_progress((i as f32 + 1.0) / total as f32);
                    ui.set_hint(format!("已扫 {}/{} 项 · 可继续勾选", i + 1, total).into());
                    refresh_selection(&ui);
                }
            });
        }

        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_busy(false);
                ui.set_hint("扫描完成 · 勾选后清理".into());
                ui.set_progress(1.0);
                refresh_selection(&ui);
            }
        });
    });
}

fn refresh_selection(ui: &DiskWindow) {
    let mut n = 0i32;
    let mut bytes = 0f64;
    for row in ui.get_rows().iter() {
        if row.checked && !row.danger {
            n += 1;
            bytes += row.bytes as f64;
        }
    }
    ui.set_checked_count(n);
    ui.set_selection_label(if n == 0 {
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

/// 设置页
pub(crate) fn open_settings() {
    let Ok(win) = SettingsWindow::new() else { return };
    win.on_win_cmd(|c| window_cmd(c.as_str()));
    let cfg = read_cfg();
    win.set_version(VERSION.into());
    win.set_recycle(cfg_bool(&cfg, "recycle", true));
    win.set_manifest(cfg_bool(&cfg, "manifest", true));
    win.set_tray_on_close(cfg_bool(&cfg, "tray_on_close", true));
    win.set_exclusions(ModelRc::new(VecModel::from(
        config::exclusions()
            .into_iter()
            .map(|p| p.into())
            .collect::<Vec<slint::SharedString>>(),
    )));

    {
        let weak = win.as_weak();
        win.on_toggle_recycle(move || {
            let Some(ui) = weak.upgrade() else { return };
            let v = !ui.get_recycle();
            ui.set_recycle(v);
            set_cfg_bool("recycle", v);
            ui.set_hint(format!("删除到回收站：{}（重启生效）", if v { "开" } else { "关" }).into());
        });
    }
    {
        let weak = win.as_weak();
        win.on_toggle_manifest(move || {
            let Some(ui) = weak.upgrade() else { return };
            let v = !ui.get_manifest();
            ui.set_manifest(v);
            set_cfg_bool("manifest", v);
            ui.set_hint("清理清单开关已保存（重启生效）".into());
        });
    }
    {
        let weak = win.as_weak();
        win.on_toggle_tray(move || {
            let Some(ui) = weak.upgrade() else { return };
            let v = !ui.get_tray_on_close();
            ui.set_tray_on_close(v);
            set_cfg_bool("tray_on_close", v);
            ui.set_hint(format!("关窗收托盘：{}（重启生效）", if v { "开" } else { "关" }).into());
        });
    }
    {
        win.on_open_path(move |kind| {
            if kind == "config" {
                if let Some(dir) = config_path().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
                    let _ = std::fs::create_dir_all(&dir);
                    shell_open(&dir.to_string_lossy());
                }
            }
        });
    }
    {
        let weak = win.as_weak();
        win.on_add_exclusion(move || {
            let Some(ui) = weak.upgrade() else { return };
            let Some(folder) = pick_folder("选一个永远不要清理的目录") else {
                return;
            };
            let mut list: Vec<String> = ui.get_exclusions().iter().map(|p| p.to_string()).collect();
            if list.iter().any(|p| p.eq_ignore_ascii_case(&folder)) {
                ui.set_hint("这个目录已经在列表里了".into());
                return;
            }
            list.push(folder);
            ui.set_exclusions(ModelRc::new(VecModel::from(
                list.iter()
                    .map(|p| p.as_str().into())
                    .collect::<Vec<slint::SharedString>>(),
            )));
            let ok = config::set_exclusions(list);
            ui.set_hint(if ok { "已保存，马上生效".into() } else { "写入配置失败".into() });
        });
    }
    {
        let weak = win.as_weak();
        win.on_remove_exclusion(move |idx| {
            let Some(ui) = weak.upgrade() else { return };
            let mut list: Vec<String> = ui.get_exclusions().iter().map(|p| p.to_string()).collect();
            let i = idx as usize;
            if i < list.len() {
                list.remove(i);
            }
            ui.set_exclusions(ModelRc::new(VecModel::from(
                list.iter()
                    .map(|p| p.as_str().into())
                    .collect::<Vec<slint::SharedString>>(),
            )));
            let ok = config::set_exclusions(list);
            ui.set_hint(if ok { "已移除，马上生效".into() } else { "写入配置失败".into() });
        });
    }

    win.show().ok();
    refresh_dark_title_bars();
}

/// 关于页
fn open_about() {
    let Ok(win) = AboutWindow::new() else { return };
    win.on_win_cmd(|c| window_cmd(c.as_str()));
    win.set_version(VERSION.into());
    win.on_open_url(move |kind| {
        let url = if kind == "upstream" {
            "https://github.com/darkmatter2048/WindowsCleaner"
        } else {
            "https://github.com/HolyMelody/WindowsCleaner-AI"
        };
        shell_open(url);
    });
    win.show().ok();
    refresh_dark_title_bars();
}

// ── 搬家迁移 ─────────────────────────────────────────
pub(crate) fn open_move() {
    let Ok(win) = MoveWindow::new() else { return };
    win.on_win_cmd(|c| window_cmd(c.as_str()));
    win.set_hint("先选一项，再挑目标盘".into());

    let drives: Vec<String> = move_engine::get_available_drives()
        .unwrap_or_default()
        .into_iter()
        .map(|d| d.letter)
        .collect();
    win.set_drives(ModelRc::new(VecModel::from(
        drives.iter().map(|d| d.as_str().into()).collect::<Vec<slint::SharedString>>(),
    )));
    if drives.is_empty() {
        win.set_hint("没有其他固定磁盘可搬".into());
    }
    win.set_drive_index(0);

    {
        let weak = win.as_weak();
        win.on_pick(move |idx| {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_picked(idx);
            let rows: Vec<AppRow> = ui.get_apps().iter().collect();
            if let Some(r) = rows.get(idx as usize) {
                ui.set_sel_name(r.name.clone());
                ui.set_sel_path(r.path.clone());
                ui.set_sel_size(r.size.clone());
                ui.set_sel_moved(r.moved);
            }
        });
    }
    {
        let weak = win.as_weak();
        win.on_pick_drive(move |idx| {
            if let Some(ui) = weak.upgrade() {
                ui.set_drive_index(idx);
            }
        });
    }
    {
        let weak = win.as_weak();
        win.on_start(move || {
            let Some(ui) = weak.upgrade() else { return };
            let idx = ui.get_picked();
            if idx < 0 {
                ui.set_hint("先选一项".into());
                return;
            }
            let rows: Vec<AppRow> = ui.get_apps().iter().collect();
            let Some(row) = rows.get(idx as usize) else { return };
            if row.moved {
                return;
            }
            let drives: Vec<String> = ui.get_drives().iter().map(|d| d.to_string()).collect();
            let Some(target) = drives.get(ui.get_drive_index() as usize) else {
                ui.set_hint("先挑一个目标盘".into());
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
        let weak = win.as_weak();
        win.on_undo(move |key| {
            let Some(ui) = weak.upgrade() else { return };
            let rows: Vec<RecRow> = ui.get_records().iter().collect();
            let Some(rec) = rows.iter().find(|r| r.key.as_str() == key.as_str()) else { return };
            run_undo_job(ui.as_weak(), key.to_string(), rec.from.to_string());
        });
    }
    {
        let weak = win.as_weak();
        win.on_rescan(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_picked(-1);
                ui.set_sel_name("".into());
                ui.set_sel_path("".into());
                ui.set_sel_size("".into());
                start_move_scan(ui.as_weak());
            }
        });
    }

    win.show().ok();
    refresh_dark_title_bars();
    start_move_scan(win.as_weak());
    refresh_move_records(win.as_weak());
}

fn start_move_scan(weak: slint::Weak<MoveWindow>) {
    if let Some(ui) = weak.upgrade() {
        ui.set_busy(true);
        ui.set_progress(0.0);
        ui.set_hint("正在扫已安装的软件…".into());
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
                ui.set_apps(ModelRc::new(VecModel::from(rows)));
                ui.set_busy(false);
                ui.set_hint(format!("共 {count} 项 · 按占用排序").into());
            }
        });
    });
}

fn refresh_move_records(weak: slint::Weak<MoveWindow>) {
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
                ui.set_records(ModelRc::new(VecModel::from(rows)));
            }
        });
    });
}

fn run_move_job(
    weak: slint::Weak<MoveWindow>,
    key: String,
    src: String,
    name: String,
    drive: String,
) {
    let Some(ui) = weak.upgrade() else { return };
    if ui.get_busy() {
        return;
    }
    ui.set_busy(true);
    ui.set_progress(0.0);
    ui.set_hint(format!("搬到 {drive}: 中，别关窗口…").into());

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
                ui.set_busy(false);
                ui.set_progress(1.0);
                let note = match result {
                    Ok(r) if r.recovery_required => {
                        "搬完了，但旧目录没清干净，可以手动删".to_string()
                    }
                    Ok(_) => "搬完了，原位已留目录联接".to_string(),
                    Err(error) => error,
                };
                ui.set_hint(note.into());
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
                    ui.set_progress(pct);
                    if !status.is_empty() {
                        ui.set_hint(describe_move_status(&status).into());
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

fn run_undo_job(weak: slint::Weak<MoveWindow>, key: String, source: String) {
    let Some(ui) = weak.upgrade() else { return };
    if ui.get_busy() {
        return;
    }
    ui.set_busy(true);
    ui.set_progress(0.0);
    ui.set_hint("正在搬回原位…".into());
    let progress = move_engine::Progress::default();
    let p2 = progress.clone();
    let weak2 = weak.clone();
    std::thread::spawn(move || {
        let result = move_engine::undo_software_move(&p2, key, source);
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = weak2.upgrade() {
                ui.set_busy(false);
                ui.set_progress(1.0);
                ui.set_hint(match result {
                    Ok(()) => "已经搬回原位".to_string(),
                    Err(error) => error,
                }.into());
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

// ── 深色标题栏 ───────────────────────────────────────
#[link(name = "dwmapi")]
extern "system" {
    fn DwmSetWindowAttribute(hwnd: isize, attr: u32, value: *const std::ffi::c_void, size: u32) -> i32;
}

#[link(name = "user32")]
extern "system" {
    fn EnumWindows(
        cb: unsafe extern "system" fn(isize, isize) -> i32,
        param: isize,
    ) -> i32;
    fn GetWindowThreadProcessId(hwnd: isize, pid: *mut u32) -> u32;
    fn IsWindowVisible(hwnd: isize) -> i32;
    fn SetWindowPos(hwnd: isize, after: isize, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    fn RedrawWindow(hwnd: isize, rect: *const std::ffi::c_void, region: isize, flags: u32) -> i32;
    fn GetForegroundWindow() -> isize;
    fn ShowWindow(hwnd: isize, cmd: i32) -> i32;
    fn PostMessageW(hwnd: isize, msg: u32, w: usize, l: isize) -> i32;
    fn ReleaseCapture() -> i32;
    fn SendMessageW(hwnd: isize, msg: u32, w: usize, l: isize) -> isize;
}

#[link(name = "kernel32")]
extern "system" {
    fn LoadLibraryW(name: *const u16) -> isize;
    fn GetProcAddress(module: isize, name: *const u8) -> *const std::ffi::c_void;
}

/// uxtheme 的两个未公开序号：Win10 上光设 DWMWA_USE_IMMERSIVE_DARK_MODE 不够，
/// 得先让进程偏好深色、再对每个窗口放行，标题栏才会真的黑。
fn uxtheme() -> Option<(unsafe extern "system" fn(i32) -> i32, unsafe extern "system" fn(isize, i32) -> i32)> {
    use std::sync::OnceLock;
    static P: OnceLock<Option<(usize, usize)>> = OnceLock::new();
    let p = P.get_or_init(|| unsafe {
        let mut name: Vec<u16> = "uxtheme.dll".encode_utf16().collect();
        name.push(0);
        let m = LoadLibraryW(name.as_ptr());
        if m == 0 {
            return None;
        }
        let mode = GetProcAddress(m, 135usize as *const u8); // SetPreferredAppMode
        let allow = GetProcAddress(m, 133usize as *const u8); // AllowDarkModeForWindow
        if mode.is_null() || allow.is_null() {
            return None;
        }
        Some((mode as usize, allow as usize))
    });
    p.map(|(m, a)| unsafe {
        (
            std::mem::transmute::<usize, unsafe extern "system" fn(i32) -> i32>(m),
            std::mem::transmute::<usize, unsafe extern "system" fn(isize, i32) -> i32>(a),
        )
    })
}

unsafe extern "system" fn dark_cb(hwnd: isize, _param: isize) -> i32 {
    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if pid != std::process::id() || IsWindowVisible(hwnd) == 0 {
        return 1;
    }
    if let Some((set_mode, allow)) = uxtheme() {
        set_mode(2); // ForceMode
        allow(hwnd, 1);
    }
    // 20 = DWMWA_USE_IMMERSIVE_DARK_MODE（19 是老编号，一起设不吃亏）
    let off: u32 = 0;
    let on: u32 = 1;
    DwmSetWindowAttribute(hwnd, 20, &off as *const u32 as *const _, 4);
    let hr = DwmSetWindowAttribute(hwnd, 20, &on as *const u32 as *const _, 4);
    DwmSetWindowAttribute(hwnd, 19, &on as *const u32 as *const _, 4);
    static LOGGED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = LOGGED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if n < 8 {
        logger::info(
            "dark",
            "标题栏",
            &format!(
                "hwnd={hwnd:x} hr={hr} uxtheme={} dark_mode={}",
                uxtheme().is_some(),
                if cfg!(debug_assertions) { "debug" } else { "release" }
            ),
        );
    }
    let caption: u32 = 0x000b_0a0a; // COLORREF: 0x00BBGGRR
    DwmSetWindowAttribute(hwnd, 35, &caption as *const u32 as *const _, 4);
    let text: u32 = 0x00f6_f4f4;
    DwmSetWindowAttribute(hwnd, 36, &text as *const u32 as *const _, 4);
    let border: u32 = 0x0029_2323;
    DwmSetWindowAttribute(hwnd, 34, &border as *const u32 as *const _, 4);
    // 光设属性不够：非客户区得重算并立刻重绘，标题栏才换色
    RedrawWindow(hwnd, std::ptr::null(), 0, 0x0001 | 0x0100 | 0x0400);
    1
}

fn dark_title_bars() {
    unsafe {
        EnumWindows(dark_cb, 0);
    }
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
                // 走 WM_CLOSE，主窗那条“关窗 = 收进托盘”的钩子照样生效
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

/// 新开一个窗口时补一次；Slint 的窗口句柄要等第一帧才出现，所以多补几次。
fn refresh_dark_title_bars() {
    dark_title_bars();
    for delay in [180u64, 420, 900, 1800] {
        slint::Timer::single_shot(Duration::from_millis(delay), dark_title_bars);
    }
}