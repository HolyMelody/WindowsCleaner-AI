//! 外部工具适配层。
//!
//! 扫描这类「把磁盘翻一遍」的活不自己写，交给机器上已有的、更专业的工具；
//! 这里只负责找到它们、调用它们、解析它们的输出。找不到就返回 None，
//! 由调用方降级到内置实现，绝不因为缺少某个工具而报错。
//!
//! 目前接了两家：
//! - Win顺 / WinShun（MIT，https://github.com/LingCore/WinShun）的 `ws.exe`
//!   —— 自带 NTFS 索引，全盘按体积排序是毫秒级；本机 173 万项，Top50 用 0.38 秒。
//! - Everything（voidtools，免费闭源）的 `es.exe` —— Win顺 不在时作为后备索引。

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

/// 不让外部工具弹出黑框。
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, serde::Serialize)]
pub struct ProviderInfo {
    pub kind: String,
    pub name: String,
    pub version: String,
    pub path: String,
    pub homepage: String,
}

fn run_tool(exe: &Path, args: &[&str]) -> Option<String> {
    let mut command = Command::new(exe);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    let output = command.output().ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Win顺 的 ws.exe：优先 PATH，其次常见安装位置，最后扫各盘顶层
/// 形如 app / software / tools 的目录下的 WinShun\bin。
fn find_ws() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let base = PathBuf::from(local);
        candidates.push(base.join("Programs").join("WinShun").join("bin").join("ws.exe"));
        candidates.push(base.join("WinShun").join("bin").join("ws.exe"));
    }
    for variable in ["ProgramFiles", "ProgramW6432"] {
        if let Ok(root) = std::env::var(variable) {
            candidates.push(PathBuf::from(root).join("WinShun").join("bin").join("ws.exe"));
        }
    }
    for drive in crate::paths::fixed_drives() {
        for folder in ["app", "apps", "software", "tools", "Programs"] {
            candidates.push(drive.join(folder).join("WinShun").join("bin").join("ws.exe"));
        }
    }
    candidates.into_iter().find(|path| path.is_file())
}

/// Everything 的 es.exe：一切「装了 Everything 的人」都可能只有 CLI 包。
fn find_es() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let base = PathBuf::from(local);
        candidates.push(
            base.join("Microsoft")
                .join("WinGet")
                .join("Packages")
                .join("voidtools.Everything.Cli_Microsoft.Winget.Source_8wekyb3d8bbwe")
                .join("es.exe"),
        );
    }
    for variable in ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"] {
        if let Ok(root) = std::env::var(variable) {
            candidates.push(PathBuf::from(root).join("Everything").join("es.exe"));
        }
    }
    for drive in crate::paths::fixed_drives() {
        candidates.push(drive.join("Everything").join("es.exe"));
    }
    candidates.into_iter().find(|path| path.is_file())
}

fn version_of(exe: &Path, args: &[&str]) -> String {
    run_tool(exe, args)
        .map(|text| text.lines().next().unwrap_or_default().trim().to_string())
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| "未知版本".into())
}

/// Win顺 的 ws.exe；探测一次后缓存。
pub(crate) fn ws_cli() -> Option<&'static PathBuf> {
    static CACHE: OnceLock<Option<PathBuf>> = OnceLock::new();
    CACHE.get_or_init(find_ws).as_ref()
}

pub(crate) fn es_cli() -> Option<&'static PathBuf> {
    static CACHE: OnceLock<Option<PathBuf>> = OnceLock::new();
    CACHE.get_or_init(find_es).as_ref()
}

/// 用 Win顺 的索引查最大的一批文件（毫秒级）。返回 (路径, 字节) 列表。
pub(crate) fn ws_largest(limit: usize, extensions: Option<&str>) -> Option<Vec<(String, u64)>> {
    let cli = ws_cli()?;
    let limit_text = limit.to_string();
    let mut args: Vec<&str> = vec![
        "*", "--sort", "largest", "--files", "-l", "-n", &limit_text, "--json",
        "--encoding", "utf8", "--no-start",
    ];
    if let Some(ext) = extensions {
        args.push("--ext");
        args.push(ext);
    }
    let raw = run_tool(cli, &args)?;
    parse_ws_json(&raw)
}

fn parse_ws_json(raw: &str) -> Option<Vec<(String, u64)>> {
    let trimmed = raw.trim();
    if !trimmed.starts_with('[') {
        return None;
    }
    let value: serde_json::Value = serde_json::from_str(trimmed).ok()?;
    let mut items = Vec::new();
    for entry in value.as_array()? {
        let Some(path) = entry.get("path").and_then(|v| v.as_str()) else {
            continue;
        };
        // 系统文件（pagefile.sys 这类）没有 size 字段，直接跳过。
        let Some(size) = entry.get("size").and_then(|v| v.as_u64()) else {
            continue;
        };
        items.push((path.to_string(), size));
    }
    Some(items)
}

/// 探测当前机器上可用的外部工具，供界面显示「这次是谁在干活」。
/// 要 spawn 两次子进程取版本号，放异步线程，避免卡住界面。
#[tauri::command]
pub async fn scan_providers() -> Vec<ProviderInfo> {
    tauri::async_runtime::spawn_blocking(detect_providers)
        .await
        .unwrap_or_default()
}

fn detect_providers() -> Vec<ProviderInfo> {
    let mut found = Vec::new();
    if let Some(cli) = ws_cli() {
        found.push(ProviderInfo {
            kind: "index".into(),
            name: "Win顺 WinShun".into(),
            version: version_of(cli, &["--version"]),
            path: cli.to_string_lossy().to_string(),
            homepage: "https://github.com/LingCore/WinShun".into(),
        });
    }
    if let Some(cli) = es_cli() {
        found.push(ProviderInfo {
            kind: "index".into(),
            name: "Everything".into(),
            version: version_of(cli, &["-version"]),
            path: cli.to_string_lossy().to_string(),
            homepage: "https://www.voidtools.com/".into(),
        });
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ws_json_array() {
        let raw = r#"[{"path":"D:\\a.bin","size":2048},{"path":"C:\\pagefile.sys"}]"#;
        let items = parse_ws_json(raw).expect("should parse");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].1, 2048);
    }

    #[test]
    fn rejects_non_json_output() {
        assert!(parse_ws_json("ws: 只列了前 8 个").is_none());
    }

    /// 需要本机真的装了 Win顺；默认跳过，用 `cargo test --lib live_ws -- --ignored --nocapture` 跑。
    #[test]
    #[ignore]
    fn live_ws_returns_sizes() {
        let Some(cli) = ws_cli() else {
            println!("未探测到 ws.exe，跳过");
            return;
        };
        println!("ws = {}", cli.display());
        let items = ws_largest(20, None).expect("ws 应返回带体积的条目");
        println!("返回 {} 条", items.len());
        for (path, size) in items.iter().take(3) {
            println!("{:.0} MB  {}", *size as f64 / 1048576.0, path);
        }
        assert!(!items.is_empty(), "带 -l 之后必须能拿到 size");
    }
}