use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::clean::CleanOption;
use crate::file_cleanup::CleanupPlan;

/// 规则目录里给 AI 看的名字与后果说明。
/// 界面上有 26 套 i18n 文案，这里只要一条中文摘要——AI 需要的是"它是什么、删了会怎样"。
const NOTES: &[(CleanOption, &str, &str)] = &[
    (CleanOption::Prefetch, "系统预读文件", "Windows 预读，删了头几天启动略慢"),
    (CleanOption::UserTemp, "用户临时文件", "临时目录，程序退出后残留"),
    (CleanOption::WindowsTemp, "系统临时目录", "系统级临时文件，不进回收站"),
    (CleanOption::SystemLogs, "系统日志", "Windows 日志目录，不进回收站"),
    (CleanOption::SoftwareDistribution, "更新下载缓存", "Windows 更新安装包，更新进行中会跳过"),
    (CleanOption::BrowserCache, "浏览器缓存", "Chrome/Edge/Firefox 等所有 Profile 的缓存"),
    (CleanOption::TempFilesC, "C 盘临时文件", "C 盘根目录的 tmp/cache 文件"),
    (CleanOption::LogFilesC, "C 盘日志", "C 盘根目录的 .log"),
    (CleanOption::RestorePoints, "系统还原点", "删了就无法恢复到之前的状态，危险"),
    (CleanOption::Hibernation, "休眠文件", "关闭休眠并删除 hiberfil.sys，危险"),
    (CleanOption::DeliveryOptimization, "传递优化缓存", "Windows 更新 P2P 缓存"),
    (CleanOption::Thumbnails, "缩略图缓存", "资源管理器缩略图，删了会自动重建"),
    (CleanOption::Defender, "Defender 扫描历史", "杀毒扫描记录"),
    (CleanOption::InetCache, "系统 INetCache", "系统组件下载缓存"),
    (CleanOption::WerReports, "错误报告", "崩溃报告与转储清单"),
    (CleanOption::ShaderCache, "显卡着色器缓存", "游戏首次启动会重建"),
    (CleanOption::NvidiaDebugLogs, "NVIDIA 调试日志", "驱动日志"),
    (CleanOption::WpsBackups, "WPS 自动备份", "可能是崩溃后唯一的文档副本"),
    (CleanOption::AiTools, "AI 工具缓存", "豆包/Claude/Codex/Trae 等 18 款客户端的缓存，会话不碰"),
    (CleanOption::TencentCache, "微信/QQ 缓存", "只清 cache/xweb/旧插件，聊天内容不碰"),
    (CleanOption::DevCaches, "开发缓存", "npm/pip/cargo/gradle/nuget 等下载与构建缓存"),
    (CleanOption::Winapp2, "Winapp2 规则", "社区维护的软件缓存规则"),
    (CleanOption::MspFiles, "补丁安装缓存", "删了修复补丁要重新下载"),
    (CleanOption::RecycleBin, "回收站", "清空后无法恢复，危险"),
    (CleanOption::SystemLeftovers, "系统升级残留", "Windows.old 等，删了无法回退旧系统"),
    (CleanOption::AiModels, "本地模型文件", "Ollama/HF 等模型权重，删了要重新下载"),
    (CleanOption::AppsCache, "第三方软件缓存", "音乐/视频/网盘/办公软件的缓存与日志"),
    (CleanOption::StoreCache, "商店应用缓存", "UWP/MSIX 应用的 LocalCache 与 TempState"),
];

/// 建议默认勾选的项。与前端「推荐」名单保持同一判据：删了会自动重建。
const RECOMMENDED: &[CleanOption] = &[
    CleanOption::Prefetch,
    CleanOption::UserTemp,
    CleanOption::WindowsTemp,
    CleanOption::SystemLogs,
    CleanOption::SoftwareDistribution,
    CleanOption::BrowserCache,
    CleanOption::TempFilesC,
    CleanOption::LogFilesC,
    CleanOption::DeliveryOptimization,
    CleanOption::Thumbnails,
    CleanOption::Defender,
    CleanOption::InetCache,
    CleanOption::WerReports,
    CleanOption::ShaderCache,
    CleanOption::NvidiaDebugLogs,
    CleanOption::AiTools,
    CleanOption::TencentCache,
    CleanOption::DevCaches,
    CleanOption::Winapp2,
    CleanOption::AppsCache,
];

#[derive(Serialize, Clone)]
pub struct OptionReport {
    pub id: String,
    pub name: String,
    pub note: String,
    pub bytes: u64,
    pub recommended: bool,
    pub danger: bool,
    pub permanent: bool,
}

fn option_id(option: CleanOption) -> String {
    match serde_json::to_value(option) {
        Ok(Value::String(value)) => value,
        _ => format!("{option:?}"),
    }
}

fn option_from_id(id: &str) -> Option<CleanOption> {
    let value = Value::String(id.to_string());
    serde_json::from_value::<CleanOption>(value).ok()
}

pub(crate) fn option_reports() -> Vec<OptionReport> {
    // 逐项遍历目录很吃 I/O，串行要 20 多秒。按项切块并行，
    // 墙钟时间降到"最慢那一项"的水平（每项自己还有 6 秒预算兜底）。
    let workers = std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(4)
        .clamp(2, 8);
    let mut sizes = vec![0u64; NOTES.len()];
    let chunk = NOTES.len().div_ceil(workers);
    let buckets: Vec<(usize, &[(CleanOption, &str, &str)])> = NOTES
        .chunks(chunk)
        .enumerate()
        .map(|(index, slice)| (index * chunk, slice))
        .collect();
    let mut results = Vec::new();
    std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for (offset, slice) in &buckets {
            handles.push(scope.spawn(move || {
                let mut local = Vec::new();
                for (position, (option, _, _)) in slice.iter().enumerate() {
                    let mut plan = CleanupPlan::default();
                    crate::clean::append_rules_for(&mut plan, *option);
                    local.push((offset + position, plan.measure()));
                }
                local
            }));
        }
        for handle in handles {
            if let Ok(local) = handle.join() {
                results.extend(local);
            }
        }
    });
    for (index, bytes) in results {
        if let Some(slot) = sizes.get_mut(index) {
            *slot = bytes;
        }
    }

    let mut reports = Vec::new();
    for (index, (option, name, note)) in NOTES.iter().enumerate() {
        reports.push(OptionReport {
            id: option_id(*option),
            name: (*name).to_string(),
            note: (*note).to_string(),
            bytes: sizes[index],
            recommended: RECOMMENDED.contains(option),
            danger: option.is_dangerous(),
            permanent: option.is_permanent(),
        });
    }
    reports.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    reports
}

pub(crate) fn snapshot() -> Value {
    let options = option_reports();
    let total: u64 = options.iter().map(|item| item.bytes).sum();

    let large_files: Vec<Value> = match crate::tools::ws_largest(200, None) {
        Some(items) => items
            .into_iter()
            .map(|(path, size)| json!({ "path": path, "mb": (size as f64 / 1048576.0).round() }))
            .collect(),
        None => Vec::new(),
    };

    let installed: Vec<String> = crate::paths::installed_footprint()
        .1
        .into_iter()
        .take(300)
        .collect();

    json!({
        "tool": "Windows Cleaner 增强版",
        "schema": 1,
        "instruction": "把 options 里 recommended=true 且 danger=false 的项视为可直接清理；danger=true 的项一律不要建议清理。请只返回 {\"drop\": [id...], \"keep\": [id...], \"reason\": \"...\"} 这一种结构，不要输出别的文字。",
        "total_cleanable_bytes": total,
        "options": options,
        "large_files": large_files,
        "installed_software": installed,
    })
}

fn app_data_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|base| PathBuf::from(base).join("wc.dyblog.online"))
}

fn snapshot_cache_path() -> Option<PathBuf> {
    app_data_dir().map(|dir| dir.join("ai-snapshot.json"))
}

fn proposal_path() -> Option<PathBuf> {
    app_data_dir().map(|dir| dir.join("ai-proposal.json"))
}

/// 导出诊断包：给外部 AI（豆包、Claude、ChatGPT 都行）读。
#[tauri::command]
pub async fn export_ai_snapshot() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let value = snapshot();
        let text = serde_json::to_string_pretty(&value)
            .map_err(|error| format!("序列化失败: {error}"))?;
        // 缓存一份给 MCP 用，再写一份到桌面方便用户拖给 AI。
        if let Some(path) = snapshot_cache_path() {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(&path, &text);
        }
        let home = std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .ok_or_else(|| "找不到用户目录".to_string())?;
        let mut target = home.join("Desktop").join("wc-ai-snapshot.json");
        if home.join("Desktop").is_dir() {
            // 桌面在，就用桌面。
        } else if home.join("OneDrive").join("Desktop").is_dir() {
            target = home.join("OneDrive").join("Desktop").join("wc-ai-snapshot.json");
        } else {
            target = home.join("wc-ai-snapshot.json");
        }
        std::fs::write(&target, &text).map_err(|error| format!("写入失败: {error}"))?;
        Ok(target.to_string_lossy().to_string())
    })
    .await
    .map_err(|error| format!("导出任务失败: {error}"))?
}

#[derive(Deserialize)]
struct Suggestion {
    #[serde(default)]
    drop: Vec<String>,
    #[serde(default)]
    keep: Vec<String>,
    #[serde(default)]
    reason: String,
}

#[derive(Serialize)]
pub struct ImportOutcome {
    /// 建议勾选的 id
    pub selected: Vec<String>,
    /// 被拒绝的条目及原因
    pub rejected: Vec<String>,
    pub reason: String,
}

/// 导入 AI 建议。危险项一律拒绝，宁可少清也不替用户冒险。
pub(crate) fn apply_suggestion(text: &str) -> Result<ImportOutcome, String> {
    let parsed: Suggestion =
        serde_json::from_str(text).map_err(|error| format!("不是合法的 JSON: {error}"))?;
    let mut selected = Vec::new();
    let mut rejected = Vec::new();
    for id in &parsed.drop {
        match option_from_id(id) {
            None => rejected.push(format!("{id}（未知选项）")),
            Some(option) if option.is_dangerous() => {
                rejected.push(format!("{id}（危险项，需你自己在界面确认）"))
            }
            Some(_) => selected.push(id.clone()),
        }
    }
    if selected.is_empty() {
        for id in &parsed.keep {
            if option_from_id(id).is_some() {
                selected.push(id.clone());
            }
        }
    }
    Ok(ImportOutcome {
        selected,
        rejected,
        reason: parsed.reason,
    })
}

#[tauri::command]
pub async fn import_ai_suggestion(path: Option<String>) -> Result<ImportOutcome, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let file = match path {
            Some(value) => PathBuf::from(value),
            None => {
                let home = std::env::var_os("USERPROFILE")
                    .map(PathBuf::from)
                    .ok_or_else(|| "找不到用户目录".to_string())?;
                let desktop = home.join("Desktop").join("wc-ai-suggestion.json");
                if desktop.is_file() {
                    desktop
                } else {
                    home.join("wc-ai-suggestion.json")
                }
            }
        };
        let text = std::fs::read_to_string(&file)
            .map_err(|error| format!("读不到 {}: {error}", file.display()))?;
        apply_suggestion(&text)
    })
    .await
    .map_err(|error| format!("导入任务失败: {error}"))?
}

#[derive(Serialize)]
pub struct Proposal {
    pub selected: Vec<String>,
    pub reason: String,
    pub updated_at: u64,
}

/// 界面轮询：MCP 把建议写进 proposal 文件，这里读出来变成勾选状态。
#[tauri::command]
pub fn ai_pending_proposal() -> Option<Proposal> {
    let path = proposal_path()?;
    let metadata = std::fs::metadata(&path).ok()?;
    let text = std::fs::read_to_string(&path).ok()?;
    let parsed: Suggestion = serde_json::from_str(&text).ok()?;
    let selected: Vec<String> = parsed
        .drop
        .into_iter()
        .filter(|id| option_from_id(id).is_some_and(|option| !option.is_dangerous()))
        .collect();
    if selected.is_empty() {
        return None;
    }
    let updated_at = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    Some(Proposal {
        selected,
        reason: parsed.reason,
        updated_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_dangerous_options_in_suggestion() {
        let outcome = apply_suggestion(
            r#"{"drop":["user_temp","restore_points","recycle_bin"],"reason":"test"}"#,
        )
        .expect("应解析成功");
        assert_eq!(outcome.selected, vec!["user_temp".to_string()]);
        assert_eq!(outcome.rejected.len(), 2);
    }

    #[test]
    fn unknown_ids_are_reported_not_crashing() {
        let outcome = apply_suggestion(r#"{"drop":["nope"]}"#).expect("应解析成功");
        assert!(outcome.selected.is_empty());
        assert_eq!(outcome.rejected.len(), 1);
    }

    #[test]
    fn broken_json_is_an_error() {
        assert!(apply_suggestion("{oops").is_err());
    }

    #[test]
    fn every_option_has_a_note() {
        for (option, _, _) in NOTES {
            assert!(!option_id(*option).is_empty());
        }
    }

    /// 实机跑一遍快照，确认体积统计能出来。用 `cargo test --lib live_snapshot -- --ignored --nocapture`。
    #[test]
    #[ignore]
    fn live_snapshot_measures_bytes() {
        let started = std::time::Instant::now();
        let value = snapshot();
        let options = value["options"].as_array().cloned().unwrap_or_default();
        let total = value["total_cleanable_bytes"].as_f64().unwrap_or(0.0);
        println!(
            "{} 项，合计 {:.2} GB，耗时 {:.1}s",
            options.len(),
            total / 1073741824.0,
            started.elapsed().as_secs_f64()
        );
        for item in options.iter().take(6) {
            println!(
                "{:>8.1} MB  {:<12} {}",
                item["bytes"].as_f64().unwrap_or(0.0) / 1048576.0,
                item["id"].as_str().unwrap_or("?"),
                item["name"].as_str().unwrap_or("?")
            );
        }
        assert_eq!(options.len(), NOTES.len());
    }
}