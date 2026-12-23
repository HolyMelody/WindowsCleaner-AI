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

use crate::move_engine2::index::{Agg, IndexStats, Mode, VolumeIndex};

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

/// 一个目录的直接子项汇总。名字只用来拼子目录路径，文件不建字符串——
/// 之前每件文件都 `char::from_u32` + `String`，70 万件就是 70 万次分配，
/// 纯属白花时间。
struct Listing {
    files: u64,
    dirs: u64,
    bytes: u64,
}

fn is_dot(name: &[u16]) -> bool {
    name == [b'.' as u16] || name == [b'.' as u16, b'.' as u16]
}

fn read_dir_into(dir: &Path, queue: &Queue, reparse: &AtomicU64) -> Result<Listing, u32> {
    let mut listing = Listing {
        files: 0,
        dirs: 0,
        bytes: 0,
    };
    // 走 scan 的批式枚举（NtQueryDirectoryFile，一次 64 KB 取回几百条）。
    // 之前用 FindNextFileW，一条一次系统调用，70 万件就是 70 万次往返。
    crate::scan::for_each_entry(dir, |name, attrs, size| {
        if is_dot(name) {
            return;
        }
        if attrs & ATTR_DIR != 0 {
            listing.dirs += 1;
            if attrs & ATTR_REPARSE != 0 {
                reparse.fetch_add(1, Ordering::Relaxed);
            } else {
                use std::os::windows::ffi::OsStringExt;
                let mut child = dir.to_path_buf();
                child.push(std::ffi::OsString::from_wide(name));
                queue.push(child);
            }
        } else {
            listing.files += 1;
            listing.bytes += size;
        }
    })
    .map_err(|error| error.raw_os_error().unwrap_or(0) as u32)?;
    Ok(listing)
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
                while let Some(dir) = q.pop() {
                    let mut agg = Agg::default();
                    match read_dir_into(&dir, &q, &reparse) {
                        Ok(listing) => {
                            agg.files = listing.files as u32;
                            agg.dirs = listing.dirs as u32;
                            agg.bytes = listing.bytes;
                        }
                        Err(code) => {
                            errors.fetch_add(1, Ordering::Relaxed);
                            let _ = first_err.compare_exchange(
                                0,
                                code as u64,
                                Ordering::Relaxed,
                                Ordering::Relaxed,
                            );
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
        let listing = read_dir_into(&dir, &q, &AtomicU64::new(0));
        let listing = listing.expect("目录打不开");
        assert!(listing.files >= 1, "文件数：{}", listing.files);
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
