//! MCP 服务端（stdio）。作为一个独立小进程运行，不监听任何端口：
//! AI 客户端通过 stdin/stdout 与本进程对话，本进程只读写
//! `%APPDATA%\wc.dyblog.online\` 下的两个文件，从不直接删除任何东西。
//!
//! 配置示例（Claude Desktop / Cursor / Codex CLI 等）：
//! ```json
//! { "mcpServers": { "windows-cleaner": {
//!     "command": "C:\\path\\to\\wc-mcp.exe" } } }
//! ```

use std::io::{BufRead, Write};

use serde_json::{json, Value};

fn data_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("APPDATA").map(|base| std::path::PathBuf::from(base).join("wc.dyblog.online"))
}

fn read_snapshot() -> Option<Value> {
    let path = data_dir()?.join("ai-snapshot.json");
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_proposal(ids: &[String], reason: &str) -> Result<(), String> {
    let dir = data_dir().ok_or_else(|| "找不到 APPDATA".to_string())?;
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let payload = json!({ "drop": ids, "reason": reason, "author": "ai" });
    let text = serde_json::to_string_pretty(&payload).map_err(|error| error.to_string())?;
    std::fs::write(dir.join("ai-proposal.json"), text).map_err(|error| error.to_string())
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "scan_summary",
            "description": "列出所有可清理项的名称、体积、是否推荐、是否危险。需要用户在 Windows Cleaner 里点过「导出诊断包」。",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        },
        {
            "name": "list_candidates",
            "description": "返回可清理候选清单（按体积降序）。danger=true 的项不要建议删除。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "max_items": { "type": "integer", "description": "返回条数，默认 30" },
                    "safe_only": { "type": "boolean", "description": "只返回推荐且不危险的项" }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "explain_option",
            "description": "解释某一项是什么、删了会怎样、是否可撤销。",
            "inputSchema": {
                "type": "object",
                "properties": { "id": { "type": "string" } },
                "required": ["id"],
                "additionalProperties": false
            }
        },
        {
            "name": "propose_clean",
            "description": "把建议勾选的项提交到 Windows Cleaner 界面。只改变勾选状态，不执行删除；用户还要自己点一次确认。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "ids": { "type": "array", "items": { "type": "string" } },
                    "reason": { "type": "string" }
                },
                "required": ["ids"],
                "additionalProperties": false
            }
        }
    ])
}

fn call_tool(name: &str, args: &Value) -> Value {
    match name {
        "scan_summary" => match read_snapshot() {
            Some(snapshot) => {
                let options = snapshot.get("options").cloned().unwrap_or(json!([]));
                let total = snapshot
                    .get("total_cleanable_bytes")
                    .cloned()
                    .unwrap_or(json!(0));
                json!({
                    "content": [{
                        "type": "text",
                        "text": format!(
                            "共 {} 项，可清理合计 {:.2} GB\n{}",
                            options.as_array().map(|list| list.len()).unwrap_or(0),
                            total.as_f64().unwrap_or(0.0) / 1073741824.0,
                            serde_json::to_string_pretty(&options).unwrap_or_default()
                        )
                    }]
                })
            }
            None => missing_snapshot(),
        },
        "list_candidates" => {
            let Some(snapshot) = read_snapshot() else {
                return missing_snapshot();
            };
            let safe_only = args
                .get("safe_only")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let max_items = args
                .get("max_items")
                .and_then(Value::as_u64)
                .unwrap_or(30) as usize;
            let items: Vec<Value> = snapshot
                .get("options")
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter()
                        .filter(|item| {
                            !safe_only
                                || (item.get("recommended").and_then(Value::as_bool) == Some(true)
                                    && item.get("danger").and_then(Value::as_bool) != Some(true))
                        })
                        .take(max_items)
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            json!({
                "content": [{
                    "type": "text",
                    "text": serde_json::to_string_pretty(&items).unwrap_or_default()
                }]
            })
        }
        "explain_option" => {
            let id = args.get("id").and_then(Value::as_str).unwrap_or_default();
            let Some(snapshot) = read_snapshot() else {
                return missing_snapshot();
            };
            let found = snapshot
                .get("options")
                .and_then(Value::as_array)
                .and_then(|list| {
                    list.iter()
                        .find(|item| item.get("id").and_then(Value::as_str) == Some(id))
                })
                .cloned();
            match found {
                Some(item) => json!({
                    "content": [{ "type": "text", "text": serde_json::to_string_pretty(&item).unwrap_or_default() }]
                }),
                None => json!({
                    "content": [{ "type": "text", "text": format!("没有找到 {id}，先调用 list_candidates 看看有哪些 id") }],
                    "isError": true
                }),
            }
        }
        "propose_clean" => {
            let ids: Vec<String> = args
                .get("ids")
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter()
                        .filter_map(|value| value.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let reason = args
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("AI 建议");
            if ids.is_empty() {
                return json!({
                    "content": [{ "type": "text", "text": "ids 是空的，没有可提交的建议" }],
                    "isError": true
                });
            }
            match write_proposal(&ids, reason) {
                Ok(()) => json!({
                    "content": [{
                        "type": "text",
                        "text": format!(
                            "已提交 {} 项建议，Windows Cleaner 的界面会在几秒内同步勾选。危险项会被程序自动剔除，删除仍需用户自己确认。",
                            ids.len()
                        )
                    }]
                }),
                Err(error) => json!({
                    "content": [{ "type": "text", "text": format!("写入失败: {error}") }],
                    "isError": true
                }),
            }
        }
        other => json!({
            "content": [{ "type": "text", "text": format!("未知工具: {other}") }],
            "isError": true
        }),
    }
}

fn missing_snapshot() -> Value {
    json!({
        "content": [{
            "type": "text",
            "text": "还没有诊断包。请先打开 Windows Cleaner，在「高级选项 → 磁盘占用分析」点「导出诊断包」，然后重试。"
        }],
        "isError": true
    })
}

fn handle(request: &Value) -> Option<Value> {
    let id = request.get("id").cloned();
    let method = request.get("method").and_then(Value::as_str).unwrap_or_default();
    // 通知（没有 id）不需要回复
    let id = id?;
    let result = match method {
        "initialize" => json!({
            "protocolVersion": "2024-11-05",
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "windows-cleaner-ai", "version": env!("CARGO_PKG_VERSION") }
        }),
        "tools/list" => json!({ "tools": tool_definitions() }),
        "tools/call" => {
            let params = request.get("params").cloned().unwrap_or(json!({}));
            let name = params.get("name").and_then(Value::as_str).unwrap_or_default();
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            call_tool(name, &args)
        }
        "ping" => json!({}),
        _ => {
            return Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("未知方法: {method}") }
            }))
        }
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

fn main() {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(request) = serde_json::from_str::<Value>(trimmed) else {
            let error = json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": { "code": -32700, "message": "JSON 解析失败" }
            });
            let _ = writeln!(stdout, "{error}");
            let _ = stdout.flush();
            continue;
        };
        if let Some(response) = handle(&request) {
            let _ = writeln!(stdout, "{response}");
            let _ = stdout.flush();
        }
    }
}