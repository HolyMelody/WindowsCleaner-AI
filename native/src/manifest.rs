use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use std::io::Write;

static WRITER: OnceLock<Mutex<Option<std::io::BufWriter<std::fs::File>>>> = OnceLock::new();

/// 这一批删除算谁清的：涤除 / 自度 / 徙。归藏页按它分范围。
static SOURCE: OnceLock<Mutex<String>> = OnceLock::new();

fn source() -> &'static Mutex<String> {
    SOURCE.get_or_init(|| Mutex::new("涤除".to_string()))
}

/// 每一批清理开始前设一次。清单里每条都记下来源。
pub(crate) fn set_source(tag: &str) {
    if let Ok(mut guard) = source().lock() {
        *guard = tag.to_string();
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
            let _ = writeln!(file, "{}\t{}\t{}", size, tag, path.display());
        }
    }
}

/// 把缓冲里的行落盘。撤销功能在同一进程内读清单，清理结束后必须调一次。
pub(crate) fn flush() {
    if let Ok(mut guard) = writer().lock() {
        if let Some(file) = guard.as_mut() {
            let _ = file.flush();
        }
    }
}