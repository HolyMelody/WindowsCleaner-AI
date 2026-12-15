// 搬迁事务的流水账。
// 每条记录一行 JSON，写完立刻 fdatasync：断电/被杀之后还能知道停在哪一步，
// 因此不需要在复制完才写清单（上游那样做，一旦中断就留永久残骸）。
//
// 目录：%LOCALAPPDATA%\Dustless\journal\<id>.jsonl
// 快照：%LOCALAPPDATA%\Dustless\journal\<id>.snapshot.json（几十个字段，压缩成一行更方便）
//
// 状态机（顺序即写入顺序，只增不改）：
//   plan → reserved → renamed → copy_start → copy_done → verify_done
//        → link_created → backup_removed → done
//   任一步失败：failed(stage, error)；回滚跑完：rolled_back
// 恢复时只认「最后一条成功记录」，从它的下一步继续。

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

pub const STAGES: &[&str] = &[
    "plan",
    "reserved",
    "renamed",
    "copy_start",
    "copy_done",
    "verify_done",
    "link_created",
    "backup_removed",
    "done",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Record {
    pub ts: String,
    pub stage: String,
    #[serde(default)]
    pub data: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snapshot {
    pub id: String,
    pub created_ts: String,
    pub kind: String, // "app" | "known_folder"
    pub source: String,
    pub staged: String,
    pub dest_staging: String,
    pub dest: String,
    pub target_root: String,
    pub files: u64,
    pub bytes: u64,
    pub needs_admin_dest: bool,
    pub browser_guard: bool,
    pub note: String,
}

pub fn journal_dir() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| "C:\\".into());
    PathBuf::from(base).join("Dustless").join("journal")
}

pub fn now_text() -> String {
    let secs = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    crate::health::util::format_epoch(secs)
}

/// 事务 id：时间 + 源路径指纹，人能看出是哪次搬迁，机器能对上目录。
pub fn make_id(source: &Path) -> String {
    let secs = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let name = source
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "root".into());
    let clean: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    format!(
        "{}-{}-{}",
        crate::health::util::format_epoch(secs).replace([':', ' '], ""),
        crate::health::util::fnv8(&source.to_string_lossy()),
        clean.trim_matches('-').chars().take(24).collect::<String>()
    )
}

pub struct Journal {
    pub id: String,
    path: PathBuf,
}

impl Journal {
    #[cfg(test)]
    pub(super) fn create_in(root: &Path, snapshot: &Snapshot) -> Result<Journal, String> {
        fs::create_dir_all(root).map_err(|e| e.to_string())?;
        let journal = Journal {
            id: snapshot.id.clone(),
            path: root.join(format!("{}.jsonl", snapshot.id)),
        };
        journal.write_snapshot(snapshot)?;
        journal.append("plan", serde_json::json!({"source": snapshot.source}))?;
        Ok(journal)
    }

    pub fn for_id(id: &str) -> Journal {
        Journal {
            id: id.to_string(),
            path: journal_dir().join(format!("{id}.jsonl")),
        }
    }

    pub fn create(id: &str, snapshot: &Snapshot) -> Result<Journal, String> {
        let journal = Journal::for_id(id);
        fs::create_dir_all(journal_dir()).map_err(|e| format!("建 journal 目录失败：{e}"))?;
        journal.write_snapshot(snapshot)?;
        // 先落一行 plan，文件先建出来，后面的 append 才有地方追
        journal.append("plan", serde_json::json!({"source": snapshot.source, "target_root": snapshot.target_root}))?;
        Ok(journal)
    }

    pub fn append(&self, stage: &str, data: serde_json::Value) -> Result<(), String> {
        let line = serde_json::to_string(&Record {
            ts: now_text(),
            stage: stage.to_string(),
            data,
        })
        .map_err(|e| e.to_string())?;
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(|e| format!("打开 journal 失败（{}）：{e}", self.path.display()))?;
        file.write_all(format!("{line}\n").as_bytes())
            .map_err(|e| e.to_string())?;
        // 关键：落到盘上再返回。写不进盘的事务等于没记。
        file.sync_data().map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn records(&self) -> Vec<Record> {
        let Ok(text) = fs::read_to_string(&self.path) else {
            return Vec::new();
        };
        text.lines()
            .filter_map(|line| serde_json::from_str::<Record>(line).ok())
            .collect()
    }

    pub fn last_stage(&self) -> Option<String> {
        self.records().last().map(|r| r.stage.clone())
    }

    pub fn snapshot_path(&self) -> PathBuf {
        self.path.with_extension("snapshot.json")
    }

    pub fn write_snapshot(&self, snap: &Snapshot) -> Result<(), String> {
        fs::create_dir_all(self.path.parent().ok_or("journal 缺少父目录")?)
            .map_err(|e| format!("建 journal 目录失败：{e}"))?;
        let text = serde_json::to_string_pretty(snap).map_err(|e| e.to_string())?;
        let tmp = self.snapshot_path().with_extension("json.tmp");
        fs::write(&tmp, text).map_err(|e| e.to_string())?;
        fs::rename(&tmp, self.snapshot_path()).map_err(|e| format!("写快照失败：{e}"))
    }

    pub fn snapshot(&self) -> Option<Snapshot> {
        let text = fs::read_to_string(self.snapshot_path()).ok()?;
        serde_json::from_str(&text).ok()
    }
}

pub fn list_ids() -> Vec<String> {
    let Ok(entries) = fs::read_dir(journal_dir()) else {
        return Vec::new();
    };
    let mut ids: Vec<String> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.strip_suffix(".jsonl").map(|s| s.to_string())
        })
        .collect();
    ids.sort();
    ids
}

/// 恢复点：返回「最后一个完成的阶段」和它的记录。
pub fn resume_point(records: &[Record]) -> (Option<String>, bool) {
    let mut last_stage: Option<String> = None;
    let mut failed_at: Option<String> = None;
    for rec in records {
        match rec.stage.as_str() {
            "failed" => {
                failed_at = rec
                    .data
                    .get("stage")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
            }
            "rolled_back" | "done" => {
                last_stage = Some(rec.stage.clone());
                failed_at = None;
            }
            other => {
                last_stage = Some(other.to_string());
                failed_at = None;
            }
        }
    }
    (last_stage, failed_at.is_some())
}
