// 搬迁引擎 2 的界面前门。
//
// journal / target / known 那三层是照 CLI 写的（println! 打日志、return 退出），
// 界面要的是「返回一句话」和「Slint 能直接吃的行」。这一层只做这两件事，
// 不复制任何搬运逻辑：真正动手的仍然是 prepare / execute / run_steps /
// rollback / move_back / known_move。

use std::path::{Path, PathBuf};

use super::{
    app_key, busy, execute, guard, journal, known, move_back, prepare, rollback, run_steps, target,
    util, Journal, SourceLock,
};

/// 事务列表的一行。
pub struct TxnRow {
    pub id: String,
    pub name: String,
    pub stage: String,
    pub detail: String,
    /// 没走完才有「接着搬」「退干净」；只有搬完的目录才有「搬回」。
    pub can_resume: bool,
    pub can_rollback: bool,
    pub can_back: bool,
}

/// 检查结果：给「源目录」那块填四个格子。
pub struct Check {
    pub ok: bool,
    pub name: String,
    pub path: String,
    pub size: String,
    pub busy: Vec<String>,
    pub hint: String,
}

/// 界面上不显示 `\\?\` 这种长路径前缀，用户看着像乱码。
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
        "copy_start" => "复制中",
        "copy_done" => "复制完，待校验",
        "verify_done" => "校验过",
        "rename_done" => "已改名",
        "link_created" => "指针已建",
        "backup_removed" => "旧目录已删",
        "done" => "完成",
        "rolled_back" => "已退干净",
        "failed" => "上次失败 · 可接着搬或退干净",
        _ => "进行中",
    }
}

/// 最近事务，新的在前。最多 40 条，够看、不拖界面。
pub fn txns() -> Vec<TxnRow> {
    let mut ids = journal::list_ids();
    ids.sort();
    ids.reverse();
    ids.truncate(40);
    let mut out = Vec::new();
    for id in ids {
        let journal = Journal::for_id(&id);
        let Some(snap) = journal.snapshot() else {
            continue;
        };
        let name = Path::new(&snap.source)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| snap.source.clone());
        let stage = stage_text(journal.last_stage().as_deref().unwrap_or(""));
        let kind = if snap.kind == "known_folder" {
            "默认目录"
        } else {
            "目录"
        };
        let last = journal.last_stage().unwrap_or_default();
        // 最后一次 done 记的是 direction=back 就说明这条已经搬回去了，
        // 不能再给「搬回」按钮（再点一次只会报错）。
        let moved_back = journal
            .records()
            .iter()
            .rev()
            .find(|r| r.stage == "done")
            .map(|r| r.data.get("direction").and_then(|v| v.as_str()) == Some("back"))
            .unwrap_or(false);
        let stage = if moved_back { "已搬回" } else { stage };
        let ended = last == "done" || last == "rolled_back";
        // 默认目录改的是 Known Folder 指向，回迁得连注册表和指针一起处理，
        // 这一步还没做，所以不给「搬回」按钮，只留接着搬。
        let can_back = last == "done" && snap.kind != "known_folder" && !moved_back;
        out.push(TxnRow {
            id,
            name,
            stage: stage.to_string(),
            detail: format!(
                "{kind} · {} / {} 个文件 · {}",
                util::human(snap.bytes),
                snap.files,
                plain(&snap.target_root)
            ),
            can_resume: !ended,
            can_rollback: !ended,
            can_back,
        });
    }
    out
}

/// 目标根的快捷按钮：最近用过的，再补上本机固定盘符。
pub fn roots() -> Vec<String> {
    let cfg = target::load();
    let mut out: Vec<String> = Vec::new();
    let mut push = |text: &str| {
        let t = text.trim().trim_end_matches('\\');
        let t = if t.is_empty() { text.trim().to_string() } else { t.to_string() };
        if !t.is_empty() && !out.iter().any(|x| x.eq_ignore_ascii_case(&t)) {
            out.push(t);
        }
    };
    push(&cfg.default_root);
    for r in &cfg.recent {
        push(r);
    }
    for d in crate::clean::fixed_drives() {
        push(&d);
    }
    out.truncate(4);
    out
}

pub fn default_root() -> String {
    target::load().default_root
}

pub fn set_default(root: &str) -> Result<(), String> {
    target::set_default(Path::new(root))
}

/// 六个默认目录 + 当前实际路径。取不到就标出来，不假装没事。
pub fn known_rows() -> Vec<(String, String, String)> {
    known::FOLDERS
        .iter()
        .map(|f| {
            let current = known::current_path(f)
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|| "（取不到当前路径）".into());
            (f.id.to_string(), f.name.to_string(), current)
        })
        .collect()
}

/// 桌面是否被 OneDrive 接管：接上就提前说，不要等用户点下去才拒绝。
pub fn onedrive_note() -> String {
    let verdict = known::desktop_onedrive();
    if verdict.redirected {
        format!("桌面已被 OneDrive 接管：{}", verdict.detail)
    } else {
        String::new()
    }
}

/// 检查一条源目录：护栏、占用、体积、目标根容量一次问完。
pub fn check(source: &str, root: &str) -> Check {
    let path = PathBuf::from(source);
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| source.to_string());
    let hits = busy::detect(&path);
    let busy_names: Vec<String> = hits.iter().map(|h| h.name.clone()).collect();
    let root_path = if root.trim().is_empty() {
        None
    } else {
        Some(PathBuf::from(root.trim()))
    };
    let mut hint = String::new();
    if !hits.is_empty() {
        let list = busy_names.join("、");
        hint = format!("这些程序正占着：{list}。自己关掉再来（工具不杀进程）");
    }
    match prepare(&path, root_path.as_deref()) {
        Ok(plan) => {
            if hint.is_empty() {
                hint = format!("可以搬：{} → {}", plain(&plan.source), plain(&plan.dest));
            }
            Check {
                ok: true,
                name,
                path: source.to_string(),
                size: format!("{} / {} 个文件", util::human(plan.bytes), plan.files),
                busy: busy_names,
                hint,
            }
        }
        Err(e) => Check {
            ok: false,
            name,
            path: source.to_string(),
            size: String::new(),
            busy: busy_names,
            hint: if hint.is_empty() { e } else { hint },
        },
    }
}

/// 搬一个目录。返回成功时给别人看的一句话。
pub fn run_move(source: &str, root: &str) -> Result<String, String> {
    let path = PathBuf::from(source);
    let root_path = if root.trim().is_empty() {
        None
    } else {
        Some(PathBuf::from(root.trim()))
    };
    let plan = prepare(&path, root_path.as_deref())?;
    let started = std::time::Instant::now();
    execute(&plan)?;
    let _ = target::remember(&app_key(&path), Path::new(&plan.target_root));
    Ok(format!(
        "搬完：{} → {}（{} ms）",
        plain(&plan.source),
        plain(&plan.dest),
        started.elapsed().as_millis()
    ))
}

/// 断电/被杀之后接着走。
pub fn run_resume(id: &str) -> Result<String, String> {
    let journal = Journal::for_id(id);
    let Some(snap) = journal.snapshot() else {
        return Err(format!("找不到这条事务的快照：{id}"));
    };
    let records = journal.records();
    let (last, _failed) = journal::resume_point(&records);
    if matches!(last.as_deref(), Some("done") | Some("rolled_back")) {
        return Err("这条事务已经结束，不用恢复".into());
    }
    let _lock = SourceLock::acquire(Path::new(&snap.source))?;
    run_steps(&journal, &snap, last.as_deref().unwrap_or("plan"))?;
    Ok(format!("接着搬完成：{} → {}", snap.source, snap.dest))
}

/// 退干净：把半截暂存删掉，源目录复原。
pub fn run_rollback(id: &str) -> Result<String, String> {
    let journal = Journal::for_id(id);
    let Some(snap) = journal.snapshot() else {
        return Err(format!("找不到这条事务的快照：{id}"));
    };
    rollback(&journal, &snap)?;
    Ok(format!("已退干净，源目录复原：{}", snap.source))
}

/// 单项回迁：这一条从目标搬回原位，指针拆掉。不是批量。
pub fn run_back(id: &str) -> Result<String, String> {
    let journal = Journal::for_id(id);
    let Some(snap) = journal.snapshot() else {
        return Err(format!("找不到这条事务的快照：{id}"));
    };
    if journal.last_stage().as_deref() != Some("done") {
        return Err("这条事务还没走到完成，搬不回去（先接着搬或退干净）".into());
    }
    move_back(&journal, &snap)?;
    Ok(format!(
        "搬回完成：{} ← {}，指针已拆",
        plain(&snap.source),
        plain(&snap.dest)
    ))
}

/// 桌面/下载/音乐… 改指向。
pub fn run_known(folder_id: &str, root: &str) -> Result<String, String> {
    super::known_move(folder_id, root)
}

/// 一条目录的占用进程名，给「检查」之外的即时提示用。
pub fn busy_names(source: &str) -> Vec<String> {
    busy::detect(Path::new(source))
        .iter()
        .map(|h| h.name.clone())
        .collect()
}

/// 护栏结论：不能搬的理由，或空串。
pub fn guard_note(source: &str) -> String {
    let g = guard::inspect(Path::new(source));
    if g.allow {
        String::new()
    } else {
        g.reason
    }
}