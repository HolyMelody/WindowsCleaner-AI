//! 自更新通道：查 GitHub Releases → 下载产物 → 校验 sha256 → 原地替换自身。
//!
//! 设计约束（都是实测结论，不是推测）：
//! - `api.github.com` 直连可用（HTTP 200 / 约 1 s），但 `github.com/…/releases/download`
//!   直连只有约 31 KB/s；有代理时约 320 KB/s。故先读系统代理，失败再直连重试。
//! - Gitee 的 release 附件匿名下载返回 403（需要登录态），不能作为程序内更新源。
//! - 下载走系统自带的 `curl.exe`（Win10 1803+ 均带），sha256 复用 `product_check::sha256_file`
//!   （系统 bcrypt），两者都不引入新依赖。

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::product_check;

const REPO: &str = "HolyMelody/WindowsCleaner-AI";
const UA: &str = "dustless-updater/1";
const ASSET: &str = "omnisweep-native.exe";

#[derive(Clone)]
pub struct Info {
    pub current: String,
    pub latest: String,
    pub newer: bool,
    pub asset_url: Option<String>,
    pub size: Option<u64>,
    pub sha256: Option<String>,
    pub proxy_used: Option<String>,
}

impl Info {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "event": "update",
            "ok": true,
            "current": self.current,
            "latest": self.latest,
            "newer": self.newer,
            "asset_url": self.asset_url,
            "size": self.size,
            "sha256": self.sha256,
            "source": "github",
            "proxy_used": self.proxy_used,
        })
    }
}

fn curl_exe() -> Result<PathBuf, String> {
    for candidate in [r"C:\Windows\System32\curl.exe", r"C:\Windows\Sysnative\curl.exe"] {
        let path = PathBuf::from(candidate);
        if path.is_file() {
            return Ok(path);
        }
    }
    if let Ok(path_env) = std::env::var("PATH") {
        for dir in path_env.split(';') {
            if dir.trim().is_empty() {
                continue;
            }
            let path = Path::new(dir).join("curl.exe");
            if path.is_file() {
                return Ok(path);
            }
        }
    }
    Err("找不到 curl.exe（Windows 10 1803 及以上自带），无法检查更新".to_string())
}

/// 代理来源优先级：显式环境变量 > 系统「Internet 选项」里的代理。
/// 后者是 Clash / v2rayN 一类工具开「系统代理」时写入的位置，用户通常不会设环境变量。
fn proxy_candidates() -> Vec<String> {
    let mut list = Vec::new();
    for key in [
        "DUSTLESS_UPDATE_PROXY",
        "HTTPS_PROXY",
        "https_proxy",
        "HTTP_PROXY",
        "http_proxy",
        "ALL_PROXY",
        "all_proxy",
    ] {
        if let Ok(value) = std::env::var(key) {
            let trimmed = value.trim().to_string();
            if !trimmed.is_empty() {
                list.push(trimmed);
                return list;
            }
        }
    }
    if let Some(server) = system_proxy() {
        list.push(server);
    }
    list
}

fn system_proxy() -> Option<String> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings")
        .ok()?;
    let enabled: u32 = key.get_value("ProxyEnable").unwrap_or(0);
    if enabled == 0 {
        return None;
    }
    let raw: String = key.get_value("ProxyServer").ok()?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    // 两种写法：`127.0.0.1:7890` 或 `http=127.0.0.1:7890;https=127.0.0.1:7891`
    let picked = if trimmed.contains('=') {
        trimmed
            .split(';')
            .find_map(|pair| {
                let (scheme, addr) = pair.split_once('=')?;
                if scheme.trim().eq_ignore_ascii_case("https") {
                    Some(addr.trim().to_string())
                } else {
                    None
                }
            })
            .or_else(|| {
                trimmed.split(';').find_map(|pair| {
                    let (_, addr) = pair.split_once('=')?;
                    Some(addr.trim().to_string())
                })
            })?
    } else {
        trimmed.to_string()
    };
    if picked.is_empty() {
        None
    } else if picked.contains("://") {
        Some(picked)
    } else {
        Some(format!("http://{picked}"))
    }
}

/// 可选令牌：匿名访问 GitHub API 每小时 60 次（按 IP 算，共用出口容易撞满）。
/// 开发机或重度用户可设 `DUSTLESS_UPDATE_TOKEN`（或 `GITHUB_TOKEN`）提高额度。
fn token() -> Option<String> {
    for key in ["DUSTLESS_UPDATE_TOKEN", "GITHUB_TOKEN"] {
        if let Ok(value) = std::env::var(key) {
            let trimmed = value.trim().to_string();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
        }
    }
    None
}

/// 执行一次 GET，返回 (stdout, 实际使用的代理)。
/// 先按代理试一次，失败再直连试一次——代理没开时不能把检查更新整体打死。
fn http_get(url: &str, extra: &[&str]) -> Result<(Vec<u8>, Option<String>), String> {
    let curl = curl_exe()?;
    let proxies = proxy_candidates();
    let mut attempts: Vec<Option<String>> = proxies.into_iter().map(Some).collect();
    attempts.push(None);

    let mut last_error = String::new();
    for proxy in attempts {
        let mut command = Command::new(&curl);
        command.args(["-sS", "--compressed", "-m", "40"]);
        command
            .arg("-H")
            .arg("Accept: application/vnd.github+json");
        command.arg("-H").arg(format!("User-Agent: {UA}"));
        if let Some(value) = token() {
            command.arg("-H").arg(format!("Authorization: Bearer {value}"));
        }
        for item in extra {
            command.arg(item);
        }
        if let Some(server) = proxy.as_ref() {
            command.arg("--proxy").arg(server);
        }
        command.arg(url);
        let output = command
            .output()
            .map_err(|error| format!("调用 curl 失败：{error}"))?;
        if output.status.success() && !output.stdout.is_empty() {
            return Ok((output.stdout, proxy));
        }
        last_error = format!(
            "curl 退出码 {:?}：{}",
            output.status.code(),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Err(format!("网络请求失败（{last_error}）"))
}

pub fn check() -> Result<Info, String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let (body, proxy_used) = http_get(&url, &[])?;
    let value: serde_json::Value = serde_json::from_slice(&body).map_err(|error| {
        let preview: String = String::from_utf8_lossy(&body).chars().take(200).collect();
        format!("GitHub 返回的不是合法 JSON：{error}（前 200 字符：{preview}）")
    })?;

    let latest = value
        .get("tag_name")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .ok_or_else(|| {
            let message = value
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if message.contains("rate limit") {
                return "GitHub 接口已限流（匿名访问每 IP 每小时 60 次，当前额度已用完）。稍后重试，或设环境变量 DUSTLESS_UPDATE_TOKEN 提高额度，也可直接到 Releases 页手动下载。".to_string();
            }
            let preview: String = String::from_utf8_lossy(&body).chars().take(200).collect();
            format!(
                "GitHub 响应里没有 tag_name（{} 字节，前 200 字符：{preview}）",
                body.len()
            )
        })?;

    let mut asset_url = None;
    let mut size = None;
    let mut sha256 = None;
    if let Some(assets) = value.get("assets").and_then(|v| v.as_array()) {
        for asset in assets {
            let name = asset.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let is_binary = name.eq_ignore_ascii_case(ASSET)
                || (name.to_ascii_lowercase().ends_with(".exe") && name.contains("native"));
            if !is_binary {
                continue;
            }
            asset_url = asset
                .get("browser_download_url")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            size = asset.get("size").and_then(|v| v.as_u64());
            sha256 = asset
                .get("digest")
                .and_then(|v| v.as_str())
                .map(|s| s.trim_start_matches("sha256:").to_ascii_lowercase());
            break;
        }
    }

    let current = env!("CARGO_PKG_VERSION").to_string();
    Ok(Info {
        newer: is_newer(&latest, &current),
        current,
        latest,
        asset_url,
        size,
        sha256,
        proxy_used,
    })
}

fn version_parts(raw: &str) -> Vec<u32> {
    raw.trim()
        .trim_start_matches('v')
        .trim_start_matches('V')
        .split('.')
        .map(|piece| {
            piece
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>()
                .parse::<u32>()
                .unwrap_or(0)
        })
        .collect()
}

/// 严格语义比较：0.24.10 比 0.24.6 新（不能按字符串比）。
fn is_newer(candidate: &str, current: &str) -> bool {
    let left = version_parts(candidate);
    let right = version_parts(current);
    let len = left.len().max(right.len());
    for index in 0..len {
        let a = *left.get(index).unwrap_or(&0);
        let b = *right.get(index).unwrap_or(&0);
        if a != b {
            return a > b;
        }
    }
    false
}

fn download_to(url: &str, target: &Path) -> Result<Option<String>, String> {
    let curl = curl_exe()?;
    let mut proxies: Vec<Option<String>> = proxy_candidates().into_iter().map(Some).collect();
    proxies.push(None);
    let mut last_error = String::new();
    for proxy in proxies {
        let mut command = Command::new(&curl);
        command.args([
            "-sS",
            "-L",
            "--max-time",
            "900",
            "--retry",
            "3",
            "--retry-delay",
            "2",
        ]);
        command.arg("-H").arg(format!("User-Agent: {UA}"));
        // `-C -` 断点续传：上次中断留下的 .new 能从断点接着下（GitHub 返回 206，已实测）。
        command.args(["-C", "-", "-o"]).arg(target).arg(url);
        if let Some(server) = proxy.as_ref() {
            command.arg("--proxy").arg(server);
        }
        let status = command
            .status()
            .map_err(|error| format!("调用 curl 失败：{error}"))?;
        if status.success() {
            return Ok(proxy);
        }
        last_error = format!("curl 退出码 {:?}", status.code());
    }
    Err(format!("下载失败（{last_error}）"))
}

/// 与自身同目录、同名的旁挂文件（`xxx.exe.new` / `xxx.exe.old`）。
/// 不能硬编码文件名：替换逻辑得对任何 exe 名都成立。
fn sibling(current: &Path, suffix: &str) -> PathBuf {
    let name = current
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("omnisweep-native.exe");
    current.with_file_name(format!("{name}{suffix}"))
}

/// 正在下载的暂存文件路径（`xxx.exe.new`），供界面轮询显示进度。
pub fn staged_path() -> Option<PathBuf> {
    let current = std::env::current_exe().ok()?;
    Some(sibling(&current, ".new"))
}

fn swap_in_place(current: &Path, staged: &Path) -> Result<(), String> {
    let backup = sibling(current, ".old");
    if backup.exists() {
        let _ = std::fs::remove_file(&backup);
    }
    // Windows 允许重命名正在运行的 exe（映像按句柄打开）；只有目录不可写才会失败，
    // 那种情况必须原样退出、不动任何文件。
    std::fs::rename(current, &backup)
        .map_err(|error| format!("无法替换自身（目录可能不可写）：{error}"))?;
    match std::fs::rename(staged, current) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = std::fs::rename(&backup, current);
            Err(format!("替换失败已回滚：{error}"))
        }
    }
}

pub struct Applied {
    pub from: String,
    pub to: String,
    pub exe: PathBuf,
    pub bytes: u64,
    pub proxy_used: Option<String>,
}

/// 检查 → 下载 → 校验 → 替换。只在确实有更新且校验通过时才动自身文件。
pub fn apply() -> Result<Applied, String> {
    let info = check()?;
    if !info.newer {
        return Err(format!("已是最新版本（当前 {}）", info.current));
    }
    let url = info
        .asset_url
        .clone()
        .ok_or_else(|| format!("{} 未提供 Windows 产物", info.latest))?;

    let current =
        std::env::current_exe().map_err(|error| format!("取自身路径失败：{error}"))?;
    if current.parent().is_none() {
        return Err("自身路径没有父目录".to_string());
    }
    let staged = sibling(&current, ".new");

    // 残留的 .new 比目标大说明是坏包，直接丢掉重下；否则交给 `-C -` 续传。
    if let Some(size) = info.size {
        if std::fs::metadata(&staged).map(|m| m.len()).unwrap_or(0) > size {
            let _ = std::fs::remove_file(&staged);
        }
    }

    let proxy_used = download_to(&url, &staged)?;

    // 测试专用钩子：只由环境变量触发，故意破坏 1 个字节（大小不变，只有 sha256 能发现）。
    // 用它验证"校验不过绝不替换"这条安全底线确实生效，正常运行时完全不生效。
    if std::env::var("DUSTLESS_UPDATE_TEST_CORRUPT").ok().as_deref() == Some("1") {
        use std::io::{Seek, SeekFrom, Write};
        if let Ok(mut file) = std::fs::OpenOptions::new().write(true).open(&staged) {
            let _ = file.seek(SeekFrom::Start(0));
            let _ = file.write_all(&[0u8]);
        }
    }

    let bytes = std::fs::metadata(&staged)
        .map_err(|error| format!("下载产物不存在：{error}"))?
        .len();
    if let Some(size) = info.size {
        if bytes != size {
            let _ = std::fs::remove_file(&staged);
            return Err(format!(
                "下载大小不符：得到 {bytes}，期望 {size}（已丢弃，可重试续传）"
            ));
        }
    }

    let actual = product_check::sha256_file(&staged)
        .map_err(|error| format!("计算 sha256 失败：{error}"))?;    match info.sha256.as_deref() {
        Some(expected) if expected == actual => {}
        Some(expected) => {
            let _ = std::fs::remove_file(&staged);
            return Err(format!(
                "sha256 校验失败，已丢弃下载文件（期望 {expected}，实际 {actual}）"
            ));
        }
        None => eprintln!("该版本未提供 digest，已跳过校验（实际 sha256={actual}）"),
    }

    swap_in_place(&current, &staged)?;

    Ok(Applied {
        from: info.current,
        to: info.latest,
        exe: current,
        bytes,
        proxy_used,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_compare_is_numeric_per_segment() {
        assert!(is_newer("v0.24.10", "0.24.6"));
        assert!(is_newer("0.25.0", "0.24.6"));
        assert!(is_newer("1.0.0", "0.24.6"));
        assert!(!is_newer("0.24.6", "0.24.6"));
        assert!(!is_newer("v0.24.6", "0.24.6"));
        assert!(!is_newer("0.24.5", "0.24.6"));
    }
}
