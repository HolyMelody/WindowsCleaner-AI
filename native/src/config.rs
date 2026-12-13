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
    /// 大批量清理时先 rename 进临时子树再整目录删，默认 false。
    /// 快几十倍，代价是还原后路径落在临时目录里，不是原位。
    #[serde(default)]
    temp_subtree: Option<bool>,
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

/// 「先挪到一起再整目录删」开关。默认关：它会把还原路径改到临时目录。
/// DUSTLESS_TEMP_SUBTREE 留给 bench 与对照实验。
pub(crate) fn temp_subtree_enabled() -> bool {
    if let Some(raw) = std::env::var_os("DUSTLESS_TEMP_SUBTREE") {
        if let Some(text) = raw.to_str() {
            return text != "0";
        }
    }
    TEMP_SUBTREE_OVERRIDE
        .get()
        .copied()
        .unwrap_or_else(|| config().temp_subtree.unwrap_or(false))
}

/// 设置页刚改完、还没重启时先认这个值；config.json 是下次启动才读的缓存。
static TEMP_SUBTREE_OVERRIDE: OnceLock<bool> = OnceLock::new();

/// 设置页的开关。写盘并在本进程内立即生效。
pub(crate) fn set_temp_subtree(on: bool) -> bool {
    let _ = TEMP_SUBTREE_OVERRIDE.set(on);
    set_bool_key("temp_subtree", on)
}

/// 建议文案：给「什么时候值得打开这个开关」一个可算的判据，而不是让用户猜。
/// 3.1 ms/件 是改后逐件路径的实测中位（4000 件 12.4 s）。
pub(crate) fn temp_subtree_advice(items: u64) -> Option<String> {
    if temp_subtree_enabled() || items < TEMP_SUBTREE_ADVISE_ITEMS {
        return None;
    }
    let seconds = items as f64 * 0.0031;
    Some(format!(
        "这次要逐件删 {} 项，预计 {:.0} 秒。打开「大批量走临时子树」可缩到约 {:.0} 秒，\
         代价是还原后文件落在临时目录里，不是原位。",
        items,
        seconds,
        items as f64 * 0.00035 + 1.0
    ))
}

/// 低于这个件数不提建议：几百件也就是一两秒的事，不值得为它改还原路径。
const TEMP_SUBTREE_ADVISE_ITEMS: u64 = 2000;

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

/// 只改一个布尔键，其余键原样保留。
pub(crate) fn set_bool_key(key: &str, value: bool) -> bool {
    let Some(path) = config_file() else {
        return false;
    };
    let mut root = std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    if !root.is_object() {
        root = serde_json::json!({});
    }
    root[key] = serde_json::json!(value);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    serde_json::to_string_pretty(&root)
        .map(|text| std::fs::write(&path, text).is_ok())
        .unwrap_or(false)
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