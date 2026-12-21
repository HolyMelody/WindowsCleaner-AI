use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::MetadataExt;
use std::path::Path;
#[link(name = "kernel32")]
extern "system" {
    fn GetDriveTypeW(root: *const u16) -> u32;
}

const DRIVE_REMOTE: u32 = 4;

fn path_is_network(path: &Path) -> bool {
    let raw = path.as_os_str().to_string_lossy();
    if raw.starts_with(r"\\") {
        return true;
    }
    let Some(prefix) = path.components().next() else { return true; };
    let root = format!("{}\\", prefix.as_os_str().to_string_lossy());
    let wide: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe { GetDriveTypeW(wide.as_ptr()) == DRIVE_REMOTE }
}

/// 超出回收站配额。调用方按"跳过"，不要走永久删除兜底。
pub(crate) fn is_bin_full(error: &io::Error) -> bool {
    error.raw_os_error() == Some(BIN_FULL_CODE)
}

const BIN_FULL_CODE: i32 = 0x7C01;

/// Delete one file according to the user's recycle-bin preference.
/// A failed recycle operation is returned to the caller without deleting permanently.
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
    let recycle = crate::config::recycle_enabled();
    // 装不下的不再"永久删除"兜底：宁可这次不清，也不让撤销变成假承诺。
    if recycle {
        if bin_has_room(path, size) == Some(false) {
            return Err(io::Error::from_raw_os_error(BIN_FULL_CODE));
        }
    }
    delete_with_policy(recycle, || send_to_bin(path), || std::fs::remove_file(path))?;
    crate::manifest::record_sized(path, size);
    Ok(true)
}

// 批量送回收站实测比逐件更慢（63 件/秒 vs 84 件/秒），所以这里只留逐件路径。

/// Send a whole directory to the recycle bin (used by the residue cleaner).
/// Permanent recursive deletion is allowed only when the user disabled recycling.
#[allow(dead_code)]
pub(crate) fn delete_tree(path: &Path) -> io::Result<()> {
    if crate::config::excluded(path) {
        return Ok(());
    }
    let recycle = crate::config::recycle_enabled();
    delete_with_policy(
        recycle,
        || send_to_bin(path),
        || std::fs::remove_dir_all(path),
    )
}

/// Keep failed recycle-bin operations from silently falling through to permanent deletion.
fn delete_with_policy<T>(
    recycle: bool,
    send_to_bin: impl FnOnce() -> io::Result<T>,
    delete_permanently: impl FnOnce() -> io::Result<T>,
) -> io::Result<T> {
    if recycle {
        send_to_bin()
    } else {
        delete_permanently()
    }
}

/// SHFileOperation rejects the verbatim prefix returned by canonicalize.
/// Convert only paths whose ordinary Win32 spelling addresses the same name.
fn shell_delete_path(path: &Path) -> io::Result<Vec<u16>> {
    let input: Vec<u16> = path.as_os_str().encode_wide().collect();
    let prefix: Vec<u16> = r"\\?\".encode_utf16().collect();
    let unc_prefix: Vec<u16> = r"\\?\UNC\".encode_utf16().collect();
    let mut from = if input.starts_with(&unc_prefix) {
        let mut ordinary: Vec<u16> = r"\\".encode_utf16().collect();
        ordinary.extend_from_slice(&input[unc_prefix.len()..]);
        ordinary
    } else if input.starts_with(&prefix) {
        input[prefix.len()..].to_vec()
    } else {
        input
    };
    let absolute_drive = from.len() >= 3
        && (from[0] as u8).is_ascii_alphabetic()
        && from[0] < 128
        && from[1] == u16::from(b':')
        && from[2] == u16::from(b'\\');
    let absolute_unc = from.starts_with(&[u16::from(b'\\'), u16::from(b'\\')])
        && from
            .get(2)
            .is_some_and(|c| *c != u16::from(b'.') && *c != u16::from(b'?'));
    if !absolute_drive && !absolute_unc {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "recycle path must be an absolute file-system path",
        ));
    }
    if from.len() >= 260 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path exceeds SHFileOperation MAX_PATH support",
        ));
    }
    if from
        .iter()
        .any(|c| *c == 0 || *c == u16::from(b'*') || *c == u16::from(b'?'))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "recycle path contains NUL or wildcard",
        ));
    }
    for part in from.split(|c| *c == u16::from(b'\\') || *c == u16::from(b'/')) {
        if part
            .last()
            .is_some_and(|c| *c == u16::from(b'.') || *c == u16::from(b' '))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "recycle path has a name that Win32 would normalize",
            ));
        }
        let stem: String = part
            .iter()
            .take_while(|c| **c != u16::from(b'.'))
            .filter_map(|c| char::from_u32(u32::from(*c)))
            .collect();
        let stem = stem.to_ascii_uppercase();
        let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || (stem.len() == 4
                && (stem.starts_with("COM") || stem.starts_with("LPT"))
                && matches!(stem.as_bytes()[3], b'1'..=b'9'));
        if reserved {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "recycle path contains a reserved Win32 device name",
            ));
        }
    }
    // SHFileOperation expects a double-null terminated list.
    from.push(0);
    from.push(0);
    Ok(from)
}

pub(crate) fn send_to_bin(path: &Path) -> io::Result<()> {
    let wide = shell_delete_path(path)?;
    let ordinary = std::ffi::OsString::from_wide(&wide[..wide.len() - 2]);
    let shell_path = Path::new(&ordinary);
    if path_is_network(shell_path) {
        return Err(io::Error::new(io::ErrorKind::Unsupported, "network paths have no guaranteed local recycle bin"));
    }
    let metadata = std::fs::symlink_metadata(shell_path)?;
    if metadata.file_attributes() & 0x400 != 0 {
        return Err(io::Error::new(io::ErrorKind::Unsupported, "reparse points are not recycled"));
    }
    // Some restricted contexts omit the recycle flag in PreDeleteItem; the
    // sink vetoes those operations before deletion. A native same-volume move
    // remains reversible and never falls through to remove_file/remove_dir_all.
    if let Err(error) = crate::undo::delete_to_bin(shell_path) {
        if error.kind() != io::ErrorKind::Unsupported { return Err(error); }
        if metadata.is_file() {
            crate::move_engine2::purge::recycle_file(shell_path, metadata.len())
                .map_err(io::Error::other)?;
        } else if metadata.is_dir() {
            crate::move_engine2::purge::recycle_tree(shell_path, true)
                .map_err(io::Error::other)?;
        } else {
            return Err(io::Error::new(io::ErrorKind::Unsupported, "unsupported recycle source"));
        }
    }
    match std::fs::symlink_metadata(shell_path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Ok(_) => Err(io::Error::new(io::ErrorKind::Other, "source remains after recycle operation")),
        Err(error) => Err(error),
    }
}
/// 从被包装过的 `io::Error` 里挖回最内层的 Win32 码。
///
/// `send_to_bin` 在 `undo::delete_to_bin` 返回 `Unsupported` 时会走
/// `io::Error::other(...)` 兜底，把原始 `io::Error` 包一层；外层的 `raw_os_error()`
/// 已经是 `None`。只看外层会把「文件被占用」误判成普通失败，所以沿 `source()` 链往下挖。
pub(crate) fn win32_code(error: &io::Error) -> Option<i32> {
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(current) = source {
        if let Some(inner) = current.downcast_ref::<io::Error>() {
            if let Some(code) = inner.raw_os_error() {
                return Some(code);
            }
        }
        source = current.source();
    }
    None
}

/// ERROR_SHARING_VIOLATION(32) / ERROR_LOCK_VIOLATION(33)：有别的进程正拿着这个文件。
///
/// 结构化判断优先；`io::Error::other(format!(...))` 那一层会把 raw 码只剩下文本里，
/// std 固定拼 ` (os error N)`（与系统语言无关），所以再补一次文本判定。
pub(crate) fn is_locked(error: &io::Error) -> bool {
    if matches!(win32_code(error), Some(32) | Some(33)) {
        return true;
    }
    let text = error.to_string();
    text.contains("os error 32") || text.contains("os error 33")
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
    static CACHE: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, Option<u64>>>,
    > = std::sync::OnceLock::new();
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
        return if mb == 0 {
            None
        } else {
            Some(mb.saturating_mul(1024 * 1024))
        };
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
    let key =
        format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume\{volume}");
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
    let mount: Vec<u16> = format!("{letter}:\\")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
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

#[cfg(test)]
mod tests {
    use super::{delete_with_policy, shell_delete_path};
    use std::cell::Cell;
    use std::io;
    use std::path::Path;

    #[test]
    fn canonical_drive_path_is_converted_for_shell_without_loss() {
        let wide = shell_delete_path(Path::new(r"\\?\C:\temp\还原\file.tmp")).unwrap();
        assert_eq!(
            String::from_utf16(&wide[..wide.len() - 2]).unwrap(),
            r"C:\temp\还原\file.tmp"
        );
        assert_eq!(&wide[wide.len() - 2..], &[0, 0]);
    }

    #[test]
    fn canonical_unc_path_is_converted_for_shell() {
        let wide = shell_delete_path(Path::new(r"\\?\UNC\server\share\file.tmp")).unwrap();
        assert_eq!(
            String::from_utf16(&wide[..wide.len() - 2]).unwrap(),
            r"\\server\share\file.tmp"
        );
    }

    #[test]
    fn shell_path_rejects_names_with_ambiguous_or_unsupported_conversion() {
        for raw in [
            r"\\?\C:\temp\name.",
            r"\\?\C:\temp\name ",
            r"C:\temp\*.tmp",
            r"C:\temp\NUL.txt",
            r"relative\file.tmp",
            r"\\.\PhysicalDrive0",
        ] {
            assert!(shell_delete_path(Path::new(raw)).is_err(), "{raw}");
        }
        let long = format!(r"\\?\C:\temp\{}", "a".repeat(260));
        assert!(shell_delete_path(Path::new(&long)).is_err());
    }

    #[test]
    fn recycle_failure_does_not_fall_back_to_permanent_delete() {
        let permanent_delete_called = Cell::new(false);
        let result = delete_with_policy(
            true,
            || Err::<(), _>(io::Error::from_raw_os_error(5)),
            || {
                permanent_delete_called.set(true);
                Ok(())
            },
        );

        assert_eq!(result.unwrap_err().raw_os_error(), Some(5));
        assert!(!permanent_delete_called.get());
    }

    #[test]
    fn explicit_recycle_disable_uses_permanent_delete() {
        let recycle_called = Cell::new(false);
        let result = delete_with_policy(
            false,
            || {
                recycle_called.set(true);
                Ok(99)
            },
            || Ok(7),
        );

        assert_eq!(result.unwrap(), 7);
        assert!(!recycle_called.get());
    }

    #[test]
    fn locked_detection_survives_the_string_wrapper() {
        use super::{is_locked, win32_code};
        // 直连 raw 码
        assert!(is_locked(&io::Error::from_raw_os_error(32)));
        assert!(is_locked(&io::Error::from_raw_os_error(33)));
        // 拒绝访问不是占用
        assert!(!is_locked(&io::Error::from_raw_os_error(5)));
        assert_eq!(win32_code(&io::Error::from_raw_os_error(32)), Some(32));
        // `purge::recycle_tree` 返回 `Result<_, String>`，调用方的 `.map_err(io::Error::other)`
        // 拿到的是一个字符串：raw 码只剩在显示文本里，结构挖码挖不到，只能靠文本兜底。
        // 这正是现场 `locked=0` 被误判成普通失败的原因。
        let wrapped = io::Error::other(format!(
            "回收站拒绝：回收失败；源或可恢复状态已保留：{}",
            io::Error::from_raw_os_error(32)
        ));
        assert_eq!(wrapped.raw_os_error(), None);
        assert_eq!(win32_code(&wrapped), None);
        assert!(is_locked(&wrapped));
        let wrapped_text = io::Error::other(format!("回收站拒绝：{}", io::Error::from_raw_os_error(33)));
        assert!(is_locked(&wrapped_text));
        // 普通的拒绝访问文本不会被当成占用
        let denied = io::Error::other(format!(
            "回收站拒绝：{}",
            io::Error::from_raw_os_error(5)
        ));
        assert!(!is_locked(&denied));
        assert!(!is_locked(&io::Error::other("普通失败")));
    }
}
