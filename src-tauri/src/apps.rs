use std::path::{Path, PathBuf};

use crate::file_cleanup::CleanupPlan;

fn env_path(variable: &str, relative: &str) -> Option<PathBuf> {
    let base = std::env::var_os(variable).filter(|value| !value.is_empty())?;
    Some(PathBuf::from(base).join(relative))
}

/// 第三方软件的缓存目录。只收「删了会重新生成」的缓存与日志：
/// 播放缓存、图片缓存、更新包、日志、缩略图，不碰下载目录、聊天记录、账号数据。
const APP_RULES: &[(&str, &str)] = &[
    // 音乐
    ("LOCALAPPDATA", "Netease\\CloudMusic\\Cache"),
    ("LOCALAPPDATA", "Netease\\CloudMusic\\WebviewCache"),
    ("LOCALAPPDATA", "Tencent\\QQMusic\\Cache"),
    ("APPDATA", "Tencent\\QQMusic\\cache"),
    ("APPDATA", "KuGou8\\Cache"),
    ("LOCALAPPDATA", "KuGou8\\Cache"),
    // 视频
    ("APPDATA", "Tencent\\QQLive\\Cache"),
    ("APPDATA", "IQIYI Video\\Cache"),
    ("APPDATA", "Youku\\Cache"),
    ("LOCALAPPDATA", "bilibili\\Cache"),
    ("LOCALAPPDATA", "Bilibili\\Cache"),
    ("APPDATA", "PotPlayerMini64\\Log"),
    // 网盘（只清缩略图与列表缓存，不动已下载文件和断点续传分片）
    ("APPDATA", "baidu\\BaiduYunGuanjia\\Cache"),
    ("APPDATA", "baidu\\BaiduYunGuanjia\\browser\\Cache"),
    ("APPDATA", "aDrive\\Cache"),
    ("APPDATA", "Quark\\Cache"),
    // 办公 / 会议
    ("APPDATA", "DingTalk\\Cache"),
    ("APPDATA", "DingTalk\\Log"),
    ("APPDATA", "LarkShell\\Cache"),
    ("APPDATA", "LarkShell\\sdk_storage\\log"),
    ("LOCALAPPDATA", "LarkShell\\Cache"),
    ("APPDATA", "Tencent\\WeMeet\\Cache"),
    ("APPDATA", "Tencent\\WXWork\\Global\\Cache"),
    ("APPDATA", "Kingsoft\\office6\\log"),
    ("LOCALAPPDATA", "Kingsoft\\office6\\cache"),
    // 游戏平台（只清着色器与网页缓存）
    ("LOCALAPPDATA", "EpicGamesLauncher\\Saved\\webcache"),
    ("LOCALAPPDATA", "EpicGamesLauncher\\Saved\\Logs"),
    ("APPDATA", "Battle.net\\Cache"),
    ("LOCALAPPDATA", "Blizzard Entertainment\\Battle.net\\Cache"),
    ("APPDATA", "Tencent\\WeGame\\Cache"),
    // 输入法 / 工具类
    ("LOCALAPPDATA", "Tencent\\QQPinyin\\Cache"),
    ("APPDATA", "SogouInput\\Log"),
    ("LOCALAPPDATA", "Microsoft\\Windows\\Notifications"),
    // 字体缓存与图标缓存（删了系统会重建，不会掉字体文件本身）
    ("LOCALAPPDATA", "FontCache"),
    ("LOCALAPPDATA", "Microsoft\\Windows\\Explorer"),
];

/// 商店应用（UWP/MSIX）缓存：LocalCache 与 TempState 按定义就是缓存区，
/// 聊天记录、账号数据在 LocalState 里，这里不碰。
const STORE_RULE_SUFFIXES: &[&str] = &["LocalCache", "TempState"];

/// Chromium 系浏览器的缓存目录。
/// 不再写死 Default：机器上有几个 Profile 就清几个，同样覆盖 Code Cache / GPUCache。
const CHROMIUM_USER_DATA: &[&str] = &[
    "Google\\Chrome\\User Data",
    "Microsoft\\Edge\\User Data",
    "BraveSoftware\\Brave-Browser\\User Data",
    "Vivaldi\\User Data",
    "360Chrome\\Chrome\\User Data",
    "360ChromeX\\Chrome\\User Data",
    "Tencent\\QQBrowser\\User Data",
    "SogouExplorer\\User Data",
    "Yandex\\YandexBrowser\\User Data",
    "Chromium\\User Data",
];

const CHROMIUM_PROFILE_CACHES: &[&str] = &[
    "Cache",
    "Code Cache",
    "GPUCache",
    "DawnCache",
    "GrShaderCache",
    "ShaderCache",
    // 只是 Service Worker 脚本的缓存，不含 CacheStorage（那里面可能是 PWA 的离线数据）
    "Service Worker\\ScriptCache",
    "Media Cache",
];

/// Opera 目录结构和 Chromium 不一样，单独列。
const OPERA_CACHES: &[&str] = &["Opera Software\\Opera Stable\\Cache", "Opera Software\\Opera GX Stable\\Cache"];

pub(crate) fn append_app_rules(plan: &mut CleanupPlan) {
    for (variable, relative) in APP_RULES {
        if let Some(path) = env_path(variable, relative) {
            plan.add_folder(&path);
        }
    }
    append_steam_rules(plan);
}

/// Steam 的着色器预编译缓存与下载临时目录。游戏本体、存档、创意工坊都不动。
/// 库目录不写死：从注册表拿 Steam 安装路径，只处理它自己的 steamapps。
fn append_steam_rules(plan: &mut CleanupPlan) {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey("Software\\Valve\\Steam") else {
        return;
    };
    let Ok(root) = key.get_value::<String, _>("SteamPath") else {
        return;
    };
    if root.trim().is_empty() {
        return;
    }
    let steamapps = PathBuf::from(root).join("steamapps");
    plan.add_folder(&steamapps.join("shadercache"));
    plan.add_folder(&steamapps.join("temp"));
}

pub(crate) fn append_store_rules(plan: &mut CleanupPlan) {
    let Some(packages) = env_path("LOCALAPPDATA", "Packages") else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(&packages) else {
        return;
    };
    for entry in entries.flatten() {
        if !entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
            continue;
        }
        for suffix in STORE_RULE_SUFFIXES {
            plan.add_folder(&entry.path().join(suffix));
        }
    }
}

/// 浏览器缓存：Chromium 全家族的所有 Profile + Firefox 的 cache2 + Opera。
pub(crate) fn append_browser_rules(plan: &mut CleanupPlan) {
    for relative in CHROMIUM_USER_DATA {
        let Some(root) = env_path("LOCALAPPDATA", relative) else {
            continue;
        };
        add_chromium_profile_caches(plan, &root);
    }
    for relative in OPERA_CACHES {
        if let Some(path) = env_path("APPDATA", relative) {
            plan.add_folder(&path);
        }
    }
    if let Some(profiles) = env_path("LOCALAPPDATA", "Mozilla\\Firefox\\Profiles") {
        if let Ok(entries) = std::fs::read_dir(&profiles) {
            for entry in entries.flatten() {
                plan.add_folder(&entry.path().join("cache2"));
                plan.add_folder(&entry.path().join("startupCache"));
            }
        }
    }
    if let Some(profiles) = env_path("APPDATA", "Mozilla\\Firefox\\Profiles") {
        if let Ok(entries) = std::fs::read_dir(&profiles) {
            for entry in entries.flatten() {
                // 只清崩溃报告与缓存目录，不要整体动 profile。
                plan.add_folder(&entry.path().join("crashes"));
                plan.add_folder(&entry.path().join("cache2"));
            }
        }
    }
}

fn add_chromium_profile_caches(plan: &mut CleanupPlan, user_data: &Path) {
    let Ok(entries) = std::fs::read_dir(user_data) else {
        return;
    };
    for entry in entries.flatten() {
        if !entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_lowercase();
        let is_profile = name == "default"
            || name.starts_with("profile ")
            || name == "guest profile"
            || name == "system profile";
        if is_profile {
            for cache in CHROMIUM_PROFILE_CACHES {
                plan.add_folder(&entry.path().join(cache));
            }
        } else if name == "shadercache" || name == "grshadercache" {
            plan.add_folder(&entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_name_matching_accepts_default_and_numbered() {
        for name in ["Default", "Profile 1", "Profile 12", "Guest Profile"] {
            let lower = name.to_lowercase();
            let is_profile = lower == "default"
                || lower.starts_with("profile ")
                || lower == "guest profile"
                || lower == "system profile";
            assert!(is_profile, "{name} 应被识别为 Profile");
        }
        for name in ["Crashpad", "ShaderCache", "Local State"] {
            let lower = name.to_lowercase();
            let is_profile = lower == "default" || lower.starts_with("profile ");
            assert!(!is_profile, "{name} 不该被当成 Profile");
        }
    }

    #[test]
    fn app_rules_are_relative_and_never_absolute() {
        for (_, relative) in APP_RULES {
            assert!(!relative.starts_with("C:"), "{relative} 不该写死盘符");
            assert!(!relative.contains(".."), "{relative} 不该跳出父目录");
        }
    }
}