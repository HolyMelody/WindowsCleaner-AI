// 浏览器红线：只许搬缓存子目录，不许整目录搬 User Data。
//
// 为什么（这段必须留在代码里，防止以后有人"顺手优化"回整目录搬迁）：
//
//   浏览器登录态 = 磁盘上的文件 + DPAPI 保护的 AES 密钥 + WAL 里的增量，三者缺一不可。
//   - 密钥存在 User Data\Local State 的 os_crypt.encrypted_key 里，由 DPAPI 用「当前
//     用户 + 当前机器」的凭据解封。整目录搬到别的盘后，浏览器在新位置重新初始化，
//     会写一份新的 Local State / 新密钥；旧 Cookies 里的密文还在，但解它的密钥没了
//     ——DPAPI 密钥不可逆，覆盖就再也解不回来。
//   - Cookies / History 是 SQLite + WAL。搬迁前必须让浏览器正常退出把 WAL checkpoint
//     进主库；强杀进程（上游的做法）会让最新的登录写入留在 -wal 里丢掉。
//   - User Data 根下还有 SingletonLock / SingletonCookie / SingletonSocket。它们记录
//     「哪个主机/进程在占用这个 profile」，跨盘复制后指向的位置不存在了，浏览器判定
//     profile 损坏，走恢复流程 → 把 Preferences 与 Secure Preferences 回滚成旧的 →
//     用户看到的现象就是「插件全没了、设置也回去了」。
//
//   所以：整目录搬迁一定同时破坏密钥与 WAL 两件事，且搬回也没救（密钥不可逆）。
//   允许搬的只有纯缓存，删了还能再下回来。

use std::path::{Path, PathBuf};

use crate::health::util;

/// 允许搬的缓存子目录（相对 User Data 或 profile 根）
pub const CACHE_NAMES: &[&str] = &[
    "Cache",
    "Code Cache",
    "GPUCache",
    "ShaderCache",
    "GrShaderCache",
    "DawnCache",
];

#[derive(Debug, Clone)]
pub struct Guard {
    /// 这个路径是否落在浏览器数据目录里
    pub in_browser_tree: bool,
    /// 浏览器名（Chrome / Edge / Brave / Firefox）
    pub browser: Option<String>,
    /// 命中红线的那个浏览器根
    pub root: Option<PathBuf>,
    /// 是否允许整目录搬
    pub allow: bool,
    /// 拒绝或允许的理由，直接展示给用户
    pub reason: String,
}

fn browser_name(name: &str) -> Option<&'static str> {
    let lower = name.to_lowercase();
    if lower.contains("chrome") && !lower.contains("chromium") {
        Some("Chrome")
    } else if lower.contains("edge") {
        Some("Edge")
    } else if lower.contains("brave") {
        Some("Brave")
    } else if lower.contains("firefox") {
        Some("Firefox")
    } else {
        None
    }
}

/// 判断一个目录是不是浏览器数据根：名字对得上，或者结构对得上。
pub fn is_browser_root(path: &Path) -> Option<String> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let lower = name.to_lowercase();
    let by_name = matches!(lower.as_str(), "user data" | "chrome" | "edge" | "brave" | "firefox" | "profiles");
    if by_name && path.is_dir() {
        // 名字对上了还要看特征，避免把随便叫 Chrome 的目录也当成浏览器
        if util::exists(&path.join("Local State"))
            || util::exists(&path.join("Login Data"))
            || util::exists(&path.join("SingletonLock"))
            || util::exists(&path.join("profiles.ini"))
            || (util::exists(&path.join("User Data")) && util::exists(&path.join("User Data").join("Local State")))
        {
            return Some(browser_name(&name).unwrap_or("Chromium 系").to_string());
        }
    }
    // 结构特征：Local State + Login Data 同时存在 = Chromium 用户数据根
    if util::exists(&path.join("Local State")) && util::exists(&path.join("Login Data")) {
        return Some("Chromium 系".into());
    }
    if util::exists(&path.join("SingletonLock")) {
        return Some("Chromium 系".into());
    }
    None
}

/// 白名单子目录名（含旧版本号目录：Chrome 的缓存偶尔放在 "10.0.19041.1" 这种目录里）
fn is_cache_name(name: &str) -> bool {
    if CACHE_NAMES.iter().any(|c| c.eq_ignore_ascii_case(name)) {
        return true;
    }
    // 版本号目录：只由数字与点组成，且至少有一个点
    !name.is_empty()
        && name.contains('.')
        && name.chars().all(|c| c.is_ascii_digit() || c == '.')
}

/// 从浏览器根到给定路径的相对层级，判断这一层是否属于允许搬运的缓存。
fn relative_cache(path: &Path, root: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(root) else {
        return false;
    };
    let parts: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    if parts.is_empty() {
        return false;
    }
    // Service Worker\CacheStorage 是一个整体单位
    if parts.len() >= 2 && parts[0].eq_ignore_ascii_case("Service Worker") && parts[1].eq_ignore_ascii_case("CacheStorage") {
        return true;
    }
    let last = parts.last().cloned().unwrap_or_default();
    is_cache_name(&last)
}

pub fn inspect(path: &Path) -> Guard {
    let mut guard = Guard {
        in_browser_tree: false,
        browser: None,
        root: None,
        allow: true,
        reason: String::new(),
    };
    if !util::is_dir(path) {
        guard.reason = "不是目录".into();
        guard.allow = false;
        return guard;
    }
    // 自己就是根
    if let Some(browser) = is_browser_root(path) {
        guard.in_browser_tree = true;
        guard.browser = Some(browser.clone());
        guard.root = Some(path.to_path_buf());
        guard.allow = false;
        guard.reason = format!(
            "{browser} 的用户数据根不能整目录搬。整目录搬会同时破坏 Local State 里的 os_crypt 密钥和 SQLite 的 -wal 增量：密钥换掉后旧 Cookie 永久解不开，WAL 丢掉后最新登录写入消失，SingletonLock 跨盘失效还会让 profile 被判损坏、扩展设置回滚。只允许搬缓存子目录（{} / Service Worker\\CacheStorage / 旧版本号目录）。",
            CACHE_NAMES.join(" / ")
        );
        return guard;
    }
    // 祖先里有没有浏览器根
    let mut ancestor = path.parent();
    while let Some(dir) = ancestor {
        if let Some(browser) = is_browser_root(dir) {
            guard.in_browser_tree = true;
            guard.browser = Some(browser);
            guard.root = Some(dir.to_path_buf());
            let ok = relative_cache(path, dir);
            guard.allow = ok;
            guard.reason = if ok {
                format!("在 {} 用户数据里的缓存子目录，允许搬（不碰登录态）", dir.display())
            } else {
                format!(
                    "在 {} 用户数据里，但不是缓存子目录。这里可能含 Cookies / Login Data / Preferences / Local State，搬了会把登录态弄丢，拒绝。",
                    dir.display()
                )
            };
            return guard;
        }
        ancestor = dir.parent();
    }
    guard.reason = "不在浏览器数据目录里".into();
    guard
}

/// 列出某个浏览器根下可以搬的缓存子目录（给 UI 做「只搬缓存」的候选）。
pub fn cache_subdirs(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(util::long_path(root)) else {
        return out;
    };
    let mut profiles: Vec<PathBuf> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !util::is_dir(&path) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.eq_ignore_ascii_case("Default") || name.starts_with("Profile ") || name.eq_ignore_ascii_case("Guest Profile") {
            profiles.push(path.clone());
        }
        if is_cache_name(&name) {
            out.push(path);
        }
    }
    for profile in profiles {
        for sub in ["Cache", "Code Cache", "GPUCache", "ShaderCache", "GrShaderCache", "DawnCache"] {
            let path = profile.join(sub);
            if util::is_dir(&path) {
                out.push(path);
            }
        }
        let sw = profile.join("Service Worker").join("CacheStorage");
        if util::is_dir(&sw) {
            out.push(sw);
        }
    }
    out
}
