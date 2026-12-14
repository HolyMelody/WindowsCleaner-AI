//! Read-only installation evidence; missing records never prove an app was uninstalled.
use std::collections::HashSet;
use std::path::PathBuf;
use winreg::{enums::*, RegKey};
#[derive(Default)]
pub(crate) struct Inventory {
    pub names: HashSet<String>,
    pub residuals: Vec<Residual>,
}
pub(crate) struct Residual {
    pub id: String,
    pub name: String,
    pub evidence: String,
}
pub(crate) fn normalize(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}
fn local_path(raw: &str, executable: bool) -> Option<PathBuf> {
    let mut value = raw.trim().to_string();
    for (key, replacement) in std::env::vars() {
        let needle = format!("%{key}%").to_ascii_lowercase();
        // Bound replacement: environment values can themselves contain placeholders.
        if let Some(at) = value.to_ascii_lowercase().find(&needle) {
            value.replace_range(at..at + needle.len(), &replacement);
        }
    }
    if executable {
        if let Some(rest) = value.strip_prefix('"') {
            value = rest.split('"').next()?.to_string();
        } else {
            let end = value.to_ascii_lowercase().find(".exe")? + 4;
            value.truncate(end);
        }
    }
    let p = PathBuf::from(value.trim_matches('"'));
    if !p.is_absolute()
        || p.to_string_lossy().starts_with(r"\\")
        || p.to_string_lossy().contains('%')
    {
        return None;
    }
    if p.file_name()
        .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("msiexec.exe"))
    {
        return None;
    }
    Some(p)
}
fn candidate(signals: &[Option<bool>]) -> bool {
    !signals.contains(&Some(true)) && signals.iter().filter(|s| **s == Some(false)).count() >= 2
}
pub(crate) fn discover() -> Inventory {
    let mut out = Inventory::default();
    let mut seen = HashSet::new();
    for (hive_name, hive) in [("HKCU", HKEY_CURRENT_USER), ("HKLM", HKEY_LOCAL_MACHINE)] {
        for (view_name, view) in [("64", KEY_WOW64_64KEY), ("32", KEY_WOW64_32KEY)] {
            let Ok(key) = RegKey::predef(hive).open_subkey_with_flags(
                r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
                KEY_READ | view,
            ) else {
                continue;
            };
            for id in key.enum_keys().flatten() {
                let Ok(row) = key.open_subkey_with_flags(&id, KEY_READ | view) else {
                    continue;
                };
                let Ok(name) = row.get_value::<String, _>("DisplayName") else {
                    continue;
                };
                if name.trim().is_empty()
                    || row.get_value::<u32, _>("SystemComponent").unwrap_or(0) == 1
                {
                    continue;
                }
                out.names.insert(normalize(&name));
                let mut paths = Vec::new();
                let mut signals = Vec::new();
                for (field, executable) in [
                    ("InstallLocation", false),
                    ("DisplayIcon", true),
                    ("UninstallString", true),
                ] {
                    let p = row
                        .get_value::<String, _>(field)
                        .ok()
                        .and_then(|v| local_path(&v, executable));
                    let exists = p.as_ref().and_then(|p| p.try_exists().ok());
                    if let Some(p) = p {
                        paths.push(format!(
                            "{field}: {} · {}",
                            p.display(),
                            match exists {
                                Some(true) => "存在",
                                Some(false) => "不存在",
                                None => "无法确认",
                            }
                        ));
                    }
                    signals.push(exists);
                }
                if candidate(&signals) && seen.insert(normalize(&name)) {
                    out.residuals.push(Residual { id: format!("residual:{hive_name}:{view_name}:{id}"), name,
                        evidence: format!("失效安装记录候选（不是已确认卸载）\n注册表：{hive_name}\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{id} · {view_name} 位视图\n{}\n至少两个明确路径不存在，未发现存在的目标。便携版、移动安装、外置磁盘离线等仍可能产生误判。\n这里只读展示，不删除注册表、不估算释放空间。目录残留归属与恢复尚未接入。", paths.join("\n")) });
                }
            }
        }
    }
    out
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rule_residual_evidence_does_not_treat_unknown_as_absent() {
        assert!(!candidate(&[None, None, None]));
        assert!(!candidate(&[Some(false), None, None]));
        assert!(!candidate(&[Some(false), Some(false), Some(true)]));
        assert!(candidate(&[Some(false), Some(false), None]));
    }
    #[test]
    fn rule_residual_path_parser_rejects_relative_network_and_shared_installer() {
        assert!(local_path("msiexec.exe /I {abc}", true).is_none());
        assert!(local_path(r"\\server\share\app.exe", true).is_none());
        assert!(local_path(r"C:\Windows\System32\msiexec.exe /x {abc}", true).is_none());
    }
}
