//! 清理日志：给每一次删除留证据链。
//!
//! 位置：`%APPDATA%\wc.dyblog.online\logs\cleanup_YYYYMMDD_HHMMSS.json`
//! 轮转：只保留最近 20 份。
//!
//! 设计约束（重要）：
//! - **不在热路径逐条写盘**。逐件删除现在是 3.1 ms/件，塞一次写盘或 fsync 会变成几十毫秒。
//!   所以先在一批（128 件）的粒度上攒进局部 Vec，整批结束才锁一次全局表。
//! - 条数封顶 50,000。超出后停止收集并置 `truncated`，避免 20 万件把内存吃掉 20 MB 以上。
//! - 每条都记「走的哪条通道」（recycle / direct）与「是否可还原」。别的清理器只记路径，
//!   出问题时只能追责；我们记了通道，就能回答「能不能拿回来」。

use std::path::PathBuf;

pub(crate) struct Item {
    pub path: String,
    pub size: u64,
    /// "recycle" = 写 `$I` + rename 进桶（可还原）；"direct" = 直接删（不可还原）。
    pub channel: &'static str,
    pub ok: bool,
    pub reason: String,
}

const CAP: usize = 50_000;

/// 极端性能场景可以关掉记账（`DUSTLESS_NO_JOURNAL=1`）。
/// 默认开：日志是证据链，不是调试开关。
pub(crate) fn enabled() -> bool {
    std::env::var_os("DUSTLESS_NO_JOURNAL").is_none()
}

static ITEMS: std::sync::Mutex<Vec<Item>> = std::sync::Mutex::new(Vec::new());

/// 一批删除结束后调用一次。锁只在这里拿。
pub(crate) fn add_batch(batch: Vec<Item>) {
    if batch.is_empty() || !enabled() {
        return;
    }
    let mut guard = ITEMS.lock().unwrap_or_else(|error| error.into_inner());
    let room = CAP.saturating_sub(guard.len());
    if room == 0 {
        return;
    }
    if batch.len() <= room {
        guard.extend(batch);
    } else {
        guard.extend(batch.into_iter().take(room));
    }
}

pub(crate) fn len() -> usize {
    ITEMS
        .lock()
        .map(|guard| guard.len())
        .unwrap_or_default()
}

/// 写盘并轮转。返回文件路径；任何一步失败都返回 None，绝不让日志问题影响清理结果。
pub(crate) fn flush(started_epoch: u64, freed: u64, failed: u64) -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")?;
    let dir = PathBuf::from(base).join("wc.dyblog.online").join("logs");
    std::fs::create_dir_all(&dir).ok()?;

    let items = {
        let mut guard = ITEMS.lock().unwrap_or_else(|error| error.into_inner());
        std::mem::take(&mut *guard)
    };
    if items.is_empty() {
        return None;
    }

    let stamp = local_stamp();
    let path = dir.join(format!("cleanup_{stamp}.json"));

    let rows: Vec<serde_json::Value> = items
        .iter()
        .map(|item| {
            serde_json::json!({
                "path": item.path,
                "size": item.size,
                "channel": item.channel,
                "ok": item.ok,
                "reason": item.reason,
            })
        })
        .collect();

    let document = serde_json::json!({
        "version": 1,
        "started": started_epoch,
        "finished": epoch_secs(),
        "count": items.len(),
        "truncated": items.len() >= CAP,
        "freed_bytes": freed,
        "failed": failed,
        "items": rows,
    });

    let text = serde_json::to_string(&document).ok()?;
    std::fs::write(&path, text).ok()?;
    rotate(&dir, 20);
    Some(path)
}

fn rotate(dir: &std::path::Path, keep: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut logs: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("cleanup_")
        })
        .filter_map(|entry| {
            let modified = entry.metadata().ok()?.modified().ok()?;
            Some((modified, entry.path()))
        })
        .collect();
    if logs.len() <= keep {
        return;
    }
    logs.sort_by_key(|(time, _)| *time);
    let drop_count = logs.len() - keep;
    for (_, path) in logs.into_iter().take(drop_count) {
        let _ = std::fs::remove_file(path);
    }
}

pub(crate) fn epoch_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

#[repr(C)]
#[derive(Default)]
struct LocalTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

#[link(name = "kernel32")]
extern "system" {
    fn GetLocalTime(time: *mut LocalTime);
}

/// `YYYYMMDD_HHMMSS`，本地时间。不引 chrono：一个时区换算不值得多一个依赖。
fn local_stamp() -> String {
    let mut time = LocalTime::default();
    unsafe { GetLocalTime(&mut time) };
    format!(
        "{:04}{:02}{:02}_{:02}{:02}{:02}",
        time.year, time.month, time.day, time.hour, time.minute, time.second
    )
}