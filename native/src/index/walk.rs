// 非 NTFS / 没有管理员时的退路：自己开 worker 池遍历。
//
// 比 std::fs::read_dir 快的地方只有一处：每个目录一次 FindFirstFileExW，带
// FIND_FIRST_EX_LARGE_FETCH（一次多取几条目录项，少几次 syscall）和
// FindExInfoBasic（不要 8.3 短名，省一半数据量）。
// 多个 worker 各抢目录，目录内部不开线程——目录级并行已经够把 IO 打满，
// 再往下切只会让同一块盘上的磁头来回跳。
//
// 结果如实标成 walk：它不是索引值，是现场算出来的。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex};

use crate::health::util;
use crate::move_engine2::index::{Agg, IndexStats, Mode, VolumeIndex};

#[link(name = "kernel32")]
extern "system" {
    fn FindFirstFileExW(
        name: *const u16,
        level: u32,
        data: *mut Win32FindData,
        search_op: u32,
        filter: *mut std::ffi::c_void,
        flags: u32,
    ) -> *mut std::ffi::c_void;
    fn FindNextFileW(handle: *mut std::ffi::c_void, data: *mut Win32FindData) -> i32;
    fn FindClose(handle: *mut std::ffi::c_void) -> i32;
    fn GetLastError() -> u32;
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

const FIND_FIRST_EX_LARGE_FETCH: u32 = 0x2;
const FIND_EX_INFO_BASIC: u32 = 1;
const ATTR_DIR: u32 = 0x10;
const ATTR_REPARSE: u32 = 0x400;

struct Queue {
    dirs: Mutex<Vec<PathBuf>>,
    cv: Condvar,
    active: AtomicU64,
    closed: AtomicBool,
}

impl Queue {
    fn push(&self, path: PathBuf) {
        {
            let mut g = self.dirs.lock().unwrap_or_else(|e| e.into_inner());
            g.push(path);
        }
        self.cv.notify_one();
    }

    /// 取一个目录并把「在飞」计数加上，避免「队列空但还有人抱着目录」被当成结束。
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
                .wait_timeout(g, std::time::Duration::from_millis(200))
                .unwrap_or_else(|e| e.into_inner());
            g = guard;
        }
    }
}

fn read_dir_into(
    dir: &Path,
    sink: &mut Vec<(String, u64, u32)>,
    queue: &Queue,
    reparse: &AtomicU64,
) -> Result<u32, u32> {
    let pattern = format!("{}\\*", util::long_path(dir).to_string_lossy());
    let wide = util::wide(&pattern);
    let mut data = Box::new(Win32FindData::default());
    let mut handle = unsafe {
        FindFirstFileExW(
            wide.as_ptr(),
            FIND_EX_INFO_BASIC,
            &mut *data,
            FIND_FIRST_EX_LARGE_FETCH,
            std::ptr::null_mut(),
            0,
        )
    };
    if handle.is_null() || handle as isize == -1 {
        // ERROR_NOT_SUPPORTED / ERROR_INVALID_PARAMETER：有些卷（含部分沙箱、
        // 网络盘、U 盘的文件系统）不认 LARGE_FETCH。退一步不带这个标志，
        // 慢一点，但要能列出东西。
        let err = unsafe { GetLastError() };
        if err == 50 || err == 87 {
            handle = unsafe {
                FindFirstFileExW(
                    wide.as_ptr(),
                    FIND_EX_INFO_BASIC,
                    &mut *data,
                    0,
                    std::ptr::null_mut(),
                    0,
                )
            };
        }
    }
    if handle.is_null() || handle as isize == -1 {
        // 打不开就是打不开：计进失败数，别当成空目录混进汇总
        return Err(unsafe { GetLastError() });
    }
    let mut entries = 0u32;
    loop {
        let attrs = data.attrs;
        let name: String = data
            .name
            .iter()
            .take_while(|c| **c != 0)
            .map(|c| char::from_u32(*c as u32).unwrap_or('?'))
            .collect();
        if name != "." && name != ".." {
            entries += 1;
            if attrs & ATTR_DIR != 0 {
                if attrs & ATTR_REPARSE != 0 {
                    reparse.fetch_add(1, Ordering::Relaxed);
                } else {
                    queue.push(dir.join(&name));
                    sink.push((name, 0, 0));
                }
            } else {
                let size = ((data.size_high as u64) << 32) | data.size_low as u64;
                sink.push((name, size, 1));
            }
        }
        if unsafe { FindNextFileW(handle, &mut *data) } == 0 {
            break;
        }
    }
    unsafe { FindClose(handle) };
    Ok(entries)
}

pub fn read_volume(letter: char, root: &str) -> Result<VolumeIndex, String> {
    let root_path = PathBuf::from(format!("{root}\\"));
    let workers = std::thread::available_parallelism()
        .map(|n| n.get().min(8))
        .unwrap_or(4);
    let q = Queue {
        dirs: Mutex::new(vec![root_path.clone()]),
        cv: Condvar::new(),
        active: AtomicU64::new(0),
        closed: AtomicBool::new(false),
    };
    let results: Mutex<HashMap<String, Agg>> = Mutex::new(HashMap::new());
    let errors = AtomicU64::new(0);
    let first_err = AtomicU64::new(0);
    let reparse = AtomicU64::new(0);

    let started = std::time::Instant::now();
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                let mut sink: Vec<(String, u64, u32)> = Vec::new();
                while let Some(dir) = q.pop() {
                    sink.clear();
                    if let Err(code) = read_dir_into(&dir, &mut sink, &q, &reparse) {
                        errors.fetch_add(1, Ordering::Relaxed);
                        let _ = first_err.compare_exchange(0, code as u64, Ordering::Relaxed, Ordering::Relaxed);
                    }
                    let mut agg = Agg::default();
                    for (name, size, is_file) in sink.iter() {
                        let _ = name;
                        if *is_file == 1 {
                            agg.bytes += *size;
                            agg.files += 1;
                        } else {
                            agg.dirs += 1;
                        }
                    }
                    {
                        let mut g = results.lock().unwrap_or_else(|e| e.into_inner());
                        g.insert(crate::move_engine2::index::key_of(&dir), agg);
                    }
                    // 目录一层层往里走，深度上限防环
                    if dir.components().count() > 260 {
                        errors.fetch_add(1, Ordering::Relaxed);
                    }
                    q.active.fetch_sub(1, Ordering::AcqRel);
                    q.cv.notify_all();
                }
            });
        }
        // 等所有 worker 抢完：active 归零 + 队列空 → 关灯
        loop {
            std::thread::sleep(std::time::Duration::from_millis(20));
            let empty = q.dirs.lock().map(|g| g.len()).unwrap_or(0) == 0;
            if empty && q.active.load(Ordering::Acquire) == 0 {
                std::thread::sleep(std::time::Duration::from_millis(50));
                let empty2 = q.dirs.lock().map(|g| g.len()).unwrap_or(0) == 0;
                if empty2 && q.active.load(Ordering::Acquire) == 0 {
                    q.closed.store(true, Ordering::Release);
                    q.cv.notify_all();
                    break;
                }
            }
        }
    });

    let mut agg = results.into_inner().unwrap_or_else(|e| e.into_inner());
    // 子树求和：按路径长度从深到浅，把孩子的数加到父名下
    let mut keys: Vec<String> = agg.keys().cloned().collect();
    keys.sort_by(|a, b| b.len().cmp(&a.len()));
    for k in &keys {
        let child = agg.get(k).copied().unwrap_or_default();
        if let Some(pos) = k.rfind('\\') {
            let parent = &k[..pos];
            if let Some(p) = agg.get_mut(parent) {
                p.bytes += child.bytes;
                p.files += child.files;
                p.dirs += child.dirs;
            }
        }
    }

    let root_key = crate::move_engine2::index::key_of(&root_path);
    let total = agg.get(&root_key).copied().unwrap_or_default();
    let dir_count = agg.len() as u64;
    let stats = IndexStats {
        mode: "walk",
        dirs: dir_count,
        files: total.files as u64,
        bytes: total.bytes,
        entries: dir_count + total.files as u64,
        names_kept: false,
        note: format!(
            "并行遍历 {workers} 线程{}{}",
            if reparse.load(Ordering::Relaxed) > 0 {
                format!("，跳过 {} 个重解析点", reparse.load(Ordering::Relaxed))
            } else {
                String::new()
            },
            if errors.load(Ordering::Relaxed) > 0 {
                format!(
                    "，{} 个目录打不开（首个错误码 {}）",
                    errors.load(Ordering::Relaxed),
                    first_err.load(Ordering::Relaxed)
                )
            } else {
                String::new()
            }
        ),
        elapsed_ms: started.elapsed().as_millis() as u64,
        ..Default::default()
    };
    Ok(VolumeIndex {
        mode: Mode::Walk,
        root: root.to_string(),
        agg,
        stats,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walk_lists_a_temp_directory() {
        let dir = std::env::temp_dir().join("dustless-walk-probe");
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join("probe.txt"), b"x");
        let q = Queue {
            dirs: Mutex::new(Vec::new()),
            cv: Condvar::new(),
            active: AtomicU64::new(0),
            closed: AtomicBool::new(false),
        };
        let mut sink = Vec::new();
        let listed = read_dir_into(&dir, &mut sink, &q, &AtomicU64::new(0));
        assert!(listed.is_ok(), "目录打不开：{listed:?}");
        assert!(
            sink.iter().any(|(name, _, is_file)| name == "probe.txt" && *is_file == 1),
            "读到的条目是 {sink:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn walk_aggregates_a_small_tree() {
        // 只拿一棵三层小树当根，绝不扫整卷——测试要秒级结束
        let root = std::env::temp_dir().join("dustless-walk-tree");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("a.txt"), vec![b'x'; 10]).unwrap();
        std::fs::write(root.join("sub").join("b.txt"), vec![b'x'; 20]).unwrap();
        let idx = read_volume('C', &root.to_string_lossy()).expect("small tree");
        assert_eq!(idx.stats.files, 2, "文件数：{}", idx.stats.files);
        assert_eq!(idx.stats.bytes, 30, "字节数：{}", idx.stats.bytes);
        assert_eq!(idx.stats.dirs, 2, "目录数：{}", idx.stats.dirs);
        let _ = std::fs::remove_dir_all(&root);
    }
}
