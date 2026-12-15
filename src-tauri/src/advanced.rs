use serde::{Deserialize, Serialize};
use std::io::ErrorKind;
use std::os::windows::process::CommandExt;
use std::process::Command;
use tauri::Emitter;
use winreg::enums::*;
use winreg::RegKey;

// ---------------------------------------------------------------------------
// Combined status (single invoke → no focus flicker)
// ---------------------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdvancedStatus {
    pub defender_disabled: Option<bool>,
    pub update_disabled: Option<bool>,
    pub update_service_disabled: Option<bool>,
    pub page_file: PageFileInfo,
}

#[tauri::command]
pub async fn get_advanced_status() -> Result<AdvancedStatus, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let defender_disabled = get_defender_status_raw().ok();
        let update_status = get_update_status_raw().ok();
        let update_disabled = update_status.as_ref().map(|s| s.disabled);
        let update_service_disabled = update_status.as_ref().map(|s| s.service_disabled);
        let page_file = get_page_file_info_raw()?;
        Ok(AdvancedStatus {
            defender_disabled,
            update_disabled,
            update_service_disabled,
            page_file,
        })
    })
    .await
    .unwrap_or_else(|_| {
        Err("Failed to read advanced status".into())
    })
}

fn get_defender_status_raw() -> Result<bool, String> {
    let output = run_defender_command(
        "$ErrorActionPreference = 'Stop'; $status = Get-MpComputerStatus; \
         if ($null -eq $status) { throw 'Defender status unavailable' }; \
         [Console]::Out.WriteLine($status.RealTimeProtectionEnabled)",
    )?;
    match output.trim().to_ascii_lowercase().as_str() {
        "true" => Ok(false),
        "false" => Ok(true),
        _ => Err("Unexpected Defender status response".into()),
    }
}

fn run_defender_command(script: &str) -> Result<String, String> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Could not run Windows Defender command: {e}"))?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        return Err(format!("Windows Defender command failed: {}", error.trim()));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn get_update_status_raw() -> Result<UpdateStatus, String> {
    let policy_disabled = read_update_policy_disabled()?;
    let service_disabled = read_service_disabled("wuauserv")?
        || read_service_disabled("UsoSvc")?
        || read_service_disabled("WaaSMedicSvc")?;
    Ok(UpdateStatus {
        disabled: policy_disabled || service_disabled,
        service_disabled,
    })
}

fn get_page_file_info_raw() -> Result<PageFileInfo, String> {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let key = hklm
        .open_subkey(MEMORY_MGMT_KEY)
        .map_err(|e| format!("Failed to open memory management key: {}", e))?;
    let paging_files: String = key.get_value("PagingFiles").unwrap_or_default();
    if paging_files.is_empty() || paging_files.trim().is_empty() {
        return Ok(PageFileInfo { initial_mb: 0, max_mb: 0, system_managed: true });
    }
    let first_line = paging_files.lines().next().unwrap_or("");
    let parts: Vec<&str> = first_line.split_whitespace().collect();
    let (initial, max) = if parts.len() >= 3 {
        (parts[1].parse::<u32>().unwrap_or(0), parts[2].parse::<u32>().unwrap_or(0))
    } else {
        (0, 0)
    };
    Ok(PageFileInfo { initial_mb: initial, max_mb: max, system_managed: initial == 0 && max == 0 })
}

// ---------------------------------------------------------------------------
// Windows Defender
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn get_defender_status() -> Result<bool, String> {
    get_defender_status_raw()
}

#[tauri::command]
pub async fn set_defender_disabled(disabled: bool) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let value = if disabled { "$true" } else { "$false" };
        run_defender_command(&format!(
            "$ErrorActionPreference = 'Stop'; Set-MpPreference -DisableRealtimeMonitoring {value} -ErrorAction Stop"
        ))?;
        let actual = get_defender_status_raw()?;
        if actual != disabled {
            return Err("Windows did not apply the Defender change. Check Tamper Protection or device policy.".into());
        }
        if disabled {
            crate::logger::warn("defender", "已关闭 Windows Defender 实时保护", "");
        } else {
            crate::logger::info("defender", "已恢复 Windows Defender 实时保护", "");
        }
        Ok(actual)
    })
    .await
    .map_err(|e| e.to_string())?
}

// ---------------------------------------------------------------------------
// Windows Update
// ---------------------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatus {
    pub disabled: bool,
    pub service_disabled: bool,
}

const UPDATE_POLICY_KEY: &str = "SOFTWARE\\Policies\\Microsoft\\Windows\\WindowsUpdate\\AU";

fn read_service_disabled(name: &str) -> Result<bool, String> {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let path = format!("SYSTEM\\CurrentControlSet\\Services\\{}", name);
    let key = hklm
        .open_subkey(&path)
        .map_err(|e| format!("Could not read {name}: {e}"))?;
    let start: u32 = key
        .get_value("Start")
        .map_err(|e| format!("Could not read {name} startup type: {e}"))?;
    Ok(start == 4)
}

fn read_update_policy_disabled() -> Result<bool, String> {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let key = match hklm.open_subkey(UPDATE_POLICY_KEY) {
        Ok(key) => key,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(format!("Could not read Windows Update policy: {e}")),
    };
    match key.get_value::<u32, _>("NoAutoUpdate") {
        Ok(value) => Ok(value == 1),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("Could not read automatic update setting: {e}")),
    }
}

#[tauri::command]
pub fn get_update_status() -> Result<UpdateStatus, String> {
    get_update_status_raw()
}

#[tauri::command]
pub fn set_update_disabled(disabled: bool) -> Result<UpdateStatus, String> {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    if disabled {
        let (key, _) = hklm
            .create_subkey(UPDATE_POLICY_KEY)
            .map_err(|e| format!("Could not open Windows Update policy: {e}"))?;
        key.set_value("NoAutoUpdate", &1u32)
            .map_err(|e| format!("Could not disable automatic updates: {e}"))?;
    } else {
        match hklm.open_subkey_with_flags(UPDATE_POLICY_KEY, KEY_SET_VALUE) {
            Ok(key) => match key.delete_value("NoAutoUpdate") {
                Ok(()) => (),
                Err(e) if e.kind() == ErrorKind::NotFound => (),
                Err(e) => return Err(format!("Could not restore automatic updates: {e}")),
            },
            Err(e) if e.kind() == ErrorKind::NotFound => (),
            Err(e) => return Err(format!("Could not open Windows Update policy: {e}")),
        }
    }
    if read_update_policy_disabled()? != disabled {
        return Err("Windows did not apply the automatic update policy.".into());
    }
    let status = get_update_status_raw()?;
    if status.disabled != disabled {
        return Err(if status.service_disabled {
            "One or more Windows Update services are still disabled by an older service setting.".into()
        } else {
            "Windows did not apply the automatic update policy.".into()
        });
    }
    if disabled {
        crate::logger::warn("update", "已关闭 Windows 自动更新", "");
    } else {
        crate::logger::info("update", "已恢复 Windows 自动更新", "");
    }
    Ok(status)
}

// ---------------------------------------------------------------------------
// Virtual Memory (Page File)
// ---------------------------------------------------------------------------

const MEMORY_MGMT_KEY: &str =
    "SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Memory Management";

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct PageFileInfo {
    pub initial_mb: u32,
    pub max_mb: u32,
    /// System-managed = true, custom size = false
    pub system_managed: bool,
}

#[tauri::command]
pub fn get_page_file_info() -> Result<PageFileInfo, String> {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let key = hklm
        .open_subkey(MEMORY_MGMT_KEY)
        .map_err(|e| format!("Failed to open memory management key: {}", e))?;

    let paging_files: String = key
        .get_value("PagingFiles")
        .unwrap_or_default();

    // "PagingFiles" is REG_MULTI_SZ but may be read as REG_SZ.
    // Format per line: "<disk>:\pagefile.sys <min> <max>"
    if paging_files.is_empty() || paging_files.trim().is_empty() {
        return Ok(PageFileInfo {
            initial_mb: 0,
            max_mb: 0,
            system_managed: true,
        });
    }

    let first_line = paging_files.lines().next().unwrap_or("");
    let parts: Vec<&str> = first_line.split_whitespace().collect();

    // Expected: "C:\pagefile.sys 0 0" or "C:\pagefile.sys 2048 4096"
    let (initial, max) = if parts.len() >= 3 {
        (parts[1].parse::<u32>().unwrap_or(0), parts[2].parse::<u32>().unwrap_or(0))
    } else {
        (0, 0)
    };

    Ok(PageFileInfo {
        initial_mb: initial,
        max_mb: max,
        // When both are 0 it means system-managed
        system_managed: initial == 0 && max == 0,
    })
}

#[tauri::command]
pub fn set_page_file(initial_mb: u32, max_mb: u32) -> Result<(), String> {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let (key, _) = hklm
        .create_subkey(MEMORY_MGMT_KEY)
        .map_err(|e| format!("Failed to open memory management key: {}", e))?;

    // Find the system drive letter
    let system_drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let entry = format!("{}\\pagefile.sys {} {}", system_drive, initial_mb, max_mb);
    key.set_value("PagingFiles", &entry)
        .map_err(|e| format!("Failed to set page file: {}", e))?;
    key.set_value("ExistingPagingFiles", &entry)
        .map_err(|e| format!("Failed to set existing page file: {}", e))?;

    crate::logger::info("pagefile", &format!("虚拟内存: {} MB - {} MB", initial_mb, max_mb), "");
    Ok(())
}

#[tauri::command]
pub fn reset_page_file_to_system_managed() -> Result<(), String> {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let (key, _) = hklm
        .create_subkey(MEMORY_MGMT_KEY)
        .map_err(|e| format!("Failed to open memory management key: {}", e))?;

    let system_drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let entry = format!("{}\\pagefile.sys 0 0", system_drive);
    key.set_value("PagingFiles", &entry)
        .map_err(|e| format!("Failed to reset page file: {}", e))?;

    Ok(())
}

// ---------------------------------------------------------------------------
// User Folder Migration
// ---------------------------------------------------------------------------

const USER_SHELL_FOLDERS: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\User Shell Folders";

const SHELL_FOLDERS: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Shell Folders";

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct UserFolderInfo {
    /// Registry value name
    pub key: String,
    /// Display name
    pub display_name: String,
    /// Current full path
    pub current_path: String,
    /// Current drive letter
    pub drive: String,
    /// Size in bytes (0 if not yet scanned)
    pub size_bytes: u64,
    /// Whether folder is on C:
    pub on_c_drive: bool,
}

static KNOWN_FOLDERS: &[(&str, &str)] = &[
    ("Personal", "Documents"),
    ("My Pictures", "Pictures"),
    ("My Video", "Videos"),
    ("My Music", "Music"),
    ("Desktop", "Desktop"),
    ("{374DE290-123F-4565-9164-39C4925E467B}", "Downloads"),
];

fn expand_env_vars(raw: &str) -> String {
    let mut result = raw.to_string();
    let vars = [("USERPROFILE", "USERPROFILE"), ("APPDATA", "APPDATA"),
        ("LOCALAPPDATA", "LOCALAPPDATA"), ("TEMP", "TEMP")];
    for (env_key, _) in &vars {
        if let Ok(val) = std::env::var(env_key) {
            result = result.replace(&format!("%{}%", env_key), &val);
        }
    }
    result
}

fn read_user_shell_folder(key_name: &str) -> Result<String, String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let key = hkcu
        .open_subkey(USER_SHELL_FOLDERS)
        .map_err(|e| format!("Failed to open User Shell Folders: {}", e))?;
    let raw: String = key
        .get_value(key_name)
        .map_err(|e| format!("Failed to read {}: {}", key_name, e))?;
    // Expand %USERPROFILE% etc.
    let expanded = expand_env_vars(&raw);
    Ok(expanded)
}

fn write_user_shell_folder(key_name: &str, new_path: &str) -> Result<(), String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    // Update User Shell Folders
    let (key, _) = hkcu
        .create_subkey(USER_SHELL_FOLDERS)
        .map_err(|e| e.to_string())?;
    key.set_value(key_name, &new_path)
        .map_err(|e| format!("Failed to write {}: {}", key_name, e))?;
    // Also update Shell Folders (without "User" prefix) for compatibility
    if let Ok((k, _)) = hkcu.create_subkey(SHELL_FOLDERS) {
        let _ = k.set_value(key_name, &new_path);
    }
    Ok(())
}

/// 用户文件夹迁移记录：%APPDATA%\wc.dyblog.online\folder-moves.json
/// 记录「迁前原路径」，程序重启后仍能撤回。
#[derive(serde::Serialize, serde::Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct FolderMoveRecord {
    pub key: String,
    pub display_name: String,
    pub original_path: String,
    pub current_path: String,
}

fn folder_moves_file() -> Option<std::path::PathBuf> {
    std::env::var_os("APPDATA").map(|base| {
        std::path::PathBuf::from(base)
            .join("wc.dyblog.online")
            .join("folder-moves.json")
    })
}

fn read_folder_moves_at(path: &std::path::Path) -> Result<Vec<FolderMoveRecord>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("Failed to read folder move records: {error}")),
    };
    serde_json::from_str(&text).map_err(|error| format!("Invalid folder move records: {error}"))
}

fn read_folder_moves() -> Vec<FolderMoveRecord> {
    folder_moves_file()
        .and_then(|path| read_folder_moves_at(&path).ok())
        .unwrap_or_default()
}

fn write_folder_moves_at(path: &std::path::Path, records: &[FolderMoveRecord]) -> Result<(), String> {
    use std::io::Write;
    use std::os::windows::ffi::OsStrExt;

    static NEXT_TEMP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let parent = path.parent().ok_or_else(|| "Folder move record path has no parent".to_string())?;
    std::fs::create_dir_all(parent).map_err(|error| format!("Failed to create record directory: {error}"))?;
    let json = serde_json::to_vec_pretty(records).map_err(|error| format!("Failed to serialize folder move records: {error}"))?;
    let name = path.file_name().and_then(|value| value.to_str()).unwrap_or("folder-moves.json");
    let temp = parent.join(format!("{name}.{}.{}.tmp", std::process::id(), NEXT_TEMP.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let write_result = (|| -> Result<(), String> {
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&temp)
            .map_err(|error| format!("Failed to create temporary move record: {error}"))?;
        file.write_all(&json).map_err(|error| format!("Failed to write move record: {error}"))?;
        file.sync_all().map_err(|error| format!("Failed to flush move record: {error}"))?;
        drop(file);
        let from: Vec<u16> = temp.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        let to: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn MoveFileExW(existing: *const u16, new_name: *const u16, flags: u32) -> i32;
        }
        const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
        const MOVEFILE_WRITE_THROUGH: u32 = 0x8;
        let moved = unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) };
        if moved == 0 {
            return Err(format!("Failed to replace folder move record: {}", std::io::Error::last_os_error()));
        }
        Ok(())
    })();
    if write_result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    write_result
}

fn save_folder_move(key: &str, original: &str, current: &str) -> Result<(), String> {
    let path = folder_moves_file().ok_or_else(|| "APPDATA is unavailable for folder move records".to_string())?;
    let mut records = read_folder_moves_at(&path)?;
    let display_name = KNOWN_FOLDERS
        .iter()
        .find(|(folder_key, _)| *folder_key == key)
        .map(|(_, name)| name.to_string())
        .unwrap_or_else(|| key.to_string());
    records.retain(|record| record.key != key);
    records.push(FolderMoveRecord {
        key: key.to_string(),
        display_name,
        original_path: original.to_string(),
        current_path: current.to_string(),
    });
    write_folder_moves_at(&path, &records)
}

fn clear_folder_move_at(path: &std::path::Path, key: &str) -> Result<(), String> {
    let mut records = read_folder_moves_at(path)?;
    records.retain(|record| record.key != key);
    write_folder_moves_at(path, &records)
}

fn clear_folder_move(key: &str) -> Result<(), String> {
    let path = folder_moves_file().ok_or_else(|| "APPDATA is unavailable for folder move records".to_string())?;
    clear_folder_move_at(&path, key)
}

fn folder_move_record_at(path: &std::path::Path, key: &str) -> Result<Option<FolderMoveRecord>, String> {
    Ok(read_folder_moves_at(path)?.into_iter().find(|record| record.key == key))
}

fn resolve_undo_original_path_at(
    path: &std::path::Path,
    key: &str,
    requested: &str,
) -> Result<String, String> {
    let record = folder_move_record_at(path, key)?
        .ok_or_else(|| "没有找到该文件夹的迁移记录，无法确定原始位置".to_string())?;
    if requested.trim().is_empty() {
        return Ok(record.original_path);
    }
    if requested.trim().eq_ignore_ascii_case(record.original_path.trim()) {
        Ok(record.original_path)
    } else {
        Err("传入的原始路径与持久化迁移记录不匹配".into())
    }
}

static FOLDER_MOVE_OPERATION: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn try_folder_move_operation(
    lock: &std::sync::Mutex<()>,
) -> Result<std::sync::MutexGuard<'_, ()>, String> {
    lock.try_lock().map_err(|_| "已有文件夹迁移或还原正在执行，请稍后重试".to_string())
}

fn validate_undo_current_path_at(
    path: &std::path::Path,
    key: &str,
    current: &str,
) -> Result<(), String> {
    let record = folder_move_record_at(path, key)?
        .ok_or_else(|| "没有找到该文件夹的迁移记录".to_string())?;
    if current.trim().eq_ignore_ascii_case(record.current_path.trim()) {
        Ok(())
    } else {
        Err("当前用户文件夹位置与迁移记录不匹配，保留记录并停止还原".into())
    }
}

#[derive(Debug, PartialEq, Eq)]
enum MoveCommitFailure {
    Record(String),
    Registry(String),
    Source(String),
}

fn commit_folder_move(
    save_record: impl FnOnce() -> Result<(), String>,
    write_registry: impl FnOnce() -> Result<(), String>,
    clear_record: impl FnOnce() -> Result<(), String>,
    remove_source: impl FnOnce() -> std::io::Result<()>,
) -> Result<(), MoveCommitFailure> {
    save_record().map_err(MoveCommitFailure::Record)?;
    if let Err(error) = write_registry() {
        let clear_error = clear_record().err().map(|error| format!("; could not clear pending record: {error}")).unwrap_or_default();
        return Err(MoveCommitFailure::Registry(format!("{error}{clear_error}")));
    }
    remove_source().map_err(|error| MoveCommitFailure::Source(error.to_string()))
}

fn ensure_undo_volumes_available(
    current: &std::path::Path,
    original: &std::path::Path,
    is_available: impl Fn(&std::path::Path) -> bool,
) -> Result<(), String> {
    for (label, path) in [("current", current), ("original", original)] {
        if !path.is_absolute() {
            return Err(format!("{label} folder path must be absolute"));
        }
        let volume = path.ancestors().last().ok_or_else(|| format!("{label} path has no volume root"))?;
        if !is_available(volume) {
            return Err(format!("{label} folder volume is unavailable: {}", volume.display()));
        }
    }
    Ok(())
}

#[tauri::command]
pub fn list_folder_moves() -> Vec<FolderMoveRecord> {
    read_folder_moves()
}

fn dir_size_fast(path: &std::path::Path) -> u64 {
    let mut total = 0u64;
    if let Ok(entries) = std::fs::read_dir(path) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() && !p.is_symlink() {
                total += dir_size_fast(&p);
            } else if let Ok(meta) = entry.metadata() {
                total += meta.len();
            }
        }
    }
    total
}

#[tauri::command]
pub fn get_user_folders() -> Result<Vec<UserFolderInfo>, String> {
    let mut folders = Vec::new();

    for (key, display_name) in KNOWN_FOLDERS {
        let current_path = match read_user_shell_folder(key) {
            Ok(p) => p,
            Err(_) => continue,
        };
        let drive = current_path
            .chars()
            .next()
            .map(|c| c.to_ascii_uppercase().to_string())
            .unwrap_or_default();
        let on_c_drive = drive == "C";
        folders.push(UserFolderInfo {
            key: key.to_string(),
            display_name: display_name.to_string(),
            current_path,
            drive,
            size_bytes: 0,
            on_c_drive,
        });
    }

    Ok(folders)
}

#[tauri::command]
pub fn scan_user_folder_sizes() -> Result<Vec<UserFolderInfo>, String> {
    let mut folders = Vec::new();

    for (key, display_name) in KNOWN_FOLDERS {
        let current_path = match read_user_shell_folder(key) {
            Ok(p) => p,
            Err(_) => continue,
        };
        let drive = current_path
            .chars()
            .next()
            .map(|c| c.to_ascii_uppercase().to_string())
            .unwrap_or_default();
        let on_c_drive = drive == "C";
        let p = std::path::Path::new(&current_path);
        let size_bytes = if p.exists() { dir_size_fast(p) } else { 0 };
        folders.push(UserFolderInfo {
            key: key.to_string(),
            display_name: display_name.to_string(),
            current_path,
            drive,
            size_bytes,
            on_c_drive,
        });
    }

    Ok(folders)
}

#[tauri::command]
pub async fn move_user_folder(
    app: tauri::AppHandle,
    folder_key: String,
    target_drive: String,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _operation = try_folder_move_operation(&FOLDER_MOVE_OPERATION)?;
        let src_str = read_user_shell_folder(&folder_key)?;
        let src = std::path::Path::new(&src_str);

        if !src.exists() {
            return Err(format!("Source folder not found: {}", src_str));
        }
        let drive_letter = target_drive
            .trim()
            .trim_end_matches(':')
            .to_uppercase();
        if drive_letter.len() != 1 || !drive_letter.chars().all(|c| c.is_ascii_alphabetic()) {
            return Err(format!("目标磁盘无效: {}", target_drive));
        }
        let dst_root = std::path::PathBuf::from(format!("{}:\\", drive_letter));
        if !dst_root.exists() {
            return Err(format!("{} 盘不存在或未就绪", drive_letter));
        }

        let folder_name = src
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&folder_key);
        let dst_str = format!("{}:\\Users\\{}\\{}",
            drive_letter,
            std::env::var("USERNAME").unwrap_or_default(),
            folder_name,
        );
        let dst = std::path::Path::new(&dst_str);

        if dst.exists() {
            return Err(format!("Target already exists: {}", dst_str));
        }

        // Step 1: Copy all files to target
        let total_size = dir_size_fast(src);
        if total_size > 0 {
            let mut copied: u64 = 0;
            let mut skipped: Vec<String> = Vec::new();
            copy_dir_with_progress(
                &app, src, dst, total_size, &mut copied, &folder_key, &mut skipped,
            );
            if !skipped.is_empty() {
                let _ = std::fs::remove_dir_all(dst);
                return Err(format!(
                    "{} 个文件无法复制。源文件夹未变动。请关闭相关程序后重试。",
                    skipped.len()
                ));
            }
        } else {
            std::fs::create_dir_all(dst)
                .map_err(|e| format!("Failed to create: {}", e))?;
        }

        // Persist recovery information before redirecting Windows or deleting the source.
        // A record write failure leaves the original folder untouched.
        crate::logger::info("folders", &format!("迁移文件夹 {}: {} → {}", folder_key, src_str, dst_str), "");
        let commit = commit_folder_move(
            || save_folder_move(&folder_key, &src_str, &dst_str),
            || write_user_shell_folder(&folder_key, &dst_str),
            || clear_folder_move(&folder_key),
            || std::fs::remove_dir_all(src),
        );
        match commit {
            Ok(()) => {}
            Err(MoveCommitFailure::Source(error)) => {
                let message = format!("迁移已登记，但原目录清理失败，原文件仍保留：{error}");
                let _ = app.emit("folder-move-progress", serde_json::json!({
                    "key": folder_key,
                    "percent": 100u64,
                    "status": "partial",
                    "message": message,
                }));
                return Err(message);
            }
            Err(MoveCommitFailure::Record(error)) => return Err(format!("迁移记录写入失败，源目录未删除：{error}")),
            Err(MoveCommitFailure::Registry(error)) => return Err(format!("更新用户文件夹位置失败，源目录未删除：{error}")),
        }

        // Step 4: Notify Explorer
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("cmd")
            .args(["/c", "explorer.exe", "/update"])
            .creation_flags(0x08000000)
            .spawn();

        let _ = app.emit("folder-move-progress", serde_json::json!({
            "key": folder_key,
            "percent": 100u64,
            "status": "done"
        }));

        Ok(())
    })
    .await
    .unwrap_or_else(|_| Err("Move task panicked".into()))
}

#[tauri::command]
pub async fn undo_user_folder(
    app: tauri::AppHandle,
    folder_key: String,
    original_path: String,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _operation = try_folder_move_operation(&FOLDER_MOVE_OPERATION)?;
        // 界面没传原路径时，用迁移记录里存的那份，避免重启后撤不回去
        let record_path = folder_moves_file()
            .ok_or_else(|| "APPDATA is unavailable for folder move records".to_string())?;
        let original_path = resolve_undo_original_path_at(&record_path, &folder_key, &original_path)?;
        let current_path = read_user_shell_folder(&folder_key)?;
        validate_undo_current_path_at(&record_path, &folder_key, &current_path)?;
        let src = std::path::Path::new(&current_path);
        let dst = std::path::Path::new(&original_path);
        // Check both volumes before changing the registry or record. In particular,
        // an offline migrated volume may still hold the only copy of the user's data.
        ensure_undo_volumes_available(src, dst, |volume| volume.is_dir())?;

        if src == dst {
            return Err("Already at original location".into());
        }
        if !src.is_dir() {
            return Err(format!("迁移目录不可用，保留迁移记录：{}", src.display()));
        }
        if dst.exists() {
            return Err(format!("原位置已存在文件夹，未覆盖也未清理迁移记录：{}", dst.display()));
        }

        let total_size = dir_size_fast(src);
        let mut copied: u64 = 0;
        let mut skipped: Vec<String> = Vec::new();
        copy_dir_with_progress(&app, src, dst, total_size, &mut copied, &folder_key, &mut skipped);

        if !skipped.is_empty() {
            let _ = std::fs::remove_dir_all(dst);
            return Err(format!("{} 个文件无法移回。请关闭相关程序后重试。", skipped.len()));
        }

        // Update registry to original path
        crate::logger::info("folders", &format!("还原文件夹 {}: {} → {}", folder_key, current_path, original_path), "");
        write_user_shell_folder(&folder_key, &original_path)?;
        // Remove the moved copy
        std::fs::remove_dir_all(src)
            .map_err(|error| format!("已复制回原位置并更新注册表，但无法清理迁移副本；保留迁移记录：{error}"))?;
        clear_folder_move(&folder_key)?;

        // Notify shell
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("cmd")
            .args(["/c", "explorer.exe", "/update"])
            .creation_flags(0x08000000)
            .spawn();

        let _ = app.emit("folder-move-progress", serde_json::json!({
            "key": folder_key,
            "percent": 100u64,
            "status": "done"
        }));

        Ok(())
    })
    .await
    .unwrap_or_else(|_| Err("Undo task panicked".into()))
}

/// Re-export copy_dir_with_progress for use here
fn copy_dir_with_progress(
    app: &tauri::AppHandle,
    src: &std::path::Path,
    dst: &std::path::Path,
    total_size: u64,
    copied: &mut u64,
    app_key: &str,
    skipped: &mut Vec<String>,
) {
    let _ = std::fs::create_dir_all(dst);
    let entries = match std::fs::read_dir(src) {
        Ok(e) => e,
        Err(e) => {
            skipped.push(format!("[dir] {} (read failed: {})", src.display(), e));
            return;
        }
    };
    for entry in entries.flatten() {
        let sp = entry.path();
        let dp = dst.join(entry.file_name());
        if sp.is_dir() {
            if sp.is_symlink() { continue; }
            copy_dir_with_progress(app, &sp, &dp, total_size, copied, app_key, skipped);
        } else {
            match std::fs::copy(&sp, &dp) {
                Ok(_) => {
                    *copied += entry.metadata().map(|m| m.len()).unwrap_or(0);
                    let pct = ((*copied as f64 / total_size as f64) * 100.0).min(99.0) as u64;
                    let _ = app.emit("folder-move-progress", serde_json::json!({
                        "key": app_key, "percent": pct, "status": "copying"
                    }));
                }
                Err(_) => {
                    // 桌面这类目录常年被 Explorer 占着，重试几次往往就过了
                    let mut ok = false;
                    for _ in 0..3 {
                        std::thread::sleep(std::time::Duration::from_millis(250));
                        if std::fs::copy(&sp, &dp).is_ok() {
                            *copied += entry.metadata().map(|m| m.len()).unwrap_or(0);
                            ok = true;
                            break;
                        }
                    }
                    if !ok {
                        skipped.push(sp.display().to_string());
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod folder_move_safety_tests {
    use super::*;
    use std::cell::Cell;
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
            let path = std::env::temp_dir().join(format!("wc-folder-move-{}-{nonce}", std::process::id()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }

    fn record() -> FolderMoveRecord {
        FolderMoveRecord {
            key: "Personal".into(),
            display_name: "Documents".into(),
            original_path: r"C:\Users\fixture\Documents".into(),
            current_path: r"Z:\Users\fixture\Documents".into(),
        }
    }

    #[test]
    fn record_write_failure_prevents_registry_update_and_source_removal() {
        let fixture = Fixture::new();
        let source = fixture.0.join("source");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("payload.bin"), b"source").unwrap();
        let blocked_parent = fixture.0.join("file-not-directory");
        fs::write(&blocked_parent, b"x").unwrap();
        let bad_record = blocked_parent.join("folder-moves.json");
        let registry_updated = Cell::new(false);
        let source_removed = Cell::new(false);
        let result = commit_folder_move(
            || write_folder_moves_at(&bad_record, &[record()]),
            || { registry_updated.set(true); Ok(()) },
            || Ok(()),
            || { source_removed.set(true); fs::remove_dir_all(&source) },
        );
        assert!(matches!(result, Err(MoveCommitFailure::Record(_))));
        assert!(!registry_updated.get());
        assert!(!source_removed.get());
        assert_eq!(fs::read(source.join("payload.bin")).unwrap(), b"source");
    }

    #[test]
    fn source_cleanup_failure_is_partial_error_and_keeps_recovery_record() {
        let fixture = Fixture::new();
        let record_path = fixture.0.join("folder-moves.json");
        let result = commit_folder_move(
            || write_folder_moves_at(&record_path, &[record()]),
            || Ok(()),
            || write_folder_moves_at(&record_path, &[]),
            || Err(std::io::Error::new(ErrorKind::PermissionDenied, "fixture source still in use")),
        );
        assert!(matches!(result, Err(MoveCommitFailure::Source(_))));
        assert!(folder_move_record_at(&record_path, "Personal").unwrap().is_some());
    }

    #[test]
    fn unavailable_undo_volume_fails_before_mutation_and_keeps_record_bytes() {
        let fixture = Fixture::new();
        let record_path = fixture.0.join("folder-moves.json");
        write_folder_moves_at(&record_path, &[record()]).unwrap();
        let before = fs::read(&record_path).unwrap();
        let result = ensure_undo_volumes_available(
            std::path::Path::new(r"Z:\Users\fixture\Documents"),
            std::path::Path::new(r"C:\Users\fixture\Documents"),
            |_| false,
        );
        assert!(result.is_err());
        assert_eq!(fs::read(&record_path).unwrap(), before);
    }

    #[test]
    fn undo_volume_check_passes_windows_volume_roots_to_availability_check() {
        let current = std::path::Path::new(r"Z:\Users\fixture\Documents");
        let original = std::path::Path::new(r"C:\Users\fixture\Documents");
        let checked = std::cell::RefCell::new(Vec::new());
        ensure_undo_volumes_available(current, original, |volume| {
            checked.borrow_mut().push(volume.to_path_buf());
            true
        })
        .unwrap();
        assert_eq!(*checked.borrow(), [PathBuf::from(r"Z:\"), PathBuf::from(r"C:\")]);
    }

    #[test]
    fn folder_move_lock_rejects_competing_operation_and_releases_on_error() {
        let lock = std::sync::Mutex::new(());
        let result = (|| -> Result<(), String> {
            let _guard = try_folder_move_operation(&lock)?;
            assert!(try_folder_move_operation(&lock).is_err());
            Err("fixture operation failed".into())
        })();
        assert!(result.is_err());
        assert!(try_folder_move_operation(&lock).is_ok());
    }

    #[test]
    fn changed_current_folder_rejects_undo_and_preserves_fixture_and_record() {
        let fixture = Fixture::new();
        let record_path = fixture.0.join("folder-moves.json");
        let recorded = fixture.0.join("recorded-target");
        let third = fixture.0.join("externally-redirected-target");
        fs::create_dir(&recorded).unwrap();
        fs::create_dir(&third).unwrap();
        fs::write(third.join("payload.bin"), b"keep external data").unwrap();
        let mut moved = record();
        moved.current_path = recorded.to_string_lossy().into_owned();
        write_folder_moves_at(&record_path, &[moved]).unwrap();
        let before = fs::read(&record_path).unwrap();
        assert!(validate_undo_current_path_at(&record_path, "Personal", &third.to_string_lossy()).is_err());
        assert!(validate_undo_current_path_at(&record_path, "Personal", &recorded.to_string_lossy()).is_ok());
        assert_eq!(fs::read(third.join("payload.bin")).unwrap(), b"keep external data");
        assert_eq!(fs::read(&record_path).unwrap(), before);
    }

    #[test]
    fn legacy_record_without_original_path_is_rejected_without_rewrite() {
        let fixture = Fixture::new();
        let record_path = fixture.0.join("folder-moves.json");
        fs::write(&record_path, r#"[{"key":"Personal","displayName":"Documents","currentPath":"Z:\\Users\\fixture\\Documents"}]"#).unwrap();
        let before = fs::read(&record_path).unwrap();
        let parse_error = serde_json::from_slice::<Vec<FolderMoveRecord>>(&before).err().unwrap();
        assert!(parse_error.to_string().contains("originalPath"));
        assert!(folder_move_record_at(&record_path, "Personal").is_err());
        assert!(resolve_undo_original_path_at(&record_path, "Personal", "").is_err());
        assert!(resolve_undo_original_path_at(&record_path, "Personal", r"C:\Users\fixture\Documents").is_err());
        assert!(clear_folder_move_at(&record_path, "Personal").is_err());
        assert_eq!(fs::read(&record_path).unwrap(), before);
    }
}
