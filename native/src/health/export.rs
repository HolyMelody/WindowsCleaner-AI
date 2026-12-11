// 导出：health.json / health.tsv / health.md。
// 内容自解释——带时间、机器、系统版本，每项都带 evidence 的出处。
// 导出的目的不是「好看」，是让用户拿去看、拿去问人。

use super::model::{Item, Policy, Risk};
use super::policy::Store;
use super::util;
use std::path::{Path, PathBuf};
use winreg::enums::*;
use winreg::RegKey;

pub struct Meta {
    pub time: String,
    pub machine: String,
    pub windows: String,
    pub build: String,
    pub user: String,
    pub elevated: bool,
}

pub fn meta() -> Meta {
    let key = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", KEY_READ)
        .ok();
    let product = key.as_ref().and_then(|k| k.get_value::<String, _>("ProductName").ok()).unwrap_or_default();
    let version = key.as_ref().and_then(|k| k.get_value::<String, _>("DisplayVersion").ok()).unwrap_or_default();
    let build = key
        .as_ref()
        .and_then(|k| k.get_value::<String, _>("CurrentBuild").ok())
        .unwrap_or_default();
    let ubr = key.as_ref().and_then(|k| k.get_value::<u32, _>("UBR").ok()).unwrap_or(0);
    Meta {
        time: super::util::format_epoch(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
        ),
        machine: std::env::var("COMPUTERNAME").unwrap_or_else(|_| "unknown".into()),
        windows: format!("{} {}", product, version).trim().to_string(),
        build: format!("{build}.{ubr}"),
        user: std::env::var("USERNAME").unwrap_or_else(|_| "unknown".into()),
        elevated: util::is_elevated(),
    }
}

pub fn write_all(dir: &Path, items: &[Item], truncated: bool, store: &Store, seconds: u128) -> Result<Vec<PathBuf>, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("建导出目录失败：{e}"))?;
    let meta = meta();
    let mut written = Vec::new();

    let rows: Vec<serde_json::Value> = items
        .iter()
        .map(|item| {
            let mut value = serde_json::to_value(item).unwrap_or(serde_json::json!({}));
            if let Some(obj) = value.as_object_mut() {
                obj.insert(
                    "policy".into(),
                    serde_json::Value::String(store.get(&item.id, item.risk).as_str().to_string()),
                );
            }
            value
        })
        .collect();
    let json = serde_json::json!({
        "schema": "dustless.health/1",
        "generated_at_utc": meta.time,
        "machine": meta.machine,
        "windows": meta.windows,
        "build": meta.build,
        "user": meta.user,
        "elevated": meta.elevated,
        "scan_seconds": seconds as f64 / 1000.0,
        "truncated": truncated,
        "risk_legend": {
            "safe": "只读检查或清可再生垃圾；上限 自动",
            "confirm": "会改用户环境；上限 询问",
            "never": "不可逆损失；上限 询问，永不可自动"
        },
        "items": rows,
    });
    let json_path = dir.join("health.json");
    std::fs::write(&json_path, serde_json::to_vec_pretty(&json).map_err(|e| e.to_string())?)
        .map_err(|e| format!("写 health.json 失败：{e}"))?;
    written.push(json_path);

    let tsv_path = dir.join("health.tsv");
    let mut tsv = String::new();
    tsv.push_str("id\tname\trisk\tpolicy\tstatus\tdetail\tsource\thint\tevidence\n");
    for item in items {
        let policy = store.get(&item.id, item.risk);
        let evidence = item
            .evidence
            .iter()
            .map(|e| format!("[{}] {} :: {}", e.kind, e.target, e.detail))
            .collect::<Vec<_>>()
            .join(" | ");
        tsv.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            cell(&item.id),
            cell(&item.name),
            item.risk.as_str(),
            policy.as_str(),
            item.status.as_str(),
            cell(&item.detail),
            cell(&item.source),
            cell(item.hint.as_deref().unwrap_or("")),
            cell(&evidence)
        ));
    }
    std::fs::write(&tsv_path, tsv).map_err(|e| format!("写 health.tsv 失败：{e}"))?;
    written.push(tsv_path);

    let md_path = dir.join("health.md");
    std::fs::write(&md_path, markdown(&meta, items, truncated, store, seconds))
        .map_err(|e| format!("写 health.md 失败：{e}"))?;
    written.push(md_path);

    Ok(written)
}

fn cell(text: &str) -> String {
    text.replace('\t', " ").replace('\n', " / ").replace('\r', "")
}

fn markdown(meta: &Meta, items: &[Item], truncated: bool, store: &Store, seconds: u128) -> String {
    let mut md = String::new();
    md.push_str("# Dustless 体检报告\n\n");
    md.push_str(&format!(
        "- 生成时间（UTC）：{}\n- 机器：{}　用户：{}\n- 系统：{}　构建：{}\n- 提权运行：{}\n- 耗时：{:.1} 秒{}\n\n",
        meta.time,
        meta.machine,
        meta.user,
        meta.windows,
        meta.build,
        if meta.elevated { "是" } else { "否（需要提权的项会报 unknown，不是异常）" },
        seconds as f64 / 1000.0,
        if truncated { "（扫描被预算截断，部分目录未覆盖）" } else { "" }
    ));
    md.push_str("## 三级定义\n\n");
    md.push_str("| 级别 | 上限 | 含义 |\n|---|---|---|\n");
    md.push_str("| safe | 自动 | 只读检查，或清可再生垃圾；不碰登录态 |\n");
    md.push_str("| confirm | 询问 | 会改用户环境（PATH、自启、回收站） |\n");
    md.push_str("| never | 询问（永不可自动） | 动一次就是不可逆损失，只能人工处理 |\n\n");

    for (label, risk) in [("safe", Risk::Safe), ("confirm", Risk::Confirm), ("never", Risk::Never)] {
        let group: Vec<&Item> = items.iter().filter(|i| i.risk == risk).collect();
        md.push_str(&format!("## {}（{} 项）\n\n", label, group.len()));
        for item in group {
            let policy = store.get(&item.id, item.risk);
            md.push_str(&format!(
                "### {}  \n`{}`　状态：{}　策略：{}\n\n{}\n\n",
                item.name,
                item.id,
                item.status.as_str(),
                policy_label(policy),
                item.detail
            ));
            if let Some(hint) = &item.hint {
                md.push_str(&format!("> {hint}\n\n"));
            }
            md.push_str(&format!("来源：{}\n\n", item.source));
            if !item.evidence.is_empty() {
                md.push_str("证据：\n\n");
                for e in &item.evidence {
                    md.push_str(&format!("- `{}` {} — {}\n", e.kind, e.target, e.detail));
                }
                md.push('\n');
            }
            if let Some(fix) = &item.fix {
                md.push_str(&format!(
                    "可修：`{}` → `{}`　{}｜{}\n\n影响：{}\n\n",
                    fix.kind,
                    fix.target,
                    if fix.reversible { "可回滚" } else { "不可逆" },
                    if fix.needs_admin { "需管理员" } else { "无需提权" },
                    fix.impact
                ));
            }
        }
    }
    md
}

fn policy_label(p: Policy) -> &'static str {
    p.label()
}
