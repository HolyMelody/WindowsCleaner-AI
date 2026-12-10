use std::path::{Path, PathBuf};
use std::sync::OnceLock;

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
    if config().exclude.is_empty() {
        return false;
    }
    let text = path.to_string_lossy().to_lowercase();
    config()
        .exclude
        .iter()
        .map(|prefix| prefix.trim().to_lowercase())
        .filter(|prefix| !prefix.is_empty())
        .any(|prefix| text.starts_with(&prefix))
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