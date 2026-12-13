use std::ffi::c_void;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

#[repr(C)]
struct ShFileOpStructW {
    hwnd: *mut c_void,
    w_func: u32,
    p_from: *const u16,
    p_to: *const u16,
    f_flags: u16,
    f_any_operations_aborted: i32,
    h_name_mappings: *mut c_void,
    lpsz_progress_title: *const u16,
}

#[link(name = "shell32")]
extern "system" {
    fn SHFileOperationW(op: *mut ShFileOpStructW) -> i32;
}

const FO_DELETE: u32 = 3;
const FOF_SILENT: u16 = 0x0004;
const FOF_NOCONFIRMATION: u16 = 0x0010;
const FOF_ALLOWUNDO: u16 = 0x0040;
const FOF_NOERRORUI: u16 = 0x0400;

/// 超出回收站配额。调用方按"跳过"，不要走永久删除兜底。
pub(crate) fn is_bin_full(error: &io::Error) -> bool {
    error.raw_os_error() == Some(BIN_FULL_CODE)
}

const BIN_FULL_CODE: i32 = 0x7C01;

/// Send one file to the recycle bin. Falls back to permanent deletion when the
/// shell refuses (non-fixed volume, file too large for the bin, path too long).
#[allow(dead_code)]
pub(crate) fn delete(path: &Path) -> io::Result<bool> {
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    delete_sized(path, size)
}

/// 同上，体积由调用方给：调用方遍历时刚拿到 metadata，不必每件再问一遍系统。
pub(crate) fn delete_sized(path: &Path, size: u64) -> io::Result<bool> {
    if crate::config::excluded(path) {
        return Ok(false);
    }
    // 系统目录走直接删除：回收站对 C:\Windows、C:\ProgramData 下的文件接不住，
    // 记进清单只会给撤销功能一个还原不了的假承诺。
    if crate::config::is_system_cache(path) {
        std::fs::remove_file(path)?;
        return Ok(true);
    }
    let recycle = crate::config::recycle_enabled();
    // 装不下的不再"永久删除"兜底：宁可这次不清，也不让撤销变成假承诺。
    if recycle {
        if bin_has_room(path, size) == Some(false) {
            return Err(io::Error::from_raw_os_error(BIN_FULL_CODE));
        }
    }
    crate::manifest::record_sized(path, size);
    if recycle && send_to_bin(path).is_ok() {
        return Ok(true);
    }
    std::fs::remove_file(path)?;
    Ok(true)
}

// 批量送回收站实测比逐件更慢（63 件/秒 vs 84 件/秒），所以这里只留逐件路径。

/// Send a whole directory to the recycle bin (used by the residue cleaner).
/// Falls back to recursive deletion when the shell refuses.
#[allow(dead_code)]
pub(crate) fn delete_tree(path: &Path) -> io::Result<()> {
    if crate::config::excluded(path) {
        return Ok(());
    }
    if crate::config::recycle_enabled() && send_to_bin(path).is_ok() {
        return Ok(());
    }
    std::fs::remove_dir_all(path)
}

pub(crate) fn send_to_bin(path: &Path) -> io::Result<()> {
    let mut from: Vec<u16> = path.as_os_str().encode_wide().collect();
    if from.contains(&0) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "path has nul"));
    }
    // SHFileOperation expects a double-null terminated list.
    from.push(0);
    from.push(0);

    let mut op = ShFileOpStructW {
        hwnd: std::ptr::null_mut(),
        w_func: FO_DELETE,
        p_from: from.as_ptr(),
        p_to: std::ptr::null(),
        f_flags: FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI,
        f_any_operations_aborted: 0,
        h_name_mappings: std::ptr::null_mut(),
        lpsz_progress_title: std::ptr::null(),
    };
    // The call is synchronous; keeping the buffer alive across it is required.
    let code = unsafe { SHFileOperationW(&mut op) };
    if code == 0 && op.f_any_operations_aborted == 0 {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::Other,
            format!("SHFileOperationW returned {code}"),
        ))
    }
}
/// ERROR_SHARING_VIOLATION / ERROR_LOCK_VIOLATION: another process holds it open.
pub(crate) fn is_locked(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(32) | Some(33))
}

/// ERROR_ACCESS_DENIED: needs higher privilege than the current process has.
pub(crate) fn is_denied(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(5))
}

// ── 回收站容量闸门 ───────────────────────────────────────────
// 单件体积超过这条卷的回收站配额时，Windows 会绕过回收站直接永久删除——FOF_ALLOWUNDO
// 在"装不下"这件事上不生效，连提示都没有。那就别假装它进了回收站：拦下、标注跳过。

fn volume_root(path: &Path) -> Option<String> {
    let mut comps = path.components();
    let text = comps.next()?.as_os_str().to_string_lossy().to_string();
    if text.len() == 2 && text.ends_with(':') {
        return Some(format!("{text}\\"));
    }
    // \\?\C:\... 这类扩展路径
    let s = path.to_string_lossy();
    let t = s.trim_start_matches(r"\\?\");
    if t.as_bytes().get(1) == Some(&b':') {
        t.get(0..3).map(|head| head.to_string())
    } else {
        None
    }
}

/// 这条卷的回收站配额：优先读用户设的上限，没设就按 Windows 默认（容量的 5%，最多 10 GB）。
/// 结论按卷缓存——原来每清一个文件就要开一次注册表、枚举一次全部卷。
fn bin_quota_bytes(root: &str) -> Option<u64> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, Option<u64>>>> =
        std::sync::OnceLock::new();
    let cache = CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(hit) = guard.get(root) {
            return *hit;
        }
    }
    let value = query_quota_bytes(root);
    if let Ok(mut guard) = cache.lock() {
        guard.insert(root.to_string(), value);
    }
    value
}

fn query_quota_bytes(root: &str) -> Option<u64> {
    let letter = root.chars().next()?;
    if let Some(mb) = configured_quota_mb(letter) {
        return if mb == 0 { None } else { Some(mb.saturating_mul(1024 * 1024)) };
    }
    let disks = sysinfo::Disks::new_with_refreshed_list();
    let total = disks
        .list()
        .iter()
        .find(|d| {
            d.mount_point()
                .to_string_lossy()
                .to_uppercase()
                .starts_with(&letter.to_uppercase().to_string())
        })
        .map(|d| d.total_space())?;
    Some((total / 20).min(10 * 1024 * 1024 * 1024))
}

fn configured_quota_mb(letter: char) -> Option<u64> {
    let volume = volume_guid(letter)?;
    let key = format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume\{volume}");
    let hkcu = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    let k = hkcu.open_subkey(&key).ok()?;
    k.get_value::<u32, _>("MaxCapacity").ok().map(u64::from)
}

/// C: → {xxxx-...}，用来定位 BitBucket 下那条卷的设置。
fn volume_guid(letter: char) -> Option<String> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetVolumeNameForVolumeMountPointW(mount: *const u16, name: *mut u16, size: u32) -> i32;
    }
    let mount: Vec<u16> = format!("{letter}:\\").encode_utf16().chain(std::iter::once(0)).collect();
    let mut buf = [0u16; 128];
    if unsafe { GetVolumeNameForVolumeMountPointW(mount.as_ptr(), buf.as_mut_ptr(), 128) } == 0 {
        return None;
    }
    let len = buf.iter().position(|c| *c == 0).unwrap_or(0);
    let raw = String::from_utf16_lossy(&buf[..len]).to_uppercase();
    let start = raw.find('{')?;
    let end = raw.rfind('}')? + 1;
    Some(raw[start..end].to_string())
}

/// 这一件进不进得去回收站：Some(false) = 单件超过配额，会变成永久删除，跳过。
/// None = 拿不到配额（卷没挂上、回收站关掉了），不做判断。
pub(crate) fn bin_has_room(path: &Path, size: u64) -> Option<bool> {
    let root = volume_root(path)?;
    Some(size <= bin_quota_bytes(&root)?)
}