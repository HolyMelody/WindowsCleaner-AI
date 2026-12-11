// 通讯与同步。两块：本机 IM 的数据目录（体积与位置），以及网盘/同步客户端的
// 「已知文件夹重定向」状态。重定向只报不关——关掉 OneDrive 备份是用户的决定。

use crate::health::model::{Evidence, Fix, Item, Risk, Status};
use crate::health::util::{self, human, is_dir, size_within, Budget};
use std::path::PathBuf;
use winreg::enums::*;
use winreg::RegKey;

struct AppProbe {
    id: &'static str,
    name: &'static str,
    roots: &'static [&'static str],
    warn_at: u64,
}

const APPS: &[AppProbe] = &[
    AppProbe {
        id: "wechat",
        name: "微信",
        roots: &[
            "%USERPROFILE%\\Documents\\WeChat Files",
            "%USERPROFILE%\\Documents\\xwechat_files",
            "%APPDATA%\\Tencent\\WeChat",
        ],
        warn_at: 20 * 1024 * 1024 * 1024,
    },
    AppProbe {
        id: "qq",
        name: "QQ",
        roots: &[
            "%USERPROFILE%\\Documents\\Tencent Files",
            "%APPDATA%\\Tencent\\QQ",
        ],
        warn_at: 20 * 1024 * 1024 * 1024,
    },
    AppProbe {
        id: "dingtalk",
        name: "钉钉",
        roots: &[
            "%APPDATA%\\DingTalk",
            "%USERPROFILE%\\Documents\\DingTalk",
        ],
        warn_at: 10 * 1024 * 1024 * 1024,
    },
    AppProbe {
        id: "feishu",
        name: "飞书",
        roots: &[
            "%APPDATA%\\LarkShell",
            "%APPDATA%\\Feishu",
            "%LOCALAPPDATA%\\Lark",
        ],
        warn_at: 10 * 1024 * 1024 * 1024,
    },
];

pub fn run(budget: &mut Budget) -> Vec<Item> {
    let mut out = Vec::new();
    out.extend(im_apps(budget));
    out.extend(sync_state());
    out
}

fn im_apps(budget: &mut Budget) -> Vec<Item> {
    let mut items = Vec::new();
    for app in APPS {
        let found: Vec<(PathBuf, u64, u64)> = app
            .roots
            .iter()
            .map(|r| PathBuf::from(util::expand_env(r)))
            .filter(|p| is_dir(p))
            .map(|p| {
                let size = size_within(&p, 2000, budget);
                (p, size.bytes, size.files)
            })
            .collect();
        if found.is_empty() {
            items.push(
                Item::new(
                    &format!("comm.{}", app.id),
                    &format!("{} 数据目录", app.name),
                    Risk::Safe,
                    Status::Ok,
                    "未发现数据目录（没装或没登录过）".to_string(),
                    app.roots.join(" / "),
                )
                .evs(app.roots.iter().map(|r| Evidence::new("dir", util::expand_env(r), "exists=0")).collect()),
            );
            continue;
        }
        let total: u64 = found.iter().map(|(_, b, _)| *b).sum();
        let status = if total >= app.warn_at { Status::Warn } else { Status::Ok };
        let mut item = Item::new(
            &format!("comm.{}", app.id),
            &format!("{} 数据目录", app.name),
            Risk::Safe,
            status,
            format!("合计 {}，{} 处目录", human(total), found.len()),
            app.roots.join(" / "),
        );
        for (path, bytes, files) in &found {
            item = item.ev("dir", util::short(path), format!("bytes={bytes} files={files}"));
        }
        item = item.fix(Fix {
            kind: "manual".into(),
            target: "用 move2 搬单个目录，不建议手拖".into(),
            impact: format!(
                "{} 合计 {}。IM 的数据目录里有本地消息库与文件缓存；搬走后聊天记录仍能读（新路径），但部分版本会在原路径重建空目录。整目录搬用 move2，一次搬一个。",
                app.name,
                human(total)
            ),
            reversible: true,
            needs_admin: false,
        });
        item = item.hint("消息库是加密的 SQLite，程序不去读内容，也不修库。");
        items.push(item);
    }
    items
}

// ── 同步/网盘重定向 ──────────────────────────────────────────────────────────

const KNOWN_FOLDERS: [(&str, &str); 5] = [
    ("Desktop", "桌面"),
    ("Personal", "文档"),
    ("My Pictures", "图片"),
    ("My Music", "音乐"),
    ("My Video", "视频"),
];

const PROVIDERS: [(&str, &str, &[&str]); 3] = [
    ("onedrive", "OneDrive", &["onedrive", "microsoft one drive"]),
    ("nutstore", "坚果云", &["nutstore", "坚果云"]),
    ("dropbox", "Dropbox", &["dropbox"]),
];

fn sync_state() -> Vec<Item> {
    let mut rows: Vec<(String, String, String, String)> = Vec::new();
    let read = |hive: winreg::HKEY, sub: &str| -> Vec<(String, String)> {
        let Ok(key) = RegKey::predef(hive).open_subkey_with_flags(sub, KEY_READ) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (name, _) in key.enum_values().flatten() {
            if let Some(value) = util::reg_text(&key, &name) {
                out.push((name, value));
            }
        }
        out
    };
    let shells = [
        ("HKCU\\...\\User Shell Folders", read(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders")),
        ("HKLM\\...\\User Shell Folders", read(HKEY_LOCAL_MACHINE, r"Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders")),
    ];
    for (key_name, values) in shells {
        for (value_name, raw) in values {
            let Some((_, label)) = KNOWN_FOLDERS
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(&value_name))
            else {
                continue;
            };
            rows.push((key_name.to_string(), value_name.clone(), raw.clone(), label.to_string()));
        }
    }

    let mut items = Vec::new();
    for (id, name, markers) in PROVIDERS {
        let hits: Vec<&(String, String, String, String)> = rows
            .iter()
            .filter(|(_, _, raw, _)| {
                let lower = raw.to_lowercase();
                markers.iter().any(|m| lower.contains(m))
            })
            .collect();
        let env_hint = match id {
            "onedrive" => std::env::var("OneDrive").ok(),
            "nutstore" => std::env::var("Nutstore").ok(),
            _ => std::env::var("Dropbox").ok(),
        };
        let mut item = if hits.is_empty() {
            Item::new(
                &format!("sync.{id}"),
                &format!("{name} 重定向状态"),
                Risk::Confirm,
                Status::Ok,
                format!("已知文件夹没有被 {name} 接管"),
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders",
            )
        } else {
            let list: Vec<String> = hits
                .iter()
                .map(|(_, value_name, raw, label)| format!("{label}({value_name}) → {raw}"))
                .collect();
            let mut made = Item::new(
                &format!("sync.{id}"),
                &format!("{name} 重定向状态"),
                Risk::Confirm,
                Status::Warn,
                format!("{} 个已知文件夹在 {name} 里：{}", hits.len(), list.join("；")),
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders",
            );
            for (key_name, value_name, raw, label) in hits.iter() {
                made = made.ev("registry", format!("{key_name}\\{value_name}"), format!("value={raw} expanded={} folder={label}", util::expand_env(raw)));
            }
            made
        };
        if hits.is_empty() {
            // 「没被接管」也必须给出来源：否则这条 Ok 没有可回溯的依据，
            // 用户没法自己核对到底查了哪些值。
            item = item.ev(
                "registry",
                r"HKCU+HKLM\Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders",
                format!("checked_values={} 无 {name} 标记", rows.len()),
            );
        }
        if let Some(dir) = env_hint {
            item = item.ev("dir", dir, "env_exists=1");
        }
        if !hits.is_empty() {
            item = item.hint(match id {
                "onedrive" => "桌面/文档在 OneDrive 里时，别去搬这些目录，也别往里面搬东西：同步客户端会把改动当成云端删除/新增。要搬先关备份。",
                _ => "同步目录内的文件一律不动；重定向本身也只提示，不代关。",
            });
            if id == "onedrive" {
                item = item.fix(Fix {
                    kind: "manual".into(),
                    target: "OneDrive 设置 → 备份 → 管理备份".into(),
                    impact: "关掉「桌面」「文档」「图片」的备份后，这些目录会留在本机原路径，OneDrive 不再接管。程序不代关：关掉等于停止把这些目录同步到云，得你自己决定。".into(),
                    reversible: true,
                    needs_admin: false,
                });
            }
        }
        items.push(item);
    }
    items
}
