// 直接读 \$MFT。
//
// 为什么可行：NTFS 的 \$MFT 是一串定长记录，每条记录里有 \$FILE_NAME（父目录 + 名字）
// 和 \$DATA（大小），读完整个 \$MFT 就等于拿到了全盘的「谁在谁下面、多大」。
// WizTree / Everything 都是这条路。全程只读卷句柄：不写、不锁、不改属性，
// 卷被别的程序独占时会读失败，那就退回遍历（见 mod.rs），不是报错退出。
//
// 只取两类属性：
//   \$FILE_NAME(0x30)：parent ref、名字、namespace（Win32 / DOS 双名要去重）
//   \$DATA(0x80)：无名流的逻辑大小（含压缩/稀疏文件的逻辑值，和资源管理器「大小」一列同口径）
//
// 记录条数多时逐个解析要避免分配：复用一块 record_size 的缓冲，只对拷进来的那条做 fixup。

use crate::health::util;
use crate::move_engine2::index::{Agg, DirNode, FileNode, IndexStats, Mode, VolumeIndex};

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
    fn DeviceIoControl(
        handle: *mut std::ffi::c_void,
        code: u32,
        inbuf: *mut std::ffi::c_void,
        inlen: u32,
        outbuf: *mut std::ffi::c_void,
        outlen: u32,
        returned: *mut u32,
        overlapped: *mut std::ffi::c_void,
    ) -> i32;
    fn SetFilePointerEx(
        handle: *mut std::ffi::c_void,
        distance: i64,
        new_pos: *mut i64,
        method: u32,
    ) -> i32;
    fn ReadFile(
        handle: *mut std::ffi::c_void,
        buf: *mut u8,
        n: u32,
        got: *mut u32,
        ov: *mut std::ffi::c_void,
    ) -> i32;
    fn GetVolumeInformationW(
        root: *const u16,
        label: *mut u16,
        label_len: u32,
        serial: *mut u32,
        max_component: *mut u32,
        flags: *mut u32,
        fs_name: *mut u16,
        fs_name_len: u32,
    ) -> i32;
}

const GENERIC_READ: u32 = 0x8000_0000;
const FILE_SHARE_ALL: u32 = 0x7;
const OPEN_EXISTING: u32 = 3;
const FILE_BEGIN: u32 = 0;
const FSCTL_GET_NTFS_VOLUME_DATA: u32 = 0x0009_0064;
const ATTR_IN_USE: u16 = 0x1;
const ATTR_DIR: u16 = 0x2;

const CHUNK: usize = 8 * 1024 * 1024;

#[repr(C)]
#[derive(Default)]
struct NtfsVolumeData {
    serial: i64,
    sectors: i64,
    total_clusters: i64,
    free_clusters: i64,
    total_reserved: i64,
    bytes_per_sector: u32,
    bytes_per_cluster: u32,
    bytes_per_record: u32,
    clusters_per_record: u32,
    mft_valid_len: i64,
    mft_start_lcn: i64,
    mft2_start_lcn: i64,
    mft_zone_start: i64,
    mft_zone_end: i64,
}

fn rd_u16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn rd_u32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
fn rd_u64(b: &[u8], o: usize) -> u64 {
    let mut a = [0u8; 8];
    a.copy_from_slice(&b[o..o + 8]);
    u64::from_le_bytes(a)
}

fn open_volume(letter: char) -> Result<*mut std::ffi::c_void, String> {
    let path = format!("\\\\.\\{letter}:");
    let wide = util::wide(&path);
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
        let err = std::io::Error::last_os_error();
        return Err(format!(
            "打不开卷句柄（{err}）——读 $MFT 需要管理员，普通账户会走遍历"
        ));
    }
    Ok(h)
}

pub fn volume_serial(letter: char) -> Option<u32> {
    let root = format!("{letter}:\\");
    let wide = util::wide(&root);
    let mut serial = 0u32;
    let mut flags = 0u32;
    let ok = unsafe {
        GetVolumeInformationW(
            wide.as_ptr(),
            std::ptr::null_mut(),
            0,
            &mut serial,
            std::ptr::null_mut(),
            &mut flags,
            std::ptr::null_mut(),
            0,
        )
    };
    if ok != 0 { Some(serial) } else { None }
}

/// 一次读完一个卷的 MFT，返回填好的索引。
pub fn read_volume(letter: char, root: &str) -> Result<VolumeIndex, String> {
    let handle = open_volume(letter)?;
    let result = read_with_handle(letter, root, handle);
    unsafe { util::close_handle(handle) };
    result
}

fn read_with_handle(letter: char, root: &str, handle: *mut std::ffi::c_void) -> Result<VolumeIndex, String> {
    let mut vd = NtfsVolumeData::default();
    let mut got = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            handle,
            FSCTL_GET_NTFS_VOLUME_DATA,
            std::ptr::null_mut(),
            0,
            &mut vd as *mut _ as *mut std::ffi::c_void,
            std::mem::size_of::<NtfsVolumeData>() as u32,
            &mut got,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(format!("FSCTL_GET_NTFS_VOLUME_DATA 失败：{}", std::io::Error::last_os_error()));
    }
    let rec_size = vd.bytes_per_record as usize;
    let cluster = vd.bytes_per_cluster as usize;
    if rec_size < 512 || rec_size > 65536 {
        return Err(format!("不认识的 MFT 记录长度：{rec_size}"));
    }
    if vd.mft_valid_len <= 0 {
        return Err("MFT 长度异常".into());
    }
    let start = vd.mft_start_lcn as usize * cluster;
    let total = (vd.mft_valid_len as usize).min(4 * 1024 * 1024 * 1024);

    let mut idx = VolumeIndex {
        mode: Mode::Mft,
        root: root.to_string(),
        ..Default::default()
    };
    idx.stats.mode = "index";

    let mut dirs: std::collections::HashMap<u64, DirNode> = std::collections::HashMap::new();
    let mut files: std::collections::HashMap<u64, FileNode> = std::collections::HashMap::new();
    // 父 → 子目录（只存目录之间，1M 文件不占这块）
    let mut children: std::collections::HashMap<u64, Vec<u64>> = std::collections::HashMap::new();

    let mut chunk = vec![0u8; CHUNK];
    let mut rec = vec![0u8; rec_size];
    let mut pos = 0usize;
    let mut bad = 0u64;
    let mut parsed = 0u64;
    let mut in_use = 0u64;

    while pos < total {
        let want = CHUNK.min(total - pos);
        let mut moved: i64 = 0;
        let ok = unsafe {
            SetFilePointerEx(handle, (start + pos) as i64, &mut moved, FILE_BEGIN)
        };
        if ok == 0 {
            bad += 1;
            break;
        }
        let mut read = 0u32;
        let ok = unsafe { ReadFile(handle, chunk.as_mut_ptr(), want as u32, &mut read, std::ptr::null_mut()) };
        if ok == 0 || read == 0 {
            // MFT 不连续或卷被独占：这一块读不到，后面的别猜
            bad += 1;
            break;
        }
        let filled = read as usize;
        let mut off = 0usize;
        while off + rec_size <= filled {
            rec.copy_from_slice(&chunk[off..off + rec_size]);
            off += rec_size;
            parsed += 1;
            match parse_record(&mut rec) {
                Some(p) => {
                    if !p.in_use {
                        continue;
                    }
                    in_use += 1;
                    if p.is_dir {
                        dirs.insert(
                            p.frn,
                            DirNode {
                                parent: p.parent,
                                name: p.name,
                                own: 0,
                                subtree: 0,
                                files: 0,
                                depth: 0,
                            },
                        );
                    } else {
                        files.insert(p.frn, FileNode { parent: p.parent, size: p.size });
                    }
                }
                None => bad += 1,
            }
        }
        pos += filled;
        if filled < want {
            break;
        }
    }

    if parsed == 0 {
        return Err("一条 MFT 记录都没读到".into());
    }
    let ratio = in_use as f64 / parsed as f64;
    if in_use < 16 || ratio < 0.30 {
        return Err(format!(
            "MFT 解析覆盖太低（读到 {parsed} 条、认出 {in_use} 条，{:.0}%），判定为不连续",
            ratio * 100.0
        ));
    }

    // 文件大小并进父目录；父目录不在表里（孤儿）就记一笔，不硬塞
    let mut orphans = 0u64;
    for f in files.values() {
        match dirs.get_mut(&f.parent) {
            Some(d) => {
                d.own += f.size;
                d.files += 1;
            }
            None => orphans += 1,
        }
    }
    for (frn, d) in dirs.iter() {
        if *frn != 5 {
            if let Some(parent) = dirs.get(&d.parent) {
                let _ = parent;
                children.entry(d.parent).or_default().push(*frn);
            }
        }
    }

    // 从根（记录号 5）往下走，边算路径边记深度
    let root_frn = if dirs.contains_key(&5) {
        5u64
    } else {
        // 根记录缺失时，找没有父的目录当根
        *dirs.keys().next().ok_or("MFT 里没有目录")?
    };
    if let Some(d) = dirs.get_mut(&root_frn) {
        d.depth = 0;
        d.name = String::new();
    }
    let mut stack: Vec<u64> = vec![root_frn];
    let mut paths: std::collections::HashMap<u64, String> = std::collections::HashMap::new();
    paths.insert(root_frn, root.to_string());
    let mut reachable = 0u64;
    while let Some(frn) = stack.pop() {
        let path = paths.get(&frn).cloned().unwrap_or_default();
        let depth = dirs.get(&frn).map(|d| d.depth).unwrap_or(0);
        if depth > 255 {
            continue;
        }
        reachable += 1;
        if let Some(kids) = children.get(&frn) {
            for kid in kids {
                let name = dirs.get(kid).map(|d| d.name.clone()).unwrap_or_default();
                let child_path = crate::move_engine2::index::key_join(&path, &name);
                if let Some(d) = dirs.get_mut(kid) {
                    d.depth = depth + 1;
                }
                paths.insert(*kid, child_path);
                stack.push(*kid);
            }
        }
    }

    // 子树求和：深度大的先算，把自己的子树加给父
    for (_, d) in dirs.iter_mut() {
        if !paths.contains_key(&(d.parent)) && d.depth != 0 {
            // 够不着的目录（父链断了）自成一根，不参与总量
        }
        d.subtree = d.own;
    }
    let mut order: Vec<(u16, u64)> = paths.iter().map(|(frn, p)| (dirs.get(frn).map(|d| d.depth).unwrap_or(0), *frn)).collect();
    order.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, frn) in order {
        let (parent, sub) = match dirs.get(&frn) {
            Some(d) => (d.parent, d.subtree),
            None => continue,
        };
        if frn == root_frn {
            continue;
        }
        if let Some(p) = dirs.get_mut(&parent) {
            p.subtree += sub;
        }
    }

    // 路径表：备份查询用的键。内存超预算就整块丢掉，查询退回遍历（不崩）
    let mut path_bytes = 0u64;
    for p in paths.values() {
        path_bytes += p.len() as u64 + 56;
    }
    let mut names_budget_note = String::new();
    if path_bytes > 200 * 1024 * 1024 {
        idx.by_path = Default::default();
        names_budget_note = format!("路径表 {:0.1} MB 超过预算，只保留内存内聚合，dir_size 退回遍历", path_bytes as f64 / 1e6);
    } else {
        for (frn, p) in paths.iter() {
            if let Some(d) = dirs.get(frn) {
                idx.by_path.insert(p.to_ascii_lowercase(), *frn);
                let _ = d;
            }
        }
    }

    let total_bytes = dirs.get(&root_frn).map(|d| d.subtree).unwrap_or(0);
    let total_files = files.len() as u64;
    let dir_count = reachable;

    idx.dirs = dirs;
    idx.files = files;
    idx.stats = IndexStats {
        mode: "index",
        dirs: dir_count,
        files: total_files,
        bytes: total_bytes,
        entries: dir_count + total_files,
        names_kept: false,
        note: if bad > 0 {
            format!("{bad} 个块读失败（MFT 不连续），数字可能偏小")
        } else if orphans > 0 {
            format!("{orphans} 个文件记在够不着的目录下（父链断），未计入")
        } else if names_budget_note.is_empty() {
            String::new()
        } else {
            names_budget_note
        },
        ..Default::default()
    };
    Ok(idx)
}

struct Parsed {
    frn: u64,
    parent: u64,
    name: String,
    size: u64,
    is_dir: bool,
    in_use: bool,
}

fn parse_record(buf: &mut [u8]) -> Option<Parsed> {
    let rec_size = buf.len();
    if rec_size < 48 || &buf[0..4] != b"FILE" {
        return None;
    }
    // USA fixup：每条记录的每个扇区最后两字节是校验值，不过这一关读出来的内容是错的
    let usa_off = rd_u16(buf, 4) as usize;
    let usa_count = rd_u16(buf, 6) as usize;
    if usa_off == 0 || usa_count == 0 || usa_off + usa_count * 2 > rec_size {
        return None;
    }
    let usn = [buf[usa_off], buf[usa_off + 1]];
    for i in 1..usa_count {
        let at = i * 512 - 2;
        if at + 2 > rec_size {
            break;
        }
        if buf[at] != usn[0] || buf[at + 1] != usn[1] {
            return None;
        }
        buf[at] = buf[usa_off + i * 2];
        buf[at + 1] = buf[usa_off + i * 2 + 1];
    }

    let used = rd_u32(buf, 24) as usize;
    let attrs_off = rd_u16(buf, 20) as usize;
    let flags = rd_u16(buf, 22);
    let seq = rd_u16(buf, 16) as u64;
    let rec_no = rd_u32(buf, 44) as u64;
    if attrs_off >= rec_size || used > rec_size {
        return None;
    }
    let frn = rec_no | (seq << 48);
    let in_use = flags & ATTR_IN_USE != 0;
    let is_dir = flags & ATTR_DIR != 0;

    let mut best_name: Option<(u8, u64, String)> = None;
    let mut size = 0u64;
    let mut off = attrs_off;
    while off + 8 <= used {
        let ty = rd_u32(buf, off);
        let len = rd_u32(buf, off + 4) as usize;
        if ty == 0xFFFF_FFFF {
            break;
        }
        if len < 8 || off + len > used {
            break;
        }
        let resident = buf[off + 8] == 0;
        let name_len = buf[off + 9] as usize;
        match ty {
            0x30 => {
                if resident {
                    let vlen = rd_u32(buf, off + 16) as usize;
                    let voff = rd_u16(buf, off + 20) as usize;
                    let vs = off + voff;
                    if vlen >= 66 && vs + 66 <= rec_size {
                        let parent = rd_u64(buf, vs);
                        let nlen = rd_u32(buf, vs + 60) as usize;
                        let ns = buf[vs + 64];
                        if ns != 2 && vs + 65 + nlen * 2 <= rec_size && nlen > 0 {
                            let raw = &buf[vs + 65..vs + 65 + nlen * 2];
                            let mut w = Vec::with_capacity(nlen);
                            for i in 0..nlen {
                                w.push(u16::from_le_bytes([raw[i * 2], raw[i * 2 + 1]]));
                            }
                            let name = String::from_utf16_lossy(&w);
                            let pri = match ns {
                                3 => 0u8,
                                1 => 1,
                                0 => 2,
                                _ => 3,
                            };
                            if best_name.as_ref().map(|(p, _, _)| pri < *p).unwrap_or(true) {
                                best_name = Some((pri, parent, name));
                            }
                        }
                    }
                }
            }
            0x80 => {
                if name_len == 0 {
                    let s = if resident {
                        rd_u32(buf, off + 16) as u64
                    } else if off + 56 <= rec_size {
                        rd_u64(buf, off + 48)
                    } else {
                        0
                    };
                    size = size.max(s);
                }
            }
            _ => {}
        }
        off += len;
    }

    if !in_use {
        return Some(Parsed { frn, parent: 0, name: String::new(), size: 0, is_dir, in_use });
    }
    let Some((_, parent, name)) = best_name else {
        // 有记录没名字（$MFT 自身、$Secure 之类）：不算文件也不算目录
        return Some(Parsed { frn, parent: 0, name: String::new(), size: 0, is_dir, in_use });
    };
    Some(Parsed { frn, parent, name, size, is_dir, in_use })
}

/// 给 bench 用：只读 MFT 并计时，不写任何东西。
pub fn bench_raw(letter: char) -> Result<(u64, u64, u64, u64), String> {
    let started = std::time::Instant::now();
    let idx = read_volume(letter, &format!("{letter}:"))?;
    let ms = started.elapsed().as_millis() as u64;
    Ok((idx.stats.entries, idx.stats.dirs, idx.stats.files, ms))
}

/// 目录聚合（walk 模式与 mft 模式共用同一种结构，方便调用方不分支）
pub fn empty_agg() -> Agg {
    Agg::default()
}
