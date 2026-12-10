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
mod manifest;
mod paths;
mod recycle;
mod system_leftover;
mod tencent;
mod tray;
mod winapp2;

use clean::{CleanOption, CleanResult};
use slint::{Model, ModelRc, VecModel};
use std::os::windows::ffi::OsStrExt;
use std::sync::Arc;
use std::time::Instant;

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
            "原生版 0.1.0 · 盘符实时读取，用时 {} ms",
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
                "settings" => open_settings(),
                "about" => open_about(),
                other => ui.set_foot_note(format!("{other}：这一页还没做").into()),
            }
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
    // 自检入口：--disk / --custom / --settings / --about 直接开对应窗口
    for arg in std::env::args().skip(1) {
        let launch: fn() = match arg.as_str() {
            "--disk" => || open_disk("C 盘专清", true),
            "--custom" => || open_disk("自定义清理", false),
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
fn open_disk(title: &str, show_areas: bool) {
    let Ok(win) = DiskWindow::new() else { return };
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

const VERSION: &str = "OmniSweep 0.1.0 · native";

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
fn open_settings() {
    let Ok(win) = SettingsWindow::new() else { return };
    let cfg = read_cfg();
    win.set_version(VERSION.into());
    win.set_recycle(cfg_bool(&cfg, "recycle", true));
    win.set_manifest(cfg_bool(&cfg, "manifest", true));
    win.set_tray_on_close(cfg_bool(&cfg, "tray_on_close", true));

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

    win.show().ok();
}

/// 关于页
fn open_about() {
    let Ok(win) = AboutWindow::new() else { return };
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
}
