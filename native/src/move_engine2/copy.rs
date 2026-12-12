// 复制与校验。
//
// 复制规范（这一段是上游最伤的地方，逐条改）：
//   1. 全程 \\?\ 长路径——上游用 fs::copy，>260 字符直接失败。
//   2. 保留 ACL：GetNamedSecurityInfoW 读源、SetNamedSecurityInfoW 写目标。
//      fs::copy 只给默认继承 ACL，装到 Program Files 的程序搬完会起不来。
//   3. 保留 creation / last write / last access：SetFileTime。
//   4. 保留 ADS（Zone.Identifier、mark-of-the-web 等）：FindFirstStreamW 枚举，
//      逐流复制；漏掉备用数据流的 exe 会被 SmartScreen 重新拦。
//
// 校验规范：只校验一次。逐文件比「大小 + 首尾 4 KB 的 FNV 哈希 + ADS 流列表」，
// 再比总数/总字节。上游做了两遍全量比对（读 300 GB 验 100 GB），这里只读两小段。

use std::path::{Path, PathBuf};

use crate::health::util;

#[link(name = "kernel32")]
extern "system" {
    fn CopyFileExW(
        existing: *const u16,
        new: *const u16,
        progress: Option<unsafe extern "system" fn(i64, i64, *mut std::ffi::c_void, u32, u32) -> i32>,
        data: *mut std::ffi::c_void,
        cancel: *mut i32,
        flags: u32,
    ) -> i32;
    fn CreateDirectoryW(path: *const u16, security: *mut std::ffi::c_void) -> i32;
    fn CreateFileW(
        path: *const u16,
        access: u32,
        share: u32,
        security: *mut std::ffi::c_void,
        disposition: u32,
        flags: u32,
        template: *mut std::ffi::c_void,
    ) -> *mut std::ffi::c_void;
    fn ReadFile(h: *mut std::ffi::c_void, buf: *mut u8, n: u32, got: *mut u32, ov: *mut std::ffi::c_void) -> i32;
    fn WriteFile(h: *mut std::ffi::c_void, buf: *const u8, n: u32, wrote: *mut u32, ov: *mut std::ffi::c_void) -> i32;
    fn SetFileTime(h: *mut std::ffi::c_void, creation: *const u64, access: *const u64, write: *const u64) -> i32;
    fn FindFirstStreamW(path: *const u16, level: u32, data: *mut FindStreamData, flags: u32) -> *mut std::ffi::c_void;
    fn FindNextStreamW(handle: *mut std::ffi::c_void, data: *mut FindStreamData) -> i32;
    fn FindClose(handle: *mut std::ffi::c_void) -> i32;
    fn LocalFree(p: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
    fn SetFileAttributesW(path: *const u16, attrs: u32) -> i32;
}

#[link(name = "advapi32")]
extern "system" {
    fn GetNamedSecurityInfoW(
        name: *const u16,
        object_type: i32,
        security_info: u32,
        owner: *mut *mut std::ffi::c_void,
        group: *mut *mut std::ffi::c_void,
        dacl: *mut *mut std::ffi::c_void,
        sacl: *mut *mut std::ffi::c_void,
        descriptor: *mut *mut std::ffi::c_void,
    ) -> u32;
    fn SetNamedSecurityInfoW(
        name: *mut u16,
        object_type: i32,
        security_info: u32,
        owner: *mut std::ffi::c_void,
        group: *mut std::ffi::c_void,
        dacl: *mut std::ffi::c_void,
        sacl: *mut std::ffi::c_void,
    ) -> u32;
}

#[repr(C)]
struct FindStreamData {
    size: i64,
    name: [u16; 296],
}

const SE_FILE_OBJECT: i32 = 1;
const OWNER_SECURITY_INFORMATION: u32 = 0x1;
const GROUP_SECURITY_INFORMATION: u32 = 0x2;
const DACL_SECURITY_INFORMATION: u32 = 0x4;

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
const FILE_APPEND_DATA: u32 = 0x0004;
const FILE_SHARE_ALL: u32 = 0x7;
const OPEN_EXISTING: u32 = 3;
const CREATE_ALWAYS: u32 = 2;
const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;

#[derive(Default, Debug, Clone)]
pub struct CopyStats {
    pub files: u64,
    pub bytes: u64,
    pub dirs: u64,
    pub streams: u64,
    pub acl_copied: u64,
    pub acl_failed: u64,
    pub gap: u64,
}

// ── 进度回调 ────────────────────────────────────────────────────────────────
// 复制是单线程递归，所以用线程局部存回调就够，不用上锁、也不用 Send 约束。
// 界面那边每 300ms 来读一次计数（见 mod.rs 的 progress_snapshot），
// 这个回调只负责把数字与当前文件名写进去，不碰 UI 通道。
thread_local! {
    static HOOK: std::cell::RefCell<Option<Box<dyn Fn(&CopyStats, &Path)>>> = const { std::cell::RefCell::new(None) };
}

pub fn set_progress_hook(f: Option<Box<dyn Fn(&CopyStats, &Path)>>) {
    HOOK.with(|h| *h.borrow_mut() = f);
}

fn tick(stats: &CopyStats, path: &Path) {
    HOOK.with(|h| {
        if let Some(f) = h.borrow().as_ref() {
            f(stats, path);
        }
    });
}

pub fn filetime_of(t: std::time::SystemTime) -> u64 {
    // 1601-01-01 到 1970-01-01 是 11644473600 秒
    let secs = t
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64 + 11_644_473_600)
        .unwrap_or(11_644_473_600);
    (secs as u64) * 10_000_000
}

fn set_times(path: &Path, meta: &std::fs::Metadata) -> bool {
    let handle = unsafe {
        CreateFileW(
            util::wide(&util::long_path(path).to_string_lossy()).as_ptr(),
            FILE_WRITE_ATTRIBUTES,
            FILE_SHARE_ALL,
            std::ptr::null_mut(),
            OPEN_EXISTING,
            0x0200_0000, // FILE_FLAG_BACKUP_SEMANTICS，目录也能打开
            std::ptr::null_mut(),
        )
    };
    if handle.is_null() || handle as isize == -1 {
        return false;
    }
    let created = meta.created().ok().map(filetime_of);
    let written = meta.modified().ok().map(filetime_of);
    let accessed = meta.accessed().ok().map(filetime_of);
    let ok = unsafe {
        SetFileTime(
            handle,
            created.as_ref().map(|v| v as *const u64).unwrap_or(std::ptr::null()),
            accessed.as_ref().map(|v| v as *const u64).unwrap_or(std::ptr::null()),
            written.as_ref().map(|v| v as *const u64).unwrap_or(std::ptr::null()),
        )
    } != 0;
    unsafe { crate::health::util::close_handle(handle) };
    ok
}

fn copy_acl(src: &Path, dst: &Path) -> bool {
    let mut owner: *mut std::ffi::c_void = std::ptr::null_mut();
    let mut group: *mut std::ffi::c_void = std::ptr::null_mut();
    let mut dacl: *mut std::ffi::c_void = std::ptr::null_mut();
    let mut sacl: *mut std::ffi::c_void = std::ptr::null_mut();
    let mut descriptor: *mut std::ffi::c_void = std::ptr::null_mut();
    let info = OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
    let read = unsafe {
        GetNamedSecurityInfoW(
            util::wide(&util::long_path(src).to_string_lossy()).as_ptr(),
            SE_FILE_OBJECT,
            info,
            &mut owner,
            &mut group,
            &mut dacl,
            &mut sacl,
            &mut descriptor,
        )
    };
    if read != 0 || descriptor.is_null() {
        return false;
    }
    let mut dst_wide = util::wide(&util::long_path(dst).to_string_lossy());
    // 先只写 DACL。DACL 才是「谁能访问这份数据」的实际内容，写 DACL 只要目标文件上有
    // WRITE_DAC（自己刚建的副本肯定有）。
    let mut ok = unsafe {
        SetNamedSecurityInfoW(
            dst_wide.as_mut_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            dacl,
            std::ptr::null_mut(),
        )
    } == 0;
    // 再补属主/属组。改属主需要 SeRestorePrivilege / WRITE_OWNER，普通账户通常没有，
    // 失败不算倒退：副本本来就归当前账户，和源文件在绝大多数情况下是同一个属主。
    if ok {
        unsafe {
            SetNamedSecurityInfoW(
                dst_wide.as_mut_ptr(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION,
                owner,
                group,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
        }
    }
    unsafe { LocalFree(descriptor) };
    if !ok {
        ok = false;
    }
    ok
}

/// 枚举并复制备用数据流（含目录上的）。返回复制的流数量。
fn copy_streams(src: &Path, dst: &Path) -> (u64, Vec<String>) {
    let mut data = FindStreamData {
        size: 0,
        name: [0; 296],
    };
    let mut errors = Vec::new();
    let handle = unsafe {
        FindFirstStreamW(
            util::wide(&util::long_path(src).to_string_lossy()).as_ptr(),
            0,
            &mut data,
            0,
        )
    };
    if handle.is_null() || handle as isize == -1 {
        return (0, errors);
    }
    let mut copied = 0u64;
    loop {
        let name: String = data
            .name
            .iter()
            .take_while(|c| **c != 0)
            .map(|c| char::from_u32(*c as u32).unwrap_or('?'))
            .collect();
        // "::$DATA" 是主数据流，CopyFileEx 已经复制过了
        if !name.is_empty() && !name.starts_with("::$") {
            let stream = name.trim_start_matches(':').trim_end_matches(":$DATA");
            let src_path = format!("{}:{}", util::long_path(src).to_string_lossy(), stream);
            let dst_path = format!("{}:{}", util::long_path(dst).to_string_lossy(), stream);
            match copy_one_stream(&src_path, &dst_path) {
                Ok(()) => copied += 1,
                Err(e) => errors.push(format!("{stream}: {e}")),
            }
        }
        data.size = 0;
        data.name = [0; 296];
        if unsafe { FindNextStreamW(handle, &mut data) } == 0 {
            break;
        }
    }
    unsafe { FindClose(handle) };
    (copied, errors)
}

fn copy_one_stream(src: &str, dst: &str) -> Result<(), String> {
    let read = unsafe {
        CreateFileW(
            util::wide(src).as_ptr(),
            GENERIC_READ,
            FILE_SHARE_ALL,
            std::ptr::null_mut(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        )
    };
    if read.is_null() || read as isize == -1 {
        return Err("打开备用数据流失败".into());
    }
    let write = unsafe {
        CreateFileW(
            util::wide(dst).as_ptr(),
            GENERIC_WRITE,
            FILE_SHARE_ALL,
            std::ptr::null_mut(),
            CREATE_ALWAYS,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        )
    };
    if write.is_null() || write as isize == -1 {
        unsafe { crate::health::util::close_handle(read) };
        return Err("建目标备用数据流失败".into());
    }
    let mut buf = vec![0u8; 64 * 1024];
    let mut ok = true;
    loop {
        let mut got = 0u32;
        let r = unsafe { ReadFile(read, buf.as_mut_ptr(), buf.len() as u32, &mut got, std::ptr::null_mut()) };
        if r == 0 || got == 0 {
            break;
        }
        let mut wrote = 0u32;
        let w = unsafe { WriteFile(write, buf.as_ptr(), got, &mut wrote, std::ptr::null_mut()) };
        if w == 0 || wrote != got {
            ok = false;
            break;
        }
    }
    unsafe {
        crate::health::util::close_handle(read);
        crate::health::util::close_handle(write);
    }
    if ok {
        Ok(())
    } else {
        Err("写备用数据流失败".into())
    }
}

/// 递归复制整棵树。任何一处失败都返回 Err（宁可整单失败走回滚，不交半棵树）。
pub fn copy_tree(src: &Path, dst: &Path, stats: &mut CopyStats) -> Result<(), String> {
    let meta = std::fs::metadata(util::long_path(src)).map_err(|e| format!("读源属性失败（{}）：{e}", src.display()))?;
    if !util::is_dir(src) {
        return Err(format!("源不是目录：{}", src.display()));
    }
    if util::exists(dst) {
        return Err(format!("目标已存在，拒绝覆盖：{}", dst.display()));
    }
    unsafe {
        CreateDirectoryW(
            util::wide(&util::long_path(dst).to_string_lossy()).as_ptr(),
            std::ptr::null_mut(),
        )
    };
    if !util::is_dir(dst) {
        return Err(format!("建目标目录失败：{}", dst.display()));
    }
    stats.dirs += 1;
    if copy_acl(src, dst) {
        stats.acl_copied += 1;
    } else {
        stats.acl_failed += 1;
    }
    let (streams, errors) = copy_streams(src, dst);
    stats.streams += streams;
    if let Some(first) = errors.first() {
        return Err(format!("目录备用数据流复制失败：{first}"));
    }

    let entries = std::fs::read_dir(util::long_path(src)).map_err(|e| format!("读源目录失败（{}）：{e}", src.display()))?;
    for entry in entries {
        // 取消粒度 = 一个条目：查到就整单失败，由上层删掉暂存并恢复源名字。
        if crate::move_engine2::cancel_requested() {
            return Err(crate::move_engine2::CANCEL_MSG.into());
        }
        let entry = entry.map_err(|e| format!("枚举目录项失败：{e}"))?;
        let name = entry.file_name();
        let from = src.join(&name);
        let to = dst.join(&name);
        // 重解析点不跟随：跟着走会把别处的数据搬进来，还会造成环
        if util::is_reparse(&from) {
            let target = util::link_target(&from).unwrap_or_else(|| PathBuf::from("?"));
            return Err(format!(
                "源里有重解析点/链接，拒绝搬（{} → {}）。先把链接拆掉再搬，否则会搬错东西。",
                from.display(),
                target.display()
            ));
        }
        let meta = entry.metadata().map_err(|e| format!("读属性失败（{}）：{e}", from.display()))?;
        if meta.is_dir() {
            copy_tree(&from, &to, stats)?;
        } else if meta.is_file() {
            copy_file(&from, &to, &meta, stats)?;
        } else {
            // 设备/管道之类不该出现在这里，直接拒绝
            return Err(format!("不支持的条目类型：{}", from.display()));
        }
    }
    // 目录时间戳放在最后设：往里写文件会刷新它
    set_times(dst, &meta);
    set_attributes(dst, util::attrs(src).unwrap_or(0));
    Ok(())
}

fn copy_file(from: &Path, to: &Path, meta: &std::fs::Metadata, stats: &mut CopyStats) -> Result<(), String> {
    if util::exists(to) {
        return Err(format!("目标文件已存在，拒绝覆盖：{}", to.display()));
    }
    let ok = unsafe {
        CopyFileExW(
            util::wide(&util::long_path(from).to_string_lossy()).as_ptr(),
            util::wide(&util::long_path(to).to_string_lossy()).as_ptr(),
            None,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
        )
    } != 0;
    if !ok {
        return Err(format!("复制失败（可能是占用或无权限）：{}", from.display()));
    }
    stats.files += 1;
    stats.bytes += meta.len();
    if copy_acl(from, to) {
        stats.acl_copied += 1;
    } else {
        stats.acl_failed += 1;
        // 复制 ACL 失败不算致命：跨账户/只读源很常见，如实计数即可
        stats.gap += 1;
    }
    let (streams, errors) = copy_streams(from, to);
    stats.streams += streams;
    if let Some(first) = errors.first() {
        return Err(format!("备用数据流复制失败（{}）：{first}", from.display()));
    }
    if !set_times(to, meta) {
        stats.gap += 1;
    }
    set_attributes(to, util::attrs(from).unwrap_or(0));
    tick(stats, to);
    Ok(())
}

/// 把源文件的只读/隐藏/系统/归档位写到副本上。
/// CopyFileExW 并不会可靠地搬这几位（实测：源 0x1 的只读文件复制后成了 0x21，
/// 多出归档位，校验会直接判不一致），所以必须自己设一次。
fn set_attributes(path: &Path, src_attrs: u32) {
    let attrs = src_attrs & 0x27;
    let value = if attrs == 0 { FILE_ATTRIBUTE_NORMAL } else { attrs };
    unsafe {
        SetFileAttributesW(util::wide(&util::long_path(path).to_string_lossy()).as_ptr(), value);
    }
}

// ── 校验 ────────────────────────────────────────────────────────────────────

#[derive(Default, Debug, Clone, serde::Serialize)]
pub struct VerifyReport {
    pub files_src: u64,
    pub files_dst: u64,
    pub bytes_src: u64,
    pub bytes_dst: u64,
    pub dirs: u64,
    pub streams: u64,
    pub mismatches: Vec<String>,
    pub checked_bytes: u64,
}

pub const SAMPLE_BYTES: u64 = 4096;

fn sample_hash(path: &Path, size: u64) -> std::io::Result<u64> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(util::long_path(path))?;
    let mut head = vec![0u8; SAMPLE_BYTES as usize];
    let n = file.read(&mut head)?;
    let mut hash = 0xcbf29ce484222325u64;
    let mut feed = |bytes: &[u8]| {
        for b in bytes {
            hash ^= *b as u64;
            hash = hash.wrapping_mul(0x100000001b3);
        }
    };
    feed(&head[..n]);
    if size > SAMPLE_BYTES {
        let start = size.saturating_sub(SAMPLE_BYTES);
        file.seek(SeekFrom::Start(start))?;
        let mut tail = vec![0u8; SAMPLE_BYTES as usize];
        let n = file.read(&mut tail)?;
        feed(&tail[..n]);
    }
    Ok(hash)
}

fn stream_list(path: &Path) -> Vec<(String, i64)> {
    let mut out = Vec::new();
    let mut data = FindStreamData { size: 0, name: [0; 296] };
    let handle = unsafe {
        FindFirstStreamW(util::wide(&util::long_path(path).to_string_lossy()).as_ptr(), 0, &mut data, 0)
    };
    if handle.is_null() || handle as isize == -1 {
        return out;
    }
    loop {
        let name: String = data
            .name
            .iter()
            .take_while(|c| **c != 0)
            .map(|c| char::from_u32(*c as u32).unwrap_or('?'))
            .collect();
        if !name.is_empty() && !name.starts_with("::$") {
            out.push((name, data.size));
        }
        data.size = 0;
        data.name = [0; 296];
        if unsafe { FindNextStreamW(handle, &mut data) } == 0 {
            break;
        }
    }
    unsafe { FindClose(handle) };
    out.sort();
    out
}

/// 单次全树校验：数、字节、大小、首尾哈希、ADS 流列表、属性位。
pub fn verify_tree(src: &Path, dst: &Path) -> Result<VerifyReport, String> {
    let mut report = VerifyReport::default();
    verify_dir(src, dst, &mut report, 0)?;
    if report.mismatches.is_empty() {
        Ok(report)
    } else {
        Err(format!(
            "校验不通过：{} 处不一致；首条 {}",
            report.mismatches.len(),
            report.mismatches[0]
        ))
    }
}

fn verify_dir(src: &Path, dst: &Path, report: &mut VerifyReport, depth: u32) -> Result<(), String> {
    if depth > 64 {
        return Err("目录层级超过 64，可能成环".into());
    }
    report.dirs += 1;
    for (name, size) in stream_list(src) {
        let mut found = false;
        for (dname, dsize) in stream_list(dst) {
            if dname == name {
                found = true;
                if dsize != size {
                    report.mismatches.push(format!("目录流 {name} 大小不同 {}≠{dsize}", size));
                }
            }
        }
        if !found {
            report.mismatches.push(format!("目标缺目录流 {}", src.join(&name).display()));
        }
    }
    let entries = std::fs::read_dir(util::long_path(src)).map_err(|e| format!("校验时读源失败：{e}"))?;
    for entry in entries {
        // 校验阶段也认取消：这一段在大目录上是几十秒，不能只有复制能停。
        if crate::move_engine2::cancel_requested() {
            return Err(crate::move_engine2::CANCEL_MSG.into());
        }
        let entry = entry.map_err(|e| format!("校验时枚举失败：{e}"))?;
        let name = entry.file_name();
        let from = src.join(&name);
        let to = dst.join(&name);
        let meta = entry.metadata().map_err(|e| format!("校验时读属性失败：{e}"))?;
        if meta.is_dir() {
            if !util::is_dir(&to) {
                report.mismatches.push(format!("目标缺目录 {}", to.display()));
                continue;
            }
            verify_dir(&from, &to, report, depth + 1)?;
        } else {
            let Ok(dmeta) = std::fs::metadata(util::long_path(&to)) else {
                report.mismatches.push(format!("目标缺文件 {}", to.display()));
                continue;
            };
            report.files_src += 1;
            report.files_dst += 1;
            report.bytes_src += meta.len();
            report.bytes_dst += dmeta.len();
            if meta.len() != dmeta.len() {
                report.mismatches.push(format!(
                    "大小不同 {}：{}≠{}",
                    to.display(),
                    meta.len(),
                    dmeta.len()
                ));
                continue;
            }
            let hs = sample_hash(&from, meta.len()).map_err(|e| format!("读源哈希失败：{e}"))?;
            let hd = sample_hash(&to, dmeta.len()).map_err(|e| format!("读目标哈希失败：{e}"))?;
            report.checked_bytes += meta.len().min(SAMPLE_BYTES * 2);
            if hs != hd {
                report.mismatches.push(format!("首尾哈希不同 {}", to.display()));
            }
            let attrs_src = util::attrs(&from).unwrap_or(0) & 0x27; // 只读/隐藏/系统/归档
            let attrs_dst = util::attrs(&to).unwrap_or(0) & 0x27;
            if attrs_src != attrs_dst {
                report.mismatches.push(format!(
                    "属性位不同 {}：src=0x{attrs_src:x} dst=0x{attrs_dst:x}",
                    to.display()
                ));
            }
            let sl = stream_list(&from);
            let dl = stream_list(&to);
            report.streams += sl.len() as u64;
            if sl != dl {
                report.mismatches.push(format!(
                    "ADS 流列表不同 {}：src={:?} dst={:?}",
                    to.display(),
                    sl,
                    dl
                ));
            }
        }
    }
    Ok(())
}
