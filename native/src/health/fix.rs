// 单条修复。规则：
//  - 一次只修一条，修前把 impact 原样打出来
//  - Never 一律拒绝（只能提示人工）
//  - 先备份到 %LOCALAPPDATA%\Dustless\backup\，备份目录写进 journal
//  - 失败按备份回滚；回滚失败也如实报，不假装成功
//  - 大目录超过备份上限就不备份，但必须当场说明「不可逆」

use super::model::{Fix, Item, Policy, Risk};
use super::policy::Store;
use super::util;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use winreg::enums::*;
use winreg::RegKey;

const BACKUP_CAP: u64 = 64 * 1024 * 1024;

pub struct Report {
    pub applied: bool,
    pub message: String,
    pub backup: Option<PathBuf>,
    pub journal: Option<PathBuf>,
}

#[derive(Serialize, Deserialize)]
struct BackupOp {
    kind: String,
    /// file / dir：原路径；reg：HIVE|KEY|VALUE
    path: String,
    /// 备份文件相对路径（在 backup/files/ 下）
    #[serde(default)]
    copy: String,
    #[serde(default)]
    hive: String,
    #[serde(default)]
    key: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    vtype: u32,
    #[serde(default)]
    data_hex: String,
    #[serde(default)]
    tree: Option<serde_json::Value>,
    #[serde(default)]
    absent: bool,
}

#[derive(Serialize, Deserialize)]
struct BackupFile {
    item: String,
    fix_kind: String,
    target: String,
    created: String,
    ops: Vec<BackupOp>,
}

fn base_dir() -> PathBuf {
    PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".into()))
        .join("Dustless")
}

fn stamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    util::format_epoch(secs).replace([':', '-', ' ', 'Z'], "").replace('T', "")
}

struct Journal {
    path: PathBuf,
    file: Option<std::fs::File>,
}

impl Journal {
    fn open(tag: &str) -> Journal {
        let dir = base_dir().join("journal");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(format!("fix-{}-{}.jsonl", stamp(), util::fnv8(tag)));
        let file = std::fs::OpenOptions::new().create(true).append(true).open(&path).ok();
        Journal { path, file }
    }

    fn note(&mut self, stage: &str, extra: serde_json::Value) {
        use std::io::Write;
        let Some(file) = self.file.as_mut() else { return };
        let line = serde_json::json!({
            "ts": util::format_epoch(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)),
            "stage": stage,
            "data": extra,
        });
        let _ = writeln!(file, "{line}");
        let _ = file.sync_data();
    }
}

pub fn preview(item: &Item) -> String {
    match &item.fix {
        Some(fix) => format!(
            "{}｜{}｜{}｜{}",
            item.name,
            if fix.reversible { "可回滚" } else { "不可逆" },
            if fix.needs_admin { "需管理员" } else { "无需提权" },
            fix.impact
        ),
        None => format!("{}｜没有可执行修复（只能人工处理）", item.name),
    }
}

/// 判断这一条现在能不能动手。返回 Ok(()) 或拒绝理由。
pub fn gate(item: &Item, store: &Store, assume_yes: bool) -> Result<(), String> {
    if item.risk == Risk::Never {
        return Err("Never 项不可自动修复：只能由人决定，程序不代做".into());
    }
    let policy = store.get(&item.id, item.risk);
    if policy == Policy::Off {
        return Err("这一项在设置里是「关闭」，先改回「询问」才能修".into());
    }
    if item.fix.is_none() {
        return Err("这一条没有可执行修复（需要人工处理）".into());
    }
    if policy == Policy::Ask && !assume_yes {
        return Err(format!(
            "这一条是「询问」策略，需要确认。原样展示影响：{}",
            preview(item)
        ));
    }
    Ok(())
}

pub fn apply(item: &Item, assume_yes: bool, store: &mut Store) -> Report {
    let deny = |msg: String| Report {
        applied: false,
        message: msg,
        backup: None,
        journal: None,
    };
    if let Err(reason) = gate(item, store, assume_yes) {
        return deny(reason);
    }
    let Some(fix) = item.fix.clone() else {
        return deny("没有可执行修复".into());
    };
    let mut journal = Journal::open(&item.id);
    journal.note("plan", serde_json::json!({
        "item": item.id,
        "risk": item.risk.as_str(),
        "policy": store.get(&item.id, item.risk).as_str(),
        "fix": fix.kind,
        "target": fix.target,
        "impact": fix.impact,
        "reversible": fix.reversible,
    }));

    if fix.kind == "manual" {
        journal.note("manual_only", serde_json::json!({"command": fix.target}));
        return Report {
            applied: false,
            message: format!(
                "这一条不由程序执行，原样给你命令：{}\n影响：{}\n{}",
                fix.target,
                fix.impact,
                if fix.needs_admin { "需要管理员权限。" } else { "" }
            ),
            backup: None,
            journal: Some(journal.path),
        };
    }

    let backup_dir = base_dir()
        .join("backup")
        .join(format!("{}-{}", stamp(), util::fnv8(&item.id)));
    if let Err(e) = std::fs::create_dir_all(backup_dir.join("files")) {
        return deny(format!("无法建立备份目录，未做任何改动：{e}"));
    }
    let mut record = BackupFile {
        item: item.id.clone(),
        fix_kind: fix.kind.clone(),
        target: fix.target.clone(),
        created: util::format_epoch(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
        ),
        ops: Vec::new(),
    };
    journal.note("backup_begin", serde_json::json!({"dir": backup_dir.to_string_lossy()}));

    let outcome = match fix.kind.as_str() {
        "delete_file" => delete_file(&fix, &mut record, &backup_dir),
        "delete_dir" => delete_dir(&fix, &mut record, &backup_dir),
        "temp_cleanup" => temp_cleanup(&fix),
        "empty_recycle" => empty_recycle(&fix),
        "reg_delete_value" => reg_delete_value(&fix, &mut record),
        "reg_delete_key" => reg_delete_key(&fix, &mut record),
        "path_entry_remove" => path_entry_remove(&fix, &mut record),
        other => Err(format!("未知修复类型 {other}")),
    };

    let _ = std::fs::write(
        backup_dir.join("restore.json"),
        serde_json::to_vec_pretty(&record).unwrap_or_default(),
    );

    match outcome {
        Ok(message) => {
            journal.note("done", serde_json::json!({"message": message}));
            Report {
                applied: true,
                message,
                backup: Some(backup_dir),
                journal: Some(journal.path),
            }
        }
        Err(error) => {
            journal.note("failed", serde_json::json!({"error": error}));
            let rollback = rollback(&record, &backup_dir);
            journal.note("rolled_back", serde_json::json!({"ok": rollback.is_ok(), "detail": format!("{rollback:?}")}));
            Report {
                applied: false,
                message: format!(
                    "修复失败：{error}\n回滚：{}",
                    match rollback {
                        Ok(()) => "已按备份还原".to_string(),
                        Err(e) => format!("未能完全还原（{e}）。备份仍在 {backup_dir}", backup_dir = backup_dir.display()),
                    }
                ),
                backup: Some(backup_dir),
                journal: Some(journal.path),
            }
        }
    }
}

fn delete_file(fix: &Fix, record: &mut BackupFile, dir: &Path) -> Result<String, String> {
    let path = PathBuf::from(&fix.target);
    if !path.is_file() {
        return Err(format!("目标已不存在：{}", path.display()));
    }
    let size = std::fs::metadata(util::long_path(&path)).map(|m| m.len()).unwrap_or(0);
    let mut copy = String::new();
    if size <= BACKUP_CAP {
        copy = format!("files/{}.bin", record.ops.len());
        let dst = dir.join(&copy);
        std::fs::copy(util::long_path(&path), util::long_path(&dst))
            .map_err(|e| format!("备份失败，未删除：{e}"))?;
    }
    record.ops.push(BackupOp {
        kind: "file".into(),
        path: util::short(&path),
        copy,
        hive: String::new(),
        key: String::new(),
        name: String::new(),
        vtype: 0,
        data_hex: String::new(),
        tree: None,
        absent: false,
    });
    std::fs::remove_file(util::long_path(&path)).map_err(|e| format!("删除失败：{e}"))?;
    Ok(format!("已删除 {}（{}）", path.display(), util::human(size)))
}

fn delete_dir(fix: &Fix, record: &mut BackupFile, dir: &Path) -> Result<String, String> {
    let path = PathBuf::from(&fix.target);
    if !path.is_dir() {
        return Err(format!("目标不是目录：{}", path.display()));
    }
    let mut budget = util::Budget::new(30_000);
    let size = util::tree_size(&path, &mut budget);
    let mut copy = String::new();
    let mut note = String::from("未备份（超过 64 MB 上限）");
    if size.bytes <= BACKUP_CAP {
        copy = format!("files/tree{}", record.ops.len());
        copy_tree(&path, &dir.join(&copy))?;
        note = "已备份整树".to_string();
    }
    record.ops.push(BackupOp {
        kind: "dir".into(),
        path: util::short(&path),
        copy,
        hive: String::new(),
        key: String::new(),
        name: String::new(),
        vtype: 0,
        data_hex: String::new(),
        tree: None,
        absent: false,
    });
    std::fs::remove_dir_all(util::long_path(&path)).map_err(|e| format!("删除失败：{e}"))?;
    Ok(format!(
        "已删除目录 {}（{}，{} 个文件，{}）",
        path.display(),
        util::human(size.bytes),
        size.files,
        note
    ))
}

fn copy_tree(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(util::long_path(dst)).map_err(|e| e.to_string())?;
    for entry in std::fs::read_dir(util::long_path(src)).map_err(|e| e.to_string())?.flatten() {
        let from = entry.path();
        let to = dst.join(entry.file_name());
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_dir() {
            copy_tree(&from, &to)?;
        } else if meta.is_file() {
            std::fs::copy(util::long_path(&from), util::long_path(&to)).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Restore a single file without replacing anything created after the backup.
///
/// 写入中途失败（copy / sync_all）时，会尽力删除本次调用由 create_new
/// 新建的半成品目标文件；清理失败只附加说明，不吞掉原始错误。
/// 此前已存在的同名文件走 AlreadyExists 分支，语义与中文文案不变，
/// 绝不删除或覆盖。
fn restore_file(src: &Path, dst: &Path) -> Result<(), String> {
    let mut input = std::fs::File::open(util::long_path(src)).map_err(|e| e.to_string())?;
    restore_file_from_reader(&mut input, dst)
}

/// 新建目标文件并从注入的读取者写入。抽成内部函数是为了让测试能塞入
/// 一个读 N 字节后返回 Err 的自定义 Read，触发 copy 中途失败。
fn restore_file_from_reader<R: std::io::Read>(input: &mut R, dst: &Path) -> Result<(), String> {
    use std::io;

    let mut output = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(util::long_path(dst))
        .map_err(|e| {
            if e.kind() == io::ErrorKind::AlreadyExists {
                format!("目标已存在，保留现有文件：{}", dst.display())
            } else {
                e.to_string()
            }
        })?;

    let write_result = io::copy(input, &mut output).and_then(|_| output.sync_all());
    // Windows 上句柄未关闭时无法删除，先关闭输出再清理半成品。
    drop(output);

    match write_result {
        Ok(()) => Ok(()),
        Err(error) => match std::fs::remove_file(util::long_path(dst)) {
            Ok(()) => Err(error.to_string()),
            Err(cleanup_error) => Err(format!(
                "{}（半成品文件清理失败：{}）",
                error, cleanup_error
            )),
        },
    }
}

/// Merge a backed-up tree into the original location without replacing files.
/// Existing directories are traversed so partially deleted trees can be filled
/// back in, while paths that now contain another kind of entry are preserved.
///
/// 失败清理采用可证明安全的保守取舍：
///  - 经 restore_file 写入失败的文件，由 restore_file 自行删除半成品；
///  - 进入目录前先记录本次调用之前 dst 是否已存在。只有「本次新建、子树
///    还原出错」的目录，才尝试用 remove_dir（目录非空时必然失败，安全）
///    移除；非空说明有兄弟项已完整还原成功，一律保留，绝不递归
///    remove_dir_all；
///  - 本次调用之前已存在的目录/文件，以及已完整还原成功的文件，
///    任何情况下都不删除。
fn restore_tree(src: &Path, dst: &Path) -> Result<(), String> {
    let existed = match std::fs::symlink_metadata(util::long_path(dst)) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(format!("目标变成了重解析路径，拒绝写入：{}", dst.display()));
        }
        Ok(meta) if !meta.is_dir() => {
            return Err(format!("目标已存在且不是目录，拒绝覆盖：{}", dst.display()));
        }
        Ok(_) => true,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            std::fs::create_dir(util::long_path(dst)).map_err(|e| e.to_string())?;
            false
        }
        Err(error) => return Err(error.to_string()),
    };

    let mut errors = Vec::new();
    for entry in std::fs::read_dir(util::long_path(src)).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        let meta = std::fs::symlink_metadata(util::long_path(&from)).map_err(|e| e.to_string())?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            if let Err(error) = restore_tree(&from, &to) {
                errors.push(error);
            }
        } else if meta.is_file() {
            if let Err(error) = restore_file(&from, &to) {
                errors.push(error);
            }
        }
    }

    // 本次新建的目录在子树出错后，若已为空（失败子项都被各自清理掉了），
    // 尽力移除；非空（有成功还原的兄弟项）则保留，remove_dir 本身会拒绝。
    if !existed && !errors.is_empty() {
        let _ = std::fs::remove_dir(util::long_path(dst));
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("；"))
    }
}

fn temp_cleanup(fix: &Fix) -> Result<String, String> {
    let root = PathBuf::from(&fix.target);
    if !root.is_dir() {
        return Err(format!("临时目录不存在：{}", root.display()));
    }
    let cutoff = std::time::SystemTime::now() - std::time::Duration::from_secs(7 * 86_400);
    let mut removed = 0u64;
    let mut bytes = 0u64;
    let mut skipped = 0u64;
    let mut stack = vec![root.clone()];
    while let Some(cur) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(util::long_path(&cur)) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if util::is_reparse(&path) {
                skipped += 1;
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                stack.push(path);
                continue;
            }
            let old = meta.modified().map(|t| t < cutoff).unwrap_or(false);
            if !old {
                continue;
            }
            match std::fs::remove_file(util::long_path(&path)) {
                Ok(()) => {
                    removed += 1;
                    bytes += meta.len();
                }
                Err(_) => skipped += 1, // 正在被用，跳过，不强删
            }
        }
    }
    Ok(format!("删除 {removed} 个 7 天以上的临时文件，共 {}；{skipped} 个跳过（被占用或重解析点）", util::human(bytes)))
}

fn empty_recycle(fix: &Fix) -> Result<String, String> {
    // 只清本账户能访问的：$Recycle.Bin\<SID>。别的账户的桶不动（也没权限）。
    let _ = fix;
    let mut removed = 0u64;
    let mut bytes = 0u64;
    let mut skipped = 0u64;
    for letter in util::logical_drives() {
        match empty_recycle_in(&letter) {
            Ok((r, s, b)) => {
                removed += r;
                skipped += s;
                bytes += b;
            }
            Err(_) => continue,
        }
    }
    // 一项也没删掉却又"跳过"了一堆，说明权限或占用出了问题。
    // 这时候报「清空回收站 0 项」等于骗人——12 月 13 日实测过：
    // 57,000 项全被拒，文案却是「完成」。宁可失败，也不许把它说成成功。
    if removed == 0 && skipped > 0 {
        return Err(format!(
            "一项也没删掉：{skipped} 项被系统拒绝。回收站可能被其他程序占用，或当前用户对回收站没有删除权限。"
        ));
    }
    Ok(format!("清空回收站 {removed} 项，{}；{skipped} 项跳过（权限或占用）", util::human(bytes)))
}

/// 从回收站的 `$I` 侧车文件里读「原始大小」（第 8..16 字节，u64 LE）。
/// 现在统一引擎走 `clean.rs` 的目录枚举（目录项自带大小），这里留着给别的诊断用。
#[allow(dead_code)]
fn sidecar_size(p: &std::path::Path) -> Option<u64> {
    let raw = std::fs::read(p).ok()?;
    if raw.len() < 16 {
        return None;
    }
    Some(u64::from_le_bytes(raw[8..16].try_into().ok()?))
}

/// 多个顶层条目一起删：一次起一批线程，共享一个游标。
/// 12 月 23 日那版并行删就用它；12 月 24 日实测多线程在小文件删除上反而慢
/// （1,141 对 1,281 文件/秒），回收站清空改回串行，这里只留作历史与诊断。
#[allow(dead_code)]
fn delete_many(items: &[std::path::PathBuf], workers: usize) -> (u64, u64) {
    use std::sync::atomic::{AtomicU64, Ordering};
    let removed = AtomicU64::new(0);
    let skipped = AtomicU64::new(0);
    let next = AtomicU64::new(0);
    let (removed, skipped, next) = (&removed, &skipped, &next);
    std::thread::scope(|s| {
        for _ in 0..workers.max(1) {
            s.spawn(move || loop {
                let i = next.fetch_add(1, Ordering::Relaxed) as usize;
                let Some(p) = items.get(i) else { break };
                let ok = if util::is_dir(p) {
                    std::fs::remove_dir_all(util::long_path(p)).is_ok()
                } else {
                    std::fs::remove_file(util::long_path(p)).is_ok()
                };
                if ok {
                    removed.fetch_add(1, Ordering::Relaxed);
                } else {
                    skipped.fetch_add(1, Ordering::Relaxed);
                }
            });
        }
    });
    (removed.load(Ordering::Relaxed), skipped.load(Ordering::Relaxed))
}

/// 清一卷的回收站桶。返回 (删掉几项, 跳过几项, 字节)。
///
/// 这里不再自己实现删除：`--bench-empty` 以前量的是这份代码，而界面清理走的是
/// `clean::purge_recycle_dir_observed`，两条实现并存，基准数字和产品对不上
/// （2026-12-24 查出的三处不一致之一）。现在统一交给 `clean::purge_recycle_volume`，
/// 账目（条目/文件/目录/跳过/前四条原因/耗时）在那一份里出。
pub fn empty_recycle_in(letter: &str) -> Result<(u64, u64, u64), String> {
    let root = PathBuf::from(format!("{letter}\\"));
    if !util::is_fixed_volume(&root) {
        return Err("不是固定卷".into());
    }
    let out = crate::clean::purge_recycle_volume(&format!("{letter}:\\"), None);
    if out.removed == 0 && out.skipped > 0 {
        return Err(format!(
            "一项也没删掉：{} 条被系统拒绝（首因：{}）",
            out.skipped,
            out.reasons.first().cloned().unwrap_or_else(|| "原因没取到".into())
        ));
    }
    Ok((out.removed, out.skipped, out.bytes))
}

#[allow(dead_code)]
fn current_sid() -> Result<String, String> {
    // whoami /user 的最后一段就是 SID；不走 WMI，也不猜。
    let Some((code, text)) = util::run("whoami", &["/user", "/fo", "csv", "/nh"]) else {
        return Err("取不到当前用户 SID（whoami 不可用）".into());
    };
    if code != 0 {
        return Err("取不到当前用户 SID（whoami 非零退出）".into());
    };
    text.split(',')
        .map(|s| s.trim().trim_matches('"'))
        .find(|s| s.starts_with("S-1-5-"))
        .map(|s| s.to_string())
        .ok_or_else(|| "whoami 输出里没有 SID".to_string())
}

fn hive_of(tag: &str) -> Option<winreg::HKEY> {
    match tag {
        "HKCU" => Some(HKEY_CURRENT_USER),
        "HKLM" => Some(HKEY_LOCAL_MACHINE),
        _ => None,
    }
}

fn reg_delete_value(fix: &Fix, record: &mut BackupFile) -> Result<String, String> {
    let parts: Vec<&str> = fix.target.split('|').collect();
    if parts.len() != 3 {
        return Err("reg_delete_value 的 target 必须是 TAG|KEY|VALUE".into());
    }
    let hive = hive_of(parts[0]).ok_or("未知 hive")?;
    let key = RegKey::predef(hive)
        .open_subkey_with_flags(parts[1], KEY_READ | KEY_WRITE)
        .map_err(|e| format!("注册表键打不开（可能需提权）：{e}"))?;
    let raw = key.get_raw_value(parts[2]).map_err(|e| format!("值不存在：{e}"))?;
    record.ops.push(BackupOp {
        kind: "reg".into(),
        path: format!("{}|{}|{}", parts[0], parts[1], parts[2]),
        copy: String::new(),
        hive: parts[0].into(),
        key: parts[1].into(),
        name: parts[2].into(),
        vtype: raw.vtype as u32,
        data_hex: hex_of(&raw.bytes),
        tree: None,
        absent: false,
    });
    key.delete_value(parts[2]).map_err(|e| format!("删除失败：{e}"))?;
    Ok(format!("已删除注册表值 {}|{}|{}（原值已备份）", parts[0], parts[1], parts[2]))
}

fn reg_delete_key(fix: &Fix, record: &mut BackupFile) -> Result<String, String> {
    let parts: Vec<&str> = fix.target.splitn(2, '|').collect();
    if parts.len() != 2 {
        return Err("reg_delete_key 的 target 必须是 TAG|KEY".into());
    }
    let hive = hive_of(parts[0]).ok_or("未知 hive")?;
    let parent_path = match parts[1].rfind('\\') {
        Some(i) => &parts[1][..i],
        None => return Err("键路径没有父级".into()),
    };
    let leaf = &parts[1][parent_path.len() + 1..];
    let root = RegKey::predef(hive);
    let parent = root
        .open_subkey_with_flags(parent_path, KEY_READ | KEY_WRITE)
        .map_err(|e| format!("父键打不开（可能需提权）：{e}"))?;
    let key = parent.open_subkey_with_flags(leaf, KEY_READ).map_err(|e| format!("子键打不开：{e}"))?;
    let tree = dump_key(&key, 0);
    record.ops.push(BackupOp {
        kind: "regkey".into(),
        path: format!("{}|{}", parts[0], parts[1]),
        copy: String::new(),
        hive: parts[0].into(),
        key: parts[1].into(),
        name: String::new(),
        vtype: 0,
        data_hex: String::new(),
        tree: Some(tree),
        absent: false,
    });
    parent.delete_subkey(leaf).map_err(|e| format!("删除失败：{e}"))?;
    Ok(format!("已删除注册表键 {}|{}（已整键导出到备份）", parts[0], parts[1]))
}

fn path_entry_remove(fix: &Fix, record: &mut BackupFile) -> Result<String, String> {
    let parts: Vec<&str> = fix.target.splitn(2, '|').collect();
    if parts.len() != 2 {
        return Err("path_entry_remove 的 target 必须是 TAG|ENTRY".into());
    }
    let (tag, entry) = (parts[0], parts[1]);
    let (hive, sub) = match tag {
        "HKCU" => (HKEY_CURRENT_USER, r"Environment".to_string()),
        "HKLM" => (HKEY_LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment".to_string()),
        _ => return Err("未知 hive".into()),
    };
    let key = RegKey::predef(hive)
        .open_subkey_with_flags(&sub, KEY_READ | KEY_WRITE)
        .map_err(|e| format!("Path 键打不开（HKLM 需提权）：{e}"))?;
    let raw = key.get_raw_value("Path").map_err(|e| format!("Path 读不到：{e}"))?;
    let vtype_code = raw.vtype as u32;
    let old = util::reg_text(&key, "Path").unwrap_or_default();
    let kept: Vec<String> = old
        .split(';')
        .filter(|s| !s.trim().is_empty())
        .filter(|s| s.trim() != entry.trim())
        .map(|s| s.trim().to_string())
        .collect();
    if kept.len() == old.split(';').filter(|s| !s.trim().is_empty()).count() {
        return Err("Path 里已经没有这一段（可能刚被别处改过）".into());
    }
    record.ops.push(BackupOp {
        kind: "reg".into(),
        path: format!("{tag}|{sub}|Path"),
        copy: String::new(),
        hive: tag.into(),
        key: sub.clone(),
        name: "Path".into(),
        vtype: vtype_code,
        data_hex: hex_of(&raw.bytes),
        tree: None,
        absent: false,
    });
    let joined = kept.join(";");
    set_reg_string(&key, "Path", &joined, reg_type_of(vtype_code))?;
    Ok(format!("已从 {tag} 的 Path 移除「{entry}」；剩余 {} 段（原值已备份）", kept.len()))
}

fn set_reg_string(key: &RegKey, name: &str, value: &str, vtype: winreg::enums::RegType) -> Result<(), String> {
    let mut bytes = Vec::new();
    for unit in value.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes.extend_from_slice(&[0, 0]);
    if vtype == REG_MULTI_SZ {
        bytes.extend_from_slice(&[0, 0]);
    }
    let raw = winreg::RegValue { vtype, bytes };
    key.set_raw_value(name, &raw).map_err(|e| e.to_string())
}

fn hex_of(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn unhex(text: &str) -> Vec<u8> {
    text.as_bytes()
        .chunks_exact(2)
        .map(|c| u8::from_str_radix(&String::from_utf8_lossy(c), 16).unwrap_or(0))
        .collect()
}

fn dump_key(key: &RegKey, depth: u32) -> serde_json::Value {
    let mut values = Vec::new();
    if depth < 8 {
        for (name, value) in key.enum_values().flatten() {
            values.push(serde_json::json!({
                "name": name,
                "vtype": value.vtype as u32,
                "data_hex": hex_of(&value.bytes),
            }));
        }
    }
    let mut subs = serde_json::Map::new();
    if depth < 8 {
        for name in key.enum_keys().flatten() {
            if let Ok(child) = key.open_subkey_with_flags(&name, KEY_READ) {
                subs.insert(name, dump_key(&child, depth + 1));
            }
        }
    }
    serde_json::json!({ "values": values, "subs": subs })
}

fn restore_key(parent: &RegKey, leaf: &str, tree: &serde_json::Value) -> Result<(), String> {
    let key = parent.create_subkey(leaf).map_err(|e| e.to_string())?.0;
    if let Some(values) = tree.get("values").and_then(|v| v.as_array()) {
        for value in values {
            let name = value.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let vtype = value.get("vtype").and_then(|v| v.as_u64()).unwrap_or(1) as u32;
            let data = unhex(value.get("data_hex").and_then(|v| v.as_str()).unwrap_or(""));
            let regtype = reg_type_of(vtype);
            let raw = winreg::RegValue { vtype: regtype, bytes: data };
            let _ = key.set_raw_value(name, &raw);
        }
    }
    if let Some(subs) = tree.get("subs").and_then(|v| v.as_object()) {
        for (name, child) in subs {
            restore_key(&key, name, child)?;
        }
    }
    Ok(())
}

fn reg_type_of(v: u32) -> winreg::enums::RegType {
    use winreg::enums::*;
    match v {
        0 => REG_NONE,
        1 => REG_SZ,
        2 => REG_EXPAND_SZ,
        3 => REG_BINARY,
        4 => REG_DWORD,
        7 => REG_MULTI_SZ,
        11 => REG_QWORD,
        _ => REG_SZ,
    }
}

/// 按备份回滚。失败会返回具体错误，绝不吞。
fn rollback(record: &BackupFile, dir: &Path) -> Result<(), String> {
    let mut errors = Vec::new();
    for op in record.ops.iter().rev() {
        match op.kind.as_str() {
            "file" => {
                if op.copy.is_empty() {
                    errors.push(format!("{} 没有备份文件，无法还原", op.path));
                    continue;
                }
                let src = dir.join(&op.copy);
                if let Err(e) = restore_file(&src, Path::new(&op.path)) {
                    errors.push(format!("还原 {} 失败：{e}", op.path));
                }
            }
            "dir" => {
                if op.copy.is_empty() {
                    errors.push(format!("{} 没备份（超上限），无法还原", op.path));
                    continue;
                }
                if let Err(e) = restore_tree(&dir.join(&op.copy), Path::new(&op.path)) {
                    errors.push(format!("还原目录 {} 失败：{e}", op.path));
                }
            }
            "reg" => {
                let Some(hive) = hive_of(&op.hive) else {
                    errors.push(format!("未知 hive {}", op.hive));
                    continue;
                };
                let key = match RegKey::predef(hive).open_subkey_with_flags(&op.key, KEY_WRITE) {
                    Ok(k) => k,
                    Err(e) => {
                        errors.push(format!("回滚时打不开 {}：{e}", op.key));
                        continue;
                    }
                };
                let raw = winreg::RegValue { vtype: reg_type_of(op.vtype), bytes: unhex(&op.data_hex) };
                if let Err(e) = key.set_raw_value(&op.name, &raw) {
                    errors.push(format!("写回 {}|{}|{} 失败：{e}", op.hive, op.key, op.name));
                }
            }
            "regkey" => {
                let Some(hive) = hive_of(&op.hive) else {
                    errors.push(format!("未知 hive {}", op.hive));
                    continue;
                };
                let Some(i) = op.key.rfind('\\') else {
                    errors.push("键路径没有父级".into());
                    continue;
                };
                let (parent_path, leaf) = (&op.key[..i], &op.key[i + 1..]);
                let parent = match RegKey::predef(hive).open_subkey_with_flags(parent_path, KEY_WRITE) {
                    Ok(k) => k,
                    Err(e) => {
                        errors.push(format!("回滚时打不开父键 {parent_path}：{e}"));
                        continue;
                    }
                };
                if let Some(tree) = &op.tree {
                    if let Err(e) = restore_key(&parent, leaf, tree) {
                        errors.push(format!("还原键 {} 失败：{e}", op.key));
                    }
                }
            }
            other => errors.push(format!("未知备份操作 {other}")),
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("；"))
    }
}

#[cfg(test)]
mod restore_tests {
    use super::{restore_file, restore_file_from_reader, restore_tree};
    use std::path::PathBuf;

    fn fixture_root() -> PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        // 夹具优先落到项目 .tools/tmp 下；目录创建失败再回退系统临时目录。
        // 注意路径里不能保留 `..` 段：long_path 加 `\\?\` 前缀后不再做
        // 规范化，`..` 会被拒（os error 123）。
        //
        // 2026-12-25 实测补一条：这台机器的 E 盘（本项目所在地）**删除是假成功**——
        // `DeleteFileW` 返 TRUE、`File::delete` 不抛错，文件却还在（同操作在 C/D 上正常）。
        // 于是「夹具放 .tools/tmp」这个偏好会让 restore 相关用例在收尾 `remove_dir` 时报
        // os error 145（目录非空），四条用例红。修法是不要假设「能建就一定能删」：
        // 落地前先建一个探针文件、删一次，删不掉就换下一个候选目录。
        let candidates = std::env::var("CARGO_MANIFEST_DIR")
            .ok()
            .map(PathBuf::from)
            .and_then(|dir| dir.parent().map(|parent| parent.join(".tools").join("tmp")))
            .into_iter()
            .chain(std::iter::once(std::env::temp_dir()))
            .collect::<Vec<_>>();
        let base = candidates
            .iter()
            .find(|dir| deletion_works(dir))
            .cloned()
            .unwrap_or_else(std::env::temp_dir);
        base.join(format!("dustless-health-restore-{}-{nonce}", std::process::id()))
    }

    /// 这个目录「真能删」吗：建目录 → 写探针 → 删探针 → 确认它真的消失。
    /// 存在假成功的卷（见上），只看 `create_dir_all` 成功是不够的。
    fn deletion_works(dir: &std::path::Path) -> bool {
        if std::fs::create_dir_all(dir).is_err() {
            return false;
        }
        let probe = dir.join(format!(".dustless-del-probe-{}", std::process::id()));
        if std::fs::write(&probe, b"probe").is_err() {
            return false;
        }
        let removed = std::fs::remove_file(&probe).is_ok();
        let gone = !probe.exists();
        let _ = std::fs::remove_file(&probe);
        removed && gone
    }

    /// 读满 fail_after 字节后返回模拟错误，用于触发 io::copy 中途失败。
    struct PartialReader {
        data: Vec<u8>,
        sent: usize,
        fail_after: usize,
    }

    impl std::io::Read for PartialReader {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.sent >= self.fail_after {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::Other,
                    "模拟复制中途失败",
                ));
            }
            let upper = self.fail_after.min(self.data.len());
            let n = (upper - self.sent).min(buf.len());
            buf[..n].copy_from_slice(&self.data[self.sent..self.sent + n]);
            self.sent += n;
            Ok(n)
        }
    }

    #[test]
    fn restoring_file_preserves_a_newer_target() {
        let root = fixture_root();
        std::fs::create_dir_all(&root).unwrap();
        let backup = root.join("backup.bin");
        let target = root.join("target.bin");
        std::fs::write(&backup, b"old").unwrap();
        std::fs::write(&target, b"new").unwrap();

        let result = restore_file(&backup, &target);

        assert!(result.is_err());
        assert_eq!(std::fs::read(&target).unwrap().as_slice(), b"new");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn restore_file_cleans_half_finished_target_when_copy_fails() {
        let root = fixture_root();
        std::fs::create_dir_all(&root).unwrap();
        let target = root.join("half.bin");
        let mut reader = PartialReader {
            data: b"hello world".to_vec(),
            sent: 0,
            fail_after: 3,
        };

        let result = restore_file_from_reader(&mut reader, &target);

        assert!(result.is_err());
        // 半成品目标文件必须被清理，路径不再存在
        assert!(!target.exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn restoring_tree_merges_missing_entries_without_replacing_existing_files() {
        let root = fixture_root();
        let backup = root.join("backup");
        let target = root.join("target");
        std::fs::create_dir_all(backup.join("nested")).unwrap();
        std::fs::create_dir_all(target.join("nested")).unwrap();
        std::fs::write(backup.join("nested").join("existing.txt"), b"old").unwrap();
        std::fs::write(target.join("nested").join("existing.txt"), b"new").unwrap();
        std::fs::write(backup.join("nested").join("missing.txt"), b"restored").unwrap();

        let result = restore_tree(&backup, &target);

        assert!(result.is_err());
        assert_eq!(
            std::fs::read(target.join("nested").join("existing.txt"))
                .unwrap()
                .as_slice(),
            b"new"
        );
        assert_eq!(
            std::fs::read(target.join("nested").join("missing.txt"))
                .unwrap()
                .as_slice(),
            b"restored"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn restoring_tree_failing_keeps_preexisting_files_and_no_half_products() {
        let root = fixture_root();
        let backup = root.join("backup");
        let target = root.join("target");
        std::fs::create_dir_all(&backup).unwrap();
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(backup.join("good.txt"), b"restored").unwrap();
        std::fs::write(backup.join("collision.txt"), b"backup-old").unwrap();
        std::fs::write(target.join("collision.txt"), b"keep-me").unwrap();

        let result = restore_tree(&backup, &target);

        assert!(result.is_err());
        // 此前已存在的目标文件内容原样保留
        assert_eq!(
            std::fs::read(target.join("collision.txt")).unwrap().as_slice(),
            b"keep-me"
        );
        // 补缺成功的新文件完整保留（保守语义不回滚已完整还原的文件）
        assert_eq!(
            std::fs::read(target.join("good.txt")).unwrap().as_slice(),
            b"restored"
        );
        // 目录内不得留下半成品文件，条目集合恰好等于上述两项
        let mut entries: Vec<String> = std::fs::read_dir(&target)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        entries.sort();
        assert_eq!(entries, vec!["collision.txt".to_string(), "good.txt".to_string()]);
        std::fs::remove_dir_all(root).unwrap();
    }
}
