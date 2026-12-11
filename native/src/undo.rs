use serde::Serialize;
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

#[derive(Serialize, Clone)]
pub struct RestoreReport {
    pub restored: u64,
    pub bytes: u64,
    pub skipped: u64,
    pub scanned: u64,
    pub items: Vec<String>,
    /// 清单不存在或为空时为 true
    pub empty: bool,
}

/// 清单里的一条：谁清的、多大、原路径。
#[derive(Clone)]
pub struct Entry {
    pub path: String,
    pub size: u64,
    pub source: String,
}

fn manifest_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|base| {
        PathBuf::from(base)
            .join("wc.dyblog.online")
            .join("last-clean.tsv")
    })
}

/// 读清单：新格式三列（字节/来源/路径），旧格式两列（字节/路径，来源记为「旧记录」）。
fn read_entries() -> (Vec<Entry>, Option<SystemTime>) {
    let Some(path) = manifest_path() else {
        return (Vec::new(), None);
    };
    let Ok(text) = fs::read_to_string(&path) else {
        return (Vec::new(), None);
    };
    let mtime = fs::metadata(&path).and_then(|m| m.modified()).ok();
    let entries = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|line| {
            let mut it = line.splitn(3, '\t');
            let size: u64 = it.next()?.trim().parse().ok()?;
            let second = it.next()?;
            match it.next() {
                Some(rest) if !rest.trim().is_empty() => Some(Entry {
                    size,
                    source: second.trim().to_string(),
                    path: rest.trim().to_string(),
                }),
                _ => Some(Entry {
                    size,
                    source: "旧记录".to_string(),
                    path: second.trim().to_string(),
                }),
            }
        })
        .filter(|e| !e.path.is_empty())
        .collect();
    (entries, mtime)
}

/// 清单里的条目（给界面用，不带回收站核查）。
pub(crate) fn entries() -> Vec<Entry> {
    read_entries().0
}

/// 解析 $I 记录，返回 (原始路径, 字节数)。
fn parse_record(data: &[u8]) -> Option<(String, u64)> {
    if data.len() < 28 {
        return None;
    }
    let version = u64::from_le_bytes(data.get(0..8)?.try_into().ok()?);
    let size = u64::from_le_bytes(data.get(8..16)?.try_into().ok()?);
    let (offset, chars) = if version == 2 {
        let chars = u32::from_le_bytes(data.get(24..28)?.try_into().ok()?) as usize;
        (28usize, chars)
    } else {
        (24usize, 260usize)
    };
    if chars == 0 {
        return None;
    }
    let mut len = chars * 2;
    if offset + len > data.len() {
        len = data.len().saturating_sub(offset);
    }
    let units: Vec<u16> = data[offset..offset + len]
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|u| *u != 0)
        .collect();
    if units.is_empty() {
        return None;
    }
    Some((String::from_utf16_lossy(&units), size))
}

fn copy_dir_all(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir_all(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

fn restore_one(payload: &Path, original: &str) -> bool {
    let dest = PathBuf::from(original);
    let dest = if dest.exists() {
        PathBuf::from(format!("{original} (restored)"))
    } else {
        dest
    };
    if let Some(parent) = dest.parent() {
        if !parent.as_os_str().is_empty() && !parent.exists() && fs::create_dir_all(parent).is_err() {
            return false;
        }
    }
    let ok = if payload.is_dir() {
        copy_dir_all(payload, &dest).is_ok()
    } else {
        fs::copy(payload, &dest).is_ok()
    };
    if ok {
        let _ = if payload.is_dir() {
            fs::remove_dir_all(payload)
        } else {
            fs::remove_file(payload)
        };
    }
    ok
}

struct BinItem {
    i_file: PathBuf,
    payload: PathBuf,
    original: String,
    size: u64,
}

/// 扫一遍回收站，挑出清单时间窗内的 $I 记录。
fn scan_bin(mtime: Option<SystemTime>) -> Vec<BinItem> {
    let cutoff = mtime
        .and_then(|t| t.checked_sub(Duration::from_secs(600)))
        .unwrap_or_else(|| SystemTime::now() - Duration::from_secs(6 * 3600));
    let mut out = Vec::new();
    for drive in crate::paths::fixed_drives() {
        let bin = drive.join("$Recycle.Bin");
        let Ok(sids) = fs::read_dir(&bin) else {
            continue;
        };
        for sid in sids.flatten() {
            let Ok(files) = fs::read_dir(sid.path()) else {
                continue; // 其他用户的回收站目录，跳过
            };
            for entry in files.flatten() {
                let name = entry.file_name();
                let name = name.to_string_lossy().to_string();
                if !name.starts_with("$I") {
                    continue;
                }
                let Ok(meta) = entry.metadata() else { continue };
                if let Ok(modified) = meta.modified() {
                    if modified < cutoff {
                        continue;
                    }
                }
                let Ok(data) = fs::read(&entry.path()) else { continue };
                let Some((original, size)) = parse_record(&data) else {
                    continue;
                };
                out.push(BinItem {
                    i_file: entry.path(),
                    payload: sid.path().join(format!("$R{}", &name[2..])),
                    original,
                    size,
                });
            }
        }
    }
    out
}

/// 按范围复生：scope=None 表示全部；否则只收来源等于 scope 的条目。
pub(crate) fn restore_scope(scope: Option<&str>) -> RestoreReport {
    let mut report = RestoreReport {
        restored: 0,
        bytes: 0,
        skipped: 0,
        scanned: 0,
        items: Vec::new(),
        empty: false,
    };

    let (entries, mtime) = read_entries();
    let targets: HashSet<String> = entries
        .iter()
        .filter(|e| match scope {
            None => true,
            Some(s) => e.source.eq_ignore_ascii_case(s),
        })
        .map(|e| e.path.to_lowercase())
        .collect();
    if targets.is_empty() {
        report.empty = true;
        return report;
    }

    for item in scan_bin(mtime) {
        report.scanned += 1;
        if !targets.contains(&item.original.to_lowercase()) {
            continue;
        }
        if !item.payload.exists() {
            report.skipped += 1;
            continue;
        }
        if restore_one(&item.payload, &item.original) {
            let _ = fs::remove_file(&item.i_file);
            report.restored += 1;
            report.bytes += item.size;
            report.items.push(item.original);
        } else {
            report.skipped += 1;
        }
    }

    report
}

/// 撤销上一次清理（全部范围）。
pub(crate) fn restore_last_clean() -> RestoreReport {
    restore_scope(None)
}

/// 归藏页的明细：清单条目 + 现在还能不能在回收站里找到。
/// 返回 (路径, 字节, 来源, 是否可复生)。
pub(crate) fn audit(scope: Option<&str>) -> Vec<(String, u64, String, bool)> {
    let (entries, mtime) = read_entries();
    let alive: HashSet<String> = scan_bin(mtime)
        .iter()
        .filter(|i| i.payload.exists())
        .map(|i| i.original.to_lowercase())
        .collect();
    entries
        .into_iter()
        .filter(|e| match scope {
            None => true,
            Some(s) => e.source.eq_ignore_ascii_case(s),
        })
        .map(|e| {
            let live = alive.contains(&e.path.to_lowercase());
            (e.path, e.size, e.source, live)
        })
        .collect()
}

/// 清单里最近一次清理记录了多少条目（用于界面提示“上次清理清理了 N 项”）。
pub(crate) fn last_clean_entry_count() -> u64 {
    read_entries().0.len() as u64
}

#[cfg(test)]
mod tests {
    use super::parse_record;

    fn build_v2(path: &str, size: u64) -> Vec<u8> {
        let mut buf = Vec::new();
        buf.extend_from_slice(&2u64.to_le_bytes());
        buf.extend_from_slice(&size.to_le_bytes());
        buf.extend_from_slice(&0u64.to_le_bytes());
        buf.extend_from_slice(&((path.encode_utf16().count() + 1) as u32).to_le_bytes());
        for unit in path.encode_utf16() {
            buf.extend_from_slice(&unit.to_le_bytes());
        }
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf
    }

    #[test]
    fn parses_v2_record() {
        let data = build_v2(r"E:\app\xwechat_files\cache\a.dat", 4096);
        let (path, size) = parse_record(&data).expect("应能解析");
        assert_eq!(path, r"E:\app\xwechat_files\cache\a.dat");
        assert_eq!(size, 4096);
    }

    #[test]
    fn parses_v1_record() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&1u64.to_le_bytes());
        buf.extend_from_slice(&128u64.to_le_bytes());
        buf.extend_from_slice(&0u64.to_le_bytes());
        for unit in r"D:\temp\x.log".encode_utf16() {
            buf.extend_from_slice(&unit.to_le_bytes());
        }
        buf.extend_from_slice(&0u16.to_le_bytes());
        let (path, size) = parse_record(&buf).expect("应能解析");
        assert_eq!(path, r"D:\temp\x.log");
        assert_eq!(size, 128);
    }

    #[test]
    fn rejects_short_record() {
        assert!(parse_record(&[2, 0, 0, 0]).is_none());
    }

    #[test]
    fn splits_three_column_manifest() {
        let line = "4096\t自度\tD:\\tmp\\a.log";
        let mut it = line.splitn(3, '\t');
        let size: u64 = it.next().unwrap().parse().unwrap();
        let src = it.next().unwrap();
        let path = it.next().unwrap();
        assert_eq!(size, 4096);
        assert_eq!(src, "自度");
        assert_eq!(path, r"D:\tmp\a.log");
    }
}