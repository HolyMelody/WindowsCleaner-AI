// USN 增量：只处理「上次读完之后变过的那几条」。
//
// 记录的是 (JournalID, NextUsn)。JournalID 变了（日志被删/被重建）就说明账断了，
// 直接全量重读——不猜、不修补。
//
// 能增量处理：文件建/删/写/改名（改名靠 OpenFileById 拿新路径，再按路径找新父目录）。
// 处理不了：目录改名。那要把整棵子树的路径键全部重排，出错代价比省下的几秒大得多，
// 所以遇到目录改名一律退回全量（见 mod.rs 的 refresh）。

use std::ffi::c_void;

use crate::health::util;
use crate::move_engine2::index::{DirNode, FileNode};

#[link(name = "kernel32")]
extern "system" {
    fn CreateFileW(
        path: *const u16,
        access: u32,
        share: u32,
        security: *mut c_void,
        disposition: u32,
        flags: u32,
        template: *mut c_void,
    ) -> *mut c_void;
    fn DeviceIoControl(
        handle: *mut c_void,
        code: u32,
        inbuf: *mut c_void,
        inlen: u32,
        outbuf: *mut c_void,
        outlen: u32,
        returned: *mut u32,
        ov: *mut c_void,
    ) -> i32;
    fn OpenFileById(
        volume: *mut c_void,
        id: *mut FileIdDescriptor,
        access: u32,
        share: u32,
        security: *mut c_void,
        flags: u32,
    ) -> *mut c_void;
    fn GetFileInformationByHandleEx(
        handle: *mut c_void,
        class: u32,
        info: *mut c_void,
        len: u32,
    ) -> i32;
    fn GetFinalPathNameByHandleW(handle: *mut c_void, buf: *mut u16, len: u32, flags: u32) -> u32;
}

const GENERIC_READ: u32 = 0x8000_0000;
const FILE_SHARE_ALL: u32 = 0x7;
const OPEN_EXISTING: u32 = 3;
const FILE_READ_ATTRIBUTES: u32 = 0x80;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const FSCTL_QUERY_USN_JOURNAL: u32 = 0x0009_00F4;
const FSCTL_CREATE_USN_JOURNAL: u32 = 0x0009_00E7;
const FSCTL_READ_USN_JOURNAL: u32 = 0x0009_00BB;

const REASON_DATA_OVERWRITE: u32 = 0x1;
const REASON_DATA_EXTEND: u32 = 0x2;
const REASON_DATA_TRUNCATION: u32 = 0x4;
const REASON_FILE_CREATE: u32 = 0x100;
const REASON_FILE_DELETE: u32 = 0x200;
const REASON_RENAME_NEW: u32 = 0x2000;

#[derive(Debug, Clone, Default)]
pub struct Mark {
    pub journal_id: u64,
    pub next_usn: i64,
}

#[derive(Debug, Clone, Default)]
pub struct DeltaItem {
    pub frn: u64,
    pub parent: u64,
    pub reasons: u32,
    pub attrs: u32,
    pub name: String,
}

#[derive(Debug, Clone, Default)]
pub struct Delta {
    pub records: u64,
    pub need_full: bool,
    /// 里面出现了目录改名/移动：名字和父节点已经落到索引上，但 `by_path` 这张
    /// 全路径表还是旧键，必须整体重排一次（见 `rebuild_paths`）。
    pub repath: bool,
    pub mark: Mark,
    pub items: Vec<DeltaItem>,
    pub note: String,
}

#[derive(Debug, Clone, Default)]
pub struct Applied {
    pub mark: Mark,
    pub records: u64,
    pub total_bytes: u64,
    pub total_files: u64,
}

#[repr(C)]
#[derive(Default)]
struct UsnJournalData {
    journal_id: u64,
    first_usn: i64,
    next_usn: i64,
    max_usn: i64,
    maximum_size: u64,
    allocation_delta: u64,
    minimum_retention: u64,
}

#[repr(C, align(8))]
#[derive(Default)]
struct ReadUsnData {
    start_usn: i64,
    reason_mask: u32,
    return_only_on_close: u32,
    timeout: u64,
    bytes_to_wait: u64,
    journal_id: u64,
}

#[repr(C)]
struct FileIdDescriptor {
    ty: u32,
    _pad: u32,
    id: i64,
}

#[repr(C)]
#[derive(Default)]
struct FileStandardInfo {
    alloc: i64,
    eof: i64,
    links: u32,
    delete_pending: u8,
    directory: u8,
}

fn open_volume(letter: char) -> Result<*mut c_void, String> {
    let wide = util::wide(&format!("\\\\.\\{letter}:"));
    let h = unsafe {
        CreateFileW(
            wide.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_ALL,
            std::ptr::null_mut(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    };
    if h.is_null() || h as isize == -1 {
        return Err(format!("打不开卷：{}", std::io::Error::last_os_error()));
    }
    Ok(h)
}

fn query(handle: *mut c_void) -> Result<UsnJournalData, String> {
    let mut data = UsnJournalData::default();
    let mut got = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            handle,
            FSCTL_QUERY_USN_JOURNAL,
            std::ptr::null_mut(),
            0,
            &mut data as *mut _ as *mut c_void,
            std::mem::size_of::<UsnJournalData>() as u32,
            &mut got,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(format!("查询 USN 日志失败：{}", std::io::Error::last_os_error()));
    }
    Ok(data)
}

/// 建索引时记下起点。日志没开就尝试开一次（需要管理员），还不行返回 None。
pub fn begin(letter: char) -> Option<Mark> {
    let handle = open_volume(letter).ok()?;
    let mut data = match query(handle) {
        Ok(d) => d,
        Err(_) => {
            #[repr(C)]
            #[derive(Default)]
            struct CreateUsn {
                maximum_size: u64,
                allocation_delta: u64,
            }
            let mut arg = CreateUsn {
                maximum_size: 32 * 1024 * 1024,
                allocation_delta: 4 * 1024 * 1024,
            };
            let mut got = 0u32;
            let ok = unsafe {
                DeviceIoControl(
                    handle,
                    FSCTL_CREATE_USN_JOURNAL,
                    &mut arg as *mut _ as *mut c_void,
                    std::mem::size_of::<CreateUsn>() as u32,
                    std::ptr::null_mut(),
                    0,
                    &mut got,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                unsafe { util::close_handle(handle) };
                return None;
            }
            query(handle).ok()?
        }
    };
    unsafe { util::close_handle(handle) };
    Some(Mark { journal_id: data.journal_id, next_usn: data.next_usn })
}

fn parse_records(buf: &[u8], out: &mut Vec<DeltaItem>) -> (i64, u64) {
    let mut count = 0u64;
    if buf.len() < 8 {
        return (0, 0);
    }
    let next = i64::from_le_bytes(buf[0..8].try_into().unwrap_or([0u8; 8]));
    let mut off = 8usize;
    while off + 8 <= buf.len() {
        let len = u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]]) as usize;
        if len < 32 || off + len > buf.len() {
            break;
        }
        let major = u16::from_le_bytes([buf[off + 4], buf[off + 5]]);
        if major >= 2 {
            let frn = u64::from_le_bytes(buf[off + 8..off + 16].try_into().unwrap_or([0; 8]));
            let parent = u64::from_le_bytes(buf[off + 16..off + 24].try_into().unwrap_or([0; 8]));
            let reasons = u32::from_le_bytes(buf[off + 40..off + 44].try_into().unwrap_or([0; 4]));
            let attrs = u32::from_le_bytes(buf[off + 52..off + 56].try_into().unwrap_or([0; 4]));
            let nlen = u16::from_le_bytes([buf[off + 56], buf[off + 57]]) as usize;
            let noff = u16::from_le_bytes([buf[off + 58], buf[off + 59]]) as usize;
            let mut name = String::new();
            if noff + nlen * 2 <= len && nlen > 0 {
                let mut w = Vec::with_capacity(nlen);
                for i in 0..nlen {
                    w.push(u16::from_le_bytes([buf[off + noff + i * 2], buf[off + noff + i * 2 + 1]]));
                }
                name = String::from_utf16_lossy(&w);
            }
            out.push(DeltaItem { frn, parent, reasons, attrs, name });
            count += 1;
        }
        off += len;
    }
    (next, count)
}

/// 读「上次之后」的记录。返回的 need_full 为 true 表示这次不能增量。
pub fn read_since(letter: char, mark: &Mark) -> Result<Delta, String> {
    let handle = open_volume(letter)?;
    let result = (|| {
        let journal = query(handle)?;
        if journal.journal_id != mark.journal_id {
            return Ok(Delta {
                need_full: true,
                note: "USN 日志被重建过，账断了".into(),
                mark: Mark { journal_id: journal.journal_id, next_usn: journal.next_usn },
                ..Default::default()
            });
        }
        if mark.next_usn < journal.first_usn {
            return Ok(Delta {
                need_full: true,
                note: "起点早于日志保留区，增量接不上".into(),
                mark: Mark { journal_id: journal.journal_id, next_usn: journal.next_usn },
                ..Default::default()
            });
        }
        let mut items = Vec::new();
        let mut start = mark.next_usn;
        let mut next = start;
        let mut rounds = 0;
        let mut out = vec![0u8; 1024 * 1024];
        loop {
            rounds += 1;
            if rounds > 80 {
                // 一次变动太多（比如解压了几万个小文件），全量更划算
                return Ok(Delta {
                    need_full: true,
                    note: "变更过多，改走全量".into(),
                    mark: Mark { journal_id: journal.journal_id, next_usn: journal.next_usn },
                    ..Default::default()
                });
            }
            let mut arg = ReadUsnData {
                start_usn: start,
                reason_mask: 0xFFFF_FFFF,
                return_only_on_close: 0,
                timeout: 0,
                bytes_to_wait: 0,
                journal_id: journal.journal_id,
            };
            let mut got = 0u32;
            let ok = unsafe {
                DeviceIoControl(
                    handle,
                    FSCTL_READ_USN_JOURNAL,
                    &mut arg as *mut _ as *mut c_void,
                    std::mem::size_of::<ReadUsnData>() as u32,
                    out.as_mut_ptr() as *mut c_void,
                    out.len() as u32,
                    &mut got,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                return Err(format!("读 USN 失败：{}", std::io::Error::last_os_error()));
            }
            if got < 8 {
                break;
            }
            let buf = &out[..got as usize];
            let mut tmp = Vec::new();
            let (buf_next, count) = parse_records(buf, &mut tmp);
            next = buf_next;
            items.extend(tmp);
            if count == 0 || next <= start {
                break;
            }
            start = next;
            // 一次读到尾就够了：缓冲 1 MB，通常一轮到底
            if got as usize >= out.len() {
                continue;
            }
            break;
        }
        // 目录改名不再整份作废。C 盘那种一直在动的盘，扫描十几秒里几乎必然
        // 有一次目录改名——按老规矩一律退回全量，等于这块盘的 MFT 索引永远发不出来。
        // 现在的做法：改名落到节点上，扫完把 by_path 重排一遍（O(目录数)，C 盘 2 s 级），
        // 只有日志断档（JournalID 变了 / 读失败）才真的退回全量。
        let mut repath = false;
        let mut note = String::new();
        for it in items.iter() {
            if it.reasons & (0x1000 | 0x2000) != 0 && it.attrs & 0x10 != 0 {
                repath = true;
                note = "扫描期间有目录改名，已按新名字重排路径".into();
            }
        }
        Ok(Delta {
            records: items.len() as u64,
            need_full: false,
            repath,
            mark: Mark { journal_id: journal.journal_id, next_usn: next.max(mark.next_usn) },
            items,
            note,
        })
    })();
    unsafe { util::close_handle(handle) };
    result
}

fn open_by_id(volume: *mut c_void, frn: u64) -> Option<*mut c_void> {
    let mut d = FileIdDescriptor { ty: 0, _pad: 0, id: frn as i64 };
    let h = unsafe {
        OpenFileById(
            volume,
            &mut d as *mut _,
            FILE_READ_ATTRIBUTES,
            FILE_SHARE_ALL,
            std::ptr::null_mut(),
            FILE_FLAG_BACKUP_SEMANTICS,
        )
    };
    if h.is_null() || h as isize == -1 {
        None
    } else {
        Some(h)
    }
}

fn info_of(handle: *mut c_void) -> Option<(u64, bool)> {
    let mut info = FileStandardInfo::default();
    let ok = unsafe {
        GetFileInformationByHandleEx(
            handle,
            1, // FileStandardInfo
            &mut info as *mut _ as *mut c_void,
            std::mem::size_of::<FileStandardInfo>() as u32,
        )
    };
    if ok == 0 {
        return None;
    }
    let size = if info.eof > 0 { info.eof as u64 } else { 0 };
    Some((size, info.directory != 0))
}

fn path_of_handle(handle: *mut c_void) -> Option<String> {
    let mut buf = vec![0u16; 1024];
    let n = unsafe { GetFinalPathNameByHandleW(handle, buf.as_mut_ptr(), buf.len() as u32, 0) };
    if n == 0 || n as usize >= buf.len() {
        return None;
    }
    let text: String = buf[..n as usize]
        .iter()
        .map(|c| char::from_u32(*c as u32).unwrap_or('?'))
        .collect();
    let text = text.strip_prefix(r"\\?\").unwrap_or(&text).to_string();
    Some(text.replace('/', "\\").to_ascii_lowercase())
}

/// 把变化落到索引上。任何一条认不出就返回 Err，让调用方全量重读。
pub fn apply(letter: char, delta: Delta) -> Result<Applied, String> {
    crate::move_engine2::index::with_state(|m| {
        let idx = m.get_mut(&letter).ok_or("索引不在内存里")?;
        apply_to_index(letter, idx, delta)
    })
}

/// Apply to a private full-scan result before it is published in the shared state.
pub(super) fn apply_to_index(
    letter: char,
    idx: &mut crate::move_engine2::index::VolumeIndex,
    delta: Delta,
) -> Result<Applied, String> {
    let handle = open_volume(letter)?;
    let result = (|| {
        let mut total_bytes = 0u64;
        let mut total_files = 0u64;
        let mut repath = delta.repath;
            for item in delta.items.iter() {
                if item.reasons & REASON_FILE_DELETE != 0 {
                    remove_entry(idx, item.frn);
                    continue;
                }
                let is_dir_attr = item.attrs & 0x10 != 0;
                let known_file = idx.files.get(&item.frn).copied();
                let known_dir = idx.dirs.contains_key(&item.frn);
                if is_dir_attr && known_dir {
                    // 已知目录的改名 / 移动：就地更新名字与父节点，路径表最后统一重排。
                    // 子树的大小不受改名影响，一个字节都不用动。
                    if item.reasons & (0x1000 | 0x2000) != 0 {
                        let mut moved = false;
                        if let Some(node) = idx.dirs.get_mut(&item.frn) {
                            if !item.name.is_empty() && node.name != item.name {
                                node.name = item.name.clone();
                                moved = true;
                            }
                            if node.parent != item.parent {
                                node.parent = item.parent;
                                moved = true;
                            }
                        }
                        if moved {
                            repath = true;
                        }
                    }
                    continue;
                }
                if is_dir_attr && item.reasons & 0x100 != 0 {
                    // 新目录
                    let parent = resolve_parent(idx, item.parent, &item.name);
                    let depth = idx.dirs.get(&parent).map(|d| d.depth + 1).unwrap_or(1);
                    idx.dirs.insert(
                        item.frn,
                        DirNode {
                            parent,
                            name: item.name.clone(),
                            own: 0,
                            subtree: 0,
                            files: 0,
                            depth,
                        },
                    );
                    if let Some(path) = path_of_key(idx, item.frn) {
                        idx.by_path.insert(path, item.frn);
                    }
                    bump(idx, parent, 0, 0, 1);
                    continue;
                }
                if is_dir_attr {
                    continue;
                }
                let Some(h) = open_by_id(handle, item.frn) else {
                    // 打不开（已删除或没权限）：当删除处理，别让旧数一直挂着
                    remove_entry(idx, item.frn);
                    continue;
                };
                let (size, dir) = info_of(h).unwrap_or((0, false));
                let path = path_of_handle(h);
                unsafe { util::close_handle(h) };
                if dir {
                    continue;
                }
                let parent = match path.as_deref().and_then(|p| parent_key(p)) {
                    Some(key) => idx.by_path.get(&key).copied().unwrap_or(item.parent),
                    None => item.parent,
                };
                match known_file {
                    Some(old) if old.parent == parent => {
                        let delta_bytes = size as i64 - old.size as i64;
                        idx.files.insert(item.frn, FileNode { parent, size });
                        if delta_bytes != 0 {
                            bump(idx, parent, delta_bytes, 0, 0);
                        }
                    }
                    Some(old) => {
                        // 改名换了父目录：旧的整份减掉，新的整份加上
                        bump(idx, old.parent, -(old.size as i64), -1, 0);
                        idx.files.insert(item.frn, FileNode { parent, size });
                        bump(idx, parent, size as i64, 1, 0);
                    }
                    None => {
                        idx.files.insert(item.frn, FileNode { parent, size });
                        bump(idx, parent, size as i64, 1, 0);
                    }
                }
            }
            // 有目录改名：by_path 这张全路径表里还有旧键，整表重排一遍。
            // 目录数 40 万级也就 2 s 上下，比整盘重扫 10 s 便宜。
            if repath {
                rebuild_paths(idx);
            }
            if let Some(root) = idx.dirs.get(&5) {
                total_bytes = root.subtree;
                total_files = idx.files.len() as u64;
            }
            idx.stats.bytes = total_bytes;
            idx.stats.files = total_files;
            idx.stats.dirs = idx.dirs.len() as u64;
            idx.stats.entries = idx.stats.dirs + total_files;
            if repath {
                idx.stats.note = "扫描期间有目录改名，已按新名字重排路径".into();
            }
        Ok(Applied {
            mark: delta.mark.clone(),
            records: delta.records,
            total_bytes,
            total_files,
        })
    })();
    unsafe { util::close_handle(handle) };
    result
}

/// 按「父节点 + 名字」把全路径表整份重算，顺带把孳生出来的深度也修一遍。
/// 只在「扫描期间有目录改名」时走这条路；正常增量不需要。
fn rebuild_paths(idx: &mut crate::move_engine2::index::VolumeIndex) {
    let frns: Vec<u64> = idx.dirs.keys().copied().collect();
    let mut map = std::collections::HashMap::with_capacity(frns.len());
    let mut depths: Vec<(u64, u16)> = Vec::with_capacity(frns.len());
    for frn in frns {
        let mut parts: Vec<&str> = Vec::new();
        let mut cur = frn;
        let mut guard = 0u16;
        while cur != 5 && guard < 300 {
            let Some(node) = idx.dirs.get(&cur) else { break };
            if node.name.is_empty() {
                break;
            }
            parts.push(node.name.as_str());
            cur = node.parent;
            guard += 1;
        }
        if parts.is_empty() {
            continue;
        }
        let depth = guard;
        parts.reverse();
        map.insert(
            format!(
                "{}\\{}",
                idx.root.to_ascii_lowercase(),
                parts.join("\\").to_ascii_lowercase()
            ),
            frn,
        );
        depths.push((frn, depth));
    }
    idx.by_path = map;
    for (frn, depth) in depths {
        if let Some(node) = idx.dirs.get_mut(&frn) {
            node.depth = depth;
        }
    }
}

fn parent_key(path: &str) -> Option<String> {
    let p = path.trim_end_matches('\\');
    p.rfind('\\').map(|i| p[..i].to_string())
}

fn resolve_parent(idx: &crate::move_engine2::index::VolumeIndex, parent_frn: u64, _name: &str) -> u64 {
    if idx.dirs.contains_key(&parent_frn) {
        parent_frn
    } else {
        5
    }
}

fn path_of_key(idx: &crate::move_engine2::index::VolumeIndex, frn: u64) -> Option<String> {
    let mut parts = Vec::new();
    let mut cur = frn;
    let mut guard = 0;
    while cur != 5 && guard < 300 {
        let node = idx.dirs.get(&cur)?;
        if node.name.is_empty() {
            break;
        }
        parts.push(node.name.clone());
        cur = node.parent;
        guard += 1;
    }
    if parts.is_empty() {
        return None;
    }
    parts.reverse();
    Some(format!("{}\\{}", idx.root.to_ascii_lowercase(), parts.join("\\").to_ascii_lowercase()))
}

/// 沿父链把差值加上去：subtree 是查询口径，files 是文件计数。
fn bump(idx: &mut crate::move_engine2::index::VolumeIndex, mut parent: u64, dbytes: i64, dfiles: i64, ddirs: i64) {
    let mut guard = 0;
    loop {
        guard += 1;
        if guard > 300 {
            return;
        }
        let Some(node) = idx.dirs.get_mut(&parent) else { return };
        if dbytes >= 0 {
            node.subtree = node.subtree.saturating_add(dbytes as u64);
        } else {
            node.subtree = node.subtree.saturating_sub((-dbytes) as u64);
        }
        if dfiles >= 0 {
            node.files = node.files.saturating_add(dfiles as u32);
        } else {
            node.files = node.files.saturating_sub((-dfiles) as u32);
        }
        let _ = ddirs;
        if parent == 5 {
            return;
        }
        parent = node.parent;
    }
}

fn remove_entry(idx: &mut crate::move_engine2::index::VolumeIndex, frn: u64) {
    if let Some(f) = idx.files.remove(&frn) {
        bump(idx, f.parent, -(f.size as i64), -1, 0);
        return;
    }
    if let Some(d) = idx.dirs.remove(&frn) {
        let sub = d.subtree;
        let files = d.files as i64;
        let parent = d.parent;
        if let Some(path) = path_of_key(idx, frn) {
            idx.by_path.remove(&path);
        }
        bump(idx, parent, -(sub as i64), -files, -1);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn parent_key_works() {
        assert_eq!(super::parent_key(r"e:\a\b"), Some(r"e:\a".to_string()));
        assert_eq!(super::parent_key("e:"), None);
    }
}
