use serde::Serialize;
use std::collections::HashSet;
use std::ffi::c_void;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, SystemTime};

// 回收站还原走 IFileOperation：把 $R 从回收站 MoveItem 回原路径。
// InvokeVerb / DoIt / 自身 Move 在本机都被 ACL 拦过，只有 shell 的 COM 通道能改回父目录。
#[repr(C)]
#[derive(Clone, Copy)]
struct Guid {
    d1: u32,
    d2: u16,
    d3: u16,
    d4: [u8; 8],
}

const CLSID_FILE_OPERATION: Guid = Guid {
    d1: 0x3ad0_5575,
    d2: 0x8857,
    d3: 0x4850,
    d4: [0x92, 0x77, 0x11, 0xb8, 0x5b, 0xdb, 0x8e, 0x09],
};
const IID_IFILE_OPERATION: Guid = Guid {
    d1: 0x947a_ab5f,
    d2: 0x0a5c,
    d3: 0x4c13,
    d4: [0xb4, 0xd6, 0x4b, 0xf7, 0x83, 0x6f, 0xc9, 0xf8],
};
const IID_ISHELL_ITEM: Guid = Guid {
    d1: 0x4382_6d1e,
    d2: 0xe718,
    d3: 0x42ee,
    d4: [0xbc, 0x55, 0xa1, 0xe2, 0x61, 0xc3, 0x7b, 0xfe],
};

const COINIT_APARTMENTTHREADED: u32 = 0x2;
const CLSCTX_ALL: u32 = 0x17;
const FOF_NO_UI: u32 = 0x4 | 0x10 | 0x200 | 0x400;
const FOF_RENAMEONCOLLISION: u32 = 0x0008;
const FOFX_RECYCLEONDELETE: u32 = 0x0008_0000;
const FOFX_EARLYFAILURE: u32 = 0x0010_0000;
const FILE_READ_ATTRIBUTES: u32 = 0x0080;
const FILE_SHARE_READ: u32 = 0x0001;
const FILE_SHARE_WRITE: u32 = 0x0002;
const FILE_SHARE_DELETE: u32 = 0x0004;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;

#[repr(C)]
struct ByHandleFileInformation {
    attributes: u32,
    creation_time_low: u32,
    creation_time_high: u32,
    last_access_time_low: u32,
    last_access_time_high: u32,
    last_write_time_low: u32,
    last_write_time_high: u32,
    volume_serial_number: u32,
    file_size_high: u32,
    file_size_low: u32,
    number_of_links: u32,
    file_index_high: u32,
    file_index_low: u32,
}

#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(reserved: *const c_void, coinit: u32) -> i32;
    fn CoUninitialize();
    fn CoCreateInstance(
        clsid: *const Guid,
        outer: *mut c_void,
        clsctx: u32,
        iid: *const Guid,
        out: *mut *mut c_void,
    ) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetFileInformationByHandle(handle: *mut c_void, info: *mut ByHandleFileInformation) -> i32;
    fn CopyFileExW(
        existing: *const u16,
        new: *const u16,
        progress: Option<
            unsafe extern "system" fn(
                i64,
                i64,
                i64,
                u32,
                u32,
                *mut c_void,
                *mut c_void,
                *mut c_void,
            ) -> u32,
        >,
        data: *mut c_void,
        cancel: *mut i32,
        flags: u32,
    ) -> i32;
}

/// `COPY_FILE_FAIL_IF_EXISTS`：目标已存在就直接失败，等价于原来的 `create_new`。
const COPY_FILE_FAIL_IF_EXISTS: u32 = 0x0000_0001;
/// `FILE_ATTRIBUTE_REPARSE_POINT`：符号链接、目录联接都带这个位。
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;

#[link(name = "shell32")]
extern "system" {
    fn SHCreateItemFromParsingName(
        path: *const u16,
        bind: *mut c_void,
        iid: *const Guid,
        out: *mut *mut c_void,
    ) -> i32;
}

type ReleaseFn = unsafe extern "system" fn(*mut c_void) -> u32;
type SetFlagsFn = unsafe extern "system" fn(*mut c_void, u32) -> i32;
type MoveItemFn = unsafe extern "system" fn(
    *mut c_void,
    *mut c_void,
    *mut c_void,
    *const u16,
    *mut c_void,
) -> i32;
type DeleteItemFn = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> i32;
type PerformFn = unsafe extern "system" fn(*mut c_void) -> i32;
type AbortedFn = unsafe extern "system" fn(*mut c_void, *mut i32) -> i32;

/// 取 COM 对象 vtable 第 index 个方法。调用方保证 index 与接口声明一致。
unsafe fn com_method<T: Copy>(object: *mut c_void, index: usize) -> T {
    let vtable = *(object as *mut *const *const c_void);
    let slot = *vtable.add(index);
    std::mem::transmute_copy(&slot)
}

unsafe fn release(object: *mut c_void) {
    if !object.is_null() {
        let f: ReleaseFn = com_method(object, 2);
        f(object);
    }
}

fn trace(msg: &str) {
    if std::env::var_os("DUSTLESS_COM_TRACE").is_some() {
        eprintln!("[com] {msg}");
    }
}

fn shell_item(path: &Path) -> Option<*mut c_void> {
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut item: *mut c_void = std::ptr::null_mut();
    let hr = unsafe {
        SHCreateItemFromParsingName(
            wide.as_ptr(),
            std::ptr::null_mut(),
            &IID_ISHELL_ITEM,
            &mut item,
        )
    };
    trace(&format!("item {} hr={hr} ptr={item:p}", path.display()));
    if hr < 0 || item.is_null() {
        None
    } else {
        Some(item)
    }
}

/// Delete through the shell with the explicit recycle-on-delete flag.
/// SHFileOperation's FOF_ALLOWUNDO can report success after permanent deletion
/// in restricted execution contexts, so callers must use the explicit flag.
pub(crate) fn delete_to_bin(path: &Path) -> io::Result<()> {
    let init = unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED) };
    if init < 0 {
        return Err(shell_error(init));
    }
    let result = delete_to_bin_initialized(path);
    unsafe { CoUninitialize() };
    result
}

fn shell_error(hr: i32) -> io::Error {
    // HRESULT_FROM_WIN32 preserves Win32 errors in its low word. Keep those
    // codes so cleanup can still identify sharing violations and denied access.
    let code = hr as u32;
    if code & 0xffff_0000 == 0x8007_0000 {
        io::Error::from_raw_os_error((code & 0xffff) as i32)
    } else {
        io::Error::other(format!("shell HRESULT 0x{code:08X}"))
    }
}

fn delete_to_bin_initialized(path: &Path) -> io::Result<()> {
    let sink = crate::recycle_sink::RecycleSink::new();
    let item = shell_item(path).ok_or_else(|| io::Error::other("cannot create shell item for recycle"))?;
    let mut operation: *mut c_void = std::ptr::null_mut();
    let hr = unsafe {
        CoCreateInstance(
            &CLSID_FILE_OPERATION,
            std::ptr::null_mut(),
            CLSCTX_ALL,
            &IID_IFILE_OPERATION,
            &mut operation,
        )
    };
    if hr < 0 || operation.is_null() {
        unsafe { release(item) };
        return Err(shell_error(hr));
    }
    let result = unsafe {
        let set_flags: SetFlagsFn = com_method(operation, 5);
        let delete_item: DeleteItemFn = com_method(operation, 18);
        let perform: PerformFn = com_method(operation, 21);
        let get_aborted: AbortedFn = com_method(operation, 22);
        let mut status = set_flags(operation, FOF_NO_UI | FOFX_RECYCLEONDELETE | FOFX_EARLYFAILURE);
        if status >= 0 {
            status = delete_item(operation, item, sink.as_raw());
        }
        if status >= 0 {
            status = perform(operation);
        }
        let mut aborted = 0;
        if status >= 0 {
            status = get_aborted(operation, &mut aborted);
        }
        if status < 0 {
            Err(shell_error(status))
        } else if aborted != 0 {
            Err(io::Error::other("shell aborted recycle operation"))
        } else {
            Ok(())
        }
    };
    unsafe {
        release(operation);
        release(item);
    }
    if sink.vetoed() {
        return Err(io::Error::new(io::ErrorKind::Unsupported, "shell vetoed permanent deletion before execution"));
    }
    result?;
    sink.confirm().map(|_| ())
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct FileIdentity {
    volume: u32,
    index: u64,
}

fn identity_from_handle(handle: *mut c_void) -> Option<FileIdentity> {
    let mut info = std::mem::MaybeUninit::<ByHandleFileInformation>::uninit();
    let ok = unsafe { GetFileInformationByHandle(handle, info.as_mut_ptr()) };
    if ok == 0 {
        return None;
    }
    let info = unsafe { info.assume_init() };
    Some(FileIdentity {
        volume: info.volume_serial_number,
        index: (u64::from(info.file_index_high) << 32) | u64::from(info.file_index_low),
    })
}

fn file_identity(path: &Path) -> Option<FileIdentity> {
    let mut options = OpenOptions::new();
    options
        .read(true)
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
    let file = options.open(path).ok()?;
    identity_from_handle(file.as_raw_handle())
}

fn matching_identity(parent: &Path, identity: FileIdentity) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(parent) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| file_identity(path) == Some(identity))
        .collect()
}

enum ShellMoveResult {
    Failed,
    Moved(PathBuf),
    MovedUnidentified,
}

/// 用 shell 的 IFileOperation 把一件从回收站搬回原路径。
fn shell_move(payload: &Path, dest: &Path) -> ShellMoveResult {
    let Some(parent) = dest.parent() else {
        return ShellMoveResult::Failed;
    };
    if !parent.as_os_str().is_empty() && fs::create_dir_all(parent).is_err() {
        return ShellMoveResult::Failed;
    }
    // Shell 可能因目标名碰撞而改名。先记下同一文件对象已在目标目录中的链接，
    // 操作后只接受唯一新增且文件身份相同的路径，避免把别的并发文件当成恢复结果。
    let Some(identity) = file_identity(payload) else {
        return ShellMoveResult::Failed;
    };
    let before: HashSet<PathBuf> = matching_identity(parent, identity).into_iter().collect();
    let Some(src_item) = shell_item(payload) else {
        return ShellMoveResult::Failed;
    };
    let Some(dst_item) = shell_item(parent) else {
        unsafe { release(src_item) };
        return ShellMoveResult::Failed;
    };

    let mut operation: *mut c_void = std::ptr::null_mut();
    let hr = unsafe {
        CoCreateInstance(
            &CLSID_FILE_OPERATION,
            std::ptr::null_mut(),
            CLSCTX_ALL,
            &IID_IFILE_OPERATION,
            &mut operation,
        )
    };
    trace(&format!("cocreate hr={hr} ptr={operation:p}"));
    if hr < 0 || operation.is_null() {
        unsafe {
            release(src_item);
            release(dst_item);
        }
        return ShellMoveResult::Failed;
    }

    let name: Vec<u16> = dest
        .file_name()
        .map(|n| n.encode_wide().chain(std::iter::once(0)).collect())
        .unwrap_or_else(|| vec![0u16]);

    let _ok = unsafe {
        let set_flags: SetFlagsFn = com_method(operation, 5);
        // IFileOperation 的接口顺序是 IUnknown(0..2)、Advise(3)、
        // Unadvise(4)、SetOperationFlags(5)、...、RenameItems(13)、
        // MoveItem(14)、...、PerformOperations(21)、GetAnyOperationsAborted(22)。
        // slot 13/22 分别是 RenameItems 和 GetAnyOperationsAborted，不能按
        // MoveItem / PerformOperations 的签名调用。
        let move_item: MoveItemFn = com_method(operation, 14);
        let perform: PerformFn = com_method(operation, 21);

        let mut ok = set_flags(operation, FOF_NO_UI | FOF_RENAMEONCOLLISION) >= 0;
        trace(&format!("flags ok={ok}"));
        if ok {
            let hr_move = move_item(
                operation,
                src_item,
                dst_item,
                name.as_ptr(),
                std::ptr::null_mut(),
            );
            trace(&format!("move hr={hr_move}"));
            ok = hr_move >= 0;
        }
        if ok {
            let hr_perform = perform(operation);
            trace(&format!("perform hr={hr_perform}"));
            ok = hr_perform >= 0;
        }
        // 以 payload 文件身份定位实际目标，能验证 Shell 的自动改名结果。
        ok
    };

    trace("releasing");
    unsafe {
        release(operation);
        release(src_item);
        release(dst_item);
    }
    trace("released");
    if payload.exists() {
        return ShellMoveResult::Failed;
    }
    // payload 已离开回收站时，只有唯一身份匹配项才算可验证成功。
    let moved: Vec<PathBuf> = matching_identity(parent, identity)
        .into_iter()
        .filter(|path| !before.contains(path))
        .collect();
    if moved.len() == 1 {
        ShellMoveResult::Moved(moved.into_iter().next().unwrap())
    } else {
        // 源已离开回收站但身份无法唯一匹配时，禁止再复制或误报成功。
        ShellMoveResult::MovedUnidentified
    }
}

/// COM 需要线程先初始化；已是 STA 时 CoInitializeEx 返回 S_FALSE，仍可直接用。
#[allow(dead_code)] // 生产路径不再调用；留作 DUSTLESS_COM_TRACE 诊断与回归对照
fn move_via_shell(payload: &Path, dest: &Path) -> ShellMoveResult {
    let hr = unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED) };
    // S_OK 和 S_FALSE 都代表本次初始化成功，且都必须配对 CoUninitialize。
    // 负 HRESULT（例如 RPC_E_CHANGED_MODE）表示该线程不能切换到 STA，
    // 所以不要在未初始化的线程上调用 Shell COM。
    if hr < 0 {
        trace(&format!("CoInitializeEx failed hr={hr}"));
        return ShellMoveResult::Failed;
    }
    let ok = shell_move(payload, dest);
    unsafe { CoUninitialize() };
    ok
}

#[derive(Serialize, Clone)]
pub struct RestoreReport {
    pub restored: u64,
    pub bytes: u64,
    pub skipped: u64,
    pub scanned: u64,
    /// 清单里被标成「不可还原」的条目数（直删通道，本就不该期望能撤回）
    pub irrecoverable: u64,
    /// 还原后按清单回填了 mtime 的目录数（0.25.9 起才有；老清单没有目录行就恒为 0）
    pub dirs: u64,
    /// 同一路径在回收站里有多代时，被跳过的旧代数。它们不进 `skipped`：
    /// 不是「找不到载荷」，而是「故意不动旧版本」。
    pub older: u64,
    pub items: Vec<String>,
    /// 清单不存在或为空时为 true
    pub empty: bool,
}

/// 清单里的一条：谁清的、多大、原路径。
#[derive(Clone)]
pub struct Entry {
    pub path: String,
    pub size: u64,
    pub source: String,
    /// 直删（不进回收站）的条目会被标成不可还原：撤回时根本没有载荷可找。
    pub irrecoverable: bool,
}

fn manifest_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|base| {
        PathBuf::from(base)
            .join("wc.dyblog.online")
            .join("last-clean.tsv")
    })
}

/// 比较用的路径键：剥掉 `\\?\` / `\\?\UNC\` 前缀，再统一小写。
///
/// 清单是新旧两代写法混在一起的：旧版把 `canonicalize` 的 verbatim 形态
/// （`\\?\c:\Users\…`）原样落盘，新版写人读形态（`c:\Users\…`）；而回收站 `$I`
/// 记录里一直是人读形态。只要不归一化，旧行就永远匹配不到——
/// 2026-12-25 实测：清单 465 行（399 行带前缀）、扫到 2154 条 `$I`、**还原 0 项**。
fn path_key(raw: &str) -> String {
    let text = raw.trim();
    let stripped = if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        text.to_string()
    };
    stripped.trim_end_matches(['\\', '/']).to_lowercase()
}

/// 清单里存人读形态（剥前缀、保留原大小写），显示与复制都用它。
fn display_path(raw: &str) -> String {
    let text = raw.trim();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{rest}");
    }
    if let Some(rest) = text.strip_prefix(r"\\?\") {
        return rest.to_string();
    }
    text.to_string()
}

/// 读清单：新格式三列（字节/来源/路径），旧格式两列（字节/路径，来源记为「旧记录」）。
fn read_entries() -> (Vec<Entry>, Option<SystemTime>) {
    let Some(path) = manifest_path() else {
        return (Vec::new(), None);
    };
    let Ok(text) = fs::read_to_string(&path) else {
        return (Vec::new(), None);
    };
    let mtime = fs::metadata(&path).and_then(|m| m.modified()).ok();
    let entries = text.lines().filter_map(parse_line).collect();
    (entries, mtime)
}

/// 只读「最后一批」的条目：清单末尾那个 `#batch` 标记之后的全部行。
///
/// 清单是追加流水（最多留 400 行），不按批次切就只能把三次清理的记录一起还回去；
/// 没有标记的老清单没有批次概念，退回全量（并在 `restored` 之外如实计 `scanned`）。
fn read_last_batch() -> (Vec<Entry>, Option<SystemTime>) {
    let Some(path) = manifest_path() else {
        return (Vec::new(), None);
    };
    let Ok(text) = fs::read_to_string(&path) else {
        return (Vec::new(), None);
    };
    let mtime = fs::metadata(&path).and_then(|m| m.modified()).ok();
    let lines: Vec<&str> = text.lines().collect();
    let start = lines
        .iter()
        .rposition(|line| line.trim_start().starts_with("#batch"))
        .map(|i| i + 1)
        .unwrap_or(0);
    let entries = lines[start..].iter().filter_map(|l| parse_line(l)).collect();
    (entries, mtime)
}

/// 一行清单记录 → Entry。`#batch` 标记行、空行、坏行一律返回 None。
/// 四列（字节/来源/路径/不可还原）与三列、两列混在同一份流水里，全部兼容。
fn parse_line(line: &str) -> Option<Entry> {
    if line.trim().is_empty() || line.trim_start().starts_with('#') {
        return None;
    }
    let mut it = line.splitn(4, '\t');
    let size: u64 = it.next()?.trim().parse().ok()?;
    let second = it.next()?;
    let third = it.next();
    let fourth = it.next().unwrap_or("").trim().to_string();
    let entry = match third {
        Some(rest) if !rest.trim().is_empty() => Entry {
            size,
            source: second.trim().to_string(),
            path: display_path(rest),
            irrecoverable: fourth == crate::manifest::IRRECOVERABLE_TAG,
        },
        _ => Entry {
            size,
            source: "旧记录".to_string(),
            path: display_path(second),
            irrecoverable: false,
        },
    };
    if entry.path.is_empty() {
        return None;
    }
    Some(entry)
}

/// 清单里的一条目录时间戳记录（`#dir <ft> <来源> <路径>`）。
#[derive(Clone)]
struct DirStamp {
    path: String,
    ft: u64,
    source: String,
}

/// 解析目录行。不是目录行（含 `#batch`）一律 None。
fn parse_dir_line(line: &str) -> Option<DirStamp> {
    let mut it = line.splitn(4, '\t');
    if it.next()?.trim() != crate::manifest::DIR_TAG {
        return None;
    }
    let ft: u64 = it.next()?.trim().parse().ok()?;
    let source = it.next()?.trim().to_string();
    let path = display_path(it.next()?.trim());
    if path.is_empty() {
        return None;
    }
    Some(DirStamp { path, ft, source })
}

/// 读目录时间戳：scope=None 只取最后一批，Some(来源) 取全清单里该来源的记录。
fn read_dir_stamps(scope: Option<&str>) -> Vec<DirStamp> {
    let Some(path) = manifest_path() else {
        return Vec::new();
    };
    let Ok(text) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    let lines: Vec<&str> = text.lines().collect();
    let start = match scope {
        None => lines
            .iter()
            .rposition(|line| line.trim_start().starts_with("#batch"))
            .map(|i| i + 1)
            .unwrap_or(0),
        Some(_) => 0,
    };
    lines[start..]
        .iter()
        .filter(|line| line.trim_start().starts_with(crate::manifest::DIR_TAG))
        .filter_map(|line| parse_dir_line(line))
        .filter(|stamp| match scope {
            None => true,
            Some(s) => stamp.source.eq_ignore_ascii_case(s),
        })
        .collect()
}

/// 按清单回填目录 mtime。顺序是**深 → 浅**：往目录里建子东西会把它的 mtime 带成「现在」，
/// 所以子目录先定、父目录最后定，跟 `stamp_dir_times` 里逆序回填是同一个理由。
/// **只回填已经存在的目录，绝不新建**。逐件通道还原时父目录由 `restore_one` 顺手建出来，
/// 到这里一定存在；目录不存在只说明载荷没回来（整树通道失败、或回收站被清空）。
/// 0.25.9 实测踩过这个坑：`tree` 整棵没还原成功，这里 `create_dir_all` 造出一个
/// mtime 全对的空目录，看起来「还原了」，里面一个文件都没有 —— 那才是糊弄。
/// best-effort：设不上只少一层保真，不影响已还原的文件。
fn restore_dir_times(stamps: &[DirStamp]) -> u64 {
    if stamps.is_empty() {
        return 0;
    }
    let mut ordered: Vec<&DirStamp> = stamps.iter().collect();
    ordered.sort_by_key(|stamp| std::cmp::Reverse(stamp.path.len()));
    let mut stamped = 0u64;
    for stamp in ordered {
        let path = Path::new(&stamp.path);
        // 兜底：盘符根一律不碰。清单是老版本写的也可能带根，别把用户的盘时间改掉。
        // 注意不能用 `components().count() <= 1` 判断：`d:\` 是「前缀 + 根」两个组件。
        if path.parent().is_none() {
            continue;
        }
        if !path.is_dir() {
            continue;
        }
        if crate::move_engine2::copy::set_write_time_ft(path, stamp.ft) {
            stamped += 1;
        }
    }
    stamped
}

/// 清单里的条目（给界面用，不带回收站核查）。
pub(crate) fn entries() -> Vec<Entry> {
    read_entries().0
}

/// 解析 $I 记录，返回 (原始路径, 字节数)。
pub(crate) fn parse_record(data: &[u8]) -> Option<(String, u64)> {
    if data.len() < 28 {
        return None;
    }
    let version = u64::from_le_bytes(data.get(0..8)?.try_into().ok()?);
    let size = u64::from_le_bytes(data.get(8..16)?.try_into().ok()?);
    let (offset, chars) = match version {
        2 => {
            let chars = u32::from_le_bytes(data.get(24..28)?.try_into().ok()?) as usize;
            (28usize, chars)
        }
        // Version 1 normally reserves 260 UTF-16 units. Accept shorter records
        // produced by earlier builds only if the complete path is terminated.
        1 => (24usize, data.len().checked_sub(24)?.checked_div(2)?),
        _ => return None,
    };
    if chars == 0 {
        return None;
    }
    let end = offset.checked_add(chars.checked_mul(2)?)?;
    let path_bytes = data.get(offset..end)?;
    if version == 1 && data.len().checked_sub(offset)? % 2 != 0 {
        return None;
    }
    let units: Vec<u16> = path_bytes
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let terminator = units.iter().position(|unit| *unit == 0)?;
    if terminator == 0 || (version == 2 && terminator + 1 != units.len()) {
        return None;
    }
    let original = String::from_utf16(&units[..terminator]).ok()?;
    let path = Path::new(&original);
    if !path.is_absolute() || path.file_name().is_none() {
        return None;
    }
    Some((original, size))
}

struct CreatedFile {
    path: PathBuf,
    identity: Option<FileIdentity>,
}

struct CreatedDir {
    path: PathBuf,
    identity: Option<FileIdentity>,
}

#[derive(Default)]
struct CopyReceipt {
    files: Vec<CreatedFile>,
    dirs: Vec<CreatedDir>,
}

impl CopyReceipt {
    /// 只删除本次创建且身份仍匹配的文件。目录只用 remove_dir，绝不递归删除。
    fn rollback(&mut self) {
        for file in self.files.iter().rev() {
            if file.identity.is_some() && file_identity(&file.path) == file.identity {
                let _ = fs::remove_file(&file.path);
            }
        }
        for dir in self.dirs.iter().rev() {
            if dir.identity.is_some() && file_identity(&dir.path) == dir.identity {
                let _ = fs::remove_dir(&dir.path);
            }
        }
    }
}

/// 单个文件复制走内核的 `CopyFileExW`，不再自己 read/write 循环。
/// 手工复制时每个文件要 open + create + read + write + 两次 close；4 KB 小文件占绝对
/// 多数，光系统调用就压住吞吐（每文件 4.7 ms，被 `robocopy /MT:16` 的 1.4 ms 甩开）。
/// CopyFileEx 由内核完成搬运，syscall 减半，并且顺带带上源文件的时间戳——那是原来
/// 手工复制会丢掉的元数据。同名冲突语义靠 `COPY_FILE_FAIL_IF_EXISTS` 保留。
fn copy_file_verified(from: &Path, to: &Path, files: &mut Vec<CreatedFile>) -> io::Result<()> {
    let from_wide = wide_path(from);
    let to_wide = wide_path(to);
    let ok = unsafe {
        CopyFileExW(
            from_wide.as_ptr(),
            to_wide.as_ptr(),
            None,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            COPY_FILE_FAIL_IF_EXISTS,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    files.push(CreatedFile {
        path: to.to_path_buf(),
        identity: file_identity(to),
    });
    Ok(())
}

fn wide_path(path: &Path) -> Vec<u16> {
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);
    wide
}

fn copy_file_into(from: &Path, to: &Path, files: &mut Vec<CreatedFile>) -> io::Result<()> {
    reject_reparse_point(from)?;
    copy_file_verified(from, to, files)
}

fn copy_file_new(from: &Path, to: &Path, receipt: &mut CopyReceipt) -> io::Result<()> {
    let mut files = Vec::new();
    copy_file_into(from, to, &mut files)?;
    receipt.files.extend(files);
    Ok(())
}

fn copy_dir_all(from: &Path, to: &Path, receipt: &mut CopyReceipt) -> io::Result<()> {
    reject_reparse_point(from)?;
    // create_dir 拒绝已存在的根目标，禁止合并进现有目录。
    fs::create_dir(to)?;
    receipt.dirs.push(CreatedDir {
        path: to.to_path_buf(),
        identity: file_identity(to),
    });
    let mut jobs: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut dirs: Vec<(PathBuf, PathBuf)> = vec![(from.to_path_buf(), to.to_path_buf())];
    collect_copy_jobs(from, to, &mut jobs, receipt, &mut dirs)?;
    copy_jobs(jobs, receipt)?;
    stamp_dir_times(&dirs);
    Ok(())
}

/// 目录是新建的，`fs::create_dir` 给的 mtime/ctime 是「现在」。文件走 CopyFileExW 会带上源
/// 时间戳，目录不会 —— 于是「还原」回来的树，内容一致、属性一致，时间却全是今晚。
/// 见 docs/HONESTY-AUDIT-20261225.md 反驳位第 2 条（当时自曝「时间戳没比对」）。
/// 逆序回填：父目录的时间会被「往它里面建子东西」带脏，所以子先定、父后定。
/// best-effort：回填失败不影响已写好的副本，只是少一层保真。
fn stamp_dir_times(dirs: &[(PathBuf, PathBuf)]) {
    let mut stamped = 0usize;
    for (source, dest) in dirs.iter().rev() {
        let Ok(meta) = fs::metadata(source) else { continue };
        if crate::move_engine2::copy::set_times_exact(dest, &meta) {
            stamped += 1;
        }
    }
    if stamped > 0 {
        trace(&format!("restore dir times={stamped}/{}", dirs.len()));
    }
}

/// 单线程先把目录树建好、把「源 → 目标」文件任务收齐。
/// 建目录必须串行：同名冲突要在这里就失败，且回滚依赖 receipt 的创立顺序。
fn collect_copy_jobs(
    from: &Path,
    to: &Path,
    jobs: &mut Vec<(PathBuf, PathBuf)>,
    receipt: &mut CopyReceipt,
    dirs: &mut Vec<(PathBuf, PathBuf)>,
) -> io::Result<()> {
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        // DirEntry 自带 Win32 find data，attributes 直接读缓存，不再额外 stat。
        let meta = entry.metadata()?;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "复制恢复不遍历重解析点，原件保留在回收站",
            ));
        }
        let target = to.join(entry.file_name());
        if meta.is_dir() {
            // 子目录同名冲突同样失败，由 receipt 回滚本次创建的部分副本。
            fs::create_dir(&target)?;
            receipt.dirs.push(CreatedDir {
                path: target.clone(),
                identity: file_identity(&target),
            });
            dirs.push((entry.path(), target.clone()));
            collect_copy_jobs(&entry.path(), &target, jobs, receipt, dirs)?;
        } else {
            jobs.push((entry.path(), target));
        }
    }
    Ok(())
}

/// 并行复制已枚举好的文件任务。
/// 原先是边遍历边单线程拷贝，每文件一次 open/create/close：943 MB / 10,010 文件实测
/// 47 s（20 MB/s、每文件 4.7 ms），而被对标的 `robocopy /MT:16` 是 96 MB/s —— 差距在
/// 并行度，不在单次拷贝的缓冲（缓冲已是 64 KB–1 MB）。这里按 CPU 数起线程（上限 16，
/// 与 robocopy 默认对齐），用原子游标领任务；任一文件失败立刻置 abort 让其余线程停手，
/// 已创建的部分仍由 receipt 回滚，语义与串行版一致。
fn copy_jobs(jobs: Vec<(PathBuf, PathBuf)>, receipt: &mut CopyReceipt) -> io::Result<()> {
    if jobs.is_empty() {
        return Ok(());
    }
    let workers = thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(4)
        .saturating_mul(2)
        .clamp(1, 16);
    if workers <= 1 || jobs.len() < 2 {
        for (from, to) in jobs.iter() {
            copy_file_new(from, to, receipt)?;
        }
        return Ok(());
    }
    let cursor = AtomicUsize::new(0);
    let abort = AtomicBool::new(false);
    let mut created: Vec<CreatedFile> = Vec::with_capacity(jobs.len());
    let mut failure: Option<io::Error> = None;
    thread::scope(|scope| {
        let mut handles = Vec::with_capacity(workers);
        for _ in 0..workers {
            handles.push(scope.spawn(|| {
                let mut local: Vec<CreatedFile> = Vec::new();
                let mut error: Option<io::Error> = None;
                loop {
                    if abort.load(Ordering::Relaxed) {
                        break;
                    }
                    let index = cursor.fetch_add(1, Ordering::Relaxed);
                    let Some((from, to)) = jobs.get(index) else {
                        break;
                    };
                    if let Err(failed) = copy_file_verified(from, to, &mut local) {
                        error = Some(failed);
                        abort.store(true, Ordering::Relaxed);
                        break;
                    }
                }
                (local, error)
            }));
        }
        for handle in handles {
            match handle.join() {
                Ok((mut local, error)) => {
                    created.append(&mut local);
                    if failure.is_none() {
                        failure = error;
                    }
                }
                Err(_) => {
                    if failure.is_none() {
                        failure = Some(io::Error::other("复制线程异常退出"));
                    }
                }
            }
        }
    });
    receipt.files.append(&mut created);
    match failure {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

fn reject_reparse_point(path: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if metadata.file_attributes() & 0x400 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "复制恢复不遍历重解析点，原件保留在回收站",
        ));
    }
    Ok(())
}

fn restore_candidate(original: &Path, suffix: u32) -> PathBuf {
    if suffix == 0 {
        return original.to_path_buf();
    }
    let mut name = original.as_os_str().to_os_string();
    if suffix == 1 {
        name.push(" (restored)");
    } else {
        name.push(format!(" (restored {suffix})"));
    }
    PathBuf::from(name)
}

fn copy_payload_new(payload: &Path, dest: &Path) -> io::Result<CopyReceipt> {
    reject_reparse_point(payload)?;
    let mut receipt = CopyReceipt::default();
    let result = if payload.is_dir() {
        copy_dir_all(payload, dest, &mut receipt)
    } else {
        copy_file_new(payload, dest, &mut receipt)
    };
    if let Err(error) = result {
        receipt.rollback();
        return Err(error);
    }
    let restored = mirror_readonly(payload, dest);
    if restored > 0 {
        trace(&format!("restore readonly bits={restored}"));
    }
    Ok(receipt)
}

/// 回收站里的 `$R` 是保留 `FILE_ATTRIBUTE_READONLY` 的（实测 `edge/readonly.txt` 仍是只读），
/// 但复制通道用 `io::copy` + `create_new` 新建文件，只读位不会跟过来 —— 于是"还原"回来的
/// 文件和删之前不一样（内容与 sha256 都对，就是属性掉了）。这里按相对路径把只读位补回去，
/// 目标被 Shell 改名（`(restored)`）也照样对齐，因为按的是相对路径而不是文件名。
/// best-effort：补不上不影响已经写好的副本，只返回补成功的个数。
fn mirror_readonly(source: &Path, dest: &Path) -> usize {
    let Ok(meta) = fs::metadata(source) else {
        return 0;
    };
    if meta.is_dir() {
        let Ok(entries) = fs::read_dir(source) else {
            return 0;
        };
        let mut restored = 0;
        for entry in entries.flatten() {
            let target = dest.join(entry.file_name());
            if target.exists() {
                restored += mirror_readonly(&entry.path(), &target);
            }
        }
        return restored;
    }
    if !meta.permissions().readonly() {
        return 0;
    }
    let Ok(target_meta) = fs::metadata(dest) else {
        return 0;
    };
    let mut permissions = target_meta.permissions();
    if permissions.readonly() {
        return 0;
    }
    permissions.set_readonly(true);
    usize::from(fs::set_permissions(dest, permissions).is_ok())
}


fn restore_one(payload: &Path, original: &str) -> Option<PathBuf> {
    // 生产路径直接走复制：回收站目录的 ACL 让 fs::rename 与 IFileOperation 都搬不动原件
    // （实测 rename 53 ms 后 Access denied；IFileOperation 返回 hr=0 但 `$R` 原地不动，
    // 见 docs/DESTRUCTIVE-20261221.md 的 0.24.5 轮次）。两条通道每件白等 50 ms 以上，
    // 38 个文件就多花两秒，所以不再尝试；restore_one_impl 保留注入口，供测试覆盖历史路径。
    restore_one_impl(payload, original, |_, _| ShellMoveResult::Failed, false)
}

#[allow(dead_code)] // 生产路径已改直连复制；保留注入口给单测覆盖 rename / Shell 退路
fn restore_one_with(
    payload: &Path,
    original: &str,
    shell_move: impl FnMut(&Path, &Path) -> ShellMoveResult,
) -> Option<PathBuf> {
    restore_one_impl(payload, original, shell_move, true)
}

fn restore_one_impl(
    payload: &Path,
    original: &str,
    mut shell_move: impl FnMut(&Path, &Path) -> ShellMoveResult,
    try_rename: bool,
) -> Option<PathBuf> {
    let original = Path::new(original);
    let parent = original.parent().filter(|p| !p.as_os_str().is_empty());
    if let Some(parent) = parent {
        if fs::create_dir_all(parent).is_err() {
            return None;
        }
    }

    for suffix in 0..1000 {
        let dest = restore_candidate(original, suffix);
        if dest.exists() {
            continue;
        }
        // 同卷 rename 排在 Shell 之前：一次目录项改名，毫秒级，且时间戳与全部属性
        // （含 FILE_ATTRIBUTE_READONLY）原样跟过去 —— 复制通道只能事后补只读位。
        // 实测 IFileOperation 从 `$R` 搬出会返回 hr=0 但**什么都没搬**（见
        // docs/DESTRUCTIVE-20261221.md 的 0.24.5 轮次），所以它不再是首选。
        if try_rename {
            match fs::rename(payload, &dest) {
                Ok(()) => return Some(dest),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                // 跨卷（ERROR_NOT_SAME_DEVICE=17）等情形交给后续通道。
                Err(_) => {}
            }
        }
        match shell_move(payload, &dest) {
            ShellMoveResult::Moved(actual) => return Some(actual),
            ShellMoveResult::MovedUnidentified => return None,
            ShellMoveResult::Failed => {}
        }

        match copy_payload_new(payload, &dest) {
            Ok(_receipt) => {
                // fallback 仅复制恢复。递归删除桶中原件可能中途失败，导致原件
                // 不完整，因此保留 payload 与 $I。只有移动成功才清理 $I。
                return Some(dest);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(_) => return None,
        }
    }
    None
}

struct BinItem {
    i_file: PathBuf,
    payload: PathBuf,
    original: String,
    size: u64,
    /// `$I` 的落盘时间，也就是「这一代是什么时候被删的」。同一个路径可能有多代，
    /// 撤回时只能取最新一代，否则会把几小时前的同名文件顶回原位。
    deleted: SystemTime,
}

/// 扫一遍回收站，挑出清单时间窗内的 $I 记录。
///
/// `volumes` 非空时只扫这些盘符的回收站。理由：本机 D 盘回收站实测 28 754 条 `$I`、
/// 三盘合计 115 551 条时，全盘扫一遍要几十秒，而清单里的路径只落在其中一两卷上。
/// 按卷收敛后扫描量与用户实际清过的卷成正比，与历史遗留条目无关。
fn scan_bin(mtime: Option<SystemTime>, volumes: Option<&HashSet<char>>) -> Vec<BinItem> {
    let cutoff = mtime
        .and_then(|t| t.checked_sub(Duration::from_secs(600)))
        .unwrap_or_else(|| SystemTime::now() - Duration::from_secs(6 * 3600));
    // 第一步：单线程枚举候选（read_dir + metadata 过滤）。这一步是目录遍历，不并行更稳。
    let mut candidates: Vec<(PathBuf, PathBuf, SystemTime)> = Vec::new();
    for drive in crate::paths::fixed_drives() {
        if let (Some(wanted), Some(letter)) = (volumes, drive_letter(&drive)) {
            if !wanted.contains(&letter) {
                continue;
            }
        }
        let bin = drive.join("$Recycle.Bin");
        let Ok(sids) = fs::read_dir(&bin) else {
            continue;
        };
        for sid in sids.flatten() {
            let Ok(files) = fs::read_dir(sid.path()) else {
                continue; // 其他用户的回收站目录，跳过
            };
            for entry in files.flatten() {
                let name = entry.file_name();
                let name = name.to_string_lossy().to_string();
                if !name.starts_with("$I") {
                    continue;
                }
                let Ok(meta) = entry.metadata() else { continue };
                let deleted = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                if deleted < cutoff {
                    continue;
                }
                candidates.push((
                    entry.path(),
                    sid.path().join(format!("$R{}", &name[2..])),
                    deleted,
                ));
            }
        }
    }

    // 第二步：并行读 $I 并解析。每个 $I 只有几十字节，但条数在真人机器上是几千到几万，
    // 逐条 `fs::read` 的往返就是全部成本 —— 本机实测 6 784 条单线程要 39 s（`--undo-test`
    // 在真实 APPDATA 下的读数），这里按 CPU 核数切块并发。
    let workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(1, 8);
    let chunk = (candidates.len() + workers - 1) / workers.max(1);
    let mut out: Vec<BinItem> = Vec::with_capacity(candidates.len());
    if candidates.is_empty() {
        return out;
    }
    std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for part in candidates.chunks(chunk.max(1)) {
            handles.push(scope.spawn(move || {
                let mut local = Vec::with_capacity(part.len());
                for (i_file, payload, deleted) in part {
                    let Ok(data) = fs::read(i_file) else { continue };
                    let Some((original, size)) = parse_record(&data) else {
                        continue;
                    };
                    local.push(BinItem {
                        i_file: i_file.clone(),
                        payload: payload.clone(),
                        original,
                        size,
                        deleted: *deleted,
                    });
                }
                local
            }));
        }
        for handle in handles {
            if let Ok(mut items) = handle.join() {
                out.append(&mut items);
            }
        }
    });
    out
}

/// 一个卷根（`D:\`）的盘符，小写；UNC 之类没有盘符的返回 None。
fn drive_letter(drive: &Path) -> Option<char> {
    drive
        .to_string_lossy()
        .chars()
        .next()
        .filter(|c| c.is_ascii_alphabetic())
        .map(|c| c.to_ascii_lowercase())
}

/// 从 `path_key` 形态的路径里取盘符（`d:\zz\a.txt` -> `d`）。UNC 与相对路径返回 None。
fn volume_of_key(key: &str) -> Option<char> {
    let mut chars = key.chars();
    let letter = chars.next()?;
    if !letter.is_ascii_alphabetic() || chars.next()? != ':' {
        return None;
    }
    Some(letter.to_ascii_lowercase())
}

/// The recycle-bin $I format is owned by Windows, so keep fallback-copy state
/// in app data. The key includes the record bytes to avoid stale hits.
fn copy_restore_marker_in(state_dir: &Path, i_file: &Path, record: &[u8]) -> PathBuf {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in i_file
        .to_string_lossy()
        .to_lowercase()
        .bytes()
        .chain([0xff])
        .chain(record.iter().copied())
    {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    state_dir.join(format!("{hash:016x}.done"))
}

fn copy_restore_done_at(state_dir: &Path, i_file: &Path, record: &[u8]) -> Option<PathBuf> {
    let marker = copy_restore_marker_in(state_dir, i_file, record);
    let data = fs::read(marker).ok()?;
    serde_json::from_slice::<String>(&data).ok().map(PathBuf::from)
}

fn copy_restore_done(i_file: &Path, record: &[u8]) -> Option<PathBuf> {
    let state_dir = manifest_path()?.parent()?.join("restore-copy-state");
    copy_restore_done_at(&state_dir, i_file, record)
}

fn mark_copy_restore_done_at(
    state_dir: &Path,
    i_file: &Path,
    record: &[u8],
    destination: &Path,
) -> io::Result<()> {
    let marker = copy_restore_marker_in(state_dir, i_file, record);
    let parent = marker
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "marker has no parent"))?;
    fs::create_dir_all(parent)?;
    let contents = serde_json::to_vec(&destination.to_string_lossy().to_string())
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let mut file = match OpenOptions::new().write(true).create_new(true).open(&marker) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            match copy_restore_done_at(state_dir, i_file, record) {
                Some(saved) if saved == destination => return Ok(()),
                Some(saved) if !saved.exists() => {
                    fs::remove_file(&marker)?;
                    return mark_copy_restore_done_at(state_dir, i_file, record, destination);
                }
                _ => return Err(error),
            }
        }
        Err(error) => return Err(error),
    };
    let result = file.write_all(&contents).and_then(|()| file.sync_all());
    drop(file);
    if result.is_err() {
        let _ = fs::remove_file(&marker);
    }
    result
}

fn mark_copy_restore_done(
    i_file: &Path,
    record: &[u8],
    destination: &Path,
) -> io::Result<()> {
    let state_dir = manifest_path()
        .and_then(|path| path.parent().map(|parent| parent.join("restore-copy-state")))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "APPDATA unavailable"))?;
    mark_copy_restore_done_at(&state_dir, i_file, record, destination)
}

/// 按范围复生：scope=None 表示全部；否则只收来源等于 scope 的条目。
pub(crate) fn restore_scope(scope: Option<&str>) -> RestoreReport {
    let mut report = RestoreReport {
        restored: 0,
        bytes: 0,
        skipped: 0,
        scanned: 0,
        irrecoverable: 0,
        dirs: 0,
        older: 0,
        items: Vec::new(),
        empty: false,
    };

    // 不带来源 = 「复生上一次清理」，只取最后一批；带来源 = 归藏页按来源撤回，取该来源全部。
    let (entries, mtime) = match scope {
        None => read_last_batch(),
        Some(_) => read_entries(),
    };
    // 直删条目单独计数：它们没有载荷，混进 skipped 会让人以为「本来能还、只是没找到」。
    report.irrecoverable = entries
        .iter()
        .filter(|e| e.irrecoverable)
        .filter(|e| match scope {
            None => true,
            Some(s) => e.source.eq_ignore_ascii_case(s),
        })
        .count() as u64;
    let targets: HashSet<String> = entries
        .iter()
        .filter(|e| !e.irrecoverable)
        .filter(|e| match scope {
            None => true,
            Some(s) => e.source.eq_ignore_ascii_case(s),
        })
        .map(|e| path_key(&e.path))
        .collect();
    if targets.is_empty() {
        report.empty = true;
        return report;
    }

    // 回收站里同一个路径可能躺着好几代（早上删一次、晚上又删一次）。
    // 清单只说明「这条被清过」，不说明有几代；如果每一代都还原，就会把几小时前
    // 的同名文件顶回原位，且把它们从回收站里一并消耗掉。0.25.9 实测：
    // 清单 4 条，`restored=12` —— 多出来的 8 条正是历史代。
    // 所以先按路径分组，每组只留 `$I` 落盘时间最新的那一条，其余记 `older` 不动。
    let mut candidates: Vec<BinItem> = Vec::new();
    // 清单只落在某几卷上，就只扫那几卷的回收站（见 scan_bin 注释）。
    let wanted: HashSet<char> = targets.iter().filter_map(|k| volume_of_key(k)).collect();
    let wanted = if wanted.is_empty() { None } else { Some(&wanted) };
    for item in scan_bin(mtime, wanted) {
        report.scanned += 1;
        if !targets.contains(&path_key(&item.original)) {
            continue;
        }
        if !item.payload.exists() {
            report.skipped += 1;
            continue;
        }
        candidates.push(item);
    }
    let mut newest: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for (index, item) in candidates.iter().enumerate() {
        let key = path_key(&item.original);
        match newest.get(&key) {
            Some(&best) if candidates[best].deleted >= item.deleted => {}
            _ => {
                newest.insert(key, index);
            }
        }
    }
    let keep: std::collections::HashSet<usize> = newest.values().copied().collect();
    for (index, item) in candidates.iter().enumerate() {
        if !keep.contains(&index) {
            report.older += 1;
            continue;
        }
        let record = match fs::read(&item.i_file) {
            Ok(record) => record,
            Err(_) => {
                report.skipped += 1;
                continue;
            }
        };
        if let Some(destination) = copy_restore_done(&item.i_file, &record) {
            if destination.exists() {
                report.skipped += 1;
                report.items.push(format!(
                    "{}（已复制恢复到 {}）",
                    item.original,
                    destination.display()
                ));
                continue;
            }
        }
        if let Some(actual) = restore_one(&item.payload, &item.original) {
            if item.payload.exists() {
                if let Err(error) = mark_copy_restore_done(&item.i_file, &record, &actual) {
                    report.skipped += 1;
                    report.items.push(format!(
                        "{}（副本已写入 {}，但去重标记失败：{}）",
                        item.original,
                        actual.display(),
                        error
                    ));
                    continue;
                }
            } else {
                let _ = fs::remove_file(&item.i_file);
            }
            report.restored += 1;
            report.bytes += item.size;
            report.items.push(actual.display().to_string());
        } else {
            report.skipped += 1;
        }
    }

    // 文件都回来之后再回填目录时间：先把目录建成、把文件写进去，最后才定时间，
    // 否则写文件、建子目录都会把父目录 mtime 重新带成「现在」。
    report.dirs = restore_dir_times(&read_dir_stamps(scope));
    report
}

/// 撤销上一次清理（全部范围）。
pub(crate) fn restore_last_clean() -> RestoreReport {
    restore_scope(None)
}

/// 单条还原：参数是回收站里的 `$I` 文件。用于验证 COM 通道，也供排障直接点名。
pub(crate) fn restore_record(i_file: &Path) -> Result<(String, u64), String> {
    let data = fs::read(i_file).map_err(|e| format!("读 $I 失败：{e}"))?;
    let (original, size) = parse_record(&data).ok_or_else(|| "$I 解析失败".to_string())?;
    let name = i_file
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    if !name.starts_with("$I") {
        return Err("不是 $I 记录".to_string());
    }
    let payload = i_file.with_file_name(format!("$R{}", &name[2..]));
    if !payload.exists() {
        return Err("$R 不存在".to_string());
    }
    if let Some(destination) = copy_restore_done(i_file, &data) {
        if destination.exists() {
            return Ok((destination.display().to_string(), size));
        }
    }
    let actual = restore_one(&payload, &original).ok_or_else(|| "还原失败".to_string())?;
    if !payload.exists() {
        fs::remove_file(i_file).map_err(|e| format!("$R 已还原但 $I 删不掉：{e}"))?;
    } else if let Err(error) = mark_copy_restore_done(i_file, &data, &actual) {
        return Err(format!(
            "副本已写入 {}，但去重标记失败：{error}",
            actual.display()
        ));
    }
    Ok((actual.display().to_string(), size))
}

/// 归藏页的明细：清单条目 + 现在还能不能在回收站里找到。
/// 返回 (路径, 字节, 来源, 是否可复生)。
pub(crate) fn audit(scope: Option<&str>) -> Vec<(String, u64, String, bool)> {
    let (entries, mtime) = read_entries();
    // 只扫清单涉及的那几卷，理由同 restore_scope。
    let wanted: HashSet<char> = entries
        .iter()
        .filter_map(|e| volume_of_key(&path_key(&e.path)))
        .collect();
    let wanted = if wanted.is_empty() { None } else { Some(&wanted) };
    let alive: HashSet<String> = scan_bin(mtime, wanted)
        .iter()
        .filter(|i| i.payload.exists())
        .map(|i| path_key(&i.original))
        .collect();
    entries
        .into_iter()
        .filter(|e| match scope {
            None => true,
            Some(s) => e.source.eq_ignore_ascii_case(s),
        })
        .map(|e| {
            // 直删条目永远不可能「可复生」：没有载荷，界面要按「拿不回来」说。
            let live = !e.irrecoverable && alive.contains(&path_key(&e.path));
            (e.path, e.size, e.source, live)
        })
        .collect()
}

/// 清单里最近一次清理记录了多少条目（用于界面提示“上次清理清理了 N 项”）。
pub(crate) fn last_clean_entry_count() -> u64 {
    read_entries().0.len() as u64
}

#[cfg(test)]
mod tests {
    use super::{
        copy_payload_new, copy_restore_done_at, copy_restore_marker_in, drive_letter,
        mark_copy_restore_done_at, parse_record, path_key, restore_one_impl, restore_one_with,
        volume_of_key, ShellMoveResult,
    };
    use std::fs::{self, OpenOptions};
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "omnisweep-undo-test-{}-{stamp}",
                std::process::id()
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            // 目录仅由本测试 create_dir 创建，绝不清理回收站或真实用户路径。
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// 清单里的路径与回收站 `$I` 里的路径必须是同一个键。
    ///
    /// 实测：清单 465 行里有 399 行是旧版写的 `\\?\c:\...`，`$I` 写 `C:\...`，
    /// 直接比较等于永远匹配不到 → 扫 2154 条、还原 0 项。
    #[test]
    fn manifest_and_bin_paths_normalize_to_the_same_key() {
        let from_manifest = r"\\?\c:\Users\x\AppData\Local\Temp\a.db";
        let from_bin = r"C:\Users\x\AppData\Local\Temp\a.db";
        assert_eq!(path_key(from_manifest), path_key(from_bin));
        // UNC 形态剥完要留下 `\\srv\share`，不能变成 `UNC\...`
        assert_eq!(path_key(r"\\?\UNC\srv\share\a.db"), r"\\srv\share\a.db");
        assert_eq!(path_key(r"\\?\C:\Users\x\"), r"c:\users\x");
    }

    /// `#batch` 标记行不能被当成条目读，且「最后一批」只取标记之后的记录。
    #[test]
    fn batch_marker_splits_manifest_into_batches() {
        let text = "\
100\t涤除\tc:\\temp\\old1.bin
200\t涤除\tc:\\temp\\old2.bin
#batch 1700000000000 涤除
300\t涤除\tc:\\temp\\new1.bin
";
        let lines: Vec<&str> = text.lines().collect();
        let start = lines
            .iter()
            .rposition(|line| line.trim_start().starts_with("#batch"))
            .map(|i| i + 1)
            .unwrap_or(0);
        let last: Vec<super::Entry> = lines[start..]
            .iter()
            .filter_map(|l| super::parse_line(l))
            .collect();
        assert_eq!(last.len(), 1, "最后一批只应有 1 条，实际 {}", last.len());
        assert_eq!(last[0].path, r"c:\temp\new1.bin");
        // 标记行本身不是条目
        assert!(super::parse_line("#batch 1700000000000 涤除").is_none());
        // 全量读仍能看到 3 条（标记行被跳过）
        let all: Vec<super::Entry> = lines.iter().filter_map(|l| super::parse_line(l)).collect();
        assert_eq!(all.len(), 3);
    }

    #[test]
    fn fallback_preserves_payload_and_occupied_names() {
        let fixture = Fixture::new();
        let payload = fixture.0.join("payload.bin");
        let original = fixture.0.join("original.bin");
        let occupied = fixture.0.join("original.bin (restored)");
        fs::write(&payload, b"recoverable payload").unwrap();
        fs::write(&original, b"original owner").unwrap();
        fs::write(&occupied, b"previous restore").unwrap();

        // 这里要验的是复制退路本身，所以显式关掉 rename 首选通道。
        let actual = restore_one_impl(&payload, original.to_str().unwrap(), |_, _| {
            ShellMoveResult::Failed
        }, false)
        .unwrap();

        assert_eq!(actual, fixture.0.join("original.bin (restored 2)"));
        assert_eq!(fs::read(&actual).unwrap(), b"recoverable payload");
        assert_eq!(fs::read(&payload).unwrap(), b"recoverable payload");
        assert_eq!(fs::read(&original).unwrap(), b"original owner");
        assert_eq!(fs::read(&occupied).unwrap(), b"previous restore");
    }

    #[test]
    fn fallback_rejects_existing_directory_without_merging() {
        let fixture = Fixture::new();
        let payload = fixture.0.join("payload");
        let dest = fixture.0.join("existing");
        fs::create_dir(&payload).unwrap();
        fs::create_dir(&dest).unwrap();
        fs::write(payload.join("source.bin"), b"source").unwrap();
        fs::write(dest.join("owner.bin"), b"owner").unwrap();

        assert!(copy_payload_new(&payload, &dest).is_err());
        assert_eq!(fs::read(payload.join("source.bin")).unwrap(), b"source");
        assert_eq!(fs::read(dest.join("owner.bin")).unwrap(), b"owner");
        assert!(!dest.join("source.bin").exists());
    }

    #[test]
    fn fallback_copy_error_keeps_source_and_removes_only_created_empty_root() {
        let fixture = Fixture::new();
        let payload = fixture.0.join("payload");
        let dest = fixture.0.join("restore");
        fs::create_dir(&payload).unwrap();
        let source = payload.join("locked.bin");
        fs::write(&source, b"locked source").unwrap();
        let locked = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&source)
            .unwrap();

        assert!(copy_payload_new(&payload, &dest).is_err());
        assert!(!dest.exists());
        drop(locked);
        assert_eq!(fs::read(&source).unwrap(), b"locked source");
    }

    #[test]
    fn rollback_preserves_file_replaced_after_copy() {
        let fixture = Fixture::new();
        let payload = fixture.0.join("payload.bin");
        let dest = fixture.0.join("restore.bin");
        let moved = fixture.0.join("moved-by-owner.bin");
        fs::write(&payload, b"payload").unwrap();
        let mut receipt = copy_payload_new(&payload, &dest).unwrap();
        fs::rename(&dest, &moved).unwrap();
        fs::write(&dest, b"new owner").unwrap();

        receipt.rollback();

        assert_eq!(fs::read(&dest).unwrap(), b"new owner");
        assert_eq!(fs::read(&moved).unwrap(), b"payload");
        assert_eq!(fs::read(&payload).unwrap(), b"payload");
    }

    #[test]
    fn fallback_restores_readonly_flag() {
        let fixture = Fixture::new();
        let payload = fixture.0.join("payload");
        let dest = fixture.0.join("restore");
        fs::create_dir(&payload).unwrap();
        fs::write(payload.join("plain.bin"), b"plain").unwrap();
        let locked = payload.join("readonly.bin");
        fs::write(&locked, b"locked payload").unwrap();
        let mut permissions = fs::metadata(&locked).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&locked, permissions).unwrap();

        copy_payload_new(&payload, &dest).unwrap();

        let restored = dest.join("readonly.bin");
        assert_eq!(fs::read(&restored).unwrap(), b"locked payload");
        assert!(fs::metadata(&restored).unwrap().permissions().readonly());
        assert!(!fs::metadata(dest.join("plain.bin"))
            .unwrap()
            .permissions()
            .readonly());

        // 放开只读位，否则 Fixture::drop 的 remove_dir_all 删不掉这个临时目录。
        let mut writable = fs::metadata(&restored).unwrap().permissions();
        writable.set_readonly(false);
        fs::set_permissions(&restored, writable).unwrap();
    }

    #[test]
    fn rename_channel_keeps_readonly_and_never_reaches_shell() {
        let fixture = Fixture::new();
        let payload = fixture.0.join("payload");
        let original = fixture.0.join("original");
        fs::create_dir(&payload).unwrap();
        let locked = payload.join("readonly.bin");
        fs::write(&locked, b"locked payload").unwrap();
        let mut permissions = fs::metadata(&locked).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&locked, permissions).unwrap();

        let actual = restore_one_with(&payload, original.to_str().unwrap(), |_, _| {
            panic!("同卷 rename 应当先成功，不该再走 Shell 通道")
        })
        .unwrap();

        assert_eq!(actual, original);
        assert!(!payload.exists());
        let restored = original.join("readonly.bin");
        assert!(fs::metadata(&restored).unwrap().permissions().readonly());

        // 放开只读位，否则 Fixture::drop 的 remove_dir_all 删不掉这个临时目录。
        let mut writable = fs::metadata(&restored).unwrap().permissions();
        writable.set_readonly(false);
        fs::set_permissions(&restored, writable).unwrap();
    }

    #[test]
    fn rename_channel_respects_occupied_names() {
        let fixture = Fixture::new();
        let payload = fixture.0.join("payload.bin");
        let original = fixture.0.join("original.bin");
        fs::write(&payload, b"recoverable payload").unwrap();
        fs::write(&original, b"original owner").unwrap();

        let actual = restore_one_with(&payload, original.to_str().unwrap(), |_, _| {
            ShellMoveResult::Failed
        })
        .unwrap();

        assert_eq!(actual, fixture.0.join("original.bin (restored)"));
        assert!(!payload.exists());
        assert_eq!(fs::read(&original).unwrap(), b"original owner");
        assert_eq!(fs::read(&actual).unwrap(), b"recoverable payload");
    }

    #[test]
    fn unidentified_shell_move_never_starts_fallback_copy() {
        let fixture = Fixture::new();
        let payload = fixture.0.join("payload.bin");
        let dest = fixture.0.join("restore.bin");
        fs::write(&payload, b"payload").unwrap();

        // 显式关掉 rename 首选通道，验「身份无法唯一确认时绝不落回复制」。
        let result = restore_one_impl(
            &payload,
            dest.to_str().unwrap(),
            |_, _| ShellMoveResult::MovedUnidentified,
            false,
        );

        assert!(result.is_none());
        assert!(!dest.exists());
        assert_eq!(fs::read(&payload).unwrap(), b"payload");
    }

    fn build_v2(path: &str, size: u64) -> Vec<u8> {
        let mut buf = Vec::new();
        buf.extend_from_slice(&2u64.to_le_bytes());
        buf.extend_from_slice(&size.to_le_bytes());
        buf.extend_from_slice(&0u64.to_le_bytes());
        buf.extend_from_slice(&((path.encode_utf16().count() + 1) as u32).to_le_bytes());
        for unit in path.encode_utf16() {
            buf.extend_from_slice(&unit.to_le_bytes());
        }
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf
    }

    #[test]
    fn parses_v2_record() {
        let data = build_v2(r"E:\app\xwechat_files\cache\a.dat", 4096);
        let (path, size) = parse_record(&data).expect("应能解析");
        assert_eq!(path, r"E:\app\xwechat_files\cache\a.dat");
        assert_eq!(size, 4096);
    }

    #[test]
    fn parses_v1_record() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&1u64.to_le_bytes());
        buf.extend_from_slice(&128u64.to_le_bytes());
        buf.extend_from_slice(&0u64.to_le_bytes());
        for unit in r"D:\temp\x.log".encode_utf16() {
            buf.extend_from_slice(&unit.to_le_bytes());
        }
        buf.extend_from_slice(&0u16.to_le_bytes());
        let (path, size) = parse_record(&buf).expect("应能解析");
        assert_eq!(path, r"D:\temp\x.log");
        assert_eq!(size, 128);
    }

    #[test]
    fn rejects_short_record() {
        assert!(parse_record(&[2, 0, 0, 0]).is_none());
    }

    #[test]
    fn rejects_unknown_and_truncated_recycle_records() {
        let mut unknown = build_v2(r"E:\temp\x.log", 128);
        unknown[..8].copy_from_slice(&3u64.to_le_bytes());
        assert!(parse_record(&unknown).is_none());

        let mut truncated = build_v2(r"E:\temp\x.log", 128);
        truncated.pop();
        assert!(parse_record(&truncated).is_none());

        assert!(parse_record(&build_v2(r"relative\x.log", 128)).is_none());
    }

    #[test]
    fn copy_restore_marker_makes_same_record_idempotent() {
        let fixture = Fixture::new();
        let i_file = fixture.0.join("$Irecord");
        let state = fixture.0.join("state");
        let record = b"record bytes";
        let destination = fixture.0.join("restored.bin");
        let marker = copy_restore_marker_in(&state, &i_file, record);
        assert!(!marker.exists());
        assert_eq!(copy_restore_done_at(&state, &i_file, record), None);
        mark_copy_restore_done_at(&state, &i_file, record, &destination).unwrap();
        assert_eq!(
            copy_restore_done_at(&state, &i_file, record).as_deref(),
            Some(destination.as_path())
        );
        mark_copy_restore_done_at(&state, &i_file, record, &destination).unwrap();
        assert_ne!(
            marker,
            copy_restore_marker_in(&state, &i_file, b"changed record")
        );
        fs::write(&destination, b"restored payload").unwrap();
        assert!(mark_copy_restore_done_at(
            &state,
            &i_file,
            record,
            &fixture.0.join("another.bin")
        )
        .is_err());
    }

    #[test]
    fn stale_copy_restore_marker_can_be_replaced() {
        let fixture = Fixture::new();
        let i_file = fixture.0.join("$Irecord");
        let state = fixture.0.join("state");
        let record = b"record bytes";
        let stale_destination = fixture.0.join("removed.bin");
        let current_destination = fixture.0.join("restored-again.bin");

        fs::write(&stale_destination, b"old restore").unwrap();
        mark_copy_restore_done_at(&state, &i_file, record, &stale_destination).unwrap();
        fs::remove_file(&stale_destination).unwrap();
        mark_copy_restore_done_at(&state, &i_file, record, &current_destination).unwrap();

        assert_eq!(
            copy_restore_done_at(&state, &i_file, record).as_deref(),
            Some(current_destination.as_path())
        );
    }

    #[test]
    fn copy_restore_marker_write_failure_leaves_no_partial_marker() {
        let fixture = Fixture::new();
        let i_file = fixture.0.join("$Irecord");
        let state_file = fixture.0.join("state-file");
        fs::write(&state_file, b"not a directory").unwrap();
        let marker = copy_restore_marker_in(&state_file, &i_file, b"record bytes");

        assert!(mark_copy_restore_done_at(
            &state_file,
            &i_file,
            b"record bytes",
            &fixture.0.join("restored.bin")
        )
        .is_err());
        assert!(!marker.exists());
    }

    #[test]
    fn copy_fallback_rejects_reparse_points_and_keeps_payload() {
        let fixture = Fixture::new();
        let target = fixture.0.join("target");
        let junction = fixture.0.join("payload-link");
        fs::create_dir(&target).unwrap();
        fs::write(target.join("outside.txt"), b"outside payload").unwrap();
        fs::create_dir(&junction).unwrap();
        crate::move_engine2::link::create_junction(&junction, &target)
            .expect("创建本地测试 junction");

        let result = copy_payload_new(&junction, &fixture.0.join("restored"));

        assert!(result.is_err());
        assert!(junction.exists());
        assert_eq!(fs::read(target.join("outside.txt")).unwrap(), b"outside payload");
        let _ = crate::move_engine2::link::remove_junction(&junction);
    }

    #[test]
    fn splits_three_column_manifest() {
        let line = "4096\t自度\tD:\\tmp\\a.log";
        let mut it = line.splitn(3, '\t');
        let size: u64 = it.next().unwrap().parse().unwrap();
        let src = it.next().unwrap();
        let path = it.next().unwrap();
        assert_eq!(size, 4096);
        assert_eq!(src, "自度");
        assert_eq!(path, r"D:\tmp\a.log");
    }

    /// 直删条目在清单里多一列 `不可还原`：解析必须认出来，且不能把路径吃掉。
    #[test]
    fn four_column_manifest_marks_irrecoverable() {
        let marked = super::parse_line("1024\t涤除\tC:\\Users\\x\\AppData\\Local\\Temp\\a.db\t不可还原")
            .expect("四列行应当解析成功");
        assert_eq!(marked.path, r"C:\Users\x\AppData\Local\Temp\a.db");
        assert!(marked.irrecoverable, "第四列就是不可还原标记");
        // 未标记的三列行仍然是可撤回的，别误伤。
        let plain = super::parse_line("1024\t涤除\tC:\\Users\\x\\b.db").expect("三列行");
        assert!(!plain.irrecoverable);
    }

    /// 整目录通道（`recycle_tree`）的还原：载荷是一个**目录**，不是单个文件。
    ///
    /// 2026-12-25 实测的空壳现场：清 5 个文件 5 MB（走整目录搬运），回收站里确实躺着一个
    /// `$R` 目录、`$I` 写着原目录路径，但清单没这条 → `--undo-test` 报 `empty=true restored=0`。
    /// 清单补上之后能不能真的搬回来，取决于这条路径：目录载荷必须按整棵树复制，
    /// 只读位要跟回来，且不能碰已经存在的同名文件。
    #[test]
    fn directory_payload_restores_whole_tree() {
        let fixture = Fixture::new();
        let payload = fixture.0.join("$Rpayload");
        fs::create_dir(&payload).unwrap();
        fs::create_dir(payload.join("nested")).unwrap();
        fs::write(payload.join("a.txt"), b"alpha").unwrap();
        fs::write(payload.join("nested").join("b.bin"), b"beta").unwrap();
        let readonly = payload.join("c.txt");
        fs::write(&readonly, b"gamma").unwrap();
        let mut permissions = fs::metadata(&readonly).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&readonly, permissions).unwrap();

        let dest = fixture.0.join("restored");
        // 时间戳要能看出来：等 2.5 s 再复制，若目录时间戳没回填，目标的 mtime 会是「现在」，
        // 比源新 2.5 s，下面两条断言就会红。
        std::thread::sleep(std::time::Duration::from_millis(2500));
        copy_payload_new(&payload, &dest).expect("目录载荷应当整棵复制");

        assert_eq!(fs::read(dest.join("a.txt")).unwrap(), b"alpha");
        assert_eq!(fs::read(dest.join("nested").join("b.bin")).unwrap(), b"beta");
        assert_eq!(fs::read(dest.join("c.txt")).unwrap(), b"gamma");
        assert!(
            fs::metadata(dest.join("c.txt")).unwrap().permissions().readonly(),
            "只读位必须跟着回来，否则还原回来的文件和删之前不一样"
        );
        // 时间戳保真：文件走 CopyFileExW 自带，目录由 stamp_dir_times 回填。
        // 比的是 Win32 的 last_write_time（100 ns 刻度），跟 set_times 写进去的是同一个单位；
        // 用 `modified()` 比会差不到 1 ms（std 的纳秒换算口径不同），那是测量误差不是丢时间。
        use std::os::windows::fs::MetadataExt;
        for rel in ["", "nested"] {
            let src = if rel.is_empty() { payload.clone() } else { payload.join(rel) };
            let dst = if rel.is_empty() { dest.clone() } else { dest.join(rel) };
            assert_eq!(
                fs::metadata(&src).unwrap().last_write_time(),
                fs::metadata(&dst).unwrap().last_write_time(),
                "目录 {} 的 mtime 应当与源一致（否则「还原」只还原了内容，没还原时间）",
                rel
            );
        }
        assert_eq!(
            fs::metadata(payload.join("a.txt")).unwrap().last_write_time(),
            fs::metadata(dest.join("a.txt")).unwrap().last_write_time(),
            "文件 mtime 应当与源一致"
        );
        // 副本写好后原件仍在桶里（fallback 语义）：这里只验目标树完整。
        assert!(payload.join("a.txt").exists());
    }

    /// 目录行（`#dir <ft> <来源> <路径>`）的解析与回填。
    ///
    /// 0.25.8 release 实测过的窟窿：逐件通道清完后「还能撤回」，文件 sha256 与 mtime
    /// 全对，只有被清空的父目录 mtime 是还原时刻（2026-12-26 01:22 而不是 2020-01-02）。
    /// 这条测试钉的就是：清单里有目录行时，还原能把新建目录的 mtime 定回原件值，
    /// 且父目录最后定（先建子目录会把父目录 mtime 带成「现在」）。
    #[test]
    fn directory_rows_restore_mtime_of_recreated_parents() {
        use std::os::windows::fs::MetadataExt;
        let fixture = Fixture::new();
        let parent = fixture.0.join("work");
        let child = parent.join("nested");
        fs::create_dir_all(&child).unwrap();
        // 与 0.25.8 release 实测同一段刻度：2020-01-02 03:04:05.678…
        let known: u64 = 134_426_622_829_397_983;
        assert!(crate::move_engine2::copy::set_write_time_ft(&child, known));
        assert!(crate::move_engine2::copy::set_write_time_ft(&parent, known + 7));
        let child_ft = fs::metadata(&child).unwrap().last_write_time();
        let parent_ft = fs::metadata(&parent).unwrap().last_write_time();
        fs::remove_dir_all(&parent).unwrap();
        assert!(!parent.exists());

        let stamps = vec![
            super::DirStamp {
                path: parent.to_string_lossy().to_string(),
                ft: parent_ft,
                source: "涤除".to_string(),
            },
            super::DirStamp {
                path: child.to_string_lossy().to_string(),
                ft: child_ft,
                source: "涤除".to_string(),
            },
        ];

        // 目录还不存在时不许「凭空建一个时间全对的空目录」：那会让人以为还原成功，
        // 打开一看里面一个文件都没有。逐件通道的父目录是 `restore_one` 建出来的，
        // 到这里必然存在；不存在就说明载荷没回来。
        assert_eq!(
            super::restore_dir_times(&stamps),
            0,
            "目录不在就一条都不该回填"
        );
        assert!(!parent.exists(), "更不该把目录建出来");

        // 模拟逐件通道：文件已经还原、父目录被 `create_dir_all` 建出来（mtime 是「现在」）
        fs::create_dir_all(&child).unwrap();
        assert_eq!(super::restore_dir_times(&stamps), 2, "两层目录都应当按清单定回时间");
        assert_eq!(
            fs::metadata(&child).unwrap().last_write_time(),
            child_ft,
            "子目录 mtime 必须是原件值，不是还原时刻"
        );
        assert_eq!(
            fs::metadata(&parent).unwrap().last_write_time(),
            parent_ft,
            "父目录最后定，不能被建子目录带脏"
        );

        // 目录行不能被当成「0 字节的可还原条目」
        let row = "#dir\t134426622829397983\t涤除\tD:\\tmp\\probe";
        let stamp = super::parse_dir_line(row).expect("目录行应当解析成功");
        assert_eq!(stamp.ft, 134_426_622_829_397_983);
        assert_eq!(stamp.source, "涤除");
        assert_eq!(stamp.path, r"D:\tmp\probe");
        assert!(super::parse_line(row).is_none(), "目录行不是条目");
        assert!(super::parse_dir_line("#batch 1700000000000 涤除").is_none());
    }

    #[test]
    fn volume_filter_reads_letter_from_both_path_forms() {
        // 清单里存的是人读形态，`path_key` 会转小写；两种都要能取出盘符。
        assert_eq!(volume_of_key(&path_key(r"D:\zz-bench\a.bin")), Some('d'));
        assert_eq!(volume_of_key("c:\\temp\\x"), Some('c'));
        // UNC 与相对路径没有盘符 —— 这类路径不在任何 $Recycle.Bin 下，不该参与扫描过滤。
        assert_eq!(volume_of_key(&path_key(r"\\srv\share\a.bin")), None);
        assert_eq!(volume_of_key("relative\\a.bin"), None);
        // 卷根本身的盘符提取（`fixed_drives()` 给的是 `D:\` 这种带反斜杠的根）。
        assert_eq!(drive_letter(std::path::Path::new(r"D:\")), Some('d'));
        assert_eq!(drive_letter(std::path::Path::new(r"\\srv\share")), None);
    }
}
