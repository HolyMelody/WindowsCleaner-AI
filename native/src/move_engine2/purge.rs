// 删除层。
//
// 现状（v0.23）：要么 SHEmptyRecycleBin 整个清空，要么逐文件 remove_dir_all。
// 几万个文件的目录删半天，瓶颈不在删，在「每个文件一次 open+close」。
//
// 两条快路，各管一种语义：
//   1. 进回收站且同卷：把整个目录一次 rename 进 <卷>:\$Recycle.Bin\<SID>\，
//      再补一个 $I 元数据文件（版本 2，路径 + 大小 + 删除时间）。
//      一次 rename 就是一次目录项改写，几万个文件的树也只花一次 IO。
//      Arke 这类工具就是这么干的。前提：同卷、回收站目录存在、有写权限。
//   2. 不进回收站（调用方显式选择）：POSIX 语义删除。
//      SetFileInformationByHandle(FileDispositionInfoEx) 打
//      FILE_DISPOSITION_DELETE | FILE_DISPOSITION_POSIX_SEMANTICS，
//      一次调用把整棵树从命名空间摘掉，NTFS 后台回收簇。
//      这条路不占前台时间，代价是「不可恢复」——所以必须显式选。
//
// 两条路都给回执：删了多少文件、多少字节、失败哪些（进 journal）、能不能恢复。
// POSIX 那条不逐个计数也没法给「删了多少」以外的进度，计数由调用方决定要不要先走一遍。

use std::path::{Path, PathBuf};
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use crate::health::util;

#[link(name = "kernel32")]
extern "system" {
    fn CreateFileW(
        path: *const u16,
        access: u32,
        share: u32,
        security: *mut std::ffi::c_void,
        disposition: u32,
        flags: u32,
        template: *mut std::ffi::c_void,
    ) -> *mut std::ffi::c_void;
    fn SetFileInformationByHandle(
        handle: *mut std::ffi::c_void,
        class: u32,
        info: *mut std::ffi::c_void,
        len: u32,
    ) -> i32;
    fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    fn GetCurrentProcess() -> *mut std::ffi::c_void;
    fn OpenProcessToken(process: *mut std::ffi::c_void, access: u32, token: *mut *mut std::ffi::c_void) -> i32;
    fn GetTokenInformation(token: *mut std::ffi::c_void, class: u32, info: *mut std::ffi::c_void, len: u32, ret: *mut u32) -> i32;
    fn ConvertSidToStringSidW(sid: *mut std::ffi::c_void, out: *mut *mut u16) -> i32;
    fn LocalFree(p: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
    fn FindFirstFileW(path: *const u16, data: *mut Win32FindData) -> *mut std::ffi::c_void;
    fn FindNextFileW(handle: *mut std::ffi::c_void, data: *mut Win32FindData) -> i32;
    fn FindClose(handle: *mut std::ffi::c_void) -> i32;
    fn GetFileInformationByHandle(handle: *mut std::ffi::c_void, info: *mut ByHandleFileInformation) -> i32;
}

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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct FileIdentity { volume: u32, index: u64 }

fn file_identity(path: &Path) -> Option<FileIdentity> {
    let mut options = OpenOptions::new();
    options.read(true).access_mode(0x80).share_mode(0x7).custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
    let file = options.open(path).ok()?;
    identity_from_file(&file).ok()
}

fn identity_from_file(file: &File) -> io::Result<FileIdentity> {
    let mut info = std::mem::MaybeUninit::<ByHandleFileInformation>::uninit();
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let info = unsafe { info.assume_init() };
    Ok(FileIdentity {
        volume: info.volume_serial_number,
        index: (u64::from(info.file_index_high) << 32) | u64::from(info.file_index_low),
    })
}

const DELETE_ACCESS: u32 = 0x0001_0000;
const FILE_SHARE_ALL: u32 = 0x7;
const OPEN_EXISTING: u32 = 3;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const FILE_DISPOSITION_INFO_EX_CLASS: u32 = 21;
const DISPOSITION_DELETE: u32 = 0x1;
const DISPOSITION_POSIX: u32 = 0x2;
const DISPOSITION_IGNORE_READONLY: u32 = 0x10;
const MOVEFILE_WRITE_THROUGH: u32 = 0x8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// 进回收站，可恢复
    Recycle,
    /// 直接删，不可恢复（POSIX 语义）
    Posix,
    /// 多线程逐文件删。只在 posix 拿不到句柄时兜底，以及做基准对照：
    /// 2026-12-24 实测 1 KB 小文件 8 线程 1,141 文件/秒、单线程 remove_dir_all 1,281，
    /// 多线程在这个场景反而慢，别拿它当默认。
    Parallel,
    /// 老路：remove_dir_all，只用来做基准对照
    Legacy,
}

impl Mode {
    pub fn text(&self) -> &'static str {
        match self {
            Mode::Recycle => "recycle",
            Mode::Posix => "posix",
            Mode::Parallel => "parallel",
            Mode::Legacy => "legacy",
        }
    }
    pub fn parse(text: &str) -> Option<Mode> {
        match text.to_ascii_lowercase().as_str() {
            "recycle" => Some(Mode::Recycle),
            "posix" => Some(Mode::Posix),
            "parallel" => Some(Mode::Parallel),
            "legacy" => Some(Mode::Legacy),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct PurgeReport {
    pub mode: String,
    pub files: u64,
    pub dirs: u64,
    pub bytes: u64,
    pub failed: Vec<(String, String)>,
    pub recoverable: bool,
    pub where_to: String,
    pub elapsed_ms: u64,
    pub note: String,
    /// true 表示「一次调用摘链，没有逐个文件进度」
    pub one_shot: bool,
}

#[repr(C)]
struct Win32FindData {
    attrs: u32,
    creation: [u32; 2],
    access: [u32; 2],
    write: [u32; 2],
    size_high: u32,
    size_low: u32,
    reserved0: u32,
    reserved1: u32,
    name: [u16; 260],
    alt_name: [u16; 14],
}

impl Default for Win32FindData {
    fn default() -> Self {
        Win32FindData {
            attrs: 0,
            creation: [0; 2],
            access: [0; 2],
            write: [0; 2],
            size_high: 0,
            size_low: 0,
            reserved0: 0,
            reserved1: 0,
            name: [0; 260],
            alt_name: [0; 14],
        }
    }
}

/// 当前用户的 SID 字符串（回收站目录名就是它）。
pub fn current_sid() -> Option<String> {
    let mut token: *mut std::ffi::c_void = std::ptr::null_mut();
    let ok = unsafe { OpenProcessToken(GetCurrentProcess(), 0x8 /* TOKEN_QUERY */, &mut token) };
    if ok == 0 {
        return None;
    }
    // TOKEN_USER = SID_AND_ATTRIBUTES { Sid ptr, Attributes u32 }，8 字节指针 + 4 属性
    let mut buf = vec![0u8; 64];
    let mut ret = 0u32;
    let mut got = unsafe {
        GetTokenInformation(token, 1, buf.as_mut_ptr() as *mut std::ffi::c_void, buf.len() as u32, &mut ret)
    };
    if got == 0 && ret > buf.len() as u32 {
        buf.resize(ret as usize, 0);
        got = unsafe {
            GetTokenInformation(token, 1, buf.as_mut_ptr() as *mut std::ffi::c_void, buf.len() as u32, &mut ret)
        };
    }
    unsafe { util::close_handle(token) };
    if got == 0 {
        return None;
    }
    let sid = unsafe { *(buf.as_ptr() as *const *mut std::ffi::c_void) };
    let mut text: *mut u16 = std::ptr::null_mut();
    if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 || text.is_null() {
        return None;
    }
    let mut out = String::new();
    let mut i = 0usize;
    loop {
        let c = unsafe { *text.add(i) };
        if c == 0 {
            break;
        }
        out.push(char::from_u32(c as u32).unwrap_or('?'));
        i += 1;
    }
    unsafe { LocalFree(text as *mut std::ffi::c_void) };
    Some(out)
}

fn recycle_dir(volume: char) -> Option<PathBuf> {
    let sid = current_sid()?;
    let dir = PathBuf::from(format!("{volume}:\\$Recycle.Bin\\{sid}"));
    if dir.is_dir() { Some(dir) } else { None }
}

fn recycle_info_bytes(size: u64, original: &Path) -> io::Result<Vec<u8>> {
    // $I 版本 2：version(8) + size(8) + delete_time(8) + path_chars(4) + 路径(UTF-16，含结尾 NUL)
    //
    // 两个坑，都是实测踩出来的：
    //   1. 路径必须写成普通形式（E:\...），不能带 `\\?\` 前缀。带上以后 Explorer 解析不出来，
    //      条目在回收站里根本不显示，等于「删了但拿不回来」。
    //   2. 文件名必须是 `$I` + 与 `$R` 同名的后半段。写成 `$I$R...` 会让 Explorer 配不上对，
    //      同样不显示。
    let plain = original.to_str().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "回收路径不是有效的 Unicode，源文件保留"))?;
    if !original.is_absolute() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "回收路径必须是绝对路径，源文件保留"));
    }
    let path_text = plain.strip_prefix(r"\\?\").unwrap_or(&plain).to_string();
    let mut units: Vec<u16> = path_text.encode_utf16().collect();
    if units.len() > 259 {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!(
            "路径超过 259 字符，回收站格式装不下，这条不进回收站：{}",
            path_text
        )));
    }
    units.push(0);
    let mut data = Vec::with_capacity(28 + 520);
    data.extend_from_slice(&2i64.to_le_bytes());
    data.extend_from_slice(&(size as i64).to_le_bytes());
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64 + 11_644_473_600)
        .unwrap_or(0);
    data.extend_from_slice(&(now * 10_000_000).to_le_bytes());
    data.extend_from_slice(&(units.len() as i32).to_le_bytes());
    let mut bytes = Vec::with_capacity(units.len() * 2);
    for u in units {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    data.extend_from_slice(&bytes);
    data.resize(28 + 520, 0);
    Ok(data)
}

/// Keep our metadata open without sharing write/delete until the transaction
/// has been resolved. create_new makes an orphan $I collision safe as well.
fn write_recycle_info(dir: &Path, name: &str, data: &[u8]) -> io::Result<(PathBuf, File)> {
    let info = dir.join(format!("$I{name}"));
    let mut file = OpenOptions::new().write(true).create_new(true)
        .access_mode(0x4000_0000 | DELETE_ACCESS).share_mode(0x1)
        .open(util::long_path(&info))?;
    let write_result = (|| {
        file.write_all(data)?;
        file.flush()?;
        file.sync_all()
    })();
    if let Err(error) = write_result {
        discard_own_info(&file);
        return Err(error);
    }
    Ok((info, file))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum EntryState { Missing, Identity(FileIdentity), Unknown }

fn entry_state(path: &Path) -> EntryState {
    match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => EntryState::Missing,
        Err(_) => EntryState::Unknown,
        Ok(_) => match file_identity(path) {
            Some(identity) => EntryState::Identity(identity),
            None => EntryState::Unknown,
        },
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum MoveState { Moved, SourceIntact, Uncertain }

fn classify_move(source: EntryState, payload: EntryState, expected: FileIdentity) -> MoveState {
    match (source, payload) {
        (EntryState::Missing, EntryState::Identity(actual)) if actual == expected => MoveState::Moved,
        (EntryState::Identity(actual), EntryState::Missing) if actual == expected => MoveState::SourceIntact,
        _ => MoveState::Uncertain,
    }
}

#[cfg(test)]
mod recycle_transaction_tests {
    use super::*;

    #[test]
    fn move_state_requires_source_disappearance_and_matching_payload_identity() {
        let expected = FileIdentity { volume: 7, index: 19 };
        assert_eq!(classify_move(EntryState::Missing, EntryState::Identity(expected), expected), MoveState::Moved);
        assert_eq!(classify_move(EntryState::Identity(expected), EntryState::Missing, expected), MoveState::SourceIntact);
        assert_eq!(classify_move(EntryState::Missing, EntryState::Identity(FileIdentity { volume: 7, index: 20 }), expected), MoveState::Uncertain);
        assert_eq!(classify_move(EntryState::Unknown, EntryState::Missing, expected), MoveState::Uncertain);
        assert_eq!(classify_move(EntryState::Identity(expected), EntryState::Identity(expected), expected), MoveState::Uncertain);
    }

    #[test]
    fn recycle_info_v2_roundtrips_absolute_unicode_path_and_size() {
        let original = Path::new(r"C:\temp\恢复\fixture.bin");
        let bytes = recycle_info_bytes(12345, original).unwrap();
        assert_eq!(bytes.len(), 548);
        assert_eq!(crate::undo::parse_record(&bytes), Some((original.to_string_lossy().into_owned(), 12345)));
    }

    #[test]
    fn recycle_info_rejects_relative_and_overlong_paths() {
        assert!(recycle_info_bytes(1, Path::new(r"relative\fixture.bin")).is_err());
        let long = PathBuf::from(format!(r"C:\{}\fixture.bin", "x".repeat(260)));
        assert_eq!(recycle_info_bytes(1, &long).unwrap_err().kind(), io::ErrorKind::InvalidInput);
    }
}

/// Delete only this transaction's metadata through its still-exclusive handle.
/// If the platform refuses cleanup, the harmless orphan is retained.
fn discard_own_info(file: &File) {
    #[repr(C)]
    struct Disposition { delete: u8 }
    let mut disposition = Disposition { delete: 1 };
    unsafe {
        SetFileInformationByHandle(file.as_raw_handle(), 4, &mut disposition as *mut _ as *mut _, std::mem::size_of::<Disposition>() as u32);
    }
}

fn measure_tree_strict(root: &Path) -> io::Result<util::TreeSize> {
    fn walk(path: &Path, stats: &mut util::TreeSize, depth: u32) -> io::Result<()> {
        if depth > 128 { return Err(io::Error::other("目录层级超过 128，保留源路径")); }
        for entry in std::fs::read_dir(util::long_path(path))? {
            let entry = entry?;
            // 用 DirEntry 自带的 Win32 find data，不再给每个条目额外打一次 stat：
            // 10,010 个条目下这一项就是秒级差别（同 custom_paths::walk 的实测结论）。
            let metadata = entry.metadata()?;
            let child = entry.path();
            if metadata.file_attributes() & 0x400 != 0 {
                // The reparse point itself moves with the root; do not follow it.
                if metadata.is_dir() { stats.dirs += 1; } else { stats.files += 1; stats.bytes = stats.bytes.saturating_add(metadata.len()); }
            } else if metadata.is_dir() {
                stats.dirs += 1;
                walk(&child, stats, depth + 1)?;
            } else if metadata.is_file() {
                stats.files += 1;
                stats.bytes = stats.bytes.saturating_add(metadata.len());
            } else {
                return Err(io::Error::new(io::ErrorKind::Unsupported, format!("不支持的目录项，保留源路径：{}", child.display())));
            }
        }
        Ok(())
    }
    let mut stats = util::TreeSize::empty();
    walk(root, &mut stats, 0)?;
    Ok(stats)
}

fn prepare_recycle_source(path: &Path, directory: bool) -> io::Result<(PathBuf, File, FileIdentity, PathBuf)> {
    const REPARSE_POINT: u32 = 0x400;
    let meta = std::fs::symlink_metadata(path)?;
    if meta.file_attributes() & REPARSE_POINT != 0 || meta.is_dir() != directory || (!directory && !meta.is_file()) {
        return Err(io::Error::new(io::ErrorKind::Unsupported, "回收入口不接受重解析点或错误的条目类型"));
    }
    let canonical = path.canonicalize()?;
    let raw = canonical.to_str().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "回收路径不是有效的 Unicode"))?;
    let path = PathBuf::from(raw.strip_prefix(r"\\?\").unwrap_or(raw));
    if !path.is_absolute() || path.file_name().is_none() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "回收路径必须是盘符绝对路径"));
    }
    let volume = util::volume_of(&path).ok_or_else(|| io::Error::new(io::ErrorKind::Unsupported, "不支持网络卷回收"))?;
    let bin = recycle_dir(volume.to_ascii_uppercase()).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "本地回收站目录不可用"))?;
    if std::fs::symlink_metadata(&bin)?.file_attributes() & REPARSE_POINT != 0 {
        return Err(io::Error::new(io::ErrorKind::Unsupported, "回收站目录是重解析点"));
    }
    // Do not share writes while the original identity/size is being committed.
    let source = OpenOptions::new().read(true).access_mode(0x80).share_mode(0x5)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | 0x0020_0000).open(&path)?;
    let identity = identity_from_file(&source)?;
    let bin_identity = file_identity(&bin).ok_or_else(|| io::Error::other("无法确认回收站卷身份"))?;
    if identity.volume != bin_identity.volume || source.metadata()?.file_attributes() & REPARSE_POINT != 0 {
        return Err(io::Error::new(io::ErrorKind::Unsupported, "回收要求同卷普通文件系统条目"));
    }
    Ok((path, source, identity, bin))
}

fn recycle_item(path: &Path, directory: bool, expected_size: Option<u64>) -> io::Result<(PathBuf, Option<util::TreeSize>)> {
    let (path, source, identity, bin) = prepare_recycle_source(path, directory)?;
    let metadata = source.metadata()?;
    let tree_size = if directory {
        Some(measure_tree_strict(&path)?)
    } else {
        None
    };
    let size = tree_size.as_ref().map_or(metadata.len(), |stats| stats.bytes);
    if expected_size.is_some_and(|expected| expected != size) {
        return Err(io::Error::other("源文件大小自扫描后已改变，保留源文件并跳过"));
    }
    let data = recycle_info_bytes(size, &path)?;
    static NEXT: AtomicU64 = AtomicU64::new(0);
    for attempt in 0..100u32 {
        let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("Dustless_{:x}_{nonce:x}_{sequence:x}_{attempt:x}", std::process::id());
        let payload = bin.join(format!("$R{name}"));
        match std::fs::symlink_metadata(&payload) {
            Ok(_) => continue,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {},
            Err(error) => return Err(error),
        }
        let (info, info_file) = match write_recycle_info(&bin, &name, &data) {
            Ok(info) => info,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        };
        if entry_state(&path) != EntryState::Identity(identity) {
            discard_own_info(&info_file);
            return Err(io::Error::other("移动前源路径身份变化，保留源文件"));
        }
        let from = util::wide(&util::long_path(&path).to_string_lossy());
        let to = util::wide(&util::long_path(&payload).to_string_lossy());
        // Same-volume rename with no replacement/copy flag: never overwrite a
        // raced target, never fall through to a cross-volume copy/delete.
        let moved = unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_WRITE_THROUGH) } != 0;
        let move_error = io::Error::last_os_error();
        match classify_move(entry_state(&path), entry_state(&payload), identity) {
            MoveState::Moved => return Ok((payload, tree_size)),
            MoveState::SourceIntact => {
                discard_own_info(&info_file);
                return Err(if moved { io::Error::other("移动返回成功但源仍在，源文件保留") } else { move_error });
            }
            MoveState::Uncertain => return Err(io::Error::other(format!(
                "回收状态不确定，保留全部状态供恢复：source={}，I={}，R={}，API成功={moved}",
                path.display(), info.display(), payload.display()
            ))),
        }
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "无法分配无冲突回收站条目，源文件保留"))
}

/// Move one file into the local Recycle Bin using a durable, collision-safe
/// $I/$R pair. The source is retained unless both metadata and same-volume move
/// succeed and the resulting file identity is verified.
pub fn recycle_file(path: &Path, size: u64) -> io::Result<PathBuf> {
    recycle_item(path, false, Some(size)).map(|(payload, _)| payload)
}

/// Move a complete directory into the local Recycle Bin as one same-volume
/// rename. The tree is counted while a root handle prevents concurrent writes;
/// an incomplete count or ambiguous move leaves its metadata and source state.
pub fn recycle_tree(path: &Path, _count_first: bool) -> Result<PurgeReport, String> {
    let started = std::time::Instant::now();
    let (target, stats) = recycle_item(path, true, None)
        .map_err(|error| format!("回收失败；源或可恢复状态已保留：{error}"))?;
    let stats = stats.ok_or_else(|| "目录回收没有生成统计信息；回收项保留".to_string())?;
    Ok(PurgeReport {
        mode: "recycle".into(),
        files: stats.files,
        dirs: stats.dirs,
        bytes: stats.bytes,
        failed: Vec::new(),
        recoverable: true,
        where_to: target.to_string_lossy().into_owned(),
        elapsed_ms: started.elapsed().as_millis() as u64,
        note: "同卷事务改名，$I 落盘并通过文件身份核验".into(),
        one_shot: true,
    })
}

/// `recycle_tree` 的 `io::Result` 版本：让 `recycle::send_to_bin` 的快通道能按错误类型
/// 判断「这条能不能交给 shell 再试」，不必依赖字符串。
pub fn recycle_tree_io(path: &Path) -> io::Result<()> {
    recycle_item(path, true, None).map(|_| ())
}

/// 单个条目的 POSIX 删除：打 DELETE 权限的句柄，再让系统按 POSIX 语义摘链。
/// 目录必须先清空：非空目录会被 NTFS 以 ERROR_DIR_NOT_EMPTY 拒掉，所以按深度倒序走。
pub(crate) fn posix_remove(path: &Path, is_dir: bool) -> Result<(), std::io::Error> {
    let handle = unsafe {
        CreateFileW(
            util::wide(&util::long_path(path).to_string_lossy()).as_ptr(),
            DELETE_ACCESS,
            FILE_SHARE_ALL,
            std::ptr::null_mut(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            std::ptr::null_mut(),
        )
    };
    if handle.is_null() || handle as isize == -1 {
        return Err(std::io::Error::last_os_error());
    }
    #[repr(C)]
    struct Disposition {
        flags: u32,
    }
    let mut info = Disposition {
        flags: DISPOSITION_DELETE | DISPOSITION_POSIX | DISPOSITION_IGNORE_READONLY,
    };
    let ok = unsafe {
        SetFileInformationByHandle(
            handle,
            FILE_DISPOSITION_INFO_EX_CLASS,
            &mut info as *mut _ as *mut std::ffi::c_void,
            std::mem::size_of::<Disposition>() as u32,
        )
    };
    let err = std::io::Error::last_os_error();
    unsafe { util::close_handle(handle) };
    let _ = is_dir;
    if ok == 0 {
        return Err(err);
    }
    Ok(())
}

fn posix_walk(dir: &Path, rep: &mut PurgeReport, depth: u32) -> Result<(), String> {
    if depth > 128 {
        return Err("层级超过 128，可能成环".to_string());
    }
    let entries = std::fs::read_dir(util::long_path(dir)).map_err(|e| format!("读目录失败（{}）：{e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("枚举目录项失败：{e}"))?;
        let child = dir.join(entry.file_name());
        if util::is_reparse(&child) {
            return Err(format!("树里有重解析点，POSIX 路不管，换兜底：{}", child.display()));
        }
        let meta = entry.metadata().map_err(|e| format!("读属性失败（{}）：{e}", child.display()))?;
        if meta.is_dir() {
            posix_walk(&child, rep, depth + 1)?;
            posix_remove(&child, true).map_err(|e| format!("删目录失败（{}）：{e}", child.display()))?;
            rep.dirs += 1;
        } else if meta.is_file() {
            posix_remove(&child, false).map_err(|e| format!("删文件失败（{}）：{e}", child.display()))?;
            rep.files += 1;
            rep.bytes += meta.len();
        } else {
            return Err(format!("不支持的条目类型：{}", child.display()));
        }
    }
    Ok(())
}

/// POSIX 语义删除：深度倒序逐条摘链，最后摘根目录。
/// 任何一步被系统拒绝（老文件系统 / 非 NTFS / 权限）都返回 Err，由调用方退回并行删。
pub fn posix_tree(path: &Path, count_first: bool) -> Result<PurgeReport, String> {
    let started = std::time::Instant::now();
    let mut rep = PurgeReport {
        mode: "posix".into(),
        ..Default::default()
    };
    if count_first {
        let _ = count_first; // 计数在删的过程中顺带做，不再预先扫一遍
    }
    posix_walk(path, &mut rep, 0)?;
    posix_remove(path, true).map_err(|e| format!("删根目录被拒（{e}）——目录非空或文件系统不支持，退回并行删"))?;
    rep.dirs += 1;
    rep.recoverable = false;
    rep.where_to = String::new();
    rep.elapsed_ms = started.elapsed().as_millis() as u64;
    rep.note = "FileDispositionInfoEx + POSIX_SEMANTICS，深度倒序逐条摘链，簇由 NTFS 后台回收".into();
    Ok(rep)
}

// ── 并行逐文件删（兜底）──────────────────────────────────────────────────────

struct Queue {
    dirs: Mutex<Vec<PathBuf>>,
    cv: Condvar,
    closed: AtomicBool,
    active: AtomicU64,
}

impl Queue {
    fn push(&self, p: PathBuf) {
        self.dirs.lock().unwrap_or_else(|e| e.into_inner()).push(p);
        self.cv.notify_one();
    }
    fn pop(&self) -> Option<PathBuf> {
        let mut g = self.dirs.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(p) = g.pop() {
                self.active.fetch_add(1, Ordering::AcqRel);
                return Some(p);
            }
            if self.closed.load(Ordering::Acquire) {
                return None;
            }
            let (guard, _) = self
                .cv
                .wait_timeout(g, std::time::Duration::from_millis(100))
                .unwrap_or_else(|e| e.into_inner());
            g = guard;
        }
    }
}

pub fn parallel_delete(path: &Path, cancel: Option<Arc<AtomicBool>>) -> Result<PurgeReport, String> {
    let started = std::time::Instant::now();
    let q = Arc::new(Queue {
        dirs: Mutex::new(vec![path.to_path_buf()]),
        cv: Condvar::new(),
        closed: AtomicBool::new(false),
        active: AtomicU64::new(0),
    });
    let files = AtomicU64::new(0);
    let bytes = AtomicU64::new(0);
    let dirs = AtomicU64::new(0);
    let failed: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
    let workers = std::thread::available_parallelism().map(|n| n.get().min(8)).unwrap_or(4);

    std::thread::scope(|s| {
        for _ in 0..workers {
            let q = Arc::clone(&q);
            let files = &files;
            let bytes = &bytes;
            let dirs = &dirs;
            let failed = &failed;
            let cancel = cancel.clone();
            s.spawn(move || {
                while let Some(dir) = q.pop() {
                    if cancel.as_ref().map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
                        q.active.fetch_sub(1, Ordering::AcqRel);
                        continue;
                    }
                    let Ok(entries) = std::fs::read_dir(util::long_path(&dir)) else {
                        q.active.fetch_sub(1, Ordering::AcqRel);
                        continue;
                    };
                    for entry in entries.flatten() {
                        let p = entry.path();
                        let meta = match entry.metadata() {
                            Ok(m) => m,
                            Err(e) => {
                                failed.lock().unwrap_or_else(|e| e.into_inner()).push((p.display().to_string(), e.to_string()));
                                continue;
            }
                        };
                        if meta.is_dir() {
                            q.push(p);
                        } else {
                            let size = meta.len();
                            let lp = util::long_path(&p);
                            match std::fs::remove_file(&lp) {
                                Ok(()) => {
                                    // 删除调用返回成功，不等于文件真没了：本机 E 盘整盘静默失效，
                                    // remove_file/File.Delete/Remove-Item 全都返回成功而文件原地不动。
                                    // 所以这里自己数一眼现场，数不着才算删掉，否则记成失败。
                                    if std::fs::metadata(&lp).is_ok() {
                                        failed.lock().unwrap_or_else(|e| e.into_inner()).push((
                                            p.display().to_string(),
                                            "删除调用返回成功但文件仍在（卷级删除被静默丢弃）".into(),
                                        ));
                                    } else {
                                        files.fetch_add(1, Ordering::Relaxed);
                                        bytes.fetch_add(size, Ordering::Relaxed);
                                    }
                                }
                                Err(e) => failed
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner())
                                    .push((p.display().to_string(), e.to_string())),
                            }
                        }
                    }
                    q.active.fetch_sub(1, Ordering::AcqRel);
                    q.cv.notify_all();
                }
            });
        }
        // 等到队列空 + 无在飞
        loop {
            std::thread::sleep(std::time::Duration::from_millis(20));
            let empty = q.dirs.lock().map(|g| g.len()).unwrap_or(0) == 0;
            if empty && q.active.load(Ordering::Acquire) == 0 {
                q.closed.store(true, Ordering::Release);
                q.cv.notify_all();
                break;
            }
        }
    });

    // 目录只能从深到浅删：把还在的目录按深度倒序排一遍
    let mut left: Vec<PathBuf> = Vec::new();
    fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
        if let Ok(entries) = std::fs::read_dir(util::long_path(dir)) {
            for entry in entries.flatten() {
                let p = entry.path();
                if util::is_dir(&p) {
                    collect(&p, out);
                }
            }
        }
        out.push(dir.to_path_buf());
    }
    collect(path, &mut left);
    for d in left.iter() {
        if std::fs::remove_dir(util::long_path(d)).is_ok() {
            dirs.fetch_add(1, Ordering::Relaxed);
        }
    }

    let mut fails = failed.into_inner().unwrap_or_else(|e| e.into_inner());
    // 删不掉的文件留在原地，目录自然也删不掉：如实报，不装作删干净。
    // 整棵树派上用场：卷级删除被静默丢弃时，这里数出来的就是「报成功但还在」的真实数量。
    if util::exists(path) {
        let mut remaining = 0u64;
        fn tally(dir: &Path, n: &mut u64) {
            if let Ok(entries) = std::fs::read_dir(util::long_path(dir)) {
                for entry in entries.flatten() {
                    *n += 1;
                    let p = entry.path();
                    if util::is_dir(&p) {
                        tally(&p, n);
                    }
                }
            }
        }
        tally(path, &mut remaining);
        fails.push((
            path.display().to_string(),
            format!("目录仍在，剩余 {remaining} 件没有真正删除"),
        ));
    }
    Ok(PurgeReport {
        mode: "parallel".into(),
        files: files.load(Ordering::Relaxed),
        dirs: dirs.load(Ordering::Relaxed),
        bytes: bytes.load(Ordering::Relaxed),
        failed: fails,
        recoverable: false,
        where_to: String::new(),
        elapsed_ms: started.elapsed().as_millis() as u64,
        note: format!("{workers} 线程逐文件删，兜底路径"),
        one_shot: false,
    })
}

/// 统一入口：按语义选路。可恢复删除失败时返回错误，保留源路径。
pub fn delete_tree(path: &Path, mode: Mode, cancel: Option<Arc<AtomicBool>>) -> Result<PurgeReport, String> {
    if !util::exists(path) {
        return Err(format!("不存在：{}", path.display()));
    }
    let mut notes: Vec<String> = Vec::new();
    let report = match mode {
        Mode::Recycle => recycle_tree(path, true).map_err(|e| format!("回收失败，源文件保留：{e}"))?,
        Mode::Posix => match posix_tree(path, true) {
            Ok(r) => r,
            Err(e) => {
                notes.push(e);
                parallel_delete(path, cancel)?
            }
        },
        Mode::Parallel => parallel_delete(path, cancel)?,
        Mode::Legacy => {
            let started = std::time::Instant::now();
            let size = util::size_of(path, 60_000);
            std::fs::remove_dir_all(util::long_path(path)).map_err(|e| format!("删除失败：{e}"))?;
            PurgeReport {
                mode: "legacy".into(),
                files: size.files,
                dirs: size.dirs,
                bytes: size.bytes,
                recoverable: false,
                elapsed_ms: started.elapsed().as_millis() as u64,
                note: "remove_dir_all 单线程，只用于基准对照".into(),
                ..Default::default()
            }
        }
    };
    let mut report = report;
    if !notes.is_empty() {
        report.note = format!("{}{}", report.note, if report.note.is_empty() { "" } else { "；" });
        report.note.push_str(&notes.join("；"));
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_parse() {
        assert_eq!(Mode::parse("POSIX"), Some(Mode::Posix));
        // 用法提示里写着 parallel，解析器却不认，传进去静默落到 posix —— 2026-12-24 修
        assert_eq!(Mode::parse("parallel"), Some(Mode::Parallel));
        assert_eq!(Mode::parse("x"), None);
    }

    #[test]
    fn sid_is_readable() {
        let sid = current_sid();
        assert!(sid.is_none() || sid.unwrap().starts_with("S-1-"));
    }

    /// 整棵子树一次进回收站：真建、真删、按实际结果断言。
    ///
    /// 这条覆盖两个之前没测过的边界：**目录级删除**（不是逐件）与 **>260 字符长路径**。
    /// 现场造 8 层目录、总长超过 260，里面 3 个文件；`recycle_tree` 必须一次成功，
    /// 源目录消失，且报告的文件数不小于实建数——报少了就是账目不准。
    #[test]
    fn recycle_tree_handles_nested_and_overlong_paths() {
        use std::fs;
        let base = std::env::temp_dir().join(format!("dustless-tree-{}", std::process::id()));
        let mut deep = base.clone();
        for i in 0..12 {
            deep = deep.join(format!("d{depth}{:021}", depth = i));
        }
        assert!(
            deep.to_string_lossy().len() > 260,
            "夹具路径必须超过 260 字符，实际 {}",
            deep.to_string_lossy().len()
        );
        fs::create_dir_all(util::long_path(&deep)).expect("建深目录失败");
        for name in ["a.bin", "b.bin", "c.bin"] {
            fs::write(util::long_path(&deep.join(name)), vec![1u8; 1024]).expect("写夹具失败");
        }

        let report = recycle_tree(&base, true).expect("整树回收失败");
        assert!(!util::exists(&base), "回收后源目录必须消失");
        assert!(report.files >= 3, "报告文件数偏少：{}", report.files);
        // 口径：计数从子项开始走，根本身不计（12 层 → dirs = 12）。
        assert!(report.dirs >= 12, "报告目录数偏少：{}", report.dirs);
        assert_eq!(report.mode, "recycle");

        let _ = fs::remove_dir_all(util::long_path(&base));
    }
}
