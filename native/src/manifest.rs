use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use std::io::Write;

static WRITER: OnceLock<Mutex<Option<std::io::BufWriter<std::fs::File>>>> = OnceLock::new();

/// 这一批里已经记过的目录（按小写路径去重）。
/// 逐件删除时每个文件都会问一次「父目录的 mtime 记了吗」，没有这层去重就是
/// 每个文件一次 stat（几万件就是几万次），有了它同一目录一辈子只 stat 一次。
static DIRS_SEEN: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn dirs_seen() -> &'static Mutex<HashSet<String>> {
    DIRS_SEEN.get_or_init(|| Mutex::new(HashSet::new()))
}

/// 这一批删除算谁清的：涤除 / 自度 / 徙。归藏页按它分范围。
static SOURCE: OnceLock<Mutex<String>> = OnceLock::new();

fn source() -> &'static Mutex<String> {
    SOURCE.get_or_init(|| Mutex::new("涤除".to_string()))
}

/// 每一批清理开始前设一次。清单里每条都记下来源。
///
/// 同时写一行批次标记 `#batch <毫秒时间戳> <来源>`：清单是追加流水，
/// 没有标记就分不出「这一次」和「上一次」，`restore_last_clean` 只能全清单一起还
/// （实测会跨三批一起搬回去）。标记行以 `#` 开头、用空格分隔，
/// 旧的三列解析器按 `\t` 切、首列转数字，遇到这行会直接跳过，不会误读成条目。
pub(crate) fn set_source(tag: &str) {
    if let Ok(mut guard) = source().lock() {
        *guard = tag.to_string();
    }
    // 新的一批 = 新的目录时间快照。上一批记过的目录这一批要重新读一次，
    // 否则第二次清理写进去的是上一次的 mtime。
    if let Ok(mut seen) = dirs_seen().lock() {
        seen.clear();
    }
    let Ok(mut guard) = writer().lock() else {
        return;
    };
    if let Some(file) = guard.as_mut() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let _ = writeln!(file, "#batch {now} {tag}");
    }
}

fn writer() -> &'static Mutex<Option<std::io::BufWriter<std::fs::File>>> {
    WRITER.get_or_init(|| {
        let file = if crate::config::manifest_enabled() {
            std::env::var_os("APPDATA").and_then(|base| {
                let dir = PathBuf::from(base).join("wc.dyblog.online");
                std::fs::create_dir_all(&dir).ok()?;
                let path = dir.join("last-clean.tsv");
                // 清单是滚动流水：追加写，不是每次清空。否则清一次自度就把涤除那批记录抹掉，
                // 归藏页的「按来源撤回」就只剩最后一次。超过 400 行时只留最后 400 行。
                if let Ok(meta) = std::fs::metadata(&path) {
                    if meta.len() > 64 * 1024 {
                        if let Ok(text) = std::fs::read_to_string(&path) {
                            let lines: Vec<&str> =
                                text.lines().filter(|l| !l.trim().is_empty()).collect();
                            let skip = lines.len().saturating_sub(400);
                            let _ = std::fs::write(&path, lines[skip..].join("\n") + "\n");
                        }
                    }
                }
                std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&path)
                    .ok()
            })
        } else {
            None
        };
        Mutex::new(file.map(std::io::BufWriter::new))
    })
}

/// Records one deleted path so a cleanup run can be audited afterwards.
/// 三列：字节 \t 来源 \t 路径（旧版只有两列，读的时候兼容）。
pub(crate) fn record(path: &Path) {
    let size = std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
    record_sized(path, size);
}

/// 同上，但体积由调用方给（目录的 metadata().len() 是 0，算过整棵树的就用这个）。
pub(crate) fn record_sized(path: &Path, size: u64) {
    record_batch(std::slice::from_ref(&(path.to_path_buf(), size)));
}

/// 一批一起写。原来每写一行就 flush 一次，几万个小文件就是几万次落盘；
/// 现在走缓冲区，由调用方在一批结束时 flush 一次。
pub(crate) fn record_batch(items: &[(PathBuf, u64)]) {
    record_batch_kind(items, false);
}

/// 同上，但标出这批「进了回收站没有」。
///
/// 直删（direct 通道：缓存、系统目录）根本不进回收站，撤回时永远找不到载荷。
/// 清单是恢复功能的唯一依据，如果把它们和可回收条目写成同一形态，界面就只能
/// 把它们当「暂时找不到」摆着 —— 那正是被用户点名的「糊弄」。所以这类条目在
/// 末尾多写一列 `不可还原`，读的一方据此不再把它们算进「还能撤回」。
pub(crate) fn record_batch_kind(items: &[(PathBuf, u64)], irrecoverable: bool) {
    if items.is_empty() {
        return;
    }
    let Ok(mut guard) = writer().lock() else {
        return;
    };
    if let Some(file) = guard.as_mut() {
        let tag = source()
            .lock()
            .map(|s| s.clone())
            .unwrap_or_else(|_| "涤除".to_string());
        for (path, size) in items {
            let path = friendly_path(path);
            if irrecoverable {
                let _ = writeln!(file, "{}\t{}\t{}\t{}", size, tag, path, IRRECOVERABLE_TAG);
            } else {
                let _ = writeln!(file, "{}\t{}\t{}", size, tag, path);
            }
        }
    }
}

/// 第四列的固定值。界面与解析器按它判断「这条再也拿不回来」。
pub(crate) const IRRECOVERABLE_TAG: &str = "不可还原";

/// 目录行的前缀。为什么要有这一种行：
/// 文件的时间戳 `CopyFileExW` 会带回来，目录不会 —— 逐件删（`recycle` 通道）时清掉的
/// 文件和「被清空的父目录」，还原后父目录是新建的，mtime 就是「现在」。
/// 2026-12-26 0.25.8 release 实测差的就是这一条：`nested` 的 mtime 是还原时刻，
/// 原件是 2020-01-02。所以清理现场（删除之前）把目录 mtime 记进清单，还原时回填。
pub(crate) const DIR_TAG: &str = "#dir";

/// 记一条目录：`#dir <ft> <来源> <路径>`，ft 是 Win32 FILETIME（100 ns）。
///
/// 单独一种行而不是第五列，是为了让不认识它的旧解析器（按 `\t` 切、首列转数字）
/// 像遇到 `#batch` 一样整行跳过，不把目录当成「0 字节的可还原条目」。
pub(crate) fn record_dir(path: &Path, ft: u64) {
    let path = friendly_path(path);
    let key = path.to_lowercase();
    if let Ok(mut seen) = dirs_seen().lock() {
        if !seen.insert(key) {
            return;
        }
    }
    let Ok(mut guard) = writer().lock() else {
        return;
    };
    if let Some(file) = guard.as_mut() {
        let tag = source()
            .lock()
            .map(|s| s.clone())
            .unwrap_or_else(|_| "涤除".to_string());
        let _ = writeln!(file, "{}\t{}\t{}\t{}", DIR_TAG, ft, tag, path);
    }
}

/// 把一条路径的整条祖先链的 mtime 记下来（含自身，若是目录）。
/// 还原端 `create_dir_all` 会把缺的每一层都新建出来，所以每一层都需要时间戳；
/// 只记直接父目录的话，多删了一层就还是「现在」。
///
/// **盘符根不记**（`D:\`、`\\?\C:\` 这类没有父目录的路径）。两个理由：根的 mtime 一直在变，
/// 记下来也是脏值；还原从不新建它，记了用不上。0.25.9 的第一版把根也记了，实测还原时
/// 真的把 `D:\` 的 mtime 改成了夹具的 2020-01-02 —— 那是污染用户的盘，不是保真。
///
/// 判断用 `parent().is_none()`，**不能**用 `components().count() <= 1`：
/// `d:\` 是「前缀 + 根」两个组件，按组件数判断会把盘符根当成普通目录记下来。
pub(crate) fn capture_dirs(path: &Path) {
    use std::os::windows::fs::MetadataExt;
    let mut current = Some(path);
    while let Some(node) = current {
        if node.parent().is_none() {
            break;
        }
        if let Ok(meta) = std::fs::metadata(node) {
            record_dir(node, meta.last_write_time());
        }
        current = node.parent().filter(|p| !p.as_os_str().is_empty());
    }
}

/// 清单里记「人看的那条路径」，不记 `\\?\` 前缀。
///
/// 清理时拿到的是 `canonicalize` 出来的 verbatim 形态（`\\?\C:\Users\…`），
/// 而回收站的 `$I` 记录里写的是 `C:\Users\…`，还原脚本按原路径反查时两串永远对不上，
/// 于是「能还原」永远是 0 项（2026-12-25 实测：清单 391 条、扫到 477 条 `$I`、匹配 0）。
/// 这里在落盘前就把前缀剥掉，改为人读形态；`\\?\UNC\srv\share` 还原成 `\\srv\share`。
fn friendly_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{}", rest);
    }
    if let Some(rest) = raw.strip_prefix(r"\\?\") {
        return rest.to_string();
    }
    raw.into_owned()
}

/// 把缓冲里的行落盘。撤销功能在同一进程内读清单，清理结束后必须调一次。
pub(crate) fn flush() {
    if let Ok(mut guard) = writer().lock() {
        if let Some(file) = guard.as_mut() {
            let _ = file.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::friendly_path;
    use std::path::Path;

    #[test]
    fn verbatim_prefix_is_stripped_from_manifest_paths() {
        // 回收站 $I 记录里的原路径是 `C:\Users\…`，清单必须写同一形态，否则还原时匹配不到。
        assert_eq!(
            friendly_path(Path::new(r"\\?\C:\Users\x\AppData\Local\Temp\a.db")),
            r"C:\Users\x\AppData\Local\Temp\a.db"
        );
        // 网络映射形态要还原成 `\\srv\share`，不能留 UNC\ 残段。
        assert_eq!(
            friendly_path(Path::new(r"\\?\UNC\srv\share\a.db")),
            r"\\srv\share\a.db"
        );
        // 本来就是普通路径，原样保留。
        assert_eq!(
            friendly_path(Path::new(r"D:\Download\a.bin")),
            r"D:\Download\a.bin"
        );
    }
}