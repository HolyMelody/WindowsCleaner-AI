// 体检模块的对外入口。main.rs 只需：
//     if health::health_cli(&std::env::args().collect::<Vec<_>>()) { return Ok(()); }
// 返回 true 表示这一条命令行已经处理完，应当退出。
//
// 命令行：
//   --health [--fresh] [--all]      跑一轮体检，打印摘要（默认 10 分钟内复用缓存）
//   --health-export <dir>           导出 health.json / health.tsv / health.md
//   --health-fix <id> [--yes]       只修一条；Ask 策略需要 --yes
//   --health-policy <id>=<v>        改策略（auto/ask/off），越上限会被夹回
//   --health-policy-list            列出所有项与当前策略
//   --health-cache-clear            清掉本轮缓存

pub mod export;
pub mod fix;
pub mod lnk;
pub mod model;
pub mod policy;
pub mod scan;
pub mod util;

use model::{Item, Policy, Risk, Status};
use std::path::PathBuf;

const CACHE_TTL_SECS: u64 = 600;

// 两档的边界：
//   首轮（没有缓存）必须深度——半份数据比没有数据更坏；
//   之后 30 分钟内一律快速——回收站、计划任务这些块一轮 40 多秒，
//   每点一次都重跑一遍是白等，不是严谨。
const FAST_TTL_SECS: u64 = 1_800;

fn cache_file() -> PathBuf {
    policy::dir().join("cache").join("health-last.json")
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn save_cache(items: &[Item], truncated: bool) {
    let path = cache_file();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let payload = serde_json::json!({
        "at": now_secs(),
        "truncated": truncated,
        "items": items,
    });
    if let Ok(bytes) = serde_json::to_vec(&payload) {
        let _ = std::fs::write(&path, bytes);
    }
}

fn load_cache() -> Option<(u64, bool, Vec<Item>)> {
    let bytes = std::fs::read(cache_file()).ok()?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let at = value.get("at")?.as_u64()?;
    let truncated = value.get("truncated").and_then(|v| v.as_bool()).unwrap_or(false);
    let items: Vec<Item> = serde_json::from_value(value.get("items")?.clone()).ok()?;
    Some((at, truncated, items))
}

fn run_scan(use_cache: bool) -> (Vec<Item>, bool, u128, Option<u64>, Vec<(&'static str, u128)>) {
    if use_cache {
        if let Some((at, truncated, items)) = load_cache() {
            if now_secs().saturating_sub(at) < CACHE_TTL_SECS {
                return (items, truncated, 0, Some(now_secs().saturating_sub(at)), Vec::new());
            }
        }
    }
    // fresh=true 时连 apps 的计划任务缓存也强制重查：--health --fresh 的语义是
    // 「现在就跑一遍」，不能因为 tasks.json 还有 9 分钟就返回旧结果。
    let outcome = scan::all(120_000, !use_cache);
    save_cache(&outcome.items, outcome.truncated);
    (outcome.items, outcome.truncated, outcome.millis, None, outcome.phases)
}

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}

fn has(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

fn status_label(status: Status) -> &'static str {
    match status {
        Status::Ok => "正常",
        Status::Warn => "注意",
        Status::Bad => "异常",
        Status::Unknown => "未知",
    }
}

fn print_summary(
    items: &[Item],
    truncated: bool,
    millis: u128,
    cached: Option<u64>,
    show_all: bool,
    store: &policy::Store,
    phases: &[(&'static str, u128)],
) {
    let (mut ok, mut warn, mut bad, mut unknown) = (0, 0, 0, 0);
    for item in items {
        match item.status {
            Status::Ok => ok += 1,
            Status::Warn => warn += 1,
            Status::Bad => bad += 1,
            Status::Unknown => unknown += 1,
        }
    }
    println!(
        "health items={} ok={ok} warn={warn} bad={bad} unknown={unknown} truncated={truncated} ms={} source={}",
        items.len(),
        millis,
        match cached {
            Some(age) => format!("cache({age}s)"),
            None => "scan".to_string(),
        }
    );
    if !phases.is_empty() {
        let text: Vec<String> = phases.iter().map(|(n, ms)| format!("{n}={ms}ms")).collect();
        println!("phases {}", text.join(" "));
    }
    for item in items {
        if !show_all && item.status == Status::Ok {
            continue;
        }
        let fix = match &item.fix {
            Some(fix) => fix.kind.clone(),
            None => "-".to_string(),
        };
        println!(
            "[{}] {:<7} {:<8} {} | {} | 修复={}{}",
            status_label(item.status),
            item.risk.as_str(),
            store.get(&item.id, item.risk).label(),
            item.id,
            item.detail,
            fix,
            if item.risk == Risk::Never { "（只能人工）" } else { "" }
        );
        for e in item.evidence.iter().take(4) {
            println!("        · [{}] {} :: {}", e.kind, e.target, e.detail);
        }
    }
}

pub fn health_cli(args: &[String]) -> bool {
    let wants = args.iter().any(|a| {
        a == "--health"
            || a == "--health-scan"
            || a.starts_with("--health-")
    });
    if !wants {
        return false;
    }
    let mut store = policy::Store::load();

    if has(args, "--health-task") {
        // 计划任务枚举单独跑：它要 spawn schtasks，本机 257 个任务约 16 秒，
        // 不适合塞进默认扫描的紧凑预算里，但用户要单独查的时候必须给足时间。
        let items = scan::apps::tasks_check(true, 45_000);
        for item in &items {
            println!(
                "[{}] {} {}\n  {}\n  {}",
                item.status.as_str(),
                item.risk.as_str(),
                item.id,
                item.detail,
                item.evidence
                    .iter()
                    .map(|e| format!("{} :: {} :: {}", e.kind, e.target, e.detail))
                    .collect::<Vec<_>>()
                    .join("\n  ")
            );
        }
        return true;
    }

    if has(args, "--health-cache-clear") {
        let _ = std::fs::remove_file(cache_file());
        println!("health-cache cleared");
        return true;
    }

    if has(args, "--health-policy-list") {
        let (items, _, _, _, _) = run_scan(true);
        for item in items {
            println!(
                "{:<44} {:<8} {:<6} requested={}",
                item.id,
                item.risk.as_str(),
                store.get(&item.id, item.risk).as_str(),
                store.requested(&item.id, item.risk).as_str()
            );
        }
        return true;
    }

    if let Some(spec) = arg_value(args, "--health-policy") {
        let Some((id, value)) = spec.split_once('=') else {
            println!("用法：--health-policy <id>=<auto|ask|off>");
            return true;
        };
        let Some(wanted) = Policy::parse(value) else {
            println!("策略只能是 auto / ask / off");
            return true;
        };
        let (items, _, _, _, _) = run_scan(true);
        let Some(item) = items.iter().find(|i| i.id == id) else {
            println!("没有这一项：{id}（先用 --health-policy-list 看 id）");
            return true;
        };
        let effective = store.set(&id, item.risk, wanted);
        match store.save() {
            Ok(()) => println!(
                "policy {id} risk={} wanted={} effective={}{}",
                item.risk.as_str(),
                wanted.as_str(),
                effective.as_str(),
                if effective != wanted {
                    "（已按上限夹紧：Never/Confirm 不能到 auto）"
                } else {
                    ""
                }
            ),
            Err(e) => println!("policy 写入失败：{e}"),
        }
        return true;
    }

    if let Some(id) = arg_value(args, "--health-fix") {
        let (items, _, _, _, _) = run_scan(true);
        let Some(item) = items.iter().find(|i| i.id == id).cloned() else {
            println!("没有这一项：{id}");
            return true;
        };
        let report = fix::apply(&item, has(args, "--yes"), &mut store);
        println!("fix applied={} backup={:?}", report.applied, report.backup);
        println!("{}", report.message);
        return true;
    }

    if let Some(dir) = arg_value(args, "--health-export") {
        let fresh = has(args, "--fresh");
        let (items, truncated, millis, cached, _phases) = run_scan(!fresh);
        match export::write_all(
            std::path::Path::new(&dir),
            &items,
            truncated,
            &store,
            if millis == 0 { CACHE_TTL_SECS as u128 * 1000 } else { millis },
        ) {
            Ok(paths) => {
                for path in paths {
                    println!("export {}", path.display());
                }
                println!(
                    "export rows={} truncated={} source={}",
                    items.len(),
                    truncated,
                    if cached.is_some() { "cache" } else { "scan" }
                );
            }
            Err(e) => println!("export failed: {e}"),
        }
        return true;
    }

    // 默认：--health / --health-scan
    let fresh = has(args, "--fresh");
    let (items, truncated, millis, cached, phases) = run_scan(!fresh);
    print_summary(&items, truncated, millis, cached, has(args, "--all"), &store, &phases);
    if has(args, "--json") {
        println!("{}", serde_json::to_string_pretty(&items).unwrap_or_default());
    }
    true
}

/// 搬迁引擎 2 的 CLI 入口。main.rs 侧只需要这一行：
///
///     if health::move2_cli(&std::env::args().collect::<Vec<_>>()) { return Ok(()); }
///
/// 返回 true 表示「参数是 move2 的，已经处理完，主程序应当退出」。
/// 真正的实现在 crate::move_engine2，这里只是把它挂到同一个入口名下。
pub fn move2_cli(args: &[String]) -> bool {
    crate::move_engine2::move2_cli(args)
}

// ── 界面侧的前门（main.rs 用）────────────────────────────────────

/// 界面用：跑一轮体检，返回条目与是否被时间预算截断。
/// `fresh=false` 时 10 分钟内复用缓存——首轮要 47 秒，第二轮 27 秒，
/// 不能让人每切一次页就等一遍。
pub fn ui_scan(fresh: bool) -> (Vec<Item>, bool) {
    let (items, truncated, _millis, _cached, _phases) = run_scan(!fresh);
    (items, truncated)
}

/// 界面用：快速档。30 分钟内有结果就返回它（带年龄），否则 None——
/// None 表示必须去跑一轮深度，别在界面线程里硬等。
pub fn ui_scan_cached() -> Option<(Vec<Item>, bool, u64)> {
    let (at, truncated, items) = load_cache()?;
    let age = now_secs().saturating_sub(at);
    if age < FAST_TTL_SECS {
        Some((items, truncated, age))
    } else {
        None
    }
}

/// 扫描进行中的那句话；没在扫返回 None。
pub fn ui_scan_status() -> Option<String> {
    scan::progress_text()
}

/// 扫描进度 0–1；没在扫返回 0。
pub fn ui_scan_ratio() -> f32 {
    scan::progress_ratio()
}

/// 体检的分类归属：按 id 前缀认，不按名字猜。
/// 一级只按「这东西归谁管」分，风险是二级筛选——反过来会让人
/// 在「安全」页里看到浏览器与系统还原点混在一起，等于没分。
/// 0 总览 / 1 浏览器 / 2 通信 / 3 开发 / 4 软件 / 5 系统
pub fn category(id: &str) -> usize {
    if id.starts_with("browser.") {
        1
    } else if id.starts_with("comm.") || id.starts_with("sync.") {
        2
    } else if id.starts_with("dev.") {
        3
    } else if id.starts_with("apps.") {
        4
    } else if id.starts_with("disk.") {
        5
    } else {
        0
    }
}

/// 界面用：当前生效策略。
pub fn ui_policy(id: &str, risk: Risk) -> Policy {
    policy::Store::load().get(id, risk)
}

/// 界面用：改一条策略并落盘，返回夹紧后的实际值。
pub fn ui_set_policy(id: &str, risk: Risk, wanted: Policy) -> Policy {
    let mut store = policy::Store::load();
    let effective = store.set(id, risk, wanted);
    let _ = store.save();
    effective
}

/// 界面用：导出到默认目录（设置目录下的 health 子目录）。
pub fn ui_export(items: &[Item], truncated: bool) -> Result<PathBuf, String> {
    let dir = policy::dir().join("health");
    let store = policy::Store::load();
    export::write_all(&dir, items, truncated, &store, 0).map(|_| dir)
}
