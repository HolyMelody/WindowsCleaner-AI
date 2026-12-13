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
}

const DELETE_ACCESS: u32 = 0x0001_0000;
const FILE_SHARE_ALL: u32 = 0x7;
const OPEN_EXISTING: u32 = 3;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const FILE_DISPOSITION_INFO_EX_CLASS: u32 = 21;
const DISPOSITION_DELETE: u32 = 0x1;
const DISPOSITION_POSIX: u32 = 0x2;
const DISPOSITION_IGNORE_READONLY: u32 = 0x10;
const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
const MOVEFILE_WRITE_THROUGH: u32 = 0x8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// 进回收站，可恢复
    Recycle,
    /// 直接删，不可恢复（POSIX 语义）
    Posix,
    /// 老路：remove_dir_all，只用来做基准对照
    Legacy,
}

impl Mode {
    pub fn text(&self) -> &'static str {
        match self {
            Mode::Recycle => "recycle",
            Mode::Posix => "posix",
            Mode::Legacy => "legacy",
        }
    }
    pub fn parse(text: &str) -> Option<Mode> {
        match text.to_ascii_lowercase().as_str() {
            "recycle" => Some(Mode::Recycle),
            "posix" => Some(Mode::Posix),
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

fn write_recycle_info(dir: &Path, name: &str, size: u64, original: &Path) -> Result<PathBuf, String> {
    // $I 版本 2：version(8) + size(8) + delete_time(8) + path_chars(4) + 路径(UTF-16，含结尾 NUL)
    //
    // 两个坑，都是实测踩出来的：
    //   1. 路径必须写成普通形式（E:\...），不能带 `\\?\` 前缀。带上以后 Explorer 解析不出来，
    //      条目在回收站里根本不显示，等于「删了但拿不回来」。
    //   2. 文件名必须是 `$I` + 与 `$R` 同名的后半段。写成 `$I$R...` 会让 Explorer 配不上对，
    //      同样不显示。
    let plain = original.to_string_lossy();
    let path_text = plain.strip_prefix(r"\\?\").unwrap_or(&plain).to_string();
    let mut units: Vec<u16> = path_text.encode_utf16().collect();
    if units.len() > 259 {
        return Err(format!(
            "路径超过 259 字符，回收站格式装不下，这条不进回收站：{}",
            path_text
        ));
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
    let info = dir.join(format!("$I{name}"));
    std::fs::write(util::long_path(&info), &data).map_err(|e| format!("写回收站 $I 失败（{}）：{e}", info.display()))?;
    Ok(info)
}

/// 整个目录一次 rename 进回收站。同卷才能这么做，跨卷这里直接拒绝。
pub fn recycle_tree(path: &Path, count_first: bool) -> Result<PurgeReport, String> {
    let started = std::time::Instant::now();
    // 扫描器交出来的路径带 \\?\ 前缀（canonicalize 的产物），volume_of 和 $I 都不认这个前缀。
    // 之前不清洗，worker 线程里调到这一步会得到「不在任何卷上」，整目录快路静默退回逐文件。
    let raw = path.to_string_lossy().into_owned();
    let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw).to_string();
    let path = Path::new(&stripped);
    let Some(volume) = util::volume_of(path) else {
        return Err("不在任何卷上".into());
    };
    let volume = volume.to_ascii_uppercase();
    let Some(bin) = recycle_dir(volume) else {
        return Err(format!(
            "回收站目录不存在或不可写（{volume}:\\$Recycle.Bin\\<SID>）。这条快路走不通，改用直接删或逐文件删。"
        ));
    };
    let name_src = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "dir".into());
    let (bytes, files, dirs) = if count_first {
        let size = util::size_of(path, 60_000);
        (size.bytes, size.files, size.dirs)
    } else {
        (0, 0, 0)
    };

    let mut name = format!("Dustless_{name_src}");
    let mut target = bin.join(format!("$R{name}"));
    let mut bump = 0;
    while util::exists(&target) {
        bump += 1;
        name = format!("Dustless_{name_src}_{bump}");
        target = bin.join(format!("$R{name}"));
        if bump > 50 {
            return Err("回收站里同名太多，换个策略".into());
        }
    }
    // $R 前缀是 Explorer 认的数据文件名；$I 与它同名，只换前缀
    let r_name = format!("$R{name}");
    let target = bin.join(&r_name);
    let info = write_recycle_info(&bin, &name, bytes, path)?;

    let moved = unsafe {
        MoveFileExW(
            util::wide(&util::long_path(path).to_string_lossy()).as_ptr(),
            util::wide(&util::long_path(&target).to_string_lossy()).as_ptr(),
            MOVEFILE_WRITE_THROUGH,
        )
    } != 0;
    if !moved {
        let err = std::io::Error::last_os_error();
        let _ = std::fs::remove_file(util::long_path(&info));
        return Err(format!("移进回收站失败（{err}）：{}", path.display()));
    }
    Ok(PurgeReport {
        mode: "recycle".into(),
        files,
        dirs,
        bytes,
        failed: Vec::new(),
        recoverable: true,
        where_to: target.to_string_lossy().into_owned(),
        elapsed_ms: started.elapsed().as_millis() as u64,
        note: "整目录一次 rename，没有逐文件 IO".into(),
        one_shot: true,
    })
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
                            match std::fs::remove_file(util::long_path(&p)) {
                                Ok(()) => {
                                    files.fetch_add(1, Ordering::Relaxed);
                                    bytes.fetch_add(size, Ordering::Relaxed);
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
    // 删不掉的文件留在原地，目录自然也删不掉：如实报，不装作删干净
    let exists = util::exists(path);
    if exists && fails.is_empty() {
        fails.push((path.display().to_string(), "目录仍在（可能有文件被占用）".into()));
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

/// 统一入口：按语义选路，快路失败自动退到并行删（并把这个事实写进 note）。
pub fn delete_tree(path: &Path, mode: Mode, cancel: Option<Arc<AtomicBool>>) -> Result<PurgeReport, String> {
    if !util::exists(path) {
        return Err(format!("不存在：{}", path.display()));
    }
    let mut notes: Vec<String> = Vec::new();
    let report = match mode {
        Mode::Recycle => match recycle_tree(path, true) {
            Ok(r) => r,
            Err(e) => {
                notes.push(e);
                parallel_delete(path, cancel)?
            }
        },
        Mode::Posix => match posix_tree(path, true) {
            Ok(r) => r,
            Err(e) => {
                notes.push(e);
                parallel_delete(path, cancel)?
            }
        },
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
        assert_eq!(Mode::parse("x"), None);
    }

    #[test]
    fn sid_is_readable() {
        let sid = current_sid();
        assert!(sid.is_none() || sid.unwrap().starts_with("S-1-"));
    }
}
