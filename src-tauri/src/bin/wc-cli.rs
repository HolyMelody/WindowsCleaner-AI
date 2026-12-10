//! OmniSweep 命令行（只读 + 提建议）。
//!
//! 没有界面也能拿到同一份数据：哪些项可清、多大、能不能撤销。
//! 所有子命令都不执行删除——删除留在界面里，因为它要有清单、回收站和撤销链。
//!
//! ```text
//! omnisweep-cli scan                       # 汇总表
//! omnisweep-cli scan --json                # 机器可读
//! omnisweep-cli list --safe-only --min-mb 50
//! omnisweep-cli explain ai_tools
//! omnisweep-cli propose --ids user_temp,dev_caches --reason "每周例行"
//! omnisweep-cli export --out D:\tmp\snap.json
//! ```

use std::path::PathBuf;

use serde_json::{json, Value};

const USAGE: &str = "\
OmniSweep CLI —— 只读清理清单，不执行删除

用法:
  omnisweep-cli scan   [--json] [--fresh]              汇总：共多少项、合计多大、每项状态
  omnisweep-cli list   [--json] [--safe-only] [--fresh]
                       [--min-mb N] [--limit N]         候选清单（按体积降序）
  omnisweep-cli explain <id> [--json] [--fresh]        单项解释：是什么、多大、删了会怎样
  omnisweep-cli propose --ids a,b,c [--reason 文本] [--fresh] [--dry-run]
                                                       写建议文件，界面上会弹提示；不删除
  omnisweep-cli export [--out 路径] [--fresh]          导出诊断包（默认桌面 wc-ai-snapshot.json）
  omnisweep-cli disk   [--json]                        C 盘体检：谁占地方、能搬什么、别删什么
  omnisweep-cli version | help

说明:
  默认读上一次导出/生成的快照，加 --fresh 会重新扫一遍（约 5–15 秒）。
  删除动作不经命令行，避免绕过回收站、清单与撤销。
";

fn data_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|base| PathBuf::from(base).join("wc.dyblog.online"))
}

fn cache_path() -> Option<PathBuf> {
    data_dir().map(|dir| dir.join("ai-snapshot.json"))
}

fn desktop_dir() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from)?;
    let desktop = home.join("Desktop");
    if desktop.is_dir() {
        return Some(desktop);
    }
    let onedrive = home.join("OneDrive").join("Desktop");
    if onedrive.is_dir() {
        return Some(onedrive);
    }
    Some(desktop)
}

fn read_cache() -> Option<Value> {
    let text = std::fs::read_to_string(cache_path()?).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_cache(value: &Value) -> Result<(), String> {
    let path = cache_path().ok_or_else(|| "找不到 APPDATA".to_string())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let text = serde_json::to_string_pretty(value).map_err(|error| error.to_string())?;
    std::fs::write(path, text).map_err(|error| error.to_string())
}

/// 拿快照：优先缓存，`--fresh` 或没有缓存时现场扫一遍。
fn load_snapshot(fresh: bool) -> Result<Value, String> {
    if !fresh {
        if let Some(cached) = read_cache() {
            return Ok(cached);
        }
    }
    eprintln!("正在扫描（约 5–15 秒）…");
    let snapshot = wc_lib::ai_snapshot();
    let _ = write_cache(&snapshot);
    Ok(snapshot)
}

fn human_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let value = bytes as f64;
    if value >= GB {
        format!("{:.2} GB", value / GB)
    } else if value >= MB {
        format!("{:.1} MB", value / MB)
    } else if value >= KB {
        format!("{:.0} KB", value / KB)
    } else {
        format!("{bytes} B")
    }
}

fn option_list(snapshot: &Value) -> Vec<&Value> {
    snapshot
        .get("options")
        .and_then(Value::as_array)
        .map(|list| list.iter().collect())
        .unwrap_or_default()
}

fn field_str<'a>(item: &'a Value, key: &str) -> &'a str {
    item.get(key).and_then(Value::as_str).unwrap_or("")
}

fn field_u64(item: &Value, key: &str) -> u64 {
    item.get(key).and_then(Value::as_u64).unwrap_or(0)
}

fn field_bool(item: &Value, key: &str) -> bool {
    item.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn flags(item: &Value) -> String {
    let mut parts = Vec::new();
    if field_bool(item, "danger") {
        parts.push("危险");
    } else if field_bool(item, "recommended") {
        parts.push("推荐");
    } else {
        parts.push("可清");
    }
    if field_bool(item, "permanent") {
        parts.push("不可撤销");
    }
    parts.join(" · ")
}

fn cmd_scan(snapshot: &Value, json_out: bool) {
    let options = option_list(snapshot);
    let total: u64 = options.iter().map(|item| field_u64(item, "bytes")).sum();
    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "tool": field_str(snapshot, "tool"),
                "total_cleanable_bytes": total,
                "count": options.len(),
                "options": options,
            }))
            .unwrap_or_default()
        );
        return;
    }
    println!(
        "共 {} 项，可清理合计 {}（体积是下限估计）\n",
        options.len(),
        human_size(total)
    );
    println!("{:>10}  {:<24}{}", "SIZE", "id", "状态");
    for item in &options {
        println!(
            "{:>10}  {:<24}{}",
            human_size(field_u64(item, "bytes")),
            field_str(item, "id"),
            flags(item)
        );
    }
    println!("\n提示: 想看图鉴就 `omnisweep-cli list --safe-only`，想看单项就 `explain <id>`。");
}

fn cmd_list(snapshot: &Value, json_out: bool, safe_only: bool, min_mb: u64, limit: usize) {
    let min_bytes = min_mb * 1024 * 1024;
    let mut items: Vec<&Value> = option_list(snapshot)
        .into_iter()
        .filter(|item| field_u64(item, "bytes") >= min_bytes)
        .filter(|item| !safe_only || (field_bool(item, "recommended") && !field_bool(item, "danger")))
        .collect();
    items.sort_by(|a, b| field_u64(b, "bytes").cmp(&field_u64(a, "bytes")));
    items.truncate(limit);

    if json_out {
        println!("{}", serde_json::to_string_pretty(&items).unwrap_or_default());
        return;
    }
    if items.is_empty() {
        println!("没有符合条件的项。");
        return;
    }
    for item in &items {
        println!(
            "{}  {:<22} {}",
            human_size(field_u64(item, "bytes")),
            field_str(item, "id"),
            field_str(item, "name")
        );
        let note = field_str(item, "note");
        if !note.is_empty() {
            println!("    {note}");
        }
        println!("    {}", flags(item));
        println!();
    }
}

fn cmd_explain(snapshot: &Value, id: &str, json_out: bool) -> i32 {
    let found = option_list(snapshot)
        .into_iter()
        .find(|item| field_str(item, "id") == id);
    let Some(item) = found else {
        eprintln!("没有 {id} 这一项。用 `omnisweep-cli list` 看看有哪些 id。");
        return 2;
    };
    if json_out {
        println!("{}", serde_json::to_string_pretty(item).unwrap_or_default());
        return 0;
    }
    println!("{}  ({})", field_str(item, "name"), id);
    println!("体积: {}", human_size(field_u64(item, "bytes")));
    println!("状态: {}", flags(item));
    println!("说明: {}", field_str(item, "note"));
    0
}

fn cmd_propose(snapshot: &Value, ids: &[String], reason: &str, dry_run: bool) -> i32 {
    if ids.is_empty() {
        eprintln!("--ids 是空的。例: --ids user_temp,dev_caches");
        return 2;
    }
    let options = option_list(snapshot);
    let mut accepted: Vec<String> = Vec::new();
    let mut rejected_danger: Vec<String> = Vec::new();
    let mut unknown: Vec<String> = Vec::new();
    for id in ids {
        match options.iter().find(|item| field_str(item, "id") == id) {
            Some(item) if field_bool(item, "danger") => rejected_danger.push(id.clone()),
            Some(_) => accepted.push(id.clone()),
            None => unknown.push(id.clone()),
        }
    }

    if accepted.is_empty() {
        eprintln!("没有一项可提交：危险项 {}，未知项 {}", rejected_danger.len(), unknown.len());
        for id in rejected_danger.iter().chain(unknown.iter()) {
            eprintln!("  - {id}");
        }
        return 3;
    }

    let payload = json!({ "drop": accepted, "reason": reason, "author": "ai" });
    if dry_run {
        // stdout 只留可直接喂给程序的 JSON，被拒的项走 stderr，方便管道
        for id in &rejected_danger {
            eprintln!("拒绝(危险): {id}");
        }
        for id in &unknown {
            eprintln!("未知 id: {id}");
        }
        println!("{}", serde_json::to_string_pretty(&payload).unwrap_or_default());
        return 0;
    }
    let Some(dir) = data_dir() else {
        eprintln!("找不到 APPDATA");
        return 1;
    };
    if let Err(error) = std::fs::create_dir_all(&dir) {
        eprintln!("创建目录失败: {error}");
        return 1;
    }
    let text = serde_json::to_string_pretty(&payload).unwrap_or_default();
    if let Err(error) = std::fs::write(dir.join("ai-proposal.json"), text) {
        eprintln!("写入失败: {error}");
        return 1;
    }
    println!("已提交 {} 项建议，界面会同步勾选（仍要自己点清理）：", accepted.len());
    for id in &accepted {
        println!("  + {id}");
    }
    if !rejected_danger.is_empty() {
        println!("已拒绝危险项 {}:", rejected_danger.len());
        for id in &rejected_danger {
            println!("  - {id}");
        }
    }
    if !unknown.is_empty() {
        println!("未知 id {}（拼错了？）:", unknown.len());
        for id in &unknown {
            println!("  ? {id}");
        }
    }
    0
}

fn cmd_export(snapshot: &Value, out: Option<&str>) -> i32 {
    let target = match out {
        Some(path) => PathBuf::from(path),
        None => match desktop_dir() {
            Some(dir) => dir.join("wc-ai-snapshot.json"),
            None => PathBuf::from("wc-ai-snapshot.json"),
        },
    };
    if let Some(parent) = target.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let text = serde_json::to_string_pretty(snapshot).unwrap_or_default();
    match std::fs::write(&target, text) {
        Ok(()) => {
            println!("已写出: {}", target.display());
            0
        }
        Err(error) => {
            eprintln!("写入失败: {error}");
            1
        }
    }
}

/// C 盘体检的人读版：四组各列名字、体积，末行给总计。
fn cmd_disk(report: &Value) {
    let number = |key: &str| report.get(key).and_then(Value::as_u64).unwrap_or(0);
    let rows = |key: &str| {
        report
            .get(key)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };

    println!(
        "C 盘: 已用 {} / 共 {}（可用 {}）",
        human_size(number("used")),
        human_size(number("total")),
        human_size(number("free")),
    );
    println!("体检耗时 {} ms\n", number("elapsed_ms"));

    let sections = [
        ("top", "空间都去哪了"),
        ("relocatable", "能整体搬走的"),
        ("defaults", "装在别的盘、数据写回 C 盘的"),
        ("report_only", "只报告，不建议清"),
    ];
    for (key, title) in sections {
        let items = rows(key);
        if items.is_empty() {
            continue;
        }
        println!("{title}");
        for item in items {
            let name = item.get("name").and_then(Value::as_str).unwrap_or("?");
            let bytes = item.get("bytes").and_then(Value::as_u64).unwrap_or(0);
            let note = item.get("note").and_then(Value::as_str).unwrap_or("");
            let partial = item.get("partial").and_then(Value::as_bool).unwrap_or(false);
            println!(
                "  {:>9}  {}{}",
                // 未数完的项只给下界，不假装那就是全部
                if partial {
                    format!("≥{}", human_size(bytes))
                } else {
                    human_size(bytes)
                },
                name,
                if partial { " (未数完)" } else { "" }
            );
            if !note.is_empty() {
                println!("             {note}");
            }
        }
        println!();
    }
    println!("这一份报告只读：不会删除、不会移动任何文件。");
}

fn parse_value<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    let index = args.iter().position(|arg| arg == name)?;
    args.get(index + 1).map(String::as_str)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        print!("{USAGE}");
        return;
    }
    let command = args[0].as_str();
    let rest = &args[1..];
    let json_out = rest.iter().any(|arg| arg == "--json");
    let fresh = rest.iter().any(|arg| arg == "--fresh");

    let code = match command {
        "help" | "--help" | "-h" => {
            print!("{USAGE}");
            0
        }
        "version" | "--version" | "-v" => {
            println!("omnisweep-cli {}", env!("CARGO_PKG_VERSION"));
            0
        }
        "scan" => match load_snapshot(fresh) {
            Ok(snapshot) => {
                cmd_scan(&snapshot, json_out);
                0
            }
            Err(error) => {
                eprintln!("扫描失败: {error}");
                1
            }
        },
        "list" => {
            let safe_only = rest.iter().any(|arg| arg == "--safe-only");
            let min_mb = parse_value(rest, "--min-mb")
                .and_then(|value| value.parse::<u64>().ok())
                .unwrap_or(0);
            let limit = parse_value(rest, "--limit")
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(50);
            match load_snapshot(fresh) {
                Ok(snapshot) => {
                    cmd_list(&snapshot, json_out, safe_only, min_mb, limit);
                    0
                }
                Err(error) => {
                    eprintln!("扫描失败: {error}");
                    1
                }
            }
        }
        "explain" => {
            let Some(id) = rest.iter().find(|arg| !arg.starts_with("--")) else {
                eprintln!("用法: omnisweep-cli explain <id>");
                return;
            };
            match load_snapshot(fresh) {
                Ok(snapshot) => cmd_explain(&snapshot, id, json_out),
                Err(error) => {
                    eprintln!("扫描失败: {error}");
                    1
                }
            }
        }
        "propose" => {
            let ids: Vec<String> = parse_value(rest, "--ids")
                .map(|value| {
                    value
                        .split(',')
                        .map(str::trim)
                        .filter(|part| !part.is_empty())
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            let reason = parse_value(rest, "--reason").unwrap_or("命令行建议");
            let dry_run = rest.iter().any(|arg| arg == "--dry-run");
            match load_snapshot(fresh) {
                Ok(snapshot) => cmd_propose(&snapshot, &ids, reason, dry_run),
                Err(error) => {
                    eprintln!("扫描失败: {error}");
                    1
                }
            }
        }
        "export" => match load_snapshot(fresh) {
            Ok(snapshot) => cmd_export(&snapshot, parse_value(rest, "--out")),
            Err(error) => {
                eprintln!("扫描失败: {error}");
                1
            }
        },
        "disk" => {
            if !json_out {
                eprintln!("正在统计 C 盘（24 小时内有缓存会直接复用；读盘慢的机器首次可能 1 分钟）…");
            }
            let report = wc_lib::c_drive_report(!rest.iter().any(|arg| arg == "--force"));
            if json_out {
                println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default());
            } else {
                cmd_disk(&report);
            }
            0
        }
        other => {
            eprintln!("未知子命令: {other}\n");
            print!("{USAGE}");
            2
        }
    };
    std::process::exit(code);
}