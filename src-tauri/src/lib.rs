mod advanced;
mod ai_models;
mod ai_tools;
mod analysis;
mod auto_clean;
mod clean;
mod config;
mod dev;
mod disk;
mod file_cleanup;
mod logger;
mod manifest;
mod paths;
mod recycle;
mod system_leftover;
mod tencent;
mod tools;
mod undo;
mod ai_bridge;
mod apps;
#[path = "software_move_engine.rs"]
mod software_move;
mod winapp2;

use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use std::sync::Mutex;
use sysinfo::Disks;
use tauri::{Emitter, Manager, WindowEvent, Wry};
use tauri::menu::{MenuBuilder, MenuItemBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri_plugin_notification::NotificationExt;
use winreg::enums::*;
use winreg::RegKey;

const APP_RUN_KEY: &str = "WindowsCleaner";
const MAIN_WINDOW_WIDTH: f64 = 1080.0;
const MAIN_WINDOW_HEIGHT: f64 = 720.0;

fn windows_text_scale_factor() -> f64 {
    let value = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Software\\Microsoft\\Accessibility")
        .and_then(|key| key.get_value::<u32, _>("TextScaleFactor"))
        .unwrap_or(100);
    (value as f64 / 100.0).clamp(1.0, 3.0)
}

#[tauri::command]
fn get_windows_text_scale_factor() -> f64 {
    windows_text_scale_factor()
}

fn size_main_window_for_text(window: &tauri::WebviewWindow<Wry>) {
    let factor = windows_text_scale_factor();
    logger::info(
        "window",
        "Windows text scale",
        &format!("factor={factor:.2}"),
    );
    if factor <= 1.0 {
        return;
    }

    let monitor = window.current_monitor().ok().flatten();
    let max_size = monitor.map(|monitor| {
        let scale = monitor.scale_factor();
        let work_area = &monitor.work_area().size;
        (
            (work_area.width as f64 / scale - 32.0).max(MAIN_WINDOW_WIDTH),
            (work_area.height as f64 / scale - 32.0).max(MAIN_WINDOW_HEIGHT),
        )
    });
    let width = (MAIN_WINDOW_WIDTH * factor)
        .min(max_size.map_or(f64::INFINITY, |size| size.0));
    let height = (MAIN_WINDOW_HEIGHT * factor)
        .min(max_size.map_or(f64::INFINITY, |size| size.1));

    if let Err(error) = window.set_size(tauri::LogicalSize::new(width, height)) {
        logger::error("window", "Failed to resize main window for text scale", &error.to_string());
    } else {
        logger::info(
            "window",
            "Resized main window for text scale",
            &format!("width={width:.0}, height={height:.0}"),
        );
        if let Err(error) = window.center() {
            logger::warn("window", "Failed to center resized main window", &error.to_string());
        }
    }
}

#[derive(Default)]
struct AppState {
    close_behavior: Mutex<CloseBehavior>,
    update_check_on_startup: Mutex<bool>,
    should_exit: Mutex<bool>,
    hide_on_startup: Mutex<bool>,
    /// 主界面点了「C 盘专清」时，先把目标页记在这里。
    /// 自定义清理窗口是点了才创建的，前端挂载完才拿到事件，先存后取比抢时序可靠。
    pending_pane: Mutex<Option<String>>,
}

// ---------------------------------------------------------------------------
// Hide-on-startup persistence (same pattern as auto_clean)
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone)]
struct StartupConfig {
    hide_on_startup: bool,
}

impl Default for StartupConfig {
    fn default() -> Self {
        Self { hide_on_startup: false }
    }
}

fn startup_config_path(app: &tauri::AppHandle) -> std::path::PathBuf {
    app.path()
        .app_data_dir()
        .unwrap_or_else(|_| std::path::PathBuf::from("."))
        .join("startup_config.json")
}

fn load_startup_config(app: &tauri::AppHandle) -> StartupConfig {
    let path = startup_config_path(app);
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_startup_config(app: &tauri::AppHandle, config: &StartupConfig) -> Result<(), String> {
    let path = startup_config_path(app);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(config).map_err(|e| e.to_string())?;
    std::fs::write(&path, json).map_err(|e| e.to_string())
}

#[derive(Serialize)]
pub struct DiskInfo {
    total: u64,
    used: u64,
    free: u64,
}

#[derive(Debug, Serialize, Deserialize, Clone, Copy)]
#[serde(rename_all = "camelCase")]
enum CloseBehavior {
    MinimizeToTray,
    Exit,
}

impl Default for CloseBehavior {
    fn default() -> Self {
        CloseBehavior::Exit
    }
}

#[derive(Serialize)]
struct StartupSettings {
    autostart: bool,
    close_behavior: CloseBehavior,
    update_check_on_startup: bool,
}

fn current_exe_quoted() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    Ok(format!("\"{}\"", exe.display()))
}

fn read_autostart_enabled() -> Result<bool, String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let run = hkcu
        .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Run")
        .map_err(|e| e.to_string())?;
    Ok(run.get_value::<String, _>(APP_RUN_KEY).is_ok())
}

fn write_autostart_enabled(enabled: bool) -> Result<(), String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (run, _) = hkcu
        .create_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Run")
        .map_err(|e| e.to_string())?;

    if enabled {
        let exe = current_exe_quoted()?;
        run.set_value(APP_RUN_KEY, &exe).map_err(|e| e.to_string())?;
        crate::logger::info("autostart", "开机自启 已启用", "");
    } else {
        let _ = run.delete_value(APP_RUN_KEY);
        crate::logger::info("autostart", "开机自启 已禁用", "");
    }

    Ok(())
}

#[tauri::command]
fn fetch_app_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

#[tauri::command]
fn get_disk_info() -> Result<DiskInfo, String> {
    let disks = Disks::new_with_refreshed_list();
    for disk in disks.list() {
        let mount = disk.mount_point().to_string_lossy();
        if mount.starts_with("C:") || mount.starts_with("c:") {
            let total = disk.total_space();
            let free = disk.available_space();
            let used = total.saturating_sub(free);
            return Ok(DiskInfo { total, used, free });
        }
    }
    Err("C: drive not found".into())
}

/// 所有本地固定磁盘。主界面要一次列出 C/D/E，不再只盯着 C 盘。
#[derive(Serialize)]
struct DriveInfo {
    mount: String,
    letter: String,
    label: String,
    total: u64,
    used: u64,
    free: u64,
}

#[tauri::command]
fn get_drives() -> Vec<DriveInfo> {
    let disks = Disks::new_with_refreshed_list();
    let mut out: Vec<DriveInfo> = Vec::new();
    for disk in disks.list() {
        // U 盘、移动硬盘不进主界面：它们不参与清理，列出来只会让人以为能清
        if disk.is_removable() || disk.total_space() == 0 {
            continue;
        }
        let mount = disk.mount_point().to_string_lossy().to_string();
        let letter = mount.trim_end_matches('\\').to_string();
        let name = disk.name().to_string_lossy().trim().to_string();
        // sysinfo 在 Windows 上给的是"卷标＋盘符"（如"西涌客栈E"），
        // 界面还要补一个 (E:)，不剥掉就成了"西涌客栈E (E:)"。
        let bare = letter.trim_end_matches(':');
        let mut label = name;
        if !bare.is_empty() && label.len() > bare.len() && label.ends_with(bare) {
            label.truncate(label.len() - bare.len());
            label = label.trim().to_string();
        }
        if label.is_empty() {
            label = format!("本地磁盘 ({letter})");
        }
        let total = disk.total_space();
        let free = disk.available_space();
        out.push(DriveInfo {
            mount,
            letter,
            label,
            total,
            used: total.saturating_sub(free),
            free,
        });
    }
    // C 盘永远排第一
    out.sort_by(|a, b| {
        let a_sys = a.letter.eq_ignore_ascii_case("C:");
        let b_sys = b.letter.eq_ignore_ascii_case("C:");
        b_sys.cmp(&a_sys).then_with(|| a.letter.cmp(&b.letter))
    });
    out
}

fn open_named_window(app: &tauri::AppHandle, label: &str) -> Result<(), String> {
    if let Some(window) = app.get_webview_window(label) {
        // 自定义清理要放 26 张卡片，尺寸按屏幕工作区收一次，
        // 小屏（1366×768）上也不会跑到屏幕外面去。
        if label == "custom-clean" {
            if let Ok(Some(monitor)) = window.current_monitor() {
                let scale = monitor.scale_factor();
                let area = monitor.work_area().size;
                let max_w = area.width as f64 / scale - 40.0;
                let max_h = area.height as f64 / scale - 40.0;
                let width = 1120.0_f64.min(max_w.max(900.0));
                let height = 780.0_f64.min(max_h.max(560.0));
                let _ = window.set_size(tauri::LogicalSize::new(width, height));
                let _ = window.center();
            }
        }
        let _ = window.unminimize();
        window.show().map_err(|e| e.to_string())?;
        window.set_focus().map_err(|e| e.to_string())?;
        return Ok(());
    }

    // 窗口按需创建。五个窗口全在启动时建好，等于同时起五个 WebView2 进程，
    // 冷启动要多花好几秒，还白占几百 MB 内存。
    let Some(spec) = window_spec(label) else {
        return Err(format!("Window not found: {label}"));
    };

    let mut builder = tauri::WebviewWindowBuilder::new(
        app,
        label,
        tauri::WebviewUrl::App(spec.url.into()),
    )
    .title(spec.title)
    .inner_size(spec.width, spec.height)
    .min_inner_size(spec.min_width, spec.min_height)
    .resizable(spec.resizable)
    .decorations(false)
    .center()
    .visible(true);

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone()).map_err(|e| e.to_string())?;
    }

    let window = builder.build().map_err(|e| {
        logger::error("window", "Failed to build window", &format!("{label}: {e}"));
        e.to_string()
    })?;
    window.show().map_err(|e| e.to_string())?;
    window.set_focus().map_err(|e| e.to_string())?;
    Ok(())
}

struct WindowSpec {
    title: &'static str,
    url: &'static str,
    width: f64,
    height: f64,
    min_width: f64,
    min_height: f64,
    resizable: bool,
}

fn window_spec(label: &str) -> Option<WindowSpec> {
    let spec = match label {
        "custom-clean" => WindowSpec {
            title: "自定义清理",
            url: "index.html#/custom-clean",
            width: 1120.0,
            height: 780.0,
            min_width: 900.0,
            min_height: 560.0,
            resizable: true,
        },
        "settings" => WindowSpec {
            title: "设置",
            url: "index.html#/settings",
            width: 560.0,
            height: 520.0,
            min_width: 520.0,
            min_height: 500.0,
            resizable: false,
        },
        "about" => WindowSpec {
            title: "关于",
            url: "index.html#/about",
            width: 420.0,
            height: 400.0,
            min_width: 380.0,
            min_height: 380.0,
            resizable: false,
        },
        _ => return None,
    };
    Some(spec)
}

#[tauri::command]
fn open_path(path: String) -> Result<(), String> {
    let target = std::path::PathBuf::from(&path);
    if !target.exists() {
        return Err(format!("路径不存在: {path}"));
    }
    std::process::Command::new("explorer")
        .arg(&path)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn disk_report(deep: Option<bool>, force: Option<bool>) -> Result<disk::CReport, String> {
    // 首屏用浅测（1 天内已有缓存就直接秒回），随后界面再要一份精算结果替换掉它。
    let deep = deep.unwrap_or(false);
    let force = force.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || disk::cached(deep, force))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn restore_last_clean() -> Result<undo::RestoreReport, String> {
    tauri::async_runtime::spawn_blocking(undo::restore_last_clean)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn last_clean_entries() -> u64 {
    undo::last_clean_entry_count()
}

#[tauri::command]
async fn open_custom_clean_window(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    pane: Option<String>,
) -> Result<(), String> {
    // 先把目标页存下来再建窗：窗口是点了才创建的，
    // 建窗那一刻前端还没开始监听，早发的事件会掉在地上。
    if let Some(section) = pane.clone() {
        if let Ok(mut pending) = state.pending_pane.lock() {
            *pending = Some(section);
        }
    }
    open_named_window(&app, "custom-clean")?;
    // 不管是新建还是早就开着，最后都再确认一次"还原 + 显示 + 聚焦"。
    // 建窗路径里 Tauri 有时会把窗口留在隐藏态（等首帧），这里兜住。
    if let Some(window) = app.get_webview_window("custom-clean") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        if let Some(section) = pane.as_deref() {
            // 任务栏上能看出停在哪一节，标题也就不再是笼统的"自定义清理"
            let title = match section {
                "disk" => "自定义清理 · C 盘",
                "softwareMove" => "自定义清理 · 搬家迁移",
                _ => "自定义清理",
            };
            let _ = window.set_title(title);
        }
    }
    // 窗口已经开着的情况：直接推事件，切页不用等它重新挂载
    if let Some(section) = pane {
        let _ = app.emit("custom-clean-pane", section);
    }
    Ok(())
}

/// 自定义清理窗口挂载时取走主界面留下目标页（取一次即清空）
#[tauri::command]
fn take_pending_pane(state: tauri::State<'_, AppState>) -> Option<String> {
    state
        .pending_pane
        .lock()
        .ok()
        .and_then(|mut pending| pending.take())
}

#[tauri::command]
async fn open_settings_window(app: tauri::AppHandle) -> Result<(), String> {
    open_named_window(&app, "settings")
}

#[tauri::command]
async fn open_about_window(app: tauri::AppHandle) -> Result<(), String> {
    open_named_window(&app, "about")
}

#[tauri::command]
fn get_startup_settings(state: tauri::State<AppState>) -> Result<StartupSettings, String> {
    let autostart = read_autostart_enabled()?;
    let close_behavior = *state.close_behavior.lock().map_err(|_| "Failed to read close behavior")?;
    let update_check_on_startup = *state
        .update_check_on_startup
        .lock()
        .map_err(|_| "Failed to read update setting")?;

    Ok(StartupSettings {
        autostart,
        close_behavior,
        update_check_on_startup,
    })
}

#[tauri::command]
fn set_autostart_enabled(enabled: bool) -> Result<(), String> {
    write_autostart_enabled(enabled)
}

#[tauri::command]
fn set_close_behavior(state: tauri::State<AppState>, behavior: CloseBehavior) -> Result<(), String> {
    let mut close_behavior = state.close_behavior.lock().map_err(|_| "Failed to update close behavior")?;
    *close_behavior = behavior;
    crate::logger::info("settings", &format!("关闭行为 → {:?}", behavior), "");
    Ok(())
}

#[tauri::command]
fn set_update_check_on_startup(state: tauri::State<AppState>, enabled: bool) -> Result<(), String> {
    let mut update_setting = state
        .update_check_on_startup
        .lock()
        .map_err(|_| "Failed to update update check setting")?;
    *update_setting = enabled;
    Ok(())
}

#[tauri::command]
fn get_hide_on_startup(app: tauri::AppHandle) -> Result<bool, String> {
    Ok(load_startup_config(&app).hide_on_startup)
}

#[tauri::command]
fn set_hide_on_startup(
    app: tauri::AppHandle,
    state: tauri::State<AppState>,
    enabled: bool,
) -> Result<(), String> {
    let mut hide = state.hide_on_startup.lock().map_err(|_| "lock error")?;
    *hide = enabled;
    let config = StartupConfig { hide_on_startup: enabled };
    save_startup_config(&app, &config)
}

#[tauri::command]
fn handle_main_close(app: tauri::AppHandle<Wry>, state: tauri::State<AppState>, behavior: CloseBehavior) -> Result<(), String> {
    // Sync Rust state with what the frontend persisted
    {
        let mut stored = state.close_behavior.lock().map_err(|_| "Failed to update close behavior")?;
        *stored = behavior;
    }
    match behavior {
        CloseBehavior::MinimizeToTray => {
            if let Some(window) = app.get_webview_window("main") {
                window.hide().map_err(|e| e.to_string())?;
            }
        }
        CloseBehavior::Exit => {
            let mut should_exit = state.should_exit.lock().map_err(|_| "Failed to update exit flag")?;
            *should_exit = true;
            app.exit(0);
        }
    }
    Ok(())
}

fn check_startup_update(app: &tauri::AppHandle) {
    let state = app.state::<AppState>();
    let enabled = state
        .update_check_on_startup
        .lock()
        .map(|v| *v)
        .unwrap_or(false);
    if !enabled {
        return;
    }

    let app_handle = app.clone();
    std::thread::spawn(move || {
        let current_patch: u32 = env!("CARGO_PKG_VERSION")
            .split('.')
            .last()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);

        match ureq::get("https://wc.dyblog.online/version.json").call() {
            Ok(resp) => {
                if let Ok(json) = resp.into_json::<JsonValue>() {
                    if let Some(remote) = json["version"].as_u64() {
                        if remote as u32 > current_patch {
                            let body = format!(
                                "当前版本: v{}\n最新版本: 序号 {}\n请前往官网下载更新",
                                env!("CARGO_PKG_VERSION"),
                                remote,
                            );
                            let _ = app_handle
                                .notification()
                                .builder()
                                .title("WindowsCleaner 有可用更新")
                                .body(&body)
                                .show();
                            crate::logger::info(
                                "update",
                                &format!("发现新版本: remote={} current={}", remote, current_patch),
                                "",
                            );
                        }
                    }
                }
            }
            Err(e) => {
                crate::logger::warn("update", "检查更新失败", &e.to_string());
            }
        }
    });
}

fn wake_main(app: &tauri::AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("main") {
        // 最小化过的窗口只 show 不会还原，必须显式 unminimize
        let _ = window.unminimize();
        window.show().map_err(|e| e.to_string())?;
        // 无边框窗口偶尔 show 完还在别的窗口后面，用一次 topmost 开关顶上来
        let _ = window.set_always_on_top(true);
        let _ = window.set_always_on_top(false);
        window.set_focus().map_err(|e| e.to_string())?;
        Ok(())
    } else {
        open_named_window(app, "main")
    }
}

fn build_tray(
    app: &tauri::AppHandle<Wry>,
    icon: tauri::image::Image<'_>,
) -> tauri::Result<()> {
    let show = MenuItemBuilder::with_id("show", "打开主界面").build(app)?;
    let settings = MenuItemBuilder::with_id("settings", "设置").build(app)?;
    let quit = MenuItemBuilder::with_id("quit", "退出").build(app)?;
    let menu = MenuBuilder::new(app)
        .items(&[&show, &settings, &quit])
        .build()?;

    let tooltip = format!("WindowsCleaner v{}", env!("CARGO_PKG_VERSION"));
    TrayIconBuilder::new()
        .icon(icon)
        .tooltip(tooltip)
        .menu(&menu)
        // 左键直接唤回窗口，右键才出菜单。之前左键只弹菜单，
        // 用户点完图标还得在菜单里再找一次，等于要两下。
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                if let Err(err) = wake_main(tray.app_handle()) {
                    logger::warn("tray", "唤回主界面失败", &err);
                }
            }
        })
        .on_menu_event(|app, event| match event.id().as_ref() {
            "show" => {
                if let Err(err) = wake_main(app) {
                    logger::warn("tray", "唤回主界面失败", &err);
                }
            }
            "settings" => {
                let _ = open_named_window(app, "settings");
            }
            "quit" => {
                if let Some(state) = app.try_state::<AppState>() {
                    if let Ok(mut should_exit) = state.should_exit.lock() {
                        *should_exit = true;
                    }
                }
                app.exit(0);
            }
            _ => {}
        })
        .build(app)?;

    Ok(())
}

/// 给命令行（wc-cli）和外部进程用的只读入口：
/// 生成与界面「导出 AI 诊断」完全一致的那份快照，不碰 Tauri、不删任何东西。
pub fn ai_snapshot() -> serde_json::Value {
    ai_bridge::snapshot()
}

/// 给命令行用的 C 盘体检（只读，精算一次，24 小时内复用缓存）。与界面里「C 盘空间」页同一份数据。
pub fn c_drive_report(use_cache: bool) -> serde_json::Value {
    serde_json::to_value(disk::cached(true, !use_cache)).unwrap_or(JsonValue::Null)
}

#[cfg(windows)]
const ERROR_ALREADY_EXISTS: u32 = 183;

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn CreateMutexW(
        attributes: *mut std::ffi::c_void,
        initial_owner: i32,
        name: *const u16,
    ) -> *mut std::ffi::c_void;
    fn GetLastError() -> u32;
    fn FindWindowW(class_name: *const u16, window_name: *const u16) -> *mut std::ffi::c_void;
    fn ShowWindow(hwnd: *mut std::ffi::c_void, cmd_show: i32) -> i32;
    fn SetForegroundWindow(hwnd: *mut std::ffi::c_void) -> i32;
}

/// 单实例：第二次双击 exe 不再起新进程，而是把已经在跑的那个叫出来。
/// 多开会让托盘里叠出好几个图标，点哪个都不像"自己"那个，看起来就像唤不回主界面。
#[cfg(windows)]
fn claim_single_instance() -> bool {
    use std::os::windows::ffi::OsStrExt;
    let name = std::ffi::OsStr::new("Local\\OmniSweep.SingleInstance")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect::<Vec<u16>>();
    let handle = unsafe { CreateMutexW(std::ptr::null_mut(), 0, name.as_ptr()) };
    if handle.is_null() {
        // 拿不到互斥体就别把自己拦在外面
        return true;
    }
    // 句柄故意不释放：进程活着期间它就是那把锁
    unsafe { GetLastError() != ERROR_ALREADY_EXISTS }
}

/// 把已经存在的那个主窗口还原并顶到最前
#[cfg(windows)]
fn wake_existing_window() {
    use std::os::windows::ffi::OsStrExt;
    const SW_RESTORE: i32 = 9;
    let title = std::ffi::OsStr::new("OmniSweep")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect::<Vec<u16>>();
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
        if !hwnd.is_null() {
            ShowWindow(hwnd, SW_RESTORE);
            SetForegroundWindow(hwnd);
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(windows)]
    if !claim_single_instance() {
        wake_existing_window();
        return;
    }

    tauri::Builder::default()
        .manage(AppState::default())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            logger::init(&app.handle());

            // Decode shared icon for tray + all windows
            let png = include_bytes!("../icons/logo.png");
            let img = image::load_from_memory(png).expect("Failed to decode icon");
            let rgba = img.to_rgba8();
            let (w, h) = rgba.dimensions();
            let raw = rgba.into_raw();
            let tray_icon = tauri::image::Image::new_owned(raw.clone(), w, h);
            let win_icon = tauri::image::Image::new_owned(raw, w, h);

            build_tray(&app.handle(), tray_icon)?;
            auto_clean::spawn_auto_clean_watcher(app.handle().clone());

            // Set taskbar icon. 其余窗口改成按需创建，建窗时会自动继承应用图标。
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.set_icon(win_icon.clone());
            }

            // Apply hide-on-startup config: main is initially hidden,
            // show it only if hide_on_startup is disabled
            {
                if let Some(main) = app.get_webview_window("main") {
                    // 系统字号放大（125%/150%）时按同比例放大窗口，
                    // 免得大字号用户被挤在 480×640 里看半截。
                    size_main_window_for_text(&main);
                    let _ = main.set_min_size(Some(tauri::LogicalSize::new(900.0, 600.0)));
                }
                let config = load_startup_config(&app.handle());
                if let Ok(mut hide) = app.state::<AppState>().hide_on_startup.lock() {
                    *hide = config.hide_on_startup;
                }
                if !config.hide_on_startup {
                    if let Some(main) = app.get_webview_window("main") {
                        let _ = main.show();
                    }
                }
            }

            // 自检用：`wc.exe --probe=disk|about|settings` 启动即开对应窗口。
            // 桌面自动化点不进自家 WebView 时，靠它确认落页与渲染。
            let probe_arg = std::env::args()
                .find_map(|a| a.strip_prefix("--probe=").map(|s| s.to_string()));
            if let Some(probe) = probe_arg {
                logger::info("probe", "probe arg", &probe);
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    std::thread::sleep(std::time::Duration::from_millis(1600));
                    if probe == "disk" {
                        let state = handle.state::<AppState>();
                        match open_custom_clean_window(
                            handle.clone(),
                            state,
                            Some("disk".to_string()),
                        )
                        .await
                        {
                            Ok(()) => logger::info("probe", "custom-clean opened", "pane=disk"),
                            Err(e) => logger::error("probe", "custom-clean failed", &e),
                        }
                    } else {
                        match open_named_window(&handle, probe.as_str()) {
                            Ok(()) => logger::info("probe", "window opened", &probe),
                            Err(e) => logger::error("probe", "window failed", &e),
                        }
                    }
                });
            }

            // 启动 15 秒后再查更新：让窗口先画出来，别和冷启动抢网络与磁盘
            {
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(15));
                    check_startup_update(&handle);
                });
            }

            // Intercept main window close (taskbar X, Alt+F4, etc.)
            if let Some(window) = app.get_webview_window("main") {
                let w = window.clone();
                let handle = app.handle().clone();
                w.on_window_event(move |event| {
                    if let WindowEvent::CloseRequested { api, .. } = event {
                        let state = handle.state::<AppState>();
                        let behavior = *state.close_behavior.lock().unwrap();
                        match behavior {
                            CloseBehavior::MinimizeToTray => {
                                api.prevent_close();
                                let _ = if let Some(main) = handle.get_webview_window("main") {
                                    main.hide()
                                } else {
                                    Err(tauri::Error::WebviewNotFound)
                                };
                            }
                            CloseBehavior::Exit => {
                                handle.exit(0);
                            }
                        }
                    }
                });
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_windows_text_scale_factor,
            get_disk_info,
            get_drives,
            fetch_app_version,
            open_custom_clean_window,
            take_pending_pane,
            open_settings_window,
            open_about_window,
            get_startup_settings,
            set_autostart_enabled,
            set_close_behavior,
            set_update_check_on_startup,
            get_hide_on_startup,
            set_hide_on_startup,
            handle_main_close,
            clean::quick_clean,
            clean::deep_clean,
            clean::clean_selected,
            restore_last_clean,
            last_clean_entries,
            analysis::scan_large_files,
            analysis::scan_uninstall_residue,
            analysis::delete_residue,
            tools::scan_providers,
            ai_bridge::export_ai_snapshot,
        disk_report,
        open_path,
            ai_bridge::import_ai_suggestion,
            ai_bridge::ai_pending_proposal,
            winapp2::clean_winapp2,
            auto_clean::get_auto_clean_settings,
            auto_clean::save_auto_clean_settings,
            advanced::get_advanced_status,
            advanced::get_defender_status,
            advanced::set_defender_disabled,
            advanced::get_update_status,
            advanced::set_update_disabled,
            advanced::get_page_file_info,
            advanced::set_page_file,
            advanced::reset_page_file_to_system_managed,
            advanced::get_user_folders,
            advanced::scan_user_folder_sizes,
            advanced::move_user_folder,
            advanced::undo_user_folder,
            advanced::list_folder_moves,
            software_move::scan_software,
            software_move::list_move_records,
            software_move::get_available_drives,
            software_move::check_running_processes,
            software_move::kill_running_processes,
            software_move::move_software,
            software_move::undo_software_move,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
