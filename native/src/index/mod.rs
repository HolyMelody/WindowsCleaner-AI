// 索引层：一次读完卷上的目录树，之后「某个目录多大」不再遍历。
//
// 三条路，按可靠性排序：
//   1. MFT（管理员 + NTFS 固定盘）：直接读 \$MFT 记录，一次拿全盘文件名/大小/父目录，
//      目录大小由子树求和。只读卷句柄，不写、不锁、不改属性。
//   2. USN 日志（增量）：记下上次的 JournalID + NextUsn，下次只读变化的那几条。
//      目录改名这种要重排整棵子树的场景直接退回全量重读——重读也就几秒，不值得为它写一套易错的重命名传播。
//   3. 并行遍历（非 NTFS / 网络盘 / 没有管理员）：自己开 worker 池，
//      每个目录一次 FindFirstFileExW + FIND_FIRST_EX_LARGE_FETCH。
//      这条路的数字标成「遍历值」，不冒充索引值。
//
// 内存：目录节点里只留「父节点 + 名字 + 自身字节 + 子树聚合」，文件名一律不留
// （算完就把大小并进父目录）。100 万个文件也只占目录那点开销，这是刻意的：
// 要的是「目录多大」，不是「全盘文件名搜索」。
//
// 对外 API（给界面与体检用，主程序接线后直接调）：
//   index_volume(letter) -> Result<IndexStats, String>
//   dir_size(path)       -> Option<(u64, bool)>     // (字节, 是否约值/遍历值)
//   refresh(path)        -> Result<(), String>      // 同进程内增量，失败会退回全量
//   index_stats()        -> Option<IndexStats>

pub mod bench;
pub mod mft;
pub mod usn;
pub mod walk;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

use crate::health::util;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// 直接从 \$MFT 读出来的一手数
    Mft,
    /// 并行遍历算出来的（非 NTFS / 无管理员）
    Walk,
}

impl Mode {
    pub fn text(&self) -> &'static str {
        match self {
            Mode::Mft => "index",
            Mode::Walk => "walk",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct IndexStats {
    pub volume: String,
    pub mode: &'static str,
    pub entries: u64,
    pub dirs: u64,
    pub files: u64,
    pub bytes: u64,
    pub mem_bytes: u64,
    pub elapsed_ms: u64,
    pub incremental: bool,
    pub names_kept: bool,
    pub note: String,
}

#[derive(Debug, Clone, Default)]
pub struct DirNode {
    pub parent: u64,
    pub name: String,
    pub own: u64,
    pub subtree: u64,
    pub files: u32,
    pub depth: u16,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct FileNode {
    pub parent: u64,
    pub size: u64,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Agg {
    pub bytes: u64,
    pub files: u32,
    pub dirs: u32,
}

/// 一个卷的索引。Mft 模式下 dirs/files/by_path 都有；Walk 模式下只有 by_path。
#[derive(Default)]
pub struct VolumeIndex {
    pub letter: char,
    pub mode: Mode,
    pub root: String,
    pub dirs: HashMap<u64, DirNode>,
    pub files: HashMap<u64, FileNode>,
    pub by_path: HashMap<String, u64>,
    /// Walk 模式的路径聚合（Mft 模式不用）
    pub agg: HashMap<String, Agg>,
    pub journal: Option<usn::Mark>,
    pub stats: IndexStats,
    pub built_ms: u64,
    /// 索引建好时的卷序列号，卷换了就重读，别拿旧账对新闻
    pub serial: u32,
}

impl Default for Mode {
    fn default() -> Self {
        Mode::Walk
    }
}

static STATE: Mutex<Option<HashMap<char, VolumeIndex>>> = Mutex::new(None);

pub(crate) fn with_state<T>(f: impl FnOnce(&mut HashMap<char, VolumeIndex>) -> T) -> T {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_none() {
        *g = Some(HashMap::new());
    }
    f(g.as_mut().unwrap())
}

/// 路径 → 查表键：去掉 \\?\，统一反斜杠，全小写，去尾部反斜杠。
pub fn key_of(path: &Path) -> String {
    let mut text = util::long_path(path).to_string_lossy().replace('/', "\\");
    if let Some(rest) = text.strip_prefix(r"\\?\") {
        text = rest.to_string();
    }
    let mut out = text.trim_end_matches('\\').to_ascii_lowercase();
    if out.is_empty() {
        out = text.to_ascii_lowercase();
    }
    out
}

pub fn key_join(parent: &str, name: &str) -> String {
    if parent.is_empty() || parent.ends_with(':') {
        format!("{parent}\\{}", name.to_ascii_lowercase())
    } else {
        format!("{parent}\\{}", name.to_ascii_lowercase())
    }
}

/// 建/重建一个卷的索引。MFT 读不通就自动退回并行遍历，不让调用方处理失败。
pub fn index_volume(letter: char) -> Result<IndexStats, String> {
    let letter = letter.to_ascii_uppercase();
    let root = format!("{letter}:");
    let started = Instant::now();

    // 卷必须存在，否则别开句柄
    let probe = PathBuf::from(format!("{root}\\"));
    if !probe.exists() {
        return Err(format!("卷不存在：{root}"));
    }

    let mut note = String::new();
    let mut idx: VolumeIndex;

    let serial = mft::volume_serial(letter).unwrap_or(0);
    // Take the USN mark before reading $MFT. Changes made while the full scan
    // is in progress must be replayed onto the freshly built index.
    let scan_mark = usn::begin(letter);
    let t_rv = Instant::now();
    match mft::read_volume(letter, &root) {
        Ok(mut data) => {
            let mft_ms = started.elapsed().as_millis() as u64;
            if std::env::var_os("OMNI_MFT_DEBUG").is_some() {
                eprintln!("MFTTIME outer_readVolumeMs={}", t_rv.elapsed().as_millis());
            }
            data.stats.elapsed_ms = mft_ms;
            idx = data;
            idx.letter = letter;
            idx.root = root.clone();
            idx.mode = Mode::Mft;
            idx.serial = serial;
            if scan_mark.is_none() {
                note.push_str("USN 日志不可用（无管理员或卷没开日志），增量刷新只能靠重读；");
            }
        }
        Err(why) => {
            // MFT 读不到，最常见的原因是没有管理员。同一块盘两条路实测差 3–5 倍
            // （E 盘 MFT 6.4 s vs 遍历 7.6 s，C 盘 15.3 s vs 71.6 s），所以这里不能只说
            // 「退回遍历」——要告诉人「提权能快回来」。
            let hint = if crate::clean::is_elevated() {
                ""
            } else {
                "（点标题栏胶囊提权后重扫，索引快 3–5 倍）"
            };
            note.push_str(&format!("{why}{hint}；已退回并行遍历；"));
            idx = walk::read_volume(letter, &root)?;
            idx.letter = letter;
            idx.root = root.clone();
            idx.mode = Mode::Walk;
            idx.serial = serial;
        }
    }

    // Replay changes that landed while MFT was being read. A journal gap or an
    // unsupported change invalidates this snapshot, so rebuild once from a
    // fresh baseline instead of publishing stale directory totals.
    if idx.mode == Mode::Mft {
        if let Some(mark) = scan_mark {
            match usn::read_since(letter, &mark) {
                Ok(delta) if delta.need_full => {
                    return Err(format!(
                        "MFT 快照期间 USN 日志断档或变更需全量重排（{}），本次索引未发布",
                        delta.note
                    ));
                }
                Ok(delta) => {
                    if delta.records > 0 || delta.repath {
                        let delta_note = delta.note.clone();
                        match usn::apply_to_index(letter, &mut idx, delta.clone()) {
                            Ok(_) => {
                                if !delta_note.is_empty() {
                                    note.push_str(&format!("{delta_note}；"));
                                }
                            }
                            Err(reason) => {
                                return Err(format!(
                                    "MFT 快照期间 USN 重放失败（{reason}），本次索引未发布"
                                ));
                            }
                        }
                    }
                    idx.journal = Some(delta.mark);
                }
                Err(reason) => {
                    return Err(format!(
                        "MFT 快照期间 USN 读取失败（{reason}），本次索引未发布"
                    ));
                }
            }
        }
    }

    idx.stats.volume = root.clone();
    idx.stats.mode = idx.mode.text();
    idx.stats.elapsed_ms = started.elapsed().as_millis() as u64;
    idx.stats.names_kept = false;
    idx.stats.note = note;
    idx.stats.incremental = false;
    idx.stats.mem_bytes = estimate_mem(&idx);
    if std::env::var_os("OMNI_MFT_DEBUG").is_some() {
        eprintln!("MFTTIME outer_totalMs={}", started.elapsed().as_millis());
    }
    let stats = idx.stats.clone();
    with_state(|m| {
        m.insert(letter, idx);
    });
    Ok(stats)
}

fn estimate_mem(idx: &VolumeIndex) -> u64 {
    // 粗算：节点本身 + 名字 + 键 + HashMap 槽位开销。给人一个量级，不当精确值用。
    let mut dirs = 0u64;
    for (_, node) in idx.dirs.iter() {
        dirs += 96 + node.name.len() as u64 + node.name.len() as u64 * 2;
    }
    let files = idx.files.len() as u64 * 40;
    let keys = idx.by_path.keys().map(|k| k.len() as u64 + 48).sum::<u64>();
    let aggs = idx.agg.keys().map(|k| k.len() as u64 + 96).sum::<u64>();
    dirs + files + keys + aggs
}

pub fn index_stats() -> Option<IndexStats> {
    with_state(|m| m.values().max_by_key(|v| v.stats.entries).map(|v| v.stats.clone()))
}

pub fn stats_for(letter: char) -> Option<IndexStats> {
    let letter = letter.to_ascii_uppercase();
    with_state(|m| m.get(&letter).map(|v| v.stats.clone()))
}

/// 目录大小。第二个返回值：true 表示这个数是遍历算出来的，不是索引值。
pub fn dir_size(path: &Path) -> Option<(u64, bool)> {
    let key = key_of(path);
    let Some(letter) = util::volume_of(path) else {
        return None;
    };
    let hit = with_state(|m| {
        let idx = m.get(&letter.to_ascii_uppercase())?;
        match idx.mode {
            Mode::Mft => {
                let frn = *idx.by_path.get(&key)?;
                idx.dirs.get(&frn).map(|d| (d.subtree, false))
            }
            Mode::Walk => idx.agg.get(&key).map(|a| (a.bytes, true)),
        }
    });
    if hit.is_some() {
        return hit;
    }
    // 不在索引里（新目录、被排除的路径）：现场走一遍，并如实标成遍历值
    if util::is_dir(path) {
        let size = util::size_of(path, 20_000);
        return Some((size.bytes, true));
    }
    None
}

/// 同进程内增量。只在 MFT 模式下有意义；失败就退回全量重读，并把原因写进 stats.note。
pub fn refresh(path: &Path) -> Result<(), String> {
    let Some(letter) = util::volume_of(path) else {
        return Err("不在任何卷上，无从刷新".into());
    };
    let letter = letter.to_ascii_uppercase();
    let started = Instant::now();
    let snapshot = with_state(|m| m.get(&letter).map(|v| v.mode));
    match snapshot {
        Some(Mode::Mft) => {}
        Some(Mode::Walk) => {
            // 遍历模式没有增量账，重走一遍（它会自己更新 stats）
            index_volume(letter)?;
            return Ok(());
        }
        None => {
            index_volume(letter)?;
            return Ok(());
        }
    }

    let mark = with_state(|m| m.get(&letter).and_then(|v| v.journal.clone()));
    let Some(mark) = mark else {
        index_volume(letter)?;
        return Ok(());
    };

    let delta = usn::read_since(letter, &mark)?;
    // A journal gap may legitimately produce zero records. Check this before
    // the empty-delta fast path so stale indexes cannot advance their mark.
    if delta_requires_full_rebuild(&delta) {
        index_volume(letter)?;
        return Ok(());
    }
    if delta.records == 0 {
        with_state(|m| {
            if let Some(idx) = m.get_mut(&letter) {
                idx.journal = Some(delta.mark.clone());
                idx.stats.elapsed_ms = started.elapsed().as_millis() as u64;
                idx.stats.incremental = true;
            }
        });
        return Ok(());
    }
    let applied = usn::apply(letter, delta);
    match applied {
        Ok(applied) => {
            with_state(|m| {
                if let Some(idx) = m.get_mut(&letter) {
                    idx.journal = Some(applied.mark);
                    idx.stats.elapsed_ms = started.elapsed().as_millis() as u64;
                    idx.stats.incremental = true;
                    idx.stats.bytes = applied.total_bytes;
                    idx.stats.files = applied.total_files;
                    idx.stats.entries = idx.stats.dirs + idx.stats.files;
                    idx.stats.mem_bytes = estimate_mem(idx);
                    idx.stats.note = format!("增量：{} 条 USN 记录", applied.records);
                }
            });
            Ok(())
        }
        Err(e) => {
            index_volume(letter)?;
            with_state(|m| {
                if let Some(idx) = m.get_mut(&letter) {
                    idx.stats.note = format!("增量失败（{e}），已全量重读");
                }
            });
            Ok(())
        }
    }
}

fn delta_requires_full_rebuild(delta: &usn::Delta) -> bool {
    delta.need_full
}

/// 给界面用：这个卷现在有没有索引，覆盖多少。
pub fn coverage(letter: char) -> Option<(u32, u32, u64, u64)> {
    let letter = letter.to_ascii_uppercase();
    with_state(|m| {
        let idx = m.get(&letter)?;
        Some((idx.stats.dirs as u32, idx.stats.files as u32, idx.stats.bytes, idx.stats.mem_bytes))
    })
}

/// 抽一批目录路径，给 `--bench-index` 量单次 dir_size 延迟用。只读。
pub fn sample_keys(letter: char, limit: usize) -> Vec<String> {
    let limit = limit.max(1);
    let key = letter.to_ascii_uppercase();
    with_state(|m| {
        let Some(idx) = m.get(&key) else {
            return Vec::new();
        };
        let total = if idx.mode == Mode::Mft { idx.by_path.len() } else { idx.agg.len() };
        if total == 0 {
            return Vec::new();
        }
        let step = (total / limit).max(1);
        if idx.mode == Mode::Mft {
            idx.by_path.keys().step_by(step).take(limit).cloned().collect()
        } else {
            idx.agg.keys().step_by(step).take(limit).cloned().collect()
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_normalizes() {
        assert_eq!(key_of(Path::new(r"\\?\C:\Users\Xy\Book\")), r"c:\users\xy\book");
        assert_eq!(key_of(Path::new("E:/a/b")), r"e:\a\b");
        assert_eq!(key_join("e:", "Book"), r"e:\book");
        assert_eq!(key_join(r"e:\a", "B"), r"e:\a\b");
    }

    #[test]
    fn mem_estimate_grows_with_nodes() {
        let mut idx = VolumeIndex::default();
        let before = estimate_mem(&idx);
        idx.dirs.insert(1, DirNode { name: "x".into(), ..Default::default() });
        idx.files.insert(2, FileNode { parent: 1, size: 3 });
        assert!(estimate_mem(&idx) > before);
    }

    #[test]
    fn journal_gap_with_no_records_still_requires_rebuild() {
        let delta = usn::Delta {
            need_full: true,
            records: 0,
            ..Default::default()
        };
        assert!(delta_requires_full_rebuild(&delta));
    }

    #[test]
    fn empty_delta_without_gap_can_advance_mark() {
        let delta = usn::Delta {
            need_full: false,
            records: 0,
            ..Default::default()
        };
        assert!(!delta_requires_full_rebuild(&delta));
    }
}
