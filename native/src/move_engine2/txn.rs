// 统一事务账。
//
// 现在两本账：老引擎的 manifest（MovedApps 下的 *.wc-move.json，可撤回）和
// move_engine2 的 journal（%LOCALAPPDATA%\Dustless\journal，可续/可退/可搬回）。
// 界面要合成一页显示，所以这里只做一件事：把两本账读成同一种行。
//
// 单一账本原则（这也是 is_moved 的修法）：
//   「这个应用搬了没有」不许在扫描时另算一个布尔值存着，必须由账本反查（ledger_app_state）。
//   扫描时算出来的 is_moved 会被这里的结论覆盖，账本说什么就是什么。
//
// 每条行都带 can_* 四个布尔，界面不需要自己判断阶段：
//   can_resume   没走完、可以接着搬
//   can_rollback 没走完、可以退干净
//   can_back     搬完了、可以搬回
//   can_undo     老引擎搬的、manifest 还在、可以撤销

use std::path::Path;

use crate::health::util;
use crate::move_engine2::journal::{self, Journal};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum TxnKind {
    App,
    Dir,
    Known,
}

impl TxnKind {
    pub fn text(&self) -> &'static str {
        match self {
            TxnKind::App => "App",
            TxnKind::Dir => "Dir",
            TxnKind::Known => "Known",
        }
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct TxnRow {
    pub kind: TxnKind,
    pub id: String,
    pub name: String,
    pub from: String,
    pub to: String,
    pub stage: String,
    pub detail: String,
    pub size: String,
    pub can_resume: bool,
    pub can_rollback: bool,
    pub can_back: bool,
    pub can_undo: bool,
}

fn plain(text: &str) -> String {
    for prefix in [r"\\?\", r"\??\"] {
        if let Some(rest) = text.strip_prefix(prefix) {
            return rest.to_string();
        }
    }
    text.to_string()
}

fn stage_text(stage: &str) -> &'static str {
    match stage {
        "plan" | "reserved" => "已登记",
        "renamed" => "已改名待复制",
        "copy_start" => "复制中",
        "copy_done" => "复制完，待校验",
        "verify_done" => "校验过",
        "rename_done" => "已改名",
        "link_created" => "指针已建",
        "backup_removed" => "旧目录已删",
        "done" => "完成",
        "cancelled" => "已取消",
        "rolled_back" => "已退干净",
        "failed" => "上次失败 · 可接着搬或退干净",
        _ => "进行中",
    }
}

fn last_done_back(records: &[journal::Record]) -> bool {
    records
        .iter()
        .rev()
        .find(|r| r.stage == "done")
        .map(|r| r.data.get("direction").and_then(|v| v.as_str()) == Some("back"))
        .unwrap_or(false)
}

/// 合并视图：新的在前，最多 60 条（够一页，不拖界面）。
pub fn txn_all() -> Vec<TxnRow> {
    let mut rows: Vec<(String, TxnRow)> = Vec::new();

    for id in journal::list_ids() {
        let journal = Journal::for_id(&id);
        let Some(snap) = journal.snapshot() else { continue };
        if !snap.kind.is_empty() && snap.kind != "app" && snap.kind != "known_folder" {
            continue;
        }
        let kind = match snap.kind.as_str() {
            "known_folder" => TxnKind::Known,
            _ => TxnKind::Dir,
        };
        let last = journal.last_stage().unwrap_or_default();
        let records = journal.records();
        let moved_back = last_done_back(&records);
        let ended = last == "done" || last == "rolled_back" || last == "cancelled";
        let stage = if moved_back {
            "已搬回".to_string()
        } else {
            stage_text(&last).to_string()
        };
        let name = Path::new(&snap.source)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| snap.source.clone());
        let when = id.find('Z').map(|z| &id[..z]).unwrap_or("");
        let when_text = if when.len() >= 16 { &when[..10] } else { "" };
        rows.push((
            id.clone(),
            TxnRow {
                kind,
                id: id.clone(),
                name,
                from: plain(&snap.source),
                to: plain(&snap.dest),
                stage,
                detail: format!(
                    "{}{} · {} / {} 个文件 · {}",
                    if when_text.is_empty() { String::new() } else { format!("{when_text} · ") },
                    if kind == TxnKind::Known { "默认目录" } else { "目录" },
                    util::human(snap.bytes),
                    snap.files,
                    plain(&snap.target_root)
                ),
                size: util::human(snap.bytes),
                can_resume: !ended && last != "done",
                can_rollback: !ended,
                can_back: last == "done" && !moved_back,
                can_undo: false,
            },
        ));
    }

    // 老引擎：manifest 里那些（没有 journal），补进同一张表
    if let Ok(list) = crate::move_engine::list_move_records() {
        for rec in list {
            let id = format!("legacy:{}", rec.key);
            let target_exists = Path::new(&rec.target_path).exists();
            rows.push((
                id.clone(),
                TxnRow {
                    kind: TxnKind::App,
                    id,
                    name: rec.display_name.clone(),
                    from: plain(&rec.source_path),
                    to: plain(&rec.target_path),
                    stage: if target_exists { "完成（老引擎）" } else { "目标缺失（老引擎）" }.to_string(),
                    detail: format!(
                        "程序搬家 · {} / {} 个文件 · 目标{}",
                        util::human(rec.size_bytes),
                        rec.file_count,
                        if target_exists { "在" } else { "不在" }
                    ),
                    size: util::human(rec.size_bytes),
                    can_resume: false,
                    can_rollback: false,
                    can_back: target_exists,
                    can_undo: target_exists,
                },
            ));
        }
    }

    rows.sort_by(|a, b| b.0.cmp(&a.0));
    rows.truncate(60);
    rows.into_iter().map(|(_, row)| row).collect()
}

#[derive(Debug, Clone)]
pub struct AppState {
    pub moved: bool,
    pub dest: Option<String>,
    pub stage: String,
    /// 来自哪个账本：journal / manifest
    pub source: &'static str,
}

/// 账本反查一个应用搬到哪了。journal 优先（新账更细），其次老 manifest。
pub fn ledger_app_state(source: &str) -> Option<AppState> {
    let want = util::long_path(Path::new(source)).to_string_lossy().trim_end_matches('\\').to_ascii_lowercase();
    let mut ids = journal::list_ids();
    ids.sort();
    ids.reverse();
    for id in ids.into_iter().take(200) {
        let journal = Journal::for_id(&id);
        let Some(snap) = journal.snapshot() else { continue };
        let got = util::long_path(Path::new(&snap.source)).to_string_lossy().trim_end_matches('\\').to_ascii_lowercase();
        if got != want {
            continue;
        }
        let last = journal.last_stage().unwrap_or_default();
        let moved = last == "done";
        let stage = if moved { "完成" } else { stage_text(&last) };
        return Some(AppState {
            moved,
            dest: Some(plain(&snap.dest)),
            stage: stage.to_string(),
            source: "journal",
        });
    }
    crate::move_engine::list_move_records()
        .ok()?
        .into_iter()
        .find(|rec| {
            util::long_path(Path::new(&rec.source_path))
                .to_string_lossy()
                .trim_end_matches('\\')
                .eq_ignore_ascii_case(&want)
        })
        .map(|rec| AppState {
            moved: true,
            dest: Some(plain(&rec.target_path)),
            stage: "完成（老引擎）".to_string(),
            source: "manifest",
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_text() {
        assert_eq!(TxnKind::Known.text(), "Known");
    }

    #[test]
    fn plain_strips_prefix() {
        assert_eq!(plain(r"\\?\E:\x"), r"E:\x");
    }

    #[test]
    fn txn_all_is_sorted_and_bounded() {
        let rows = txn_all();
        assert!(rows.len() <= 60);
        let mut prev = String::new();
        for r in rows.iter() {
            // 新的在前（id 里带时间戳），整表单调不增
            assert!(prev.is_empty() || r.id <= prev);
            prev = r.id.clone();
        }
    }
}
