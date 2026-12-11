// 浏览器专项。四家：Chrome / Edge / Brave（Chromium 系）与 Firefox。
// 这里全部是「看得见的元数据」：清单、mtime、JSON、锁文件、目录体积。
// 不解密、不改 SQLite、不猜「用户还想不想要这个 profile」——只报疑似。

use crate::health::model::{Evidence, Fix, Item, Risk, Status};
use crate::health::util::{self, describe_time, human, is_reparse, link_target, size_within, Budget};
use serde_json::Value;
use std::path::{Path, PathBuf};

const STALE_DAYS: u64 = 90;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Chromium,
    Firefox,
}

struct Spec {
    id: &'static str,
    name: &'static str,
    kind: Kind,
    roots: &'static [&'static str],
    /// Chromium 的进程名，用来判断锁文件是真在用还是残留
    process: &'static str,
}

const SPECS: &[Spec] = &[
    Spec {
        id: "chrome",
        name: "Chrome",
        kind: Kind::Chromium,
        roots: &["%LOCALAPPDATA%\\Google\\Chrome\\User Data"],
        process: "chrome.exe",
    },
    Spec {
        id: "edge",
        name: "Edge",
        kind: Kind::Chromium,
        roots: &["%LOCALAPPDATA%\\Microsoft\\Edge\\User Data"],
        process: "msedge.exe",
    },
    Spec {
        id: "brave",
        name: "Brave",
        kind: Kind::Chromium,
        roots: &["%LOCALAPPDATA%\\BraveSoftware\\Brave-Browser\\User Data"],
        process: "brave.exe",
    },
    Spec {
        id: "firefox",
        name: "Firefox",
        kind: Kind::Firefox,
        roots: &["%APPDATA%\\Mozilla\\Firefox"],
        process: "firefox.exe",
    },
];

fn expand(path: &str) -> PathBuf {
    PathBuf::from(util::expand_env(path))
}

pub fn run(budget: &mut Budget) -> Vec<Item> {
    let mut out = Vec::new();
    for spec in SPECS {
        let root = spec.roots.iter().map(|r| expand(r)).find(|p| p.is_dir());
        let Some(root) = root else {
            out.push(
                Item::new(
                    &format!("browser.{}.absent", spec.id),
                    &format!("{} 用户数据", spec.name),
                    Risk::Safe,
                    Status::Ok,
                    format!("未安装或未使用（{} 不存在）", spec.roots.join(" / ")),
                    spec.roots.join(" / "),
                )
                .ev("dir", util::expand_env(spec.roots[0]), "exists=0"),
            );
            continue;
        };
        match spec.kind {
            Kind::Chromium => out.extend(chromium(spec, &root, budget)),
            Kind::Firefox => out.extend(firefox(spec, &root, budget)),
        }
    }
    out
}

fn running(process: &str) -> Option<bool> {
    // 一次扫描里每个浏览器都要问好几次「它开着吗」。sysinfo::new_all() 每次几百毫秒，
    // 用 Toolhelp 快照一次、在同一次扫描内缓存，代价从「秒」降到「毫秒」。
    use std::sync::OnceLock;
    static NAMES: OnceLock<Vec<String>> = OnceLock::new();
    let names = NAMES.get_or_init(util::process_names);
    let needle = process.to_lowercase();
    Some(names.iter().any(|n| n == &needle))
}

// ── Chromium ──────────────────────────────────────────────────────────────────

fn chromium(spec: &Spec, root: &Path, budget: &mut Budget) -> Vec<Item> {
    let prefix = format!("browser.{}", spec.id);
    let local_state = root.join("Local State");
    let state = util::read_json(&local_state);
    let mut items = Vec::new();

    // 1. profile 清单 + last_used
    let mut profile_rows: Vec<(String, Option<std::time::SystemTime>)> = Vec::new();
    if let Some(state) = &state {
        if let Some(info) = state.get("profile").and_then(|p| p.get("info_cache")).and_then(|v| v.as_object()) {
            let last_used = state.get("profile").and_then(|p| p.get("last_used")).and_then(|v| v.as_object());
            for (dir, meta) in info {
                let name = meta.get("name").and_then(|v| v.as_str()).unwrap_or(dir);
                let profile_dir = root.join(dir);
                let stamps = [
                    profile_dir.join("Network").join("Cookies"),
                    profile_dir.join("Cookies"),
                    profile_dir.join("Preferences"),
                ];
                let newest = stamps.iter().filter_map(|p| util::mtime(p)).max();
                let _ = name;
                let _ = last_used;
                profile_rows.push((dir.clone(), newest));
            }
        }
    }
    if profile_rows.is_empty() {
        // Local State 里没有清单：退回按目录名字判断，Default / Profile *
        if let Ok(entries) = std::fs::read_dir(util::long_path(root)) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name == "Default" || name.starts_with("Profile ") {
                    if entry.path().is_dir() {
                        profile_rows.push((name, util::mtime(&entry.path())));
                    }
                }
            }
        }
    }
    let mut stale = Vec::new();
    let now = std::time::SystemTime::now();
    let mut item = Item::new(
        &format!("{prefix}.profiles"),
        &format!("{} profile 清单", spec.name),
        Risk::Safe,
        Status::Ok,
        format!("{} 个 profile", profile_rows.len()),
        util::short(&local_state),
    );
    for (dir, last) in &profile_rows {
        let age = last
            .and_then(|t| now.duration_since(t).ok())
            .map(|d| d.as_secs() / 86_400)
            .unwrap_or(u64::MAX);
        let label = if age == u64::MAX { "时间未知".to_string() } else { format!("{age} 天前" ) };
        if age != u64::MAX && age > STALE_DAYS {
            stale.push(dir.clone());
        }
        item = item.ev("dir", util::short(&root.join(dir)), format!("last_write={label} last_write_utc={}", describe_time(*last)));
    }
    if !stale.is_empty() {
        item.status = Status::Warn;
        item.detail = format!("{} 个 profile，其中 {} 个超过 {STALE_DAYS} 天没有写入（疑似废弃，不代判）", profile_rows.len(), stale.len());
        item = item.hint("profile 超过三个月没写入，可能是旧身份留下的，也可能是「换电脑后才用一次的账号」。要不要清，得你自己看清单里的书签和登录状态，程序不代判。");
    }
    items.push(item);

    // 2. 重解析点
    let mut links = Vec::new();
    if is_reparse(root) {
        links.push((root.to_path_buf(), link_target(root)));
    }
    for (dir, _) in &profile_rows {
        let p = root.join(dir);
        if is_reparse(&p) {
            links.push((p.clone(), link_target(&p)));
        }
    }
    items.push(if links.is_empty() {
        Item::new(
            &format!("{prefix}.reparse"),
            &format!("{} 用户数据是否被联接指走", spec.name),
            Risk::Safe,
            Status::Ok,
            "用户数据根目录与各 profile 目录都不是重解析点".to_string(),
            util::short(root),
        )
        .ev("dir", util::short(root), "reparse=0")
    } else {
        let mut item = Item::new(
            &format!("{prefix}.reparse"),
            &format!("{} 用户数据被联接指向别处", spec.name),
            Risk::Confirm,
            Status::Warn,
            format!("{} 处目录是联接，实际数据在别盘", links.len()),
            util::short(root),
        );
        for (path, target) in &links {
            item = item.ev("dir", util::short(path), format!("junction_target={}", target.as_ref().map(|t| t.to_string_lossy().into_owned()).unwrap_or_else(|| "读取失败".into())));
        }
        item.hint("整目录被联接搬走时，浏览器自己还是会读写「原路径」，多数情况能用；但跨盘联接下的 profile 在浏览器升级后可能被判损坏。看到这条先别动，先确认浏览器还能正常登录。")
    });

    // 3. Local State / os_crypt
    let crypt = state
        .as_ref()
        .and_then(|s| s.get("os_crypt"))
        .and_then(|c| c.get("encrypted_key"))
        .and_then(|k| k.as_str());
    let parsed = state.is_some();
    let mut item = Item::new(
        &format!("{prefix}.local_state"),
        &format!("{} Local State 与 os_crypt.encrypted_key", spec.name),
        Risk::Never,
        if parsed && crypt.is_some() { Status::Ok } else { Status::Bad },
        match (parsed, crypt) {
            (true, Some(key)) => format!("Local State 可解析，encrypted_key 存在（{} 字符）", key.len()),
            (true, None) => "Local State 可解析，但没有 os_crypt.encrypted_key：这台机器上的 Cookie 密码密文解不开".to_string(),
            (false, _) => "Local State 不存在或不是合法 JSON".to_string(),
        },
        util::short(&local_state),
    )
    .ev("file", util::short(&local_state), format!("exists={} bytes={}", local_state.exists(), std::fs::metadata(&local_state).map(|m| m.len()).unwrap_or(0)));
    if let Some(key) = crypt {
        let bytes = base64_len(key);
        item = item.ev("registry", "Local State → os_crypt.encrypted_key", format!("base64_chars={} decoded_bytes={:?}", key.len(), bytes));
    }
    item = item.hint("这一项永远不自动修。密钥被覆盖就是不可逆：旧 Cookie 从此解不开，只能重新登录。");
    items.push(item);

    // 4. Singleton 残留
    let mut locks = Vec::new();
    for (dir, _) in &profile_rows {
        let p = root.join(dir);
        for name in ["SingletonLock", "SingletonCookie", "SingletonSocket"] {
            let f = p.join(name);
            if f.exists() || util::is_reparse(&f) {
                let content = std::fs::read(util::long_path(&f))
                    .map(|b| String::from_utf8_lossy(&b).trim().to_string())
                    .unwrap_or_default();
                locks.push((f, content));
            }
        }
    }
    let is_running = running(spec.process).unwrap_or(false);
    items.push(if locks.is_empty() {
        Item::new(
            &format!("{prefix}.singleton"),
            &format!("{} Singleton 锁文件", spec.name),
            Risk::Safe,
            Status::Ok,
            "没有 SingletonLock / SingletonCookie / SingletonSocket".to_string(),
            util::short(root),
        )
        .ev("dir", util::short(root), "singleton=0")
    } else {
        let mut item = Item::new(
            &format!("{prefix}.singleton"),
            &format!("{} Singleton 锁文件残留", spec.name),
            Risk::Safe,
            if is_running { Status::Ok } else { Status::Warn },
            if is_running {
                format!("{} 个锁文件，{} 正在运行，属正常", locks.len(), spec.process)
            } else {
                format!("{} 个锁文件，但 {} 没在运行：多半是上次强杀留下的残留", locks.len(), spec.process)
            },
            util::short(root),
        );
        for (path, content) in &locks {
            item = item.ev("file", util::short(path), format!("content={content}"));
        }
        if !is_running {
            item = item.fix(Fix {
                kind: "delete_file".into(),
                target: util::short(&locks[0].0),
                impact: "删除锁文件本身。浏览器下次启动会重建；不要在有进程运行时删（会打断正在跑的实例）。锁文件不含登录数据。".into(),
                reversible: true,
                needs_admin: false,
            });
            item = item.hint("如果浏览器确实关着还有锁，删锁比删 profile 安全得多。逐条修，别批量。");
        }
        item
    });

    // 5. Preferences / Secure Preferences
    let mut pref_rows = Vec::new();
    for (dir, _) in &profile_rows {
        let p = root.join(dir);
        let prefs = p.join("Preferences");
        let secure = p.join("Secure Preferences");
        let a = prefs.exists();
        let b = secure.exists();
        let ok_a = a && util::read_json(&prefs).is_some();
        let ok_b = b && util::read_json(&secure).is_some();
        pref_rows.push((dir.clone(), prefs, secure, a, b, ok_a, ok_b));
    }
    let bad_prefs: Vec<_> = pref_rows.iter().filter(|r| (r.3 && !r.5) || (r.4 && !r.6)).collect();
    let mut item = Item::new(
        &format!("{prefix}.prefs"),
        &format!("{} Preferences 是否可解析", spec.name),
        Risk::Never,
        if bad_prefs.is_empty() { Status::Ok } else { Status::Warn },
        if bad_prefs.is_empty() {
            format!("{} 个 profile 的 Preferences 都能解析成 JSON", pref_rows.len())
        } else {
            format!("{} 个 profile 的 Preferences 解析失败（可能被截断或写坏）", bad_prefs.len())
        },
        util::short(root),
    );
    for (dir, prefs, secure, a, b, ok_a, ok_b) in &pref_rows {
        item = item.ev("file", util::short(prefs), format!("exists={a} parsed={ok_a} bytes={}", std::fs::metadata(prefs).map(|m| m.len()).unwrap_or(0)));
        item = item.ev("file", util::short(secure), format!("exists={b} parsed={ok_b} bytes={}", std::fs::metadata(secure).map(|m| m.len()).unwrap_or(0)));
        let _ = dir;
    }
    item = item.hint("Preferences 坏了会表现为「设置全丢、扩展全没」，但它同时存着扩展清单，删它等于让浏览器重建一份空的。程序只报不修。");
    items.push(item);

    // 6. 扩展一致性
    // 只比「装在 Extensions 目录里的」：浏览器自带的组件扩展不出现在磁盘目录，
    // 拿总数硬比会天天报不一致，那种报告等于没有报告。
    struct ExtRow {
        dir: String,
        listed: usize,
        on_disk: usize,
        enabled: usize,
        disabled: usize,
        reasons: std::collections::BTreeMap<String, usize>,
        orphan: Vec<String>,
        dangling: Vec<String>,
    }
    let mut rows: Vec<ExtRow> = Vec::new();
    for (dir, _) in &profile_rows {
        let p = root.join(dir);
        let disk_ids = extension_dirs(&p.join("Extensions"));
        let prefs = util::read_json(&p.join("Preferences"));
        let settings = prefs
            .as_ref()
            .and_then(|v| v.get("extensions"))
            .and_then(|v| v.get("settings"))
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        let mut enabled = 0usize;
        let mut disabled = 0usize;
        let mut listed = 0usize;
        let mut reasons: std::collections::BTreeMap<String, usize> = Default::default();
        let mut listed_ids: Vec<String> = Vec::new();
        for (id, meta) in settings.iter() {
            let path = meta.get("path").and_then(|v| v.as_str()).unwrap_or("");
            let location = meta.get("location").and_then(|v| v.as_i64()).unwrap_or(0);
            let user_installed = path.to_ascii_lowercase().contains("extensions") || location == 4;
            if !user_installed {
                continue;
            }
            listed += 1;
            listed_ids.push(id.clone());
            let state = meta.get("state").and_then(|v| v.as_i64()).unwrap_or(1);
            if state == 1 {
                enabled += 1;
            } else {
                disabled += 1;
                if let Some(list) = meta.get("disable_reasons").and_then(|v| v.as_array()) {
                    for reason in list {
                        if let Some(n) = reason.as_i64() {
                            *reasons.entry(reason_label(n).to_string()).or_default() += 1;
                        }
                    }
                }
            }
        }
        // 两侧按小写 id 对齐，避免大小写差异被算成不一致
        let disk_lower: std::collections::BTreeSet<String> = disk_ids.iter().map(|s| s.to_lowercase()).collect();
        let list_lower: std::collections::BTreeSet<String> = listed_ids.iter().map(|s| s.to_lowercase()).collect();
        let orphan: Vec<String> = disk_lower.difference(&list_lower).take(3).cloned().collect();
        let dangling: Vec<String> = list_lower.difference(&disk_lower).take(3).cloned().collect();
        rows.push(ExtRow {
            dir: dir.clone(),
            listed,
            on_disk: disk_ids.len(),
            enabled,
            disabled,
            reasons,
            orphan,
            dangling,
        });
    }
    let off: Vec<&ExtRow> = rows.iter().filter(|r| !r.orphan.is_empty() || !r.dangling.is_empty()).collect();
    let total_disabled: usize = rows.iter().map(|r| r.disabled).sum();
    let mut item = Item::new(
        &format!("{prefix}.extensions"),
        &format!("{} 扩展清单 vs 磁盘目录", spec.name),
        Risk::Never,
        if off.is_empty() { Status::Ok } else { Status::Warn },
        format!(
            "{} 个 profile；清单与磁盘{}；禁用 {} 个",
            rows.len(),
            if off.is_empty() {
                "一致".to_string()
            } else {
                format!("有 {} 个 profile 对不上（有目录无条目或有条目无目录）", off.len())
            },
            total_disabled
        ),
        util::short(root),
    );
    for row in &rows {
        item = item.ev(
            "dir",
            util::short(&root.join(&row.dir).join("Extensions")),
            format!(
                "profile={} listed={} on_disk={} enabled={} disabled={} disable_reasons={:?} orphan={:?} dangling={:?}",
                row.dir, row.listed, row.on_disk, row.enabled, row.disabled, row.reasons, row.orphan, row.dangling
            ),
        );
    }
    item = item.hint("禁用有原因：2=被策略禁用、3=权限不足、4=被用户禁用、5=版本不兼容。程序只报状态和数字，不替你决定要不要启用。");
    items.push(item);

    // 7. Cookies 数据库
    let mut cookie_rows = Vec::new();
    for (dir, _) in &profile_rows {
        let p = root.join(dir).join("Network").join("Cookies");
        let alt = root.join(dir).join("Cookies");
        let file = if p.exists() { p } else { alt };
        let exists = file.exists();
        let header = util::head_bytes(&file, 16);
        let ok = header
            .as_ref()
            .and_then(|b| b.get(0..16))
            .map(|b| b == b"SQLite format 3\0")
            .unwrap_or(false);
        let wal = PathBuf::from(format!("{}-wal", file.to_string_lossy()));
        let wal_len = std::fs::metadata(util::long_path(&wal)).map(|m| m.len()).unwrap_or(0);
        cookie_rows.push((dir.clone(), file.clone(), exists, ok, wal, wal_len, util::mtime(&file)));
    }
    let broken: Vec<_> = cookie_rows.iter().filter(|r| r.2 && !r.3).collect();
    let mut item = Item::new(
        &format!("{prefix}.cookies"),
        &format!("{} Cookies 数据库可读性", spec.name),
        Risk::Never,
        if broken.is_empty() { Status::Ok } else { Status::Warn },
        if broken.is_empty() {
            format!("{} 个 profile 的 Cookies 都是合法 SQLite 头", cookie_rows.len())
        } else {
            format!("{} 个 profile 的 Cookies 头不是 SQLite（可能被截断/加密/正在写）", broken.len())
        },
        util::short(root),
    );
    for (dir, file, exists, ok, wal, wal_len, last) in &cookie_rows {
        item = item.ev(
            "db",
            util::short(file),
            format!("profile={dir} exists={exists} header_ok={ok} bytes={} wal={} wal_bytes={wal_len} last_write={}", std::fs::metadata(file).map(|m| m.len()).unwrap_or(0), wal.exists(), describe_time(*last)),
        );
    }
    item = item.hint("Cookies/Login Data 永远不自动删、不自动修。库头坏了只能重新登录，任何「修复」都会顺手把还在的登录态弄没。");
    items.push(item);

    // 8. 缓存体积分布
    let mut cache_total = 0u64;
    let mut cache_ev = Vec::new();
    let mut item = Item::new(
        &format!("{prefix}.cache"),
        &format!("{} 缓存目录体积", spec.name),
        Risk::Safe,
        Status::Ok,
        String::new(),
        util::short(root),
    );
    for (dir, _) in &profile_rows {
        let p = root.join(dir);
        for sub in [
            "Cache",
            "Code Cache",
            "GPUCache",
            "Service Worker/CacheStorage",
            "ShaderCache",
            "GrShaderCache",
            "DawnCache",
        ] {
            let path = p.join(sub);
            if !path.is_dir() {
                continue;
            }
            let size = size_within(&path, 1200, budget);
            cache_total += size.bytes;
            cache_ev.push((path.clone(), size.bytes, size.files));
            item = item.ev("dir", util::short(&path), format!("bytes={} files={} truncated={}", size.bytes, size.files, size.truncated));
        }
    }
    item.status = if cache_total >= 2 * 1024 * 1024 * 1024 {
        Status::Warn
    } else {
        Status::Ok
    };
    item.detail = format!("可搬走的缓存合计 {}（{} 个目录）", human(cache_total), cache_ev.len());
    if cache_total > 0 {
        item = item.fix(Fix {
            kind: "manual".into(),
            target: "迁到别盘请用 move2 的缓存白名单（不搬整个 User Data）".into(),
            impact: format!(
                "这些缓存可以搬或清，合计 {}。禁止整目录搬 User Data：会同时破坏 Local State 的 os_crypt 密钥与 -wal 增量，登录态解不回来。",
                human(cache_total)
            ),
            reversible: true,
            needs_admin: false,
        });
    }
    items.push(item);
    items
}

fn extension_dirs(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(util::long_path(dir)) {
        for entry in entries.flatten() {
            if entry.path().is_dir() {
                out.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
    }
    out.sort();
    out
}

fn reason_label(code: i64) -> &'static str {
    match code {
        0 => "未指明",
        1 => "未知",
        2 => "策略禁用",
        3 => "权限不足",
        4 => "用户禁用",
        5 => "版本不兼容",
        6 => "被卸载残留",
        7 => "黑名单",
        8 => "依赖缺失",
        _ => "其他",
    }
}

/// 只为了报告长度，不还原密钥内容。
fn base64_len(text: &str) -> Option<usize> {
    let clean: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if clean.is_empty() {
        return None;
    }
    let mut count = 0usize;
    for b in &clean {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'+' | b'/' => count += 1,
            b'=' => {}
            _ => return None,
        }
    }
    Some(count * 6 / 8)
}

// ── Firefox ──────────────────────────────────────────────────────────────────

fn firefox(spec: &Spec, root: &Path, budget: &mut Budget) -> Vec<Item> {
    let prefix = format!("browser.{}", spec.id);
    let ini = root.join("profiles.ini");
    let profiles = parse_ini(&ini);
    let mut items = Vec::new();
    let mut profile_dirs: Vec<(String, PathBuf)> = Vec::new();
    for line in &profiles {
        if line.section.starts_with("Profile") {
            if let Some(path) = line.kv.get("Path") {
                let base = if line.kv.get("IsRelative").map(|v| v == "1").unwrap_or(true) {
                    root.join(path)
                } else {
                    PathBuf::from(path)
                };
                profile_dirs.push((line.kv.get("Name").cloned().unwrap_or_else(|| path.clone()), base));
            }
        }
    }

    // 1. profile 清单
    let now = std::time::SystemTime::now();
    let mut stale = 0usize;
    let mut item = Item::new(
        &format!("{prefix}.profiles"),
        "Firefox profile 清单",
        Risk::Safe,
        Status::Ok,
        format!("profiles.ini 解出 {} 个 profile", profile_dirs.len()),
        util::short(&ini),
    )
    .ev("file", util::short(&ini), format!("bytes={}", std::fs::metadata(&ini).map(|m| m.len()).unwrap_or(0)));
    for (name, dir) in &profile_dirs {
        let newest = [
            dir.join("places.sqlite"),
            dir.join("cookies.sqlite"),
            dir.join("prefs.js"),
        ]
        .iter()
        .filter_map(|p| util::mtime(p))
        .max();
        let age = newest
            .and_then(|t| now.duration_since(t).ok())
            .map(|d| d.as_secs() / 86_400)
            .unwrap_or(u64::MAX);
        if age != u64::MAX && age > STALE_DAYS {
            stale += 1;
        }
        item = item.ev(
            "dir",
            util::short(dir),
            format!("profile={name} last_write_utc={} days_ago={}", describe_time(newest), if age == u64::MAX { "未知".to_string() } else { age.to_string() }),
        );
    }
    if stale > 0 {
        item.status = Status::Warn;
        item.detail = format!("{} 个 profile，其中 {stale} 个超过 {STALE_DAYS} 天没有写入（疑似废弃，不代判）", profile_dirs.len());
        item = item.hint("Firefox 的 profile 里有书签与登录库；废弃判断只看写入时间，不能确定你还想不想要。");
    }
    items.push(item);

    // 2. 重解析点
    let mut links = Vec::new();
    if is_reparse(root) {
        links.push((root.to_path_buf(), link_target(root)));
    }
    for (_, dir) in &profile_dirs {
        if is_reparse(dir) {
            links.push((dir.clone(), link_target(dir)));
        }
    }
    items.push(if links.is_empty() {
        Item::new(
            &format!("{prefix}.reparse"),
            "Firefox 用户数据是否被联接指走",
            Risk::Safe,
            Status::Ok,
            "profiles.ini 与各 profile 目录都不是重解析点".to_string(),
            util::short(root),
        )
        .ev("dir", util::short(root), "reparse=0")
    } else {
        let mut item = Item::new(
            &format!("{prefix}.reparse"),
            "Firefox 用户数据被联接指向别处",
            Risk::Confirm,
            Status::Warn,
            format!("{} 处目录是联接", links.len()),
            util::short(root),
        );
        for (path, target) in &links {
            item = item.ev("dir", util::short(path), format!("junction_target={}", target.as_ref().map(|t| t.to_string_lossy().into_owned()).unwrap_or_else(|| "读取失败".into())));
        }
        item
    });

    // 3. profiles.ini + key4.db（Firefox 的密钥库，对应 Chromium 的 os_crypt）
    let mut key_rows = Vec::new();
    for (name, dir) in &profile_dirs {
        let key4 = dir.join("key4.db");
        let logins = dir.join("logins.json");
        key_rows.push((name.clone(), key4.clone(), key4.exists(), logins.exists()));
    }
    let missing: Vec<_> = key_rows.iter().filter(|r| !r.2).collect();
    items.push(
        Item::new(
            &format!("{prefix}.local_state"),
            "Firefox profiles.ini 与密钥库",
            Risk::Never,
            if profiles.is_empty() {
                Status::Bad
            } else if missing.is_empty() {
                Status::Ok
            } else {
                Status::Warn
            },
            if profiles.is_empty() {
                "profiles.ini 缺失或无法解析".to_string()
            } else if missing.is_empty() {
                format!("profiles.ini 可解析，{} 个 profile 都有 key4.db", key_rows.len())
            } else {
                format!("{} 个 profile 缺 key4.db：登录密文解不开", missing.len())
            },
            util::short(&ini),
        )
        .ev("file", util::short(&ini), format!("sections={}", profiles.len()))
        .ev("registry", "Firefox 密钥库 = key4.db + logins.json（不是 Local State）",
            format!("profiles={}", key_rows.len()))
        .hint("key4.db 丢了等同密钥换了，旧登录救不回来；这一项永远不自动修。"),
    );

    // 4. 锁文件
    let is_running = running(spec.process).unwrap_or(false);
    let mut locks = Vec::new();
    for (_, dir) in &profile_dirs {
        for name in ["parent.lock", "lock", ".parentlock"] {
            let f = dir.join(name);
            if f.exists() {
                locks.push(f);
            }
        }
    }
    items.push(if locks.is_empty() {
        Item::new(
            &format!("{prefix}.singleton"),
            "Firefox profile 锁文件",
            Risk::Safe,
            Status::Ok,
            "没有 parent.lock / lock 残留".to_string(),
            util::short(root),
        )
        .ev("dir", util::short(root), "lock=0")
    } else {
        Item::new(
            &format!("{prefix}.singleton"),
            "Firefox profile 锁文件残留",
            Risk::Safe,
            if is_running { Status::Ok } else { Status::Warn },
            if is_running {
                format!("{} 个锁文件，firefox.exe 正在运行，属正常", locks.len())
            } else {
                format!("{} 个锁文件，但 firefox.exe 没在运行（上次可能被强杀）", locks.len())
            },
            util::short(root),
        )
        .ev("file", util::short(&locks[0]), "exists=1")
    });

    // 5. Preferences（Firefox 是 prefs.js 文本）
    let mut pref_rows = Vec::new();
    for (_, dir) in &profile_dirs {
        let prefs = dir.join("prefs.js");
        let exists = prefs.exists();
        let lines = std::fs::read_to_string(util::long_path(&prefs))
            .map(|t| t.lines().filter(|l| l.starts_with("user_pref(")).count())
            .unwrap_or(0);
        pref_rows.push((prefs, exists, lines));
    }
    items.push(
        Item::new(
            &format!("{prefix}.prefs"),
            "Firefox prefs.js 是否可读",
            Risk::Never,
            if pref_rows.iter().all(|r| r.1) { Status::Ok } else { Status::Warn },
            format!("{} 个 profile 的 prefs.js：{}", pref_rows.len(), pref_rows.iter().map(|r| if r.1 { "存在" } else { "缺失" }).collect::<Vec<_>>().join(" / ")),
            util::short(root),
        )
        .evs(pref_rows.iter().map(|(p, e, n)| Evidence::new("file", util::short(p), format!("exists={e} user_pref_lines={n}"))).collect())
        .hint("prefs.js 被截断会让扩展与设置回滚；只报不修。"),
    );

    // 6. 扩展
    let mut rows = Vec::new();
    for (_, dir) in &profile_dirs {
        let ext_dir = dir.join("extensions");
        let dirs = extension_dirs(&ext_dir);
        let xpi = std::fs::read_dir(util::long_path(&ext_dir))
            .map(|entries| {
                entries
                    .flatten()
                    .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("xpi")))
                    .count()
            })
            .unwrap_or(0);
        let listed = util::read_json(&dir.join("extensions.json"))
            .and_then(|v| v.get("addons").and_then(|a| a.as_array()).map(|a| a.len()))
            .unwrap_or(0);
        let active = util::read_json(&dir.join("extensions.json"))
            .and_then(|v| v.get("addons").and_then(|a| a.as_array()).map(|a| {
                a.iter().filter(|x| x.get("active").and_then(|v| v.as_bool()).unwrap_or(false)).count()
            }))
            .unwrap_or(0);
        rows.push((ext_dir, dirs.len(), xpi, listed, active));
    }
    let mismatch: Vec<_> = rows.iter().filter(|r| r.3 != r.1 + r.2).collect();
    items.push(
        Item::new(
            &format!("{prefix}.extensions"),
            "Firefox 扩展清单 vs 磁盘",
            Risk::Never,
            if mismatch.is_empty() { Status::Ok } else { Status::Warn },
            if mismatch.is_empty() {
                format!("{} 个 profile，清单与磁盘目录一致", rows.len())
            } else {
                format!("{} 个 profile 清单与磁盘不一致", mismatch.len())
            },
            util::short(root),
        )
        .evs(rows.iter().map(|(dir, dirs, xpi, listed, active)| {
            Evidence::new("dir", util::short(dir), format!("dirs={dirs} xpi={xpi} listed={listed} active={active}"))
        }).collect())
        .hint("Firefox 把禁用状态记在 extensions.json 的 active/signedState 上；只报状态，不替你启用。"),
    );

    // 7. cookies.sqlite
    let mut rows = Vec::new();
    for (_, dir) in &profile_dirs {
        let file = dir.join("cookies.sqlite");
        let ok = util::head_bytes(&file, 16)
            .map(|b| b == b"SQLite format 3\0")
            .unwrap_or(false);
        let wal = PathBuf::from(format!("{}-wal", file.to_string_lossy()));
        let last = util::mtime(&file);
        rows.push((file, ok, wal.exists(), wal.metadata_len(), last));
    }
    let broken: Vec<_> = rows.iter().filter(|r| !r.1).collect();
    items.push(
        Item::new(
            &format!("{prefix}.cookies"),
            "Firefox cookies.sqlite 可读性",
            Risk::Never,
            if broken.is_empty() { Status::Ok } else { Status::Warn },
            if broken.is_empty() {
                format!("{} 个 cookies.sqlite 都是合法 SQLite 头", rows.len())
            } else {
                format!("{} 个库头不合法（可能被截断或正在写）", broken.len())
            },
            util::short(root),
        )
        .evs(rows.iter().map(|(f, ok, wal, wal_len, last)| {
            Evidence::new("db", util::short(f), format!("header_ok={ok} bytes={} wal={wal} wal_bytes={wal_len} last_write={}", std::fs::metadata(util::long_path(f)).map(|m| m.len()).unwrap_or(0), describe_time(*last)))
        }).collect())
        .hint("不修、不删。库头坏了只能重新登录。"),
    );

    // 8. 缓存体积
    let mut total = 0u64;
    let mut item = Item::new(
        &format!("{prefix}.cache"),
        "Firefox 缓存目录体积",
        Risk::Safe,
        Status::Ok,
        String::new(),
        util::short(root),
    );
    for (_, dir) in &profile_dirs {
        for sub in ["cache2", "startupCache", "thumbnails"] {
            let path = dir.join(sub);
            if !path.is_dir() {
                continue;
            }
            let size = size_within(&path, 1200, budget);
            total += size.bytes;
            item = item.ev("dir", util::short(&path), format!("bytes={} files={} truncated={}", size.bytes, size.files, size.truncated));
        }
    }
    item.detail = format!("可搬走的缓存合计 {}", human(total));
    item.status = if total >= 1024 * 1024 * 1024 { Status::Warn } else { Status::Ok };
    items.push(item);
    items
}

struct IniLine {
    section: String,
    kv: std::collections::BTreeMap<String, String>,
}

fn parse_ini(path: &Path) -> Vec<IniLine> {
    let Ok(text) = std::fs::read_to_string(util::long_path(path)) else {
        return Vec::new();
    };
    let mut out: Vec<IniLine> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with(';') || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            out.push(IniLine {
                section: trimmed[1..trimmed.len() - 1].to_string(),
                kv: Default::default(),
            });
            continue;
        }
        if let Some(eq) = trimmed.find('=') {
            if let Some(last) = out.last_mut() {
                last.kv.insert(trimmed[..eq].trim().to_string(), trimmed[eq + 1..].trim().to_string());
            }
        }
    }
    out
}

trait MetadataLen {
    fn metadata_len(&self) -> u64;
}

impl MetadataLen for PathBuf {
    fn metadata_len(&self) -> u64 {
        std::fs::metadata(util::long_path(self)).map(|m| m.len()).unwrap_or(0)
    }
}
