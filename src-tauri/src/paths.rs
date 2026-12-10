use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ};
use winreg::RegKey;

#[link(name = "kernel32")]
extern "system" {
    fn GetLogicalDrives() -> u32;
    fn GetDriveTypeW(root_path_name: *const u16) -> u32;
}

const DRIVE_FIXED: u32 = 3;

pub(crate) fn env(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// All fixed local volumes, so software installed on D:\ or E:\ is still found.
pub(crate) fn fixed_drives() -> Vec<PathBuf> {
    let mask = unsafe { GetLogicalDrives() };
    let mut drives = Vec::new();
    for index in 0..26u32 {
        if mask & (1 << index) == 0 {
            continue;
        }
        let letter = (b'A' + index as u8) as char;
        let root = format!("{letter}:\\");
        let wide: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
        if unsafe { GetDriveTypeW(wide.as_ptr()) } == DRIVE_FIXED {
            drives.push(PathBuf::from(root));
        }
    }
    drives
}

/// Install directories reported by the uninstall registry keys, matched by
/// display name or install path containing the keyword.
pub(crate) fn install_locations(keyword: &str) -> Vec<PathBuf> {
    let needle = keyword.to_lowercase();
    let mut found = Vec::new();
    let roots = [
        (HKEY_CURRENT_USER, "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
        (HKEY_LOCAL_MACHINE, "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
        (HKEY_LOCAL_MACHINE, "Software\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
    ];
    for (hive, path) in roots {
        let Ok(key) = RegKey::predef(hive).open_subkey_with_flags(path, KEY_READ) else {
            continue;
        };
        for name in key.enum_keys().flatten() {
            let Ok(entry) = key.open_subkey_with_flags(&name, KEY_READ) else {
                continue;
            };
            let display: String = entry.get_value("DisplayName").unwrap_or_default();
            let location: String = entry.get_value("InstallLocation").unwrap_or_default();
            if !display.to_lowercase().contains(&needle) && !location.to_lowercase().contains(&needle) {
                continue;
            }
            if let Some(dir) = usable_dir(&location) {
                found.push(dir);
                continue;
            }
            let icon: String = entry.get_value("DisplayIcon").unwrap_or_default();
            if let Some(dir) = usable_dir(icon.split(',').next().unwrap_or_default()) {
                found.push(dir);
            }
        }
    }
    found.sort();
    found.dedup();
    found
}

/// Every install directory the uninstall keys point at, plus every display name.
/// Used to keep the uninstall-residue scan from flagging software that is installed.
pub(crate) fn installed_footprint() -> (Vec<PathBuf>, Vec<String>) {
    let roots = [
        (HKEY_CURRENT_USER, "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
        (HKEY_LOCAL_MACHINE, "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
        (HKEY_LOCAL_MACHINE, "Software\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
    ];
    let mut dirs = Vec::new();
    let mut names = Vec::new();
    for (hive, path) in roots {
        let Ok(key) = RegKey::predef(hive).open_subkey_with_flags(path, KEY_READ) else {
            continue;
        };
        for name in key.enum_keys().flatten() {
            let Ok(entry) = key.open_subkey_with_flags(&name, KEY_READ) else {
                continue;
            };
            let display: String = entry.get_value("DisplayName").unwrap_or_default();
            if !display.trim().is_empty() {
                names.push(display.trim().to_lowercase());
            }
            let location: String = entry.get_value("InstallLocation").unwrap_or_default();
            if let Some(dir) = usable_dir(&location) {
                dirs.push(dir);
                continue;
            }
            let icon: String = entry.get_value("DisplayIcon").unwrap_or_default();
            if let Some(dir) = usable_dir(icon.split(',').next().unwrap_or_default()) {
                dirs.push(dir);
            }
        }
    }
    dirs.sort();
    dirs.dedup();
    (dirs, names)
}

fn usable_dir(raw: &str) -> Option<PathBuf> {
    let text = raw.trim().trim_matches('"');
    if text.is_empty() {
        return None;
    }
    let path = PathBuf::from(text);
    let dir = if path.is_dir() {
        path
    } else {
        path.parent()?.to_path_buf()
    };
    dir.is_dir().then_some(dir)
}

/// Any `*.ini` under `dir` (one level deep) whose values look like absolute
/// paths containing `hint`. Used for clients that record a custom data folder.
pub(crate) fn ini_paths_containing(dir: &Path, hint: &str) -> Vec<PathBuf> {
    let needle = hint.to_lowercase();
    let mut hits = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return hits;
    };
    let mut candidates: Vec<PathBuf> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Ok(inner) = std::fs::read_dir(&path) {
                candidates.extend(
                    inner
                        .flatten()
                        .map(|item| item.path())
                        .filter(|item| item.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("ini"))),
                );
            }
        } else if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("ini")) {
            candidates.push(path);
        }
    }
    for file in candidates {
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        for line in text.lines() {
            let Some((_, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim().trim_matches('"');
            if value.len() < 3 || !value.to_lowercase().contains(&needle) {
                continue;
            }
            // The ini may store the folder alone or a full file path inside it.
            let mut candidate = PathBuf::from(value);
            while !candidate.as_os_str().is_empty() {
                if candidate.is_dir() {
                    hits.push(candidate);
                    break;
                }
                if !candidate.pop() {
                    break;
                }
            }
        }
    }
    hits.sort();
    hits.dedup();
    hits
}

/// Breadth-first search for directories with one of `names`, bounded by depth,
/// so a client installed or storing data outside the default profile is found.
pub(crate) fn find_dirs_named(names: &[&str], max_depth: usize) -> Vec<PathBuf> {
    let wanted: Vec<String> = names.iter().map(|name| name.to_lowercase()).collect();
    let mut found = Vec::new();
    let mut queue: VecDeque<(PathBuf, usize)> = VecDeque::new();
    for drive in fixed_drives() {
        queue.push_back((drive, 0));
    }
    while let Some((dir, depth)) = queue.pop_front() {
        if depth > max_depth {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if !file_type.is_dir() || file_type.is_symlink() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if wanted.contains(&name) {
                found.push(path.clone());
            }
            if depth < max_depth && !name.starts_with('$') && name != "windows" {
                queue.push_back((path, depth + 1));
            }
        }
    }
    found.sort();
    found.dedup();
    found
}