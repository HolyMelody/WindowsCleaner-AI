// 搬迁引擎 2 的界面前门。
//
// journal / target / known 那三层是照 CLI 写的（println! 打日志、return 退出），
// 界面要的是「返回一句话」和「Slint 能直接吃的行」。这一层只做这两件事，
// 不复制任何搬运逻辑：真正动手的仍然是 prepare / execute / run_steps /
// rollback / move_back / known_move。

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::{
    app_key, busy, copy, execute, guard, journal, known, move_back, prepare, rollback, run_steps,
    target, util, Journal, SourceLock,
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
    /// 真搬这一单会用哪种校验（人话）。检查说「可以搬」时，顺手把「搬完怎么算搬对了」交代清楚。
    pub verify: String,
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
        "back_copy_done" => "回迁：已复制回来",
        "back_verify_done" => "回迁：已校验",
        "back_pointed" => "回迁：已指回原位",
        "back_removed" => "回迁：副本已删",
        "done" => "完成",
        "rolled_back" => "已退干净",
        "failed" => "上次失败 · 可接着搬或退干净",
        _ => "进行中",
    }
}

/// 事务 id 头一段是时间戳，摘成「12-11 19:18」给人看。
/// 两种写法都得认：老的是 `2026-12-11T191851Z-…`，新的是 `2026-12-11191851Z-…`（没有 T）。
fn when_of(id: &str) -> String {
    let Some(z) = id.find('Z') else {
        return String::new();
    };
    let head = &id[..z];
    if head.len() < 16 || &head[4..5] != "-" || &head[7..8] != "-" {
        return String::new();
    }
    let date = &head[..10];
    let time = &head[head.len() - 6..];
    if !time.bytes().all(|b| b.is_ascii_digit()) {
        return String::new();
    }
    format!("{} {}:{}", &date[5..], &time[0..2], &time[2..4])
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
        // 目录与默认目录都能回迁了：目录拆指针，默认目录是复制回来再改指向（known_back）。
        let can_back = last == "done" && !moved_back;
        let when = when_of(&id);
        out.push(TxnRow {
            id,
            name,
            stage: stage.to_string(),
            detail: format!(
                "{}{kind} · {} / {} 个文件 · {}",
                if when.is_empty() { String::new() } else { format!("{when} · ") },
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
/// 第二项 true 表示「带路径」，界面上给宽一点；纯盘符画成小方块。
pub fn roots() -> Vec<(String, bool)> {
    let cfg = target::load();
    let mut out: Vec<(String, bool)> = Vec::new();
    let mut push = |text: &str| {
        let t = text.trim().trim_end_matches('\\');
        let t = if t.is_empty() { text.trim().to_string() } else { t.to_string() };
        if !t.is_empty() && !out.iter().any(|(x, _)| x.eq_ignore_ascii_case(&t)) {
            // 只有盘符（C: 或 C:\）的按钮画成小方块
            let wide = t.len() > 2;
            out.push((t, wide));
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

/// 六个默认目录 + 当前实际路径 + 可回迁的事务 id（没有就是空串）。
/// 取不到路径就标出来，不假装没事。
/// 一行「个人文件夹」：界面要的四件事——叫什么、现在指向哪、什么状态、占多少。
/// 体积不在这里量（Downloads 可能几十 GB，同步量会把进页拖住），
/// 由 measure_known 在后台量、cache_size 回填，界面先显示「—」。
pub struct KnownRow {
    pub id: String,
    pub name: String,
    pub current: String,
    /// 有值 = 有一条已完成未搬回的事务，右卡按钮变成「搬回 C 盘」
    pub back: String,
    /// 搬回去的落点（那条事务的原位），没得搬回就是空
    pub home: String,
    /// 磁盘上真实的目录名（Downloads / Desktop…），拼落点用
    pub sub: String,
    /// 已量到的体积，空 = 还没量
    pub size: String,
    pub status: String,
    /// 现在指向的不是 C 盘
    pub on_other: bool,
    /// 现在落在哪个盘（C / D / E…）
    pub drive: String,
}

/// 体积缓存：key = 目录 id。进程内只量一次，切页回来不用再等。
static SIZES: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

fn cached_size(id: &str) -> String {
    SIZES
        .lock()
        .ok()
        .and_then(|g| {
            g.iter()
                .find(|(k, _)| k == id)
                .map(|(_, v)| v.clone())
        })
        .unwrap_or_default()
}

fn cache_size(id: &str, size: String) {
    if let Ok(mut g) = SIZES.lock() {
        match g.iter_mut().find(|(k, _)| k == id) {
            Some(slot) => slot.1 = size,
            None => g.push((id.to_string(), size)),
        }
    }
}

pub fn clear_sizes() {
    if let Ok(mut g) = SIZES.lock() {
        g.clear();
    }
}

/// 后台量体积的时候要知道量哪几项。
pub fn known_ids() -> Vec<&'static str> {
    known::FOLDERS.iter().map(|f| f.id).collect()
}

/// 量一项的体积。只在后台线程调用。
pub fn measure_known(id: &str) -> Option<String> {
    let f = known::FOLDERS.iter().find(|f| f.id == id)?;
    let path = known::current_path(f)?;
    if !util::exists(&path) {
        return None;
    }
    let size = util::size_of(&path, 12_000);
    let text = if size.truncated {
        format!("{} +", util::human(size.bytes))
    } else {
        util::human(size.bytes)
    };
    cache_size(id, text.clone());
    Some(text)
}

pub fn known_rows() -> Vec<KnownRow> {
    known::FOLDERS
        .iter()
        .map(|f| {
            let path = known::current_path(f);
            let current = path
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|| "（取不到当前路径）".into());
            let back = known_back_id(f.id, &current);
            let (back_id, home) = match back {
                Some((id, src)) => (id, src),
                None => (String::new(), String::new()),
            };
            let sub = path
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| f.name.to_string());
            let drive = path
                .as_ref()
                .and_then(|p| util::volume_of(p))
                .map(|c| c.to_ascii_uppercase().to_string())
                .unwrap_or_default();
            let on_other = !drive.is_empty() && !drive.eq_ignore_ascii_case("C");
            let status = if on_other {
                if back_id.is_empty() {
                    format!("指向 {drive} 盘")
                } else {
                    format!("已搬到 {drive} 盘")
                }
            } else {
                "本机原样".to_string()
            };
            KnownRow {
                id: f.id.to_string(),
                name: f.name.to_string(),
                current,
                back: back_id,
                home,
                sub,
                size: cached_size(f.id),
                status,
                on_other,
                drive,
            }
        })
        .collect()
}

/// 这个默认目录此刻有没有一条已完成、还没搬回的事务。
/// 只认「当前指向 == 那条事务的目标」，用户自己手动改过就不给按钮。
/// 返回 (事务 id, 原位路径)：原位用来在右卡写清"搬回哪儿"。
fn known_back_id(folder_id: &str, current: &str) -> Option<(String, String)> {
    let mut ids = journal::list_ids();
    ids.sort();
    ids.reverse();
    let here = current.trim_end_matches('\\').to_lowercase();
    for id in ids.into_iter().take(80) {
        let journal = Journal::for_id(&id);
        let Some(snap) = journal.snapshot() else { continue };
        if snap.kind != "known_folder" || journal.last_stage().as_deref() != Some("done") {
            continue;
        }
        let records = journal.records();
        let moved_back = records
            .iter()
            .rev()
            .find(|r| r.stage == "done")
            .map(|r| r.data.get("direction").and_then(|v| v.as_str()) == Some("back"))
            .unwrap_or(false);
        if moved_back {
            continue;
        }
        let Some(fid) = records
            .iter()
            .find_map(|r| r.data.get("known_folder").and_then(|v| v.as_str()))
        else {
            continue;
        };
        if fid != folder_id {
            continue;
        }
        if plain(&snap.dest).trim_end_matches('\\').to_lowercase() != here {
            continue;
        }
        return Some((id, plain(&snap.source)));
    }
    None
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
/// 界面每 300ms 读一次：回来的比例给墨线，文字给那行小字。
/// phase=0 时返回 (0, "")，界面据此把进度条整条收掉。
pub fn progress() -> (f32, String) {
    let (phase, done, total, files, label) = super::progress_snapshot();
    if phase == 0 {
        return (0.0, String::new());
    }
    let ratio = if total > 0 {
        (done as f32 / total as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let text = match phase {
        1 => {
            let mut t = if total > 0 {
                format!("复制中 {} / {}", util::human(done), util::human(total))
            } else {
                format!("复制中 {}", util::human(done))
            };
            if files > 0 {
                t.push_str(&format!(" · {files} 个文件"));
            }
            if !label.is_empty() {
                t.push_str(&format!(" · {label}"));
            }
            t
        }
        2 => "校验中：先比大小，再按这单体量做首尾抽样或全量哈希".to_string(),
        _ => "收尾：改名、建指针、删旧副本".to_string(),
    };
    (ratio, text)
}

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
    // 上次搬被中断时，源目录已经被改名成 .<名字>.dustless-moving，
    // 用户再点「检查」只会看到「源不存在」。这里把话说明白：东西没丢，去事务列表接着搬。
    if !util::exists(&path) {
        if let (Some(parent), Some(fname)) = (path.parent(), path.file_name()) {
            let staged = parent.join(format!(".{}.dustless-moving", fname.to_string_lossy()));
            if util::exists(&staged) {
                return Check {
                    ok: false,
                    name,
                    path: source.to_string(),
                    size: String::new(),
                    busy: busy_names,
                    hint: format!(
                        "上次搬被中断，源已改名为 {}。东西在，去下面事务列表点那一行的「接着搬」。",
                        plain(&staged.to_string_lossy())
                    ),
                    verify: String::new(),
                };
            }
        }
    }
    if !hits.is_empty() {
        let list = busy_names.join("、");
        hint = format!("这些程序正占着：{list}。自己关掉再来（工具不杀进程）");
    }
    match prepare(&path, root_path.as_deref()) {
        Ok(plan) => {
            // 校验口径先定下来：界面上的「搬完怎么算搬对」必须与真搬一致，
            // 不然检查说「可以搬」、搬完却拿另一套标准，等于没交代。
            let vmode = check_verify_mode(plan.bytes);
            // 「检查」不能只看计划。计划是算出来的，读不读得动要真开一次文件才知道：
            // 实测 D:\Download\zz-skipfix2 里有 3 个 ACL deny 读的文件，prepare 照样报
            // 「可以搬 · 40 KB / 20 个文件」，直到真复制才炸（然后整体退回）。
            // 这就是「检查吹牛」，比不检查更坏。这里抽样开前 64 个文件试读。
            let probe = probe_readable(&path, 64);
            if let Err(first) = probe {
                return Check {
                    ok: false,
                    name,
                    path: source.to_string(),
                    size: format!("{} / {} 个文件（抽样试读没过）", util::human(plan.bytes), plan.files),
                    busy: busy_names,
                    hint: format!(
                        "有文件打不开，搬了也校验不了：{first}。先修权限，或把这几个挪走／删掉再来（真搬会整体退回，不会半搬）"
                    ),
                    verify: format!("{}·这单 {}", vmode.label(), util::human(plan.bytes)),
                };
            }
            if hint.is_empty() {
                hint = format!("可以搬：{} → {}", plain(&plan.source), plain(&plan.dest));
            }
            // 分级只看路径与扩展名，零成本。install 档要逐文件复制 ACL 与数据流，
            // 单个文件的成本是 data 档的几十倍——实测 2 GB 那一档跑不完。
            // 界面上必须写出来，否则用户会以为程序卡死。
            let install = matches!(
                copy::profile_for(&path),
                copy::Profile::Install
            );
            let tier = if install {
                if plan.files >= 2000 {
                    format!(
                        " · install 档（{} 个文件要逐个复制 ACL 与数据流，会明显慢）",
                        plan.files
                    )
                } else {
                    " · install 档（复制 ACL 与数据流）".to_string()
                }
            } else {
                String::new()
            };
            Check {
                ok: true,
                name,
                path: source.to_string(),
                size: format!("{} / {} 个文件{}", util::human(plan.bytes), plan.files, tier),
                busy: busy_names,
                hint,
                verify: format!("{}·这单 {}", vmode.label(), util::human(plan.bytes)),
            }
        }
        Err(e) => Check {
            ok: false,
            name,
            path: source.to_string(),
            size: String::new(),
            busy: busy_names,
            hint: if hint.is_empty() { e } else { hint },
            verify: String::new(),
        },
    }
}

/// 这一单会用哪种校验：环境变量可覆盖，否则按体量自动定。与真搬走的是同一个函数
/// （`super::verify_mode_for`），所以界面写的和实际做的一定一致。
fn check_verify_mode(bytes: u64) -> copy::Verify {
    super::verify_mode_for(bytes)
}

/// 抽样试读：开前 `limit` 个文件，谁打不开就把「路径 + 原因」原样返回。
/// 只读打开一次、不动内容。第 65 个才 deny 的情况这里查不出来，所以文案写「抽样」，
/// 绝不写「全部可读」——宁可说小一点。
fn probe_readable(dir: &Path, limit: usize) -> Result<(), String> {
    let mut seen = 0usize;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(next) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&next) else { continue };
        for entry in rd.flatten() {
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            let p = entry.path();
            if ft.is_dir() {
                stack.push(p);
                continue;
            }
            seen += 1;
            if seen > limit {
                return Ok(());
            }
            if let Err(e) = std::fs::File::open(&p) {
                return Err(format!("{}（{}）", plain(&p.to_string_lossy()), e));
            }
        }
    }
    Ok(())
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
    // 校验方式写在结论里。原来只说「搬完：…（N ms）」，用户无从判断搬得对不对；
    // 是不是逐字节读过全量，必须在同一条话里交代。
    let vmode = check_verify_mode(plan.bytes);
    Ok(format!(
        "搬完：{} → {}（{} ms，校验：{}）",
        plain(&plan.source),
        plain(&plan.dest),
        started.elapsed().as_millis(),
        vmode.label()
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

/// 单项回迁：这一条从目标搬回原位。目录拆指针；默认目录走 known_back（复制回来再改指向）。
pub fn run_back(id: &str) -> Result<String, String> {
    let journal = Journal::for_id(id);
    let Some(snap) = journal.snapshot() else {
        return Err(format!("找不到这条事务的快照：{id}"));
    };
    if journal.last_stage().as_deref() != Some("done") {
        return Err("这条事务还没走到完成，搬不回去（先接着搬或退干净）".into());
    }
    if snap.kind == "known_folder" {
        return super::known_back(id);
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