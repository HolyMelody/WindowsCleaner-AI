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
/// 诊断用：OMNI_MFT_NAMES=1 时连文件也解出名字，用来核对大小被读成 0 的是哪些文件
fn want_file_names() -> bool {
    static WANT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *WANT.get_or_init(|| std::env::var_os("OMNI_MFT_NAMES").is_some())
}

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

/// 从 `$MFT` 自己的记录里解出 `$DATA` 的 runlist：`(起始 LCN, 簇数)`。
///
/// 为什么必须有这一步：$MFT 逻辑上连续、物理上不连续。按「从起始 LCN 顺着读
/// mft_valid_len 个字节」去读，读着读着就进了别的文件的数据区，解析出来的
/// 记录数会突然掉到一截——实测一个 1.14M 条的卷只认出 28 万条（15%）。
fn mft_runs(handle: *mut std::ffi::c_void, start: usize, rec_size: usize) -> Vec<(i64, i64)> {
    let mut rec = vec![0u8; rec_size];
    let mut moved = 0i64;
    let dbg_t = std::env::var_os("OMNI_MFT_DEBUG").is_some();
    let ta = std::time::Instant::now();
    if unsafe { SetFilePointerEx(handle, start as i64, &mut moved, FILE_BEGIN) } == 0 {
        return Vec::new();
    }
    let tb = std::time::Instant::now();
    let mut read = 0u32;
    let ok = unsafe { ReadFile(handle, rec.as_mut_ptr(), rec_size as u32, &mut read, std::ptr::null_mut()) };
    if dbg_t {
        eprintln!(
            "MFTTIME runSeekMs={:.1} runReadMs={:.1}",
            (tb - ta).as_micros() as f64 / 1000.0,
            tb.elapsed().as_micros() as f64 / 1000.0
        );
    }
    if ok == 0 || (read as usize) < rec_size || &rec[0..4] != b"FILE" {
        return Vec::new();
    }
    let usa_off = rd_u16(&rec, 4) as usize;
    let usa_cnt = rd_u16(&rec, 6) as usize;
    if usa_off == 0 || usa_cnt == 0 || usa_off + usa_cnt * 2 > rec_size {
        return Vec::new();
    }
    for i in 1..usa_cnt {
        let at = i * 512 - 2;
        if at + 2 > rec_size {
            break;
        }
        rec[at] = rec[usa_off + i * 2];
        rec[at + 1] = rec[usa_off + i * 2 + 1];
    }
    let mut off = rd_u16(&rec, 20) as usize;
    let used = rd_u32(&rec, 24) as usize;
    while off + 8 <= rec_size && off < used {
        let ty = rd_u32(&rec, off);
        if ty == 0xFFFF_FFFF {
            break;
        }
        let len = rd_u32(&rec, off + 4) as usize;
        if len < 8 || off + len > rec_size {
            break;
        }
        let resident = rec[off + 8] == 0;
        let name_len = rec[off + 9] as usize;
        if ty == 0x80 && !resident && name_len == 0 {
            let roff = rd_u16(&rec, off + 0x20) as usize;
            let end = off + len;
            let mut rp = off + roff;
            let mut out: Vec<(i64, i64)> = Vec::new();
            let mut lcn = 0i64;
            while rp < end && rec[rp] != 0 {
                let header = rec[rp];
                rp += 1;
                let lb = (header & 0x0F) as usize;
                let ob = (header >> 4) as usize;
                if lb == 0 || rp + lb + ob > end {
                    break;
                }
                let mut run_len = 0i64;
                for i in 0..lb {
                    run_len |= (rec[rp + i] as i64) << (8 * i);
                }
                rp += lb;
                if ob == 0 {
                    // 稀疏段：$MFT 不该有，真遇到就跳过这截
                    continue;
                }
                let mut delta = 0i64;
                for i in 0..ob {
                    delta |= (rec[rp + i] as i64) << (8 * i);
                }
                let bits = 8 * ob as u32;
                if bits < 64 && (delta & (1i64 << (bits - 1))) != 0 {
                    delta |= -1i64 << bits;
                }
                rp += ob;
                lcn += delta;
                out.push((lcn, run_len));
            }
            return out;
        }
        off += len;
    }
    Vec::new()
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
    let mut bad = 0u64;
    let mut parsed = 0u64;
    let mut in_use = 0u64;
    let mut budget = total;
    let dbg = std::env::var_os("OMNI_MFT_DEBUG").is_some();
    let t_all = std::time::Instant::now();
    let mut t_read = 0u128;
    let mut t_parse = 0u128;
    let mut t_seek = 0u128;
    let zero_dump = want_file_names();
    let mut zeros: Vec<(u64, String)> = Vec::new();
    // 大小读成 0 且带 $ATTRIBUTE_LIST 的文件：$DATA 在扩展记录里，稍后补扫
    let mut pending: Vec<u64> = Vec::new();

    // $MFT 物理上不连续：按它自己的 runlist 逐段读。拿不到 runlist 才退回旧读法。
    let runs = mft_runs(handle, start, rec_size);
    let by_runs = !runs.is_empty();
    let segs: Vec<(i64, i64)> = if by_runs {
        runs.clone()
    } else {
        vec![(
            vd.mft_start_lcn,
            (total as i64 + cluster as i64 - 1) / cluster as i64,
        )]
    };

    // setup 段（mft_runs 等）与 chunk 之间的缝隙都单独计时，避免"无主时间"
    let setup_us = t_all.elapsed().as_micros();
    let mut t_between = 0u128;
    let mut last_end = std::time::Instant::now();

    for (lcn, nclu) in segs {
        if budget == 0 {
            break;
        }
        if lcn <= 0 {
            continue;
        }
        let seg_start = lcn as usize * cluster;
        let mut seg_len = if by_runs { nclu.max(0) as usize * cluster } else { total };
        if seg_len > budget {
            seg_len = budget;
        }
        let mut pos = 0usize;
        while pos < seg_len && budget > 0 {
            t_between += last_end.elapsed().as_micros();
            let want = (CHUNK.min(seg_len - pos) / rec_size) * rec_size;
            if want == 0 {
                break;
            }
            let mut moved: i64 = 0;
            let ts = std::time::Instant::now();
            let ok = unsafe {
                SetFilePointerEx(handle, (seg_start + pos) as i64, &mut moved, FILE_BEGIN)
            };
            t_seek += ts.elapsed().as_micros();
            if ok == 0 {
                bad += 1;
                break;
            }
            let mut read = 0u32;
            let t0 = std::time::Instant::now();
            let ok = unsafe { ReadFile(handle, chunk.as_mut_ptr(), want as u32, &mut read, std::ptr::null_mut()) };
            t_read += t0.elapsed().as_micros();
            if ok == 0 || read == 0 {
                // 这一段读不到（卷被独占等）：剩下的别猜
                bad += 1;
                break;
            }
            let filled = read as usize;
            let mut off = 0usize;
            let t1 = std::time::Instant::now();
            while off + rec_size <= filled {
                // 直接在读缓冲上就地解析（fixup 也是就地改）：省掉每记录 1 KB 的拷贝，
                // 183 万条就是 1.9 GB 的无谓 memcpy
                let rec_end = off + rec_size;
                off = rec_end;
                parsed += 1;
                match parse_record(&mut chunk[rec_end - rec_size..rec_end]) {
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
                            if zero_dump && p.size == 0 {
                                zeros.push((p.parent, p.name.clone()));
                            }
                            if p.size == 0 && p.has_alist {
                                pending.push(p.frn);
                            }
                            files.insert(p.frn, FileNode { parent: p.parent, size: p.size });
                        }
                    }
                    None => bad += 1,
                }
            }
            t_parse += t1.elapsed().as_micros();
            last_end = std::time::Instant::now();
            pos += filled;
            budget = budget.saturating_sub(filled);
            if filled < want {
                break;
            }
        }
        if !by_runs {
            break;
        }
    }

    if parsed == 0 {
        return Err("一条 MFT 记录都没读到".into());
    }
    if dbg {
        eprintln!(
            "MFTTIME readMs={:.1} parseMs={:.1} seekMs={:.1} setupMs={:.1} betweenMs={:.1} loopMs={} parsed={parsed}",
            t_read as f64 / 1000.0,
            t_parse as f64 / 1000.0,
            t_seek as f64 / 1000.0,
            setup_us as f64 / 1000.0,
            t_between as f64 / 1000.0,
            t_all.elapsed().as_millis()
        );
    }
    let ratio = in_use as f64 / parsed as f64;
    if in_use < 16 || ratio < 0.30 {
        return Err(format!(
            "MFT 解析覆盖太低（读到 {parsed} 条、认出 {in_use} 条，{:.0}%），判定为不连续",
            ratio * 100.0
        ));
    }

    // 补扫：$ATTRIBUTE_LIST 把 $DATA 整块搬到扩展记录的文件，基础记录里读不到大小，
    // $FILE_NAME 里那份也是 0。本机这类文件 112 个、合计 8.29 GiB（豆包自己的 DLL、
    // 微信 message_*.db、正在写的日志），不补就是全卷少 5%。
    // 只对这些 FRN 做随机读，几十次 seek，不改变顺序读的主体结构。
    if !pending.is_empty() {
        let mut seg_index: Vec<(u64, u64, u64)> = Vec::new();
        let mut acc = 0u64;
        for (lcn, nclu) in runs.iter() {
            if *lcn <= 0 || *nclu <= 0 {
                continue;
            }
            let n = (*nclu as u64 * cluster as u64) / rec_size as u64;
            seg_index.push((acc, n, *lcn as u64 * cluster as u64));
            acc += n;
        }
        let locate = |frn: u64| -> Option<u64> {
            seg_index
                .iter()
                .find(|(f, n, _)| frn >= *f && frn < *f + *n)
                .map(|(f, _, base)| base + (frn - *f) * rec_size as u64)
        };
        let mut rbuf = vec![0u8; rec_size];
        let mut ebuf = vec![0u8; rec_size];
        let mut fixed = 0u64;
        let mut gained = 0u64;
        for frn in pending.iter() {
            let Some(off) = locate(*frn) else { continue };
            if !read_record_at(handle, off, &mut rbuf) {
                continue;
            }
            let Some((mut sz, list)) = record_scan(&mut rbuf) else { continue };
            if sz == 0 {
                for ref_frn in alist_data_refs(&list, *frn) {
                    let Some(off2) = locate(ref_frn) else { continue };
                    if !read_record_at(handle, off2, &mut ebuf) {
                        continue;
                    }
                    if let Some((s2, _)) = record_scan(&mut ebuf) {
                        if s2 > sz {
                            sz = s2;
                        }
                    }
                }
            }
            if sz > 0 {
                if let Some(f) = files.get_mut(frn) {
                    gained += sz;
                    f.size = sz;
                    fixed += 1;
                }
            }
        }
        if dbg {
            eprintln!(
                "MFTTIME alist pending={} fixed={fixed} gained={gained} totalMs={}",
                pending.len(),
                t_all.elapsed().as_millis()
            );
        }
    }

    // 文件大小并进父目录；父目录不在表里（孤儿）就记一笔，不硬塞
    let mut orphans = 0u64;
    let mut orphan_bytes = 0u64;
    for f in files.values() {
        match dirs.get_mut(&f.parent) {
            Some(d) => {
                d.own += f.size;
                d.files += 1;
            }
            None => {
                orphans += 1;
                orphan_bytes += f.size;
            }
        }
    }
    // 对账缺口要能归因：遍历算的是「目录项」，MFT 算的是「记录」。两者差在
    // 孤儿记录（父目录已经不在了）和硬链接（一条记录挂多个名字），这两项的大小
    // 必须能单独拿出来看，不能笼统说一句「差几个百分点」。
    if std::env::var_os("OMNI_MFT_DEBUG").is_some() {
        eprintln!(
            "MFTDBG orphans={orphans} orphan_bytes={orphan_bytes} attached_bytes={}",
            files.values().map(|f| f.size).sum::<u64>() - orphan_bytes
        );
    }
    for (frn, d) in dirs.iter() {
        if *frn != 5 {
            if let Some(parent) = dirs.get(&d.parent) {
                let _ = parent;
                children.entry(d.parent).or_default().push(*frn);
            }
        }
    }

    // 临时诊断：OMNI_MFT_DEBUG=1 时打印建树前的规模与根是否在表里
    if std::env::var_os("OMNI_MFT_DEBUG").is_some() {
        eprintln!(
            "MFTDBG parsed={parsed} in_use={in_use} dirs={} files={} root5={} orphans={} bad={bad}",
            dirs.len(),
            files.len(),
            dirs.contains_key(&5),
            orphans
        );
        let mut sample: Vec<String> = dirs
            .iter()
            .take(6)
            .map(|(k, d)| format!("{k}->p{} d{}", d.parent, d.name))
            .collect();
        sample.sort();
        eprintln!("MFTDBG sample={:?}", sample);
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
    let t_path = std::time::Instant::now();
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

    // 临时诊断：字节对不上时看少在哪（OMNI_MFT_DEBUG=1）
    if dbg {
        eprintln!("MFTTIME pathMs={} paths={}", t_path.elapsed().as_millis(), paths.len());
    }
    if std::env::var_os("OMNI_MFT_DEBUG2").is_some() {
        let mut top: Vec<(u64, String, u64)> = dirs
            .iter()
            .filter(|(_, d)| d.parent == root_frn)
            .map(|(k, d)| (d.subtree, d.name.clone(), *k))
            .collect();
        top.sort_by(|a, b| b.0.cmp(&a.0));
        for (b, n, k) in top.iter().take(16) {
            eprintln!("MFTTOP {b}\t{n}\t{k}");
        }
        for (parent, name) in zeros.iter() {
            if let Some(base) = paths.get(parent) {
                eprintln!("MFTZERO {base}\\{name}");
            }
        }
    }
    if std::env::var_os("OMNI_MFT_DEBUG2").is_some() {
        let mut unreach: Vec<(u64, u64, String)> = dirs
            .iter()
            .filter(|(k, _)| !paths.contains_key(k))
            .map(|(k, d)| (*k, d.subtree, d.name.clone()))
            .collect();
        unreach.sort_by(|a, b| b.1.cmp(&a.1));
        let unreach_bytes: u64 = unreach.iter().map(|x| x.1).sum();
        eprintln!(
            "MFTDBG2 reachable={reachable} dirs_total={} unreach_dirs={} unreach_bytes={} zero_size_files={}",
            dirs.len(),
            unreach.len(),
            unreach_bytes,
            files.values().filter(|f| f.size == 0).count()
        );
        for (k, b, n) in unreach.iter().take(5) {
            eprintln!("MFTDBG2   unreach frn={k} name={n:?} subtree={b}");
        }
        let mut big: Vec<(u64, u64)> = files.iter().map(|(k, f)| (f.size, *k)).collect();
        big.sort_by(|a, b| b.0.cmp(&a.0));
        eprintln!("MFTDBG2   top_files={:?}", &big[..5.min(big.len())]);
        let all_files_bytes: u64 = files.values().map(|f| f.size).sum();
        let orphan_bytes: u64 = files
            .values()
            .filter(|f| !dirs.contains_key(&f.parent))
            .map(|f| f.size)
            .sum();
        let meta: Vec<(u64, u64)> = files
            .iter()
            .filter(|(k, _)| **k < 16)
            .map(|(k, f)| (*k, f.size))
            .collect();
        eprintln!(
            "MFTDBG3 all_files_bytes={all_files_bytes} orphan_bytes={orphan_bytes} meta_files={meta:?} root_subtree={}",
            dirs.get(&root_frn).map(|d| d.subtree).unwrap_or(0)
        );
    }

    // 路径表：备份查询用的键。内存超预算就整块丢掉，查询退回遍历（不崩）
    let mut path_bytes = 0u64;
    for p in paths.values() {
        path_bytes += p.len() as u64 + 56;
    }
    let mut names_budget_note = String::new();
    let t_bypath = std::time::Instant::now();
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

    if dbg {
        eprintln!(
            "MFTTIME byPathMs={} byPathN={} alistMs=see-above",
            t_bypath.elapsed().as_millis(),
            idx.by_path.len()
        );
    }

    let total_bytes = dirs.get(&root_frn).map(|d| d.subtree).unwrap_or(0);
    let total_files = files.len() as u64;
    let dir_count = reachable;
    let t_tail = std::time::Instant::now();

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
    if dbg {
        eprintln!(
            "MFTTIME totalMs={} tailMs={} dirs={} files={} entries={} bytes={}",
            t_all.elapsed().as_millis(),
            t_tail.elapsed().as_millis(),
            dir_count,
            total_files,
            dir_count + total_files,
            total_bytes
        );
    }
    Ok(idx)
}

struct Parsed {
    frn: u64,
    parent: u64,
    name: String,
    size: u64,
    is_dir: bool,
    in_use: bool,
    /// 记录里带 $ATTRIBUTE_LIST：$DATA 可能整块搬到扩展记录里，基础记录里没有
    has_alist: bool,
}

/// USA fixup：每条记录的每个扇区最后两字节是校验值，不过这一关读出来的内容是错的。
/// 同一条记录只能过一次——过完扇区尾就是原始数据了，再过一次必然对不上。
fn apply_fixup(buf: &mut [u8]) -> bool {
    let rec_size = buf.len();
    let usa_off = rd_u16(buf, 4) as usize;
    let usa_count = rd_u16(buf, 6) as usize;
    if usa_off == 0 || usa_count == 0 || usa_off + usa_count * 2 > rec_size {
        return false;
    }
    let usn = [buf[usa_off], buf[usa_off + 1]];
    for i in 1..usa_count {
        let at = i * 512 - 2;
        if at + 2 > rec_size {
            break;
        }
        if buf[at] != usn[0] || buf[at + 1] != usn[1] {
            return false;
        }
        buf[at] = buf[usa_off + i * 2];
        buf[at + 1] = buf[usa_off + i * 2 + 1];
    }
    true
}

/// 扫一条（已过 fixup 的）记录：返回最大的无名 $DATA 真实大小，以及驻留的 $ATTRIBUTE_LIST 内容。
/// 用于补扫扩展记录——扩展记录通常没有 $FILE_NAME，走不通 parse_record。
fn record_scan(buf: &mut [u8]) -> Option<(u64, Vec<u8>)> {
    let rec_size = buf.len();
    if rec_size < 48 || &buf[0..4] != b"FILE" || !apply_fixup(buf) {
        return None;
    }
    let used = (rd_u32(buf, 24) as usize).min(rec_size);
    let mut off = rd_u16(buf, 20) as usize;
    let mut size = 0u64;
    let mut alist: Vec<u8> = Vec::new();
    while off + 8 <= used {
        let ty = rd_u32(buf, off);
        if ty == 0xFFFF_FFFF {
            break;
        }
        let len = rd_u32(buf, off + 4) as usize;
        if len < 8 || off + len > used {
            break;
        }
        let resident = buf[off + 8] == 0;
        if ty == 0x80 && buf[off + 9] == 0 {
            let s = if resident {
                rd_u32(buf, off + 16) as u64
            } else if off + 56 <= rec_size {
                rd_u64(buf, off + 48)
            } else {
                0
            };
            size = size.max(s);
        } else if ty == 0x20 && resident {
            let vlen = rd_u32(buf, off + 16) as usize;
            let voff = rd_u16(buf, off + 20) as usize;
            let vs = off + voff;
            if vs + vlen <= rec_size {
                alist = buf[vs..vs + vlen].to_vec();
            }
        }
        off += len;
    }
    Some((size, alist))
}

/// $ATTRIBUTE_LIST 里指向「$DATA 落在别的记录」的那些记录号
fn alist_data_refs(list: &[u8], self_frn: u64) -> Vec<u64> {
    let mut out: Vec<u64> = Vec::new();
    let mut o = 0usize;
    while o + 26 <= list.len() {
        let ty = rd_u32(list, o);
        let len = rd_u16(list, o + 4) as usize;
        if len < 26 || o + len > list.len() {
            break;
        }
        let base = rd_u64(list, o + 16) & 0x0000_FFFF_FFFF_FFFF;
        if ty == 0x80 && base != self_frn {
            out.push(base);
        }
        o += len;
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// 按字节偏移读一条记录（补扫用，次数很少，够用就行）
fn read_record_at(handle: *mut std::ffi::c_void, off: u64, buf: &mut [u8]) -> bool {
    let mut moved: i64 = 0;
    let ok = unsafe { SetFilePointerEx(handle, off as i64, &mut moved, FILE_BEGIN) };
    if ok == 0 {
        return false;
    }
    let mut read = 0u32;
    let ok = unsafe { ReadFile(handle, buf.as_mut_ptr(), buf.len() as u32, &mut read, std::ptr::null_mut()) };
    ok != 0 && read as usize == buf.len()
}

fn parse_record(buf: &mut [u8]) -> Option<Parsed> {
    let rec_size = buf.len();
    if rec_size < 48 || &buf[0..4] != b"FILE" {
        return None;
    }
    if !apply_fixup(buf) {
        return None;
    }

    let used = rd_u32(buf, 24) as usize;
    let attrs_off = rd_u16(buf, 20) as usize;
    let flags = rd_u16(buf, 22);
    let _seq = rd_u16(buf, 16) as u64;
    let rec_no = rd_u32(buf, 44) as u64;
    if attrs_off >= rec_size || used > rec_size {
        return None;
    }
    // 引用号只用低 48 位的记录号：序列号（高 16 位）只用来判有效性，
    // 拿它当键会让「根目录 = 5」这类判断永远为假（根的真实引用是 5 | (5 << 48)）
    let frn = rec_no;
    let in_use = flags & ATTR_IN_USE != 0;
    let is_dir = flags & ATTR_DIR != 0;

    let mut best_name: Option<(u8, u64, String, u64)> = None;
    let mut size = 0u64;
    let mut has_alist = false;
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
                        let parent = rd_u64(buf, vs) & 0x0000_FFFF_FFFF_FFFF;
                        // 名字长度在 0x40、命名空间在 0x41、名字从 0x42 起。
                        // 早前这里读的是 0x3C/0x40/0x41（偏 4 字节，0x3C 是重解析点标签），
                        // 结果每条记录都被判成「没有名字」，父链全断。
                        let nlen = buf[vs + 0x40] as usize;
                        let ns = buf[vs + 0x41];
                        if ns != 2 && nlen > 0 && vs + 0x42 + nlen * 2 <= rec_size {
                            let pri = match ns {
                                3 => 0u8,
                                1 => 1,
                                0 => 2,
                                _ => 3,
                            };
                            if best_name.as_ref().map(|(p, _, _, _)| pri < *p).unwrap_or(true) {
                                // 顺带记下 $FILE_NAME 自带的大小（0x30）：
                                // 有 $ATTRIBUTE_LIST 的文件，$DATA 不在基础记录里，只能靠它兜底
                                let fsize = rd_u64(buf, vs + 0x30);
                                // 名字只有目录才用得上：文件在索引里只存 parent+size，
                                // 以前对 91 万个文件也解码一次 UTF-16，纯属白扔分配
                                let name = if is_dir || want_file_names() {
                                    let raw = &buf[vs + 0x42..vs + 0x42 + nlen * 2];
                                    let mut w = Vec::with_capacity(nlen);
                                    for i in 0..nlen {
                                        w.push(u16::from_le_bytes([raw[i * 2], raw[i * 2 + 1]]));
                                    }
                                    String::from_utf16_lossy(&w)
                                } else {
                                    String::new()
                                };
                                best_name = Some((pri, parent, name, fsize));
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
        if ty == 0x20 {
            has_alist = true;
        }
        off += len;
    }

    if !in_use {
        return Some(Parsed { frn, parent: 0, name: String::new(), size: 0, is_dir, in_use, has_alist });
    }
    let Some((_, parent, name, fsize)) = best_name else {
        // 有记录没名字（$MFT 自身、$Secure 之类）：不算文件也不算目录
        return Some(Parsed { frn, parent: 0, name: String::new(), size: 0, is_dir, in_use, has_alist });
    };
    // 目录不带大小；文件在 $DATA 缺席时用 $FILE_NAME 里的那份兜底
    // （有的文件连 $FILE_NAME 里的大小都是 0，那就得去扩展记录找 $DATA，见 read_with_handle 的补扫）
    let size = if is_dir {
        0
    } else if size == 0 {
        fsize
    } else {
        size
    };
    Some(Parsed { frn, parent, name, size, is_dir, in_use, has_alist })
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
