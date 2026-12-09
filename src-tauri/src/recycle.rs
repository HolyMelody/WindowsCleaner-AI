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

/// Send one file to the recycle bin. Falls back to permanent deletion when the
/// shell refuses (non-fixed volume, file too large for the bin, path too long).
pub(crate) fn delete(path: &Path) -> io::Result<bool> {
    if crate::config::excluded(path) {
        return Ok(false);
    }
    // 系统目录走直接删除：回收站对 C:\Windows、C:\ProgramData 下的文件接不住，
    // 记进清单只会给撤销功能一个还原不了的假承诺。
    if crate::config::is_system_cache(path) {
        std::fs::remove_file(path)?;
        return Ok(true);
    }
    crate::manifest::record(path);
    if crate::config::recycle_enabled() && send_to_bin(path).is_ok() {
        return Ok(true);
    }
    std::fs::remove_file(path)?;
    Ok(true)
}

/// Send a whole directory to the recycle bin (used by the residue cleaner).
/// Falls back to recursive deletion when the shell refuses.
pub(crate) fn delete_tree(path: &Path) -> io::Result<()> {
    if crate::config::excluded(path) {
        return Ok(());
    }
    if crate::config::recycle_enabled() && send_to_bin(path).is_ok() {
        return Ok(());
    }
    std::fs::remove_dir_all(path)
}

fn send_to_bin(path: &Path) -> io::Result<()> {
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
