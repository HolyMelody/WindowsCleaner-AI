use std::path::{Path, PathBuf};
use std::sync::{Once, OnceLock, RwLock};

use serde::Deserialize;

/// 用户配置：%APPDATA%\wc.dyblog.online\config.json
/// 不存在时全部取默认值，不影响正常使用。
#[derive(Debug, Default, Deserialize)]
struct UserConfig {
    /// 是否删除到回收站，默认 true
    #[serde(default)]
    recycle: Option<bool>,
    /// 永不清理的路径前缀（不区分大小写）
    #[serde(default)]
    exclude: Vec<String>,
    /// 额外扫描根目录，用于装在非默认位置的软件
    #[serde(default)]
    extra_roots: Vec<String>,
    /// 是否导出清理清单，默认 true
    #[serde(default)]
    manifest: Option<bool>,
    /// 缓存类文件直接删还是先进回收站，默认 true（直接删，快十倍）
    #[serde(default)]
    fast_cache: Option<bool>,
}

/// 缓存直接删：回收站对几千个小文件是笔重税，实测 84 个/秒 vs 3100 个/秒。
pub(crate) fn fast_cache() -> bool {
    config().fast_cache.unwrap_or(true)
}

fn config() -> &'static UserConfig {
    static CONFIG: OnceLock<UserConfig> = OnceLock::new();
    CONFIG.get_or_init(|| {
        let Some(base) = std::env::var_os("APPDATA") else {
            return UserConfig::default();
        };
        let path = PathBuf::from(base).join("wc.dyblog.online").join("config.json");
        let Ok(text) = std::fs::read_to_string(&path) else {
            return UserConfig::default();
        };
        serde_json::from_str(&text).unwrap_or_default()
    })
}

pub(crate) fn recycle_enabled() -> bool {
    config().recycle.unwrap_or(true)
}

pub(crate) fn manifest_enabled() -> bool {
    config().manifest.unwrap_or(true)
}

/// 命中的路径一律跳过删除，用于保护用户自己的目录。
pub(crate) fn excluded(path: &Path) -> bool {
    let list = exclusions();
    if list.is_empty() {
        return false;
    }
    let text = path.to_string_lossy().to_lowercase();
    list.iter()
        .map(|prefix| prefix.trim().to_lowercase())
        .filter(|prefix| !prefix.is_empty())
        .any(|prefix| text.starts_with(&prefix))
}

// ── 排除路径：设置页要能增删，所以单独放一份可写副本 ──
static EXCLUSIONS: RwLock<Vec<String>> = RwLock::new(Vec::new());
static EXCLUSIONS_READY: Once = Once::new();

fn ensure_exclusions() {
    EXCLUSIONS_READY.call_once(|| {
        let list = config().exclude.clone();
        if let Ok(mut slot) = EXCLUSIONS.write() {
            *slot = list;
        }
    });
}

pub(crate) fn exclusions() -> Vec<String> {
    ensure_exclusions();
    EXCLUSIONS
        .read()
        .map(|list| list.clone())
        .unwrap_or_default()
}

fn config_file() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|base| {
        PathBuf::from(base)
            .join("wc.dyblog.online")
            .join("config.json")
    })
}

/// 只改 exclude 一个字段，其余键原样保留。
pub(crate) fn set_exclusions(list: Vec<String>) -> bool {
    ensure_exclusions();
    if let Ok(mut slot) = EXCLUSIONS.write() {
        *slot = list.clone();
    }
    let Some(path) = config_file() else {
        return false;
    };
    let mut value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    if !value.is_object() {
        value = serde_json::json!({});
    }
    value["exclude"] = serde_json::json!(list);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    match serde_json::to_string_pretty(&value) {
        Ok(text) => std::fs::write(&path, text).is_ok(),
        Err(_) => false,
    }
}

pub(crate) fn extra_roots() -> Vec<PathBuf> {
    config()
        .extra_roots
        .iter()
        .map(|root| PathBuf::from(root.trim()))
        .filter(|root| root.is_absolute() && root.is_dir())
        .collect()
}

fn env_lower(name: &str, fallback: &str) -> String {
    std::env::var(name)
        .unwrap_or_else(|_| fallback.to_string())
        .trim_end_matches('\\')
        .to_lowercase()
}

/// 系统目录下的缓存（Windows、ProgramData）。
/// 这些位置回收站接不住，删了也还原不了，所以直接删并跳过清单。
pub(crate) fn is_system_cache(path: &Path) -> bool {
    let text = path.to_string_lossy().to_lowercase();
    let windows = env_lower("WINDIR", r"C:\Windows");
    let program_data = env_lower("ProgramData", r"C:\ProgramData");
    text.starts_with(&windows) || text.starts_with(&program_data)
}

#[cfg(test)]
mod tests {
    use super::is_system_cache;
    use std::path::Path;

    #[test]
    fn system_roots_are_flagged() {
        assert!(is_system_cache(Path::new(r"C:\Windows\Temp\a.tmp")));
        assert!(is_system_cache(Path::new(r"C:\ProgramData\NVIDIA\logs\a.log")));
        assert!(!is_system_cache(Path::new(
            r"C:\Users\me\AppData\Local\Temp\a.tmp"
        )));
        assert!(!is_system_cache(Path::new(r"E:\app\Doubao\cache\a.dat")));
    }
}