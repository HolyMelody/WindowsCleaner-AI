// 目标根：自选 + 记忆。
//
// 上游把目标写死成 {盘}:\MovedApps —— 用户只有一个 D 盘时没得选，D 盘满了直接失败。
// 这里的要求：
//   1. 搬之前必须由用户指定目标根，不猜。
//   2. 记住：同一个应用下次默认用它上次用的根；另存最近使用列表。
//   3. 目标根必须是本机固定盘上的 NTFS —— FAT32/exFAT 不支持 junction 与 ACL，
//      网络盘和可移动盘拔掉就断，全都要拒，并且说清为什么拒。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::health::util;

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct TargetConfig {
    /// 默认目标根（最近一次显式设定）
    pub default_root: String,
    /// 最近使用过的目标根，最新在前
    pub recent: Vec<String>,
    /// 应用指纹 → 它上次搬去的目标根
    pub apps: BTreeMap<String, String>,
}

pub fn config_path() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| "C:\\".into());
    PathBuf::from(base).join("Dustless").join("move2").join("targets.json")
}

/// 配置里只存普通路径（E:\X），不存 \\?\ 前缀。
/// 早期版本把 long_path 存进来了，读的时候顺手洗干净，免得旧配置一直报「不能是网络盘」
/// —— 那个判断按前缀看，\\?\ 会被误认成 UNC。
fn plain(text: &str) -> String {
    let mut t = text.trim().to_string();
    for prefix in [r"\\?\", r"\??\"] {
        if let Some(stripped) = t.strip_prefix(prefix) {
            t = stripped.to_string();
            break;
        }
    }
    if t.starts_with("\\\\") {
        t
    } else {
        let slashed = t.matches('\\').count();
        if slashed > 1 && t.ends_with('\\') {
            t.pop();
            t
        } else {
            t
        }
    }
}

pub fn load() -> TargetConfig {
    let Ok(text) = std::fs::read_to_string(config_path()) else {
        return TargetConfig::default();
    };
    let mut cfg: TargetConfig = serde_json::from_str(&text).unwrap_or_default();
    cfg.default_root = plain(&cfg.default_root);
    let mut seen: Vec<String> = Vec::new();
    cfg.recent = cfg
        .recent
        .iter()
        .map(|r| plain(r))
        .filter(|r| {
            if r.is_empty() || seen.iter().any(|s| s.eq_ignore_ascii_case(r)) {
                false
            } else {
                seen.push(r.clone());
                true
            }
        })
        .collect();
    for value in cfg.apps.values_mut() {
        *value = plain(value);
    }
    cfg
}

pub fn save(cfg: &TargetConfig) -> Result<(), String> {
    let path = config_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("建配置目录失败：{e}"))?;
    }
    let text = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("写配置失败：{e}"))
}

/// 记一次选择：更新默认根、最近列表、以及这个应用专属的根。
pub fn remember(app_key: &str, root: &Path) -> Result<(), String> {
    let mut cfg = load();
    let text = root.to_string_lossy().into_owned();
    cfg.default_root = text.clone();
    cfg.recent.retain(|r| !r.eq_ignore_ascii_case(&text));
    cfg.recent.insert(0, text.clone());
    cfg.recent.truncate(5);
    if !app_key.is_empty() {
        cfg.apps.insert(app_key.to_string(), text);
    }
    save(&cfg)
}

pub fn set_default(root: &Path) -> Result<(), String> {
    remember("", root)
}

/// 这个应用上次用的根；没有就用默认根。
pub fn preferred_for(app_key: &str) -> Option<PathBuf> {
    let cfg = load();
    cfg.apps
        .get(app_key)
        .cloned()
        .or(Some(cfg.default_root))
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

/// 校验目标根。失败必须给原因——用户看不懂「拒绝」两个字。
pub fn validate(root: &Path) -> Result<(), String> {
    let normalized = PathBuf::from(plain(&root.to_string_lossy()));
    let root = normalized.as_path();
    if !root.is_absolute() {
        return Err(format!("目标根必须是绝对路径：{}", root.display()));
    }
    let text = root.to_string_lossy();
    if text.starts_with("\\\\") {
        return Err("目标根不能是网络盘：断网或对方关机后指针会失效，程序会起不来".into());
    }
    let letter = util::volume_of(root)
        .ok_or_else(|| format!("目标根不在任何本机盘上：{}", root.display()))?;
    let drive_root = PathBuf::from(format!("{letter}:\\"));
    match util::drive_type(&drive_root) {
        3 => {}
        4 => return Err(format!("{letter}: 是可移动盘。拔掉之后 junction 指向不存在的位置，拒绝。",)),
        _ => return Err(format!("{letter}: 不是本机固定盘，拒绝。")),
    }
    let facts = util::volume_facts(&drive_root)
        .ok_or_else(|| format!("读不到 {letter}: 的文件系统信息"))?;
    if !facts.filesystem.eq_ignore_ascii_case("NTFS") {
        return Err(format!(
            "{letter}: 是 {}，不是 NTFS。junction 与 ACL 在 FAT32/exFAT 上不可用，拒绝。",
            facts.filesystem
        ));
    }
    if !util::exists(root) {
        std::fs::create_dir_all(util::long_path(root))
            .map_err(|e| format!("建目标根失败（{}）：{e}", root.display()))?;
    }
    if !util::is_dir(root) {
        return Err(format!("目标根不是目录：{}", root.display()));
    }
    Ok(())
}

/// 空间检查：需要 bytes，留 5% + 64 MB 余量（ACL/ADS/簇对齐会多占一点）。
pub fn has_room(root: &Path, bytes: u64) -> Result<(), String> {
    let letter = util::volume_of(root).ok_or_else(|| "目标根不在本机盘上".to_string())?;
    let facts = util::volume_facts(&PathBuf::from(format!("{letter}:\\")))
        .ok_or_else(|| format!("读不到 {letter}: 的剩余空间"))?;
    let need = bytes + bytes / 20 + 64 * 1024 * 1024;
    if facts.free < need {
        return Err(format!(
            "目标盘 {} 只剩 {}，这次要 {}，留余量后需要 {}。先腾地方或换一个目标根。",
            letter,
            util::human(facts.free),
            util::human(bytes),
            util::human(need)
        ));
    }
    Ok(())
}

/// 目录体积与文件数（带预算，避免在巨大目录上卡死）。
pub fn footprint(path: &Path, ms: u64) -> (u64, u64, bool) {
    let mut budget = util::Budget::new(ms);
    let size = util::tree_size(path, &mut budget);
    (size.bytes, size.files, size.truncated)
}
