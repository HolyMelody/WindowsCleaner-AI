//! Known Folder transaction edges, kept separate so the system pointer can be
//! injected in tests without calling the real Windows shell or registry.

use std::path::{Path, PathBuf};

use super::journal::{Journal, Snapshot};

pub(super) fn finish_move<P, R>(
    journal: &Journal,
    snap: &Snapshot,
    folder_id: &str,
    mut point_to: P,
    mut remove_source: R,
) -> Result<(), String>
where
    P: FnMut(&Path) -> Result<(), String>,
    R: FnMut(&Path) -> Result<(), String>,
{
    let source = Path::new(&snap.source);
    let dest = Path::new(&snap.dest);
    journal.append(
        "point_started",
        serde_json::json!({"known_folder": folder_id, "source": snap.source, "dest": snap.dest}),
    )?;
    if let Err(error) = point_to(dest) {
        let _ = journal.append(
            "failed",
            serde_json::json!({"stage": "point", "error": error}),
        );
        return Err(format!("设置默认目录路径失败：{error}"));
    }
    journal.append(
        "link_created",
        serde_json::json!({"known_folder": folder_id, "dest": snap.dest}),
    )?;

    if let Err(error) = remove_source(source) {
        let _ = journal.append(
            "failed",
            serde_json::json!({"stage": "backup_remove", "error": error}),
        );
        return Err(format!(
            "默认目录已指向新位置，但旧目录清理失败：{error}；事务保留，可执行回滚"
        ));
    }

    journal.append(
        "backup_removed",
        serde_json::json!({"removed": snap.source}),
    )?;
    journal.append("done", serde_json::json!({"known_folder": folder_id}))
}

pub(super) fn rollback(journal: &Journal, snap: &Snapshot) -> Result<(), String> {
    rollback_with_adapters(
        journal,
        snap,
        |folder_id| {
            let folder = super::known::find(folder_id)
                .ok_or_else(|| format!("未知 known-folder id：{folder_id}"))?;
            super::known::current_path(folder)
                .ok_or_else(|| format!("读不到 known-folder {folder_id} 的当前路径"))
        },
        |folder_id, path| {
            let folder = super::known::find(folder_id)
                .ok_or_else(|| format!("未知 known-folder id：{folder_id}"))?;
            super::known::point_to(folder, path)
        },
    )
}

fn rollback_with_adapters<G, P>(
    journal: &Journal,
    snap: &Snapshot,
    mut current_path: G,
    mut point_to: P,
) -> Result<(), String>
where
    G: FnMut(&str) -> Result<PathBuf, String>,
    P: FnMut(&str, &Path) -> Result<(), String>,
{
    let records = journal.records();
    let folder_id = records
        .iter()
        .rev()
        .find_map(|record| record.data.get("known_folder").and_then(|v| v.as_str()))
        .ok_or_else(|| "默认目录事务缺少 known-folder 标记，保留现场供恢复".to_string())?;
    let linked = records
        .iter()
        .any(|record| matches!(record.stage.as_str(), "point_started" | "link_created"));
    let source = PathBuf::from(&snap.source);
    let dest = PathBuf::from(&snap.dest);

    if linked {
        if !source.is_dir() || !dest.is_dir() {
            return Err(format!(
                "无法安全回滚默认目录：源或目标缺失（源={}，目标={}）；目标和 journal 均保留",
                source.display(),
                dest.display()
            ));
        }
        let opts = super::copy_options(super::copy::Profile::Data);
        let opts = super::copy::CopyOptions {
            verify: super::copy::Verify::Full,
            ..opts
        };
        verify_tree_shape(&source, &dest).map_err(|error| {
            format!("源与目标校验不一致，未恢复 known-folder 指针；目标和 journal 保留：{error}")
        })?;
        super::copy::verify_tree_opts(&source, &dest, &opts).map_err(|error| {
            format!("源与目标校验不一致，未恢复 known-folder 指针；目标和 journal 保留：{error}")
        })?;

        let current = current_path(folder_id).map_err(|error| {
            format!("读不到当前 known-folder 路径；目标和 journal 保留：{error}")
        })?;
        if same_path(&current, &dest) {
            point_to(folder_id, &source).map_err(|error| {
                format!("恢复 known-folder 指针失败；目标和 journal 保留：{error}")
            })?;
        } else if !same_path(&current, &source) {
            return Err(format!(
                "known-folder 当前指向 {}，既非本事务目标也非源；未改动指针，目标和 journal 保留",
                current.display()
            ));
        }
    } else if super::util::exists(&PathBuf::from(&snap.dest_staging)) || super::util::exists(&dest)
    {
        return Err("事务尚未改動 known-folder 指针；目标副本保留，请检查后再回滚".into());
    }

    journal.append(
        "rolled_back",
        serde_json::json!({"ok": true, "known_folder": folder_id, "target_retained": linked}),
    )
}

// Enumeration errors must fail closed; the content verifier alone only walks
// source entries, which cannot detect files already removed by partial cleanup.
fn verify_tree_shape(source: &Path, dest: &Path) -> Result<(), String> {
    fn inventory(root: &Path) -> Result<std::collections::BTreeMap<PathBuf, (bool, u64)>, String> {
        let mut entries = std::collections::BTreeMap::new();
        let mut pending = vec![(PathBuf::new(), 0u32)];
        while let Some((relative, depth)) = pending.pop() {
            if depth > 128 {
                return Err("目录层级超过 128".into());
            }
            let full = root.join(&relative);
            let meta = std::fs::symlink_metadata(super::util::long_path(&full))
                .map_err(|e| format!("读取元数据失败（{}）：{e}", full.display()))?;
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if meta.file_attributes() & 0x400 != 0 {
                    return Err(format!("回滚校验拒绝重解析点：{}", full.display()));
                }
            }
            if meta.file_type().is_symlink() || (!meta.is_dir() && !meta.is_file()) {
                return Err(format!("回滚校验拒绝特殊文件：{}", full.display()));
            }
            entries.insert(
                relative.clone(),
                (meta.is_dir(), if meta.is_file() { meta.len() } else { 0 }),
            );
            if meta.is_dir() {
                let children = std::fs::read_dir(super::util::long_path(&full))
                    .map_err(|e| format!("枚举目录失败（{}）：{e}", full.display()))?;
                for child in children {
                    let child = child.map_err(|e| format!("读取目录项失败：{e}"))?;
                    pending.push((relative.join(child.file_name()), depth + 1));
                }
            }
        }
        Ok(entries)
    }
    if inventory(source)? != inventory(dest)? {
        return Err("目录项、类型或文件大小不同".into());
    }
    Ok(())
}

fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        let path = p
            .to_string_lossy()
            .trim_end_matches('\\')
            .replace('/', "\\")
            .to_lowercase();
        if let Some(unc) = path.strip_prefix("\\\\?\\unc\\") {
            format!("\\\\{unc}")
        } else {
            path.strip_prefix("\\\\?\\").unwrap_or(&path).to_string()
        }
    };
    norm(a) == norm(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    static NEXT_ROOT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    fn temp_root() -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "dustless-known-txn-{}-{}-{}",
            std::process::id(),
            super::super::journal::now_text().replace([':', ' '], ""),
            NEXT_ROOT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn fixture(root: &Path) -> (Journal, Snapshot, PathBuf, PathBuf, Arc<Mutex<PathBuf>>) {
        let source = root.join("source");
        let dest = root.join("dest");
        let journal_root = root.join("journal");
        std::fs::create_dir_all(source.join("nested")).unwrap();
        std::fs::create_dir_all(dest.join("nested")).unwrap();
        std::fs::write(source.join("nested/data.bin"), vec![0x5a; 8192]).unwrap();
        std::fs::write(dest.join("nested/data.bin"), vec![0x5a; 8192]).unwrap();
        let snap = Snapshot {
            id: "known-test".into(),
            created_ts: String::new(),
            kind: "known_folder".into(),
            source: source.to_string_lossy().into_owned(),
            staged: root.join("staged").to_string_lossy().into_owned(),
            dest_staging: root.join("dest-staging").to_string_lossy().into_owned(),
            dest: dest.to_string_lossy().into_owned(),
            target_root: root.to_string_lossy().into_owned(),
            files: 1,
            bytes: 8192,
            needs_admin_dest: false,
            browser_guard: false,
            note: String::new(),
        };
        let journal = Journal::create_in(&journal_root, &snap).unwrap();
        journal
            .append(
                "reserved",
                serde_json::json!({"known_folder": "test-folder"}),
            )
            .unwrap();
        let pointer = Arc::new(Mutex::new(source.clone()));
        (journal, snap, source, dest, pointer)
    }

    #[test]
    fn source_cleanup_failure_is_error_and_rollback_restores_pointer() {
        let root = temp_root();
        let (journal, snap, source, dest, pointer) = fixture(&root);
        let set_pointer = Arc::clone(&pointer);
        let result = finish_move(
            &journal,
            &snap,
            "test-folder",
            move |path| {
                *set_pointer.lock().unwrap_or_else(|e| e.into_inner()) = path.to_path_buf();
                Ok(())
            },
            |_| Err("injected remove failure".into()),
        );
        assert!(result.is_err());
        assert_eq!(journal.last_stage().as_deref(), Some("failed"));
        assert!(journal.records().iter().any(|r| r.stage == "link_created"));
        assert!(!journal.records().iter().any(|r| r.stage == "done"));
        assert!(source.join("nested/data.bin").is_file());
        assert!(dest.join("nested/data.bin").is_file());

        // Keep the production action adapter injected too: this test never calls SHSetKnownFolderPath.
        let get_pointer = Arc::clone(&pointer);
        let set_pointer = Arc::clone(&pointer);
        rollback_with_adapters(
            &journal,
            &snap,
            move |_| Ok(get_pointer.lock().unwrap_or_else(|e| e.into_inner()).clone()),
            move |_, path| {
                *set_pointer.lock().unwrap_or_else(|e| e.into_inner()) = path.to_path_buf();
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(*pointer.lock().unwrap_or_else(|e| e.into_inner()), source);
        assert!(dest.join("nested/data.bin").is_file());
        assert_eq!(journal.last_stage().as_deref(), Some("rolled_back"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn rollback_keeps_target_and_pointer_when_source_is_partial() {
        let root = temp_root();
        let (journal, snap, source, dest, pointer) = fixture(&root);
        std::fs::write(source.join("nested/data.bin"), b"partial").unwrap();
        journal
            .append(
                "point_started",
                serde_json::json!({"known_folder": "test-folder"}),
            )
            .unwrap();
        journal
            .append(
                "link_created",
                serde_json::json!({"known_folder": "test-folder"}),
            )
            .unwrap();
        *pointer.lock().unwrap_or_else(|e| e.into_inner()) = dest.clone();
        let get_pointer = Arc::clone(&pointer);
        let set_pointer = Arc::clone(&pointer);
        let error = rollback_with_adapters(
            &journal,
            &snap,
            move |_| Ok(get_pointer.lock().unwrap_or_else(|e| e.into_inner()).clone()),
            move |_, path| {
                *set_pointer.lock().unwrap_or_else(|e| e.into_inner()) = path.to_path_buf();
                Ok(())
            },
        )
        .unwrap_err();
        assert!(error.contains("校验不一致"));
        assert_eq!(*pointer.lock().unwrap_or_else(|e| e.into_inner()), dest);
        assert!(dest.join("nested/data.bin").is_file());
        assert_ne!(journal.last_stage().as_deref(), Some("rolled_back"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn rollback_rejects_missing_file_directory_and_type_change() {
        for mode in ["file", "directory", "type", "empty_directory"] {
            let root = temp_root();
            let (journal, snap, source, dest, pointer) = fixture(&root);
            journal
                .append(
                    "link_created",
                    serde_json::json!({"known_folder": "test-folder"}),
                )
                .unwrap();
            *pointer.lock().unwrap_or_else(|e| e.into_inner()) = dest.clone();
            match mode {
                "file" => std::fs::remove_file(source.join("nested/data.bin")).unwrap(),
                "directory" => std::fs::remove_dir_all(source.join("nested")).unwrap(),
                "type" => {
                    std::fs::remove_file(source.join("nested/data.bin")).unwrap();
                    std::fs::create_dir(source.join("nested/data.bin")).unwrap();
                }
                _ => std::fs::create_dir(dest.join("empty")).unwrap(),
            }
            let get_pointer = Arc::clone(&pointer);
            let result = rollback_with_adapters(
                &journal,
                &snap,
                move |_| Ok(get_pointer.lock().unwrap_or_else(|e| e.into_inner()).clone()),
                |_, _| panic!("must not redirect an incomplete source"),
            );
            assert!(result.is_err(), "{mode}");
            assert_eq!(*pointer.lock().unwrap_or_else(|e| e.into_inner()), dest);
            assert_eq!(
                std::fs::read(dest.join("nested/data.bin")).unwrap(),
                vec![0x5a; 8192]
            );
            assert_ne!(journal.last_stage().as_deref(), Some("rolled_back"));
            std::fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn pointer_restore_failure_retains_target_and_journal() {
        let root = temp_root();
        let (journal, snap, _source, dest, pointer) = fixture(&root);
        journal
            .append(
                "link_created",
                serde_json::json!({"known_folder": "test-folder"}),
            )
            .unwrap();
        *pointer.lock().unwrap_or_else(|e| e.into_inner()) = dest.clone();
        let result = rollback_with_adapters(
            &journal,
            &snap,
            |_| Ok(dest.clone()),
            |_, _| Err("injected pointer failure".into()),
        );
        assert!(result.unwrap_err().contains("恢复 known-folder 指针失败"));
        assert_eq!(*pointer.lock().unwrap_or_else(|e| e.into_inner()), dest);
        assert!(dest.join("nested/data.bin").is_file());
        assert_ne!(journal.last_stage().as_deref(), Some("rolled_back"));
        std::fs::remove_dir_all(root).unwrap();
    }
}
