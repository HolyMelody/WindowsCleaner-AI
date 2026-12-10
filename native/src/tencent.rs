use std::path::{Path, PathBuf};

use crate::file_cleanup::CleanupPlan;
use crate::paths;

/// WeChat 4.x / 3.x and QQ caches. Paths are resolved at runtime because both
/// the program and the chat data are frequently moved to another volume.
pub(crate) fn append_rules(plan: &mut CleanupPlan) {
    // Program-side caches live in %APPDATA%\Tencent regardless of install path.
    if let Some(appdata) = paths::env("APPDATA") {
        for tail in [
            "Tencent\\xwechat\\xplugin\\Plugins",
            "Tencent\\xwechat\\radium\\cache",
            "Tencent\\xwechat\\radium\\crashpad",
            "Tencent\\QQ\\libcef",
            "Tencent\\QQ\\webkitex_cache",
            "Tencent\\WeMeet\\Global",
            "Tencent\\WeMeet\\Logs",
            "Tencent\\QQTempSys",
        ] {
            plan.add_folder(&appdata.join(tail));
        }
    }

    for root in data_roots() {
        for account in account_dirs(&root) {
            // Chat content (msg\attach, db_storage, emoticon) is never touched.
            plan.add_folder(&account.join("cache"));
            plan.add_folder(&account.join("temp"));
            plan.add_folder(&account.join("business\\xweb"));
        }
        // WeChat 3.x kept its mini-program cache at the root of the data folder.
        plan.add_folder(&root.join("Applet"));
        plan.add_folder(&root.join("All Users\\Applet"));
    }
}

pub(crate) fn data_roots() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();

    // 1. What the client itself recorded, so a data folder moved to E:\ is honored.
    if let Some(appdata) = paths::env("APPDATA") {
        roots.extend(paths::ini_paths_containing(
            &appdata.join("Tencent\\xwechat\\config"),
            "xwechat_files",
        ));
    }

    // 2. Default locations.
    if let Some(docs) = paths::env("USERPROFILE").map(|home| home.join("Documents")) {
        for name in ["xwechat_files", "WeChat Files"] {
            let candidate = docs.join(name);
            if candidate.is_dir() {
                roots.push(candidate);
            }
        }
    }

    // 3. User-declared roots and a shallow sweep of every fixed volume.
    for extra in crate::config::extra_roots() {
        roots.push(extra);
    }
    roots.extend(paths::find_dirs_named(&["xwechat_files", "wechat files"], 2));

    // 4. Portable installs that keep their data next to the program.
    for keyword in ["微信", "WeChat", "QQ"] {
        for install in paths::install_locations(keyword) {
            for name in ["xwechat_files", "WeChat Files", "Tencent Files"] {
                let candidate = install.join(name);
                if candidate.is_dir() {
                    roots.push(candidate);
                }
            }
        }
    }

    roots.sort();
    roots.dedup();
    roots
}

fn account_dirs(root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_dir()
                && (path.join("db_storage").is_dir() || path.join("msg").is_dir())
        })
        .collect()
}