use std::collections::BinaryHeap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;

const MAX_DEPTH: usize = 5;
const MAX_ENTRIES: usize = 400_000;

#[derive(Serialize, Clone)]
pub struct LargeFile {
    pub path: String,
    pub size: u64,
}

#[derive(Serialize, Clone)]
pub struct LargeScan {
    /// 这次是谁干的活：外部索引工具的名字，或内置扫描。
    pub provider: String,
    pub items: Vec<LargeFile>,
}

#[derive(Serialize, Clone)]
pub struct ResidueItem {
    pub path: String,
    pub name: String,
    pub size: u64,
    pub idle_days: u64,
}

fn is_link(metadata: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        let _ = metadata;
        false
    }
}

fn walk_files<F: FnMut(&Path, u64)>(root: &Path, depth: usize, visited: &mut usize, on_file: &mut F) {
    if depth > MAX_DEPTH || *visited > MAX_ENTRIES {
        return;
    }
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        *visited += 1;
        if *visited > MAX_ENTRIES {
            return;
        }
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if is_link(&metadata) {
            continue;
        }
        if metadata.is_dir() {
            walk_files(&entry.path(), depth + 1, visited, on_file);
        } else if metadata.is_file() {
            on_file(&entry.path(), metadata.len());
        }
    }
}

fn dir_size(path: &Path) -> u64 {
    let mut total = 0u64;
    let mut visited = 0usize;
    walk_files(path, 0, &mut visited, &mut |_, size| total = total.saturating_add(size));
    total
}

fn contains_executable(path: &Path, depth: usize) -> bool {
    if depth > 2 {
        return false;
    }
    let Ok(entries) = std::fs::read_dir(path) else {
        return false;
    };
    for entry in entries.flatten() {
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if is_link(&metadata) {
            continue;
        }
        if metadata.is_dir() {
            if contains_executable(&entry.path(), depth + 1) {
                return true;
            }
        } else if entry
            .path()
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        {
            return true;
        }
    }
    false
}

fn idle_days(metadata: &std::fs::Metadata) -> u64 {
    let modified = metadata.modified().unwrap_or(UNIX_EPOCH);
    SystemTime::now()
        .duration_since(modified)
        .map(|age| age.as_secs() / 86_400)
        .unwrap_or(0)
}

/// 扫描范围：用户目录 + 用户自定义根目录 + 各固定盘顶层可见目录。
/// 只读遍历，不改任何文件；命中结果按体积倒序取前 limit 条。
#[tauri::command]
pub async fn scan_large_files(
    min_mb: u64,
    limit: usize,
    kind: Option<String>,
) -> Result<LargeScan, String> {
    let extensions = kind
        .as_deref()
        .and_then(kind_extensions)
        .map(|list| list.to_string());
    tauri::async_runtime::spawn_blocking(move || {
        let threshold = min_mb.max(1) * 1024 * 1024;
        let limit = limit.clamp(1, 200);
        // 先用机器上已有的索引工具（毫秒级）；没有索引再退回自己爬。
        if let Some(found) = crate::tools::ws_largest(600, extensions.as_deref()) {
            let mut items: Vec<LargeFile> = found
                .into_iter()
                .filter(|(_, size)| *size >= threshold)
                .map(|(path, size)| LargeFile { path, size })
                .collect();
            items.sort_by(|a, b| b.size.cmp(&a.size));
            items.truncate(limit);
            return Ok(LargeScan {
                provider: "Win顺索引".into(),
                items,
            });
        }
        let items = crawl_large_files(threshold, limit, extensions.as_deref());
        Ok(LargeScan {
            provider: "内置扫描".into(),
            items,
        })
    })
    .await
    .map_err(|error| format!("扫描失败: {error}"))?
}

fn kind_extensions(kind: &str) -> Option<&'static str> {
    match kind {
        "video" => Some("mp4,mkv,avi,mov,wmv,flv,webm,ts,m4v"),
        "installer" => Some("msi,iso,img,msix,appx,msu"),
        "archive" => Some("zip,7z,rar,tar,gz,bz2,xz"),
        _ => None,
    }
}

fn crawl_large_files(threshold: u64, limit: usize, extensions: Option<&str>) -> Vec<LargeFile> {
    let suffix: Option<Vec<String>> = extensions.map(|list| {
        list.split(',')
            .map(|item| item.trim().to_ascii_lowercase())
            .filter(|item| !item.is_empty())
            .collect()
    });
    let mut roots: Vec<PathBuf> = Vec::new();
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            roots.push(PathBuf::from(profile));
        }
        roots.extend(crate::config::extra_roots());
        for letter in b'C'..=b'Z' {
            let root = PathBuf::from(format!("{}:\\", letter as char));
            if root.is_dir() {
                if let Ok(entries) = std::fs::read_dir(&root) {
                    for entry in entries.flatten() {
                        let Ok(metadata) = entry.metadata() else { continue };
                        if !metadata.is_dir() || is_link(&metadata) {
                            continue;
                        }
                        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                        if matches!(
                            name.as_str(),
                            "windows" | "program files" | "program files (x86)" | "programdata"
                                | "$recycle.bin" | "system volume information" | "recovery"
                                | "perflogs" | "config.msi" | "$windows.~bt" | "$windows.~ws"
                        ) {
                            continue;
                        }
                        roots.push(entry.path());
                    }
                }
            }
        }
        roots.sort();
        roots.dedup();

        // 小顶堆保存当前最大的 limit 个
        let mut heap: BinaryHeap<std::cmp::Reverse<(u64, String)>> = BinaryHeap::new();
        for root in &roots {
            let mut visited = 0usize;
            let mut push = |path: &Path, size: u64| {
                if let Some(list) = &suffix {
                    let matched = path
                        .extension()
                        .map(|ext| ext.to_string_lossy().to_ascii_lowercase())
                        .is_some_and(|ext| list.iter().any(|item| *item == ext));
                    if !matched {
                        return;
                    }
                }
                if size < threshold {
                    return;
                }
                let text = path.to_string_lossy().to_string();
                if heap.len() < limit {
                    heap.push(std::cmp::Reverse((size, text)));
                } else if let Some(std::cmp::Reverse((smallest, _))) = heap.peek() {
                    if size > *smallest {
                        heap.pop();
                        heap.push(std::cmp::Reverse((size, text)));
                    }
                }
            };
            walk_files(root, 0, &mut visited, &mut push);
        }
        let mut items: Vec<LargeFile> = heap
            .into_iter()
            .map(|std::cmp::Reverse((size, path))| LargeFile { path, size })
            .collect();
    items.sort_by(|a, b| b.size.cmp(&a.size));
    items
}

const RESIDUE_WHITELIST: &[&str] = &[
    "microsoft",
    "packages",
    "temp",
    "programs",
    "connecteddevicesplatform",
    "comms",
    "adobe",
    "google",
    "mozilla",
    "nvidia",
    "intel",
    "amd",
    "dropbox",
    "zoom",
    "slack",
    "discord",
    "spotify",
    "steam",
    "tencent",
    "doubao",
    "doubaowork",
    "code",
    "cursor",
    "trae",
    "kiro",
    "windsurf",
    "kimi",
    "qwen",
    "zcode",
    "devin",
    "claude",
    "cherrystudio",
    "xyz.chatboxapp.app",
    "pi",
    "workbuddy",
];

/// 卸载残留候选：AppData 下一级目录中，超过 days 天没动过、里面没有可执行文件、
/// 体积超过 min_mb 的。只是候选，删除一律进回收站，勾选前请自行确认。
#[tauri::command]
pub async fn scan_uninstall_residue(min_mb: u64, days: u64) -> Result<Vec<ResidueItem>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let threshold = min_mb.max(1) * 1024 * 1024;
        let (installed_dirs, installed_names) = crate::paths::installed_footprint();
        let mut items = Vec::new();
        for variable in ["LOCALAPPDATA", "APPDATA"] {
            let Some(root) = std::env::var_os(variable) else {
                continue;
            };
            let Ok(entries) = std::fs::read_dir(&root) else {
                continue;
            };
            for entry in entries.flatten() {
                let Ok(metadata) = entry.metadata() else { continue };
                if !metadata.is_dir() || is_link(&metadata) {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_string();
                if RESIDUE_WHITELIST
                    .iter()
                    .any(|allowed| allowed.eq_ignore_ascii_case(&name))
                {
                    continue;
                }
                let idle = idle_days(&metadata);
                if idle < days {
                    continue;
                }
                // 注册表里还有安装记录的软件，不算残留：名字或安装目录对得上就跳过。
                if installed_names
                    .iter()
                    .any(|installed| installed.contains(&name.to_lowercase()))
                {
                    continue;
                }
                if installed_dirs
                    .iter()
                    .any(|installed| installed.starts_with(&entry.path()) || entry.path().starts_with(installed))
                {
                    continue;
                }
                if contains_executable(&entry.path(), 0) {
                    continue;
                }
                let size = dir_size(&entry.path());
                if size < threshold {
                    continue;
                }
                items.push(ResidueItem {
                    path: entry.path().to_string_lossy().to_string(),
                    name,
                    size,
                    idle_days: idle,
                });
            }
        }
        items.sort_by(|a, b| b.size.cmp(&a.size));
        Ok(items)
    })
    .await
    .map_err(|error| format!("扫描失败: {error}"))?
}

/// 删除残留候选：只接受 AppData 的直接子目录，逐个送回收站。
#[tauri::command]
pub async fn delete_residue(paths: Vec<String>) -> Result<u64, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut roots: Vec<PathBuf> = Vec::new();
        for variable in ["LOCALAPPDATA", "APPDATA"] {
            if let Some(value) = std::env::var_os(variable) {
                if let Ok(canonical) = std::fs::canonicalize(&value) {
                    roots.push(canonical);
                }
            }
        }
        delete_residue_under_roots(&paths, &roots, crate::recycle::delete_tree)
    })
    .await
    .map_err(|error| format!("删除失败: {error}"))?
}

fn delete_residue_under_roots(
    paths: &[String],
    roots: &[PathBuf],
    mut delete_tree: impl FnMut(&Path) -> std::io::Result<bool>,
) -> Result<u64, String> {
    let mut freed = 0u64;
    let mut failures = Vec::new();
    for raw in paths {
            let path = PathBuf::from(raw);
            let canonical = match std::fs::canonicalize(&path) {
                Ok(path) => path,
                Err(error) => {
                    failures.push(format!("{}: {error}", path.display()));
                    continue;
                }
            };
            let allowed = roots
                .iter()
                .any(|root| canonical.parent().is_some_and(|parent| parent == root));
            if !allowed {
                failures.push(format!("{}: path is outside AppData direct children", path.display()));
                continue;
            }
            let size = dir_size(&canonical);
            match delete_tree(&canonical) {
                Ok(true) => freed = freed.saturating_add(size),
                Ok(false) => {}
                Err(error) => failures.push(format!("{}: {error}", canonical.display())),
            }
    }
    if failures.is_empty() {
        Ok(freed)
    } else {
        Err(format!(
            "删除未全部完成（成功回收约 {} 字节）：{}",
            freed,
            failures.join("；")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn sandbox(tag: &str) -> PathBuf {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("wc-analysis-{tag}-{}-{nonce}", std::process::id()));
        fs::create_dir(&root).unwrap();
        root
    }

    #[test]
    fn directory_size_sums_nested_files() {
        let root = sandbox("size");
        fs::create_dir_all(root.join("a").join("b")).unwrap();
        fs::write(root.join("a").join("b").join("one.bin"), vec![0u8; 1024]).unwrap();
        fs::write(root.join("two.bin"), vec![0u8; 2048]).unwrap();
        assert_eq!(dir_size(&root), 3072);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn residue_delete_failure_returns_error_without_counting_or_removing_fixture() {
        let root = sandbox("delete-failure");
        let candidate = root.join("candidate");
        fs::create_dir(&candidate).unwrap();
        fs::write(candidate.join("payload.bin"), [7u8; 32]).unwrap();
        let result = delete_residue_under_roots(
            &[candidate.to_string_lossy().into_owned()],
            &[fs::canonicalize(&root).unwrap()],
            |_| Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "fixture failure")),
        );
        assert!(result.is_err());
        assert_eq!(fs::read(candidate.join("payload.bin")).unwrap(), [7u8; 32]);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn residue_delete_counts_only_successful_fixture_removals() {
        let root = sandbox("delete-success");
        let candidate = root.join("candidate");
        fs::create_dir(&candidate).unwrap();
        fs::write(candidate.join("payload.bin"), [3u8; 23]).unwrap();
        let result = delete_residue_under_roots(
            &[candidate.to_string_lossy().into_owned()],
            &[fs::canonicalize(&root).unwrap()],
            |path| {
                fs::remove_dir_all(path)?;
                Ok(true)
            },
        );
        assert_eq!(result.unwrap(), 23);
        assert!(!candidate.exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn mixed_residue_result_reports_only_successful_bytes_and_propagates_failures() {
        let root = sandbox("delete-mixed");
        let succeeded = root.join("success");
        let failed = root.join("failure");
        fs::create_dir(&succeeded).unwrap();
        fs::create_dir(&failed).unwrap();
        fs::write(succeeded.join("payload.bin"), [1u8; 17]).unwrap();
        fs::write(failed.join("payload.bin"), [2u8; 31]).unwrap();
        let result = delete_residue_under_roots(
            &[succeeded.to_string_lossy().into_owned(), failed.to_string_lossy().into_owned()],
            &[fs::canonicalize(&root).unwrap()],
            |path| {
                if path.ends_with("success") {
                    fs::remove_dir_all(path)?;
                    Ok(true)
                } else {
                    Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "fixture failure"))
                }
            },
        );
        let error = result.unwrap_err();
        assert!(error.contains("17"));
        assert!(!error.contains("48"));
        assert!(!succeeded.exists());
        assert_eq!(fs::read(failed.join("payload.bin")).unwrap(), [2u8; 31]);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn executable_detection_ignores_pure_data_directories() {
        let root = sandbox("exe");
        fs::create_dir_all(root.join("data").join("cache")).unwrap();
        fs::write(root.join("data").join("cache").join("db.dat"), b"x").unwrap();
        assert!(!contains_executable(&root, 0));
        fs::write(root.join("data").join("app.exe"), b"x").unwrap();
        assert!(contains_executable(&root, 0));
        let _ = fs::remove_dir_all(&root);
    }
}
