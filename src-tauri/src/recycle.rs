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

/// Send one file to the recycle bin. A failed recycle operation is returned to
/// the caller; permanent deletion requires a separate, explicit user action.
pub(crate) fn delete(path: &Path) -> io::Result<bool> {
    if crate::config::excluded(path) {
        return Ok(false);
    }
    delete_with_policy(crate::config::recycle_enabled(), || send_to_bin(path))?;
    crate::manifest::record(path);
    Ok(true)
}

/// Send a whole directory to the recycle bin (used by the residue cleaner).
/// Never falls back to recursive deletion when recycling is disabled or fails.
pub(crate) fn delete_tree(path: &Path) -> io::Result<bool> {
    if crate::config::excluded(path) {
        return Ok(false);
    }
    delete_with_policy(crate::config::recycle_enabled(), || send_to_bin(path))?;
    Ok(true)
}

fn delete_with_policy<T>(recycle_enabled: bool, send_to_bin: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    if !recycle_enabled {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "recycle bin is disabled; permanent deletion requires explicit confirmation",
        ));
    }
    send_to_bin()
}

#[cfg(test)]
mod tests {
    use super::{delete_with_policy, shell_path_buffer};
    use std::fs;
    use std::io;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn fixture() -> PathBuf {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("wc-recycle-policy-{}-{nonce}.bin", std::process::id()));
        fs::write(&path, b"keep me").unwrap();
        path
    }

    #[test]
    fn disabled_recycling_never_invokes_permanent_fallback() {
        let path = fixture();
        let called = std::cell::Cell::new(false);
        let result = delete_with_policy(false, || {
            called.set(true);
            fs::remove_file(&path)
        });
        assert!(result.is_err());
        assert!(!called.get());
        assert_eq!(fs::read(&path).unwrap(), b"keep me");
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn recycle_failure_returns_error_and_preserves_fixture() {
        let path = fixture();
        let result: io::Result<()> = delete_with_policy(true, || {
            Err(io::Error::new(io::ErrorKind::PermissionDenied, "fixture recycle failure"))
        });
        assert!(result.is_err());
        assert_eq!(fs::read(&path).unwrap(), b"keep me");
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn shell_path_buffer_normalizes_canonical_drive_and_unc_paths() {
        for (input, expected) in [
            (r"\\?\C:\fixture\folder", r"C:\fixture\folder"),
            (r"\\?\UNC\server\share\folder", r"\\server\share\folder"),
            (r"C:\fixture\folder", r"C:\fixture\folder"),
        ] {
            let buffer = shell_path_buffer(std::path::Path::new(input)).unwrap();
            let mut expected: Vec<u16> = expected.encode_utf16().collect();
            expected.extend([0, 0]);
            assert_eq!(buffer, expected);
        }
    }
}

fn shell_path_buffer(path: &Path) -> io::Result<Vec<u16>> {
    let mut from: Vec<u16> = path.as_os_str().encode_wide().collect();
    if from.contains(&0) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "path has nul"));
    }
    // canonicalize returns extended-length paths on Windows, but the legacy
    // Shell API accepts ordinary drive/UNC paths. Preserve UTF-16 code units.
    let extended: Vec<u16> = r"\\?\".encode_utf16().collect();
    let unc: Vec<u16> = r"UNC\".encode_utf16().collect();
    if from.starts_with(&extended) {
        from.drain(..extended.len());
        if from.starts_with(&unc) {
            from.drain(..unc.len());
            from.splice(..0, [b'\\' as u16, b'\\' as u16]);
        } else if from.get(1) != Some(&(b':' as u16)) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "unsupported Shell path prefix"));
        }
    }
    // SHFileOperation expects a double-null terminated list.
    from.push(0);
    from.push(0);
    Ok(from)
}

fn send_to_bin(path: &Path) -> io::Result<()> {
    let from = shell_path_buffer(path)?;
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
