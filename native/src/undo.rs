use serde::Serialize;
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

fn manifest_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|base| {
        PathBuf::from(base)
            .join("wc.dyblog.online")
            .join("last-clean.tsv")
    })
}

/// 读清单，返回小写原路径集合，同时返回清单写入时间。
fn read_manifest() -> (Vec<String>, Option<SystemTime>) {
    let Some(path) = manifest_path() else {
        return (Vec::new(), None);
    };
    let Ok(text) = fs::read_to_string(&path) else {
        return (Vec::new(), None);
    };
    let mtime = fs::metadata(&path).and_then(|m| m.modified()).ok();
    let paths = text
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(_, p)| p.trim().to_lowercase())
        .filter(|p| !p.is_empty())
        .collect();
    (paths, mtime)
}

/// 解析 $I 记录，返回 (原始路径, 字节数)。
fn parse_record(data: &[u8]) -> Option<(String, u64)> {
    if data.len() < 28 {
        return None;
    }
    let version = u64::from_le_bytes(data.get(0..8)?.try_into().ok()?) ;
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

/// 撤销上一次清理：按清单里的路径去回收站记录里反查，复制回原处。
pub(crate) fn restore_last_clean() -> RestoreReport {
    let mut report = RestoreReport {
        restored: 0,
        bytes: 0,
        skipped: 0,
        scanned: 0,
        items: Vec::new(),
        empty: false,
    };

    let (targets, mtime) = read_manifest();
    if targets.is_empty() {
        report.empty = true;
        return report;
    }

    // 清单写入时间即清理时间，往前留 10 分钟余量，避免逐条扫描整座回收站。
    let cutoff = mtime
        .and_then(|t| t.checked_sub(Duration::from_secs(600)))
        .unwrap_or_else(|| SystemTime::now() - Duration::from_secs(6 * 3600));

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
                let name = name.to_string_lossy();
                if !name.starts_with("$I") {
                    continue;
                }
                let path = entry.path();
                let Ok(meta) = entry.metadata() else { continue };
                if let Ok(modified) = meta.modified() {
                    if modified < cutoff {
                        continue;
                    }
                }
                let Ok(data) = fs::read(&path) else { continue };
                report.scanned += 1;
                let Some((original, size)) = parse_record(&data) else {
                    continue;
                };
                if !targets.iter().any(|t| *t == original.to_lowercase()) {
                    continue;
                }
                let payload = sid.path().join(format!("$R{}", &name[2..]));
                if !payload.exists() {
                    report.skipped += 1;
                    continue;
                }
                if restore_one(&payload, &original) {
                    let _ = fs::remove_file(&path);
                    report.restored += 1;
                    report.bytes += size;
                    report.items.push(original);
                } else {
                    report.skipped += 1;
                }
            }
        }
    }

    report
}

/// 清单里最近一次清理记录了多少条目（用于界面提示“上次清理清理了 N 项”）。
pub(crate) fn last_clean_entry_count() -> u64 {
    let (targets, _) = read_manifest();
    targets.len() as u64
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
}