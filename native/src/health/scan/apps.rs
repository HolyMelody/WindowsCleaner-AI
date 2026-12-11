// 应用与安装：僵尸卸载项、多版本共存、App Paths、开机自启、计划任务、服务。
// 全部只读枚举；卸载表与服务的「删」都不在这里做（风险等级锁在 Never / 人工）。

use crate::health::lnk;
use crate::health::model::{Evidence, Fix, Item, Risk, Status};
use crate::health::util::{self, expand_env, human, Budget};
use std::path::{Path, PathBuf};
use winreg::enums::*;
use winreg::RegKey;

const UNINSTALL_PATHS: [&str; 2] = [
    r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
    r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
];

struct UninstallRow {
    hive: &'static str,
    key: String,
    display: String,
    version: String,
    install: Option<PathBuf>,
    icon_ok: bool,
    uninstall_ok: bool,
}

fn uninstall_rows(budget: &mut Budget) -> Vec<UninstallRow> {
    let mut rows = Vec::new();
    let mut seen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut seq = 0u32;
    for (hive_tag, hive) in [("HKLM", HKEY_LOCAL_MACHINE), ("HKCU", HKEY_CURRENT_USER)] {
        for path in UNINSTALL_PATHS {
            // 只走 64 / 32 两个视图。原先还加了 0（默认视图），在 64 位进程里
            // 0 等价于 KEY_WOW64_64KEY，于是同一批键被枚举三遍：
            // 耗时不必要地 ×3，同一项还会带同一个 id 出现三次。
            for view in [KEY_WOW64_64KEY, KEY_WOW64_32KEY] {
                let root = RegKey::predef(hive);
                let Ok(uninstall) = root.open_subkey_with_flags(path, KEY_READ | view) else {
                    continue;
                };
                for name in uninstall.enum_keys().flatten() {
                    seq += 1;
                    if seq % 64 == 0 && budget.expired() {
                        return rows;
                    }
                    let Ok(entry) = uninstall.open_subkey_with_flags(&name, KEY_READ | view) else {
                        continue;
                    };
                    if entry.get_value::<u32, _>("SystemComponent").unwrap_or(0) == 1
                        || util::reg_text(&entry, "ParentKeyName").is_some()
                    {
                        continue;
                    }
                    let display = util::reg_text(&entry, "DisplayName").unwrap_or_default();
                    if display.trim().is_empty() {
                        continue;
                    }
                    let lower = display.to_lowercase();
                    if ["security update", "hotfix", "update for", "更新程序", "补丁"]
                        .iter()
                        .any(|m| lower.contains(m))
                    {
                        continue;
                    }
                    let install = util::reg_text(&entry, "InstallLocation")
                        .map(|v| PathBuf::from(expand_env(v.trim())))
                        .filter(|p| !p.as_os_str().is_empty());
                    let icon_ok = util::reg_text(&entry, "DisplayIcon")
                        .and_then(|v| exe_from_string(&v))
                        .is_some_and(|p| util::quick_exists(&p));
                    let uninstall_ok = util::reg_text(&entry, "UninstallString")
                        .and_then(|v| exe_from_string(&v))
                        .is_some_and(|p| util::quick_exists(&p));
                    if !seen.insert(format!("{hive_tag}|{path}\\{name}")) {
                        continue;
                    }
                    rows.push(UninstallRow {
                        hive: hive_tag,
                        key: format!("{path}\\{name}"),
                        display,
                        version: util::reg_text(&entry, "DisplayVersion").unwrap_or_default(),
                        install,
                        icon_ok,
                        uninstall_ok,
                    });
                }
            }
        }
    }
    rows
}

/// 从命令行/图标串里抠出 exe 路径。引号优先，其次第一个 .exe。
fn exe_from_string(value: &str) -> Option<PathBuf> {
    let text = expand_env(value.trim());
    let text = text.trim().trim_start_matches(',');
    if let Some(rest) = text.strip_prefix('"') {
        if let Some(end) = rest.find('"') {
            let path = PathBuf::from(&rest[..end]);
            return util::quick_exists(&path).then_some(path);
        }
    }
    let lower = text.to_lowercase();
    let end = lower.find(".exe").map(|i| i + 4)?;
    let path = PathBuf::from(text[..end].trim());
    util::quick_exists(&path).then_some(path)
}

pub fn run(budget: &mut Budget, fresh: bool) -> Vec<Item> {
    let trace = std::env::var_os("DUSTLESS_TRACE").is_some();
    let t_all = std::time::Instant::now();
    // 顺序按「单价 × 可得性」排：
    //   app_paths / startup / services 都是毫秒级，先跑，保证用户在预算紧张时也看得到；
    //   卸载表每条要读五六个注册表值、再做三次存在性判断，异常机器上能吃掉十几秒；
    //   计划任务要 spawn schtasks，本机 257 个任务实测 15.8 s，压在最后。
    // 之前的顺序是「卸载表 → 计划任务」，预算一耗尽，后面两项整段消失，
    // 用户最该看到的服务与计划任务反而看不到。
    let mut out = Vec::new();
    let mut stages: Vec<(&str, u128)> = Vec::new();
    let mut mark = |stages: &mut Vec<(&str, u128)>, t: std::time::Instant, name: &'static str| {
        stages.push((name, t.elapsed().as_millis()));
    };

    let t = std::time::Instant::now();
    out.extend(app_paths_with(budget));
    mark(&mut stages, t, "app_paths");
    let t = std::time::Instant::now();
    out.extend(startup(budget));
    mark(&mut stages, t, "startup");
    let t = std::time::Instant::now();
    out.extend(services());
    mark(&mut stages, t, "services");

    if !budget.expired() {
        let t = std::time::Instant::now();
        let rows = uninstall_rows(budget);
        mark(&mut stages, t, "uninstall_rows");
        let t = std::time::Instant::now();
        out.extend(zombies(&rows));
        out.extend(multi_version(&rows));
        mark(&mut stages, t, "zombie_multi");

        if trace {
            eprintln!("[health] apps rows={} zombie_bad={}", rows.len(), out.len());
        }
    }

    let t = std::time::Instant::now();
    out.extend(scheduled_tasks(budget, fresh));
    mark(&mut stages, t, "tasks");

    if trace {
        let parts: Vec<String> = stages
            .iter()
            .map(|(name, ms)| format!("{name}={ms}"))
            .collect();
        eprintln!(
            "[health] apps total={}ms budget_left={}ms :: {}",
            t_all.elapsed().as_millis(),
            budget.left().as_millis(),
            parts.join(" ")
        );
    }
    out
}
fn zombies(rows: &[UninstallRow]) -> Vec<Item> {
    let mut bad = Vec::new();
    for row in rows {
        let install_ok = row.install.as_ref().is_some_and(|p| util::is_dir(p));
        if install_ok || row.icon_ok || row.uninstall_ok {
            continue;
        }
        bad.push(row);
    }
    if bad.is_empty() {
        return vec![Item::new(
            "apps.uninstall_zombie",
            "卸载表僵尸项",
            Risk::Never,
            Status::Ok,
            format!("{} 条卸载表记录，InstallLocation / DisplayIcon / UninstallString 至少有一处能落地", rows.len()),
            r"HKLM+HKCU\Software[WOW6432Node]\Microsoft\Windows\CurrentVersion\Uninstall",
        )
        .ev("registry", r"HKLM\Software\Microsoft\Windows\CurrentVersion\Uninstall", format!("rows={}", rows.len()))];
    }
    let mut items = Vec::new();
    // 列满 30 条时按 hive 排序：HKCU 的排前面。
    // 用户自己装的软件才会落在 HKCU，那些键不需要管理员也能删/改，是他真正能动手的；
    // HKLM 的一律要走管理员，排在后面被截断掉一半也不影响行动顺序。
    let mut listed: Vec<&UninstallRow> = bad.iter().copied().collect();
    listed.sort_by_key(|r| if r.hive == "HKCU" { 0 } else { 1 });
    for row in listed.into_iter().take(30) {
        let id = format!("apps.uninstall_zombie.{}", util::fnv8(&format!("{}\\{}", row.hive, row.key)));
        let install = row
            .install
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| "(空)".to_string());
        items.push(
            Item::new(
                &id,
                "卸载表僵尸项",
                Risk::Never,
                Status::Bad,
                format!("「{}」{} 的 InstallLocation 不存在，图标与卸载命令也落不到文件", row.display, row.version),
                format!("HKEY_{}\\{}", row.hive, row.key),
            )
            .ev("registry", format!("HKEY_{}\\{}", row.hive, row.key),
                format!("InstallLocation={install} DisplayIcon/UninstallString 均不可用"))
            .hint("卸载表键只能人来删：删错就等于从「程序和功能」里抹掉一个还装着的东西。程序不代删。"),
        );
    }
    if bad.len() > 30 {
        // 只列 30 条的时候必须给出按 hive 的分布：否则 HKCU 里的问题项被 HKLM 挤掉，
        // 用户会以为「我没问题」。这里给数字，具体条目靠单条复查。
        let hklm = bad.iter().filter(|r| r.hive == "HKLM").count();
        let hkcu = bad.len() - hklm;
        items.push(
            Item::new(
                "apps.uninstall_zombie.more",
                "卸载表僵尸项（截断）",
                Risk::Never,
                Status::Bad,
                format!("共 {} 条，只列了前 30 条", bad.len()),
                "自检上限",
            )
            .ev(
                "registry",
                r"HKLM+HKCU\Software[WOW6432Node]\Microsoft\Windows\CurrentVersion\Uninstall",
                format!(
                    "rows={} zombie={} listed=30 by_hive=HKLM:{} HKCU:{}",
                    rows.len(),
                    bad.len(),
                    hklm,
                    hkcu
                ),
            ),
        );
    }
    items
}

fn multi_version(rows: &[UninstallRow]) -> Vec<Item> {
    // 同一软件多版本：按去掉版本号后的名字聚类，两种以上不同 DisplayVersion 就算。
    let mut groups: std::collections::BTreeMap<String, Vec<&UninstallRow>> = Default::default();
    for row in rows {
        let name = strip_version(&row.display);
        if name.trim().is_empty() {
            continue;
        }
        groups.entry(name.to_lowercase()).or_default().push(row);
    }
    let total_groups = groups.len();
    let mut items = Vec::new();
    for (name, group) in groups {
        let mut versions: Vec<String> = group.iter().map(|r| r.version.clone()).collect();
        versions.sort();
        versions.dedup();
        if versions.len() < 2 {
            continue;
        }
        let display = group.first().map(|r| r.display.clone()).unwrap_or(name);
        let id = format!("apps.multi_version.{}", util::fnv8(&display));
        let mut item = Item::new(
            &id,
            "同一软件多版本共存",
            Risk::Safe,
            Status::Warn,
            format!("「{}」在册版本 {} 个：{}", display, versions.len(), versions.join(" / ")),
            r"卸载表 DisplayName + DisplayVersion 聚类",
        );
        for row in group.iter() {
            item = item.ev(
                "registry",
                format!("HKEY_{}\\{}", row.hive, row.key),
                format!("{} v{} install={}", row.display, row.version,
                    row.install.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| "(空)".into())),
            );
        }
        item = item.hint("多版本通常是升级没有清旧版；旧版目录能不能删取决于它是否还被引用，程序不代删。");
        items.push(item);
    }
    if items.is_empty() {
        items.push(
            Item::new(
                "apps.multi_version",
                "同一软件多版本共存",
                Risk::Safe,
                Status::Ok,
                "没有发现同名多版本",
                r"卸载表 DisplayName + DisplayVersion 聚类",
            )
            .ev(
                "registry",
                r"HKLM+HKCU\Software[WOW6432Node]\Microsoft\Windows\CurrentVersion\Uninstall",
                format!("rows={} groups={} 无同名多版本组", rows.len(), total_groups),
            ),
        );
    }
    items
}

fn strip_version(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut depth = 0i32;
    for ch in name.chars() {
        match ch {
            '(' | '（' => depth += 1,
            ')' | '）' => depth -= 1,
            _ => {
                if depth > 0 {
                    continue;
                }
                out.push(ch);
            }
        }
    }
    out.trim().to_string()
}

fn app_paths() -> Vec<Item> {
    app_paths_with(&mut Budget::new(3_000))
}

fn app_paths_with(budget: &mut Budget) -> Vec<Item> {
    let paths = [
        r"Software\Microsoft\Windows\CurrentVersion\App Paths",
        r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\App Paths",
    ];
    let mut items = Vec::new();
    let mut checked = 0u64;
    let mut seen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for (hive_tag, hive) in [("HKLM", HKEY_LOCAL_MACHINE), ("HKCU", HKEY_CURRENT_USER)] {
        for path in paths {
            // 同上：0 与 KEY_WOW64_64KEY 在 64 位进程里等价，重复枚举只会让同一条
            // App Paths 出现三次（同一个 id、同一份证据）。
            for view in [KEY_WOW64_64KEY, KEY_WOW64_32KEY] {
                let Ok(apps) = RegKey::predef(hive).open_subkey_with_flags(path, KEY_READ | view) else {
                    continue;
                };
                for name in apps.enum_keys().flatten() {
                    if budget.expired() {
                        return items;
                    }
                    let Ok(entry) = apps.open_subkey_with_flags(&name, KEY_READ | view) else {
                        continue;
                    };
                    let Some(exe) = util::reg_text(&entry, "") else { continue };
                    if !seen.insert(format!("{hive_tag}|{path}\\{name}")) {
                        continue;
                    }
                    checked += 1;
                    let resolved = PathBuf::from(expand_env(exe.trim().trim_matches('"')));
                    if util::quick_exists(&resolved) {
                        continue;
                    }
                    let key_path = format!("{path}\\{name}");
                    let id = format!("apps.app_paths.{}", util::fnv8(&format!("{hive_tag}|{key_path}")));
                    items.push(
                        Item::new(
                            &id,
                            "App Paths 指向不存在的程序",
                            Risk::Confirm,
                            Status::Warn,
                            format!("{name} → {} 不存在", resolved.display()),
                            format!("HKEY_{hive_tag}\\{key_path}"),
                        )
                        .ev("registry", format!("HKEY_{hive_tag}\\{key_path}"), format!("default={}", resolved.display()))
                        .fix(Fix {
                            kind: "reg_delete_key".into(),
                            target: format!("{hive_tag}|{key_path}"),
                            impact: format!(
                                "删除 {hive_tag} 下 App Paths 的「{name}」整个键。影响：命令行直接敲 {} 会找不到程序（本来也找不到）。删除前导出为 .reg 备份，可原样导入回滚。",
                                name
                            ),
                            reversible: true,
                            needs_admin: hive_tag == "HKLM",
                        }),
                    );
                }
            }
        }
    }
    if items.is_empty() {
        items.push(
            Item::new(
                "apps.app_paths",
                "App Paths 有效性",
                Risk::Confirm,
                Status::Ok,
                format!("{checked} 条 App Paths，全部落地"),
                r"HKLM+HKCU\Software[WOW6432Node]\Microsoft\Windows\CurrentVersion\App Paths",
            )
            .ev("registry", r"HKCU\Software\Microsoft\Windows\CurrentVersion\App Paths", format!("checked={checked}")),
        );
    }
    items
}

fn startup(budget: &mut Budget) -> Vec<Item> {
    let mut items = Vec::new();
    let mut checked = 0u64;
    let run_keys = [
        ("HKCU", HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Run", false),
        ("HKLM", HKEY_LOCAL_MACHINE, r"Software\Microsoft\Windows\CurrentVersion\Run", true),
    ];
    for (tag, hive, sub, admin) in run_keys {
        let Ok(key) = RegKey::predef(hive).open_subkey_with_flags(sub, KEY_READ) else {
            continue;
        };
        for name in key.enum_values().flatten().map(|(n, _)| n) {
            let Some(command) = util::reg_text(&key, &name) else { continue };
            checked += 1;
            let resolved = command_exe(&command);
            if let Some(exe) = &resolved {
                if util::quick_exists(&exe) {
                    continue;
                }
            }
            let id = format!("apps.startup.{}", util::fnv8(&format!("{tag}|{name}")));
            items.push(
                Item::new(
                    &id,
                    "开机自启项失效",
                    Risk::Confirm,
                    Status::Warn,
                    format!("{tag} Run「{name}」→ {} 不存在", resolved.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| command.clone())),
                    format!("HKEY_{tag}\\{sub}"),
                )
                .ev("registry", format!("HKEY_{tag}\\{sub}\\{name}"), format!("command={command}"))
                .fix(Fix {
                    kind: "reg_delete_value".into(),
                    target: format!("{tag}|{sub}|{name}"),
                    impact: format!("删除 {tag} 的 Run 值「{name}」。影响：开机不再尝试启动这个已经不存在的程序；删除前备份原值与类型，可原样写回。"),
                    reversible: true,
                    needs_admin: admin,
                }),
            );
        }
    }

    // 启动文件夹里的 .lnk
    let folders = [
        std::env::var("APPDATA").ok().map(|v| PathBuf::from(v).join(r"Microsoft\Windows\Start Menu\Programs\Startup")),
        std::env::var("PROGRAMDATA").ok().map(|v| PathBuf::from(v).join(r"Microsoft\Windows\Start Menu\Programs\Startup")),
    ];
    for folder in folders.into_iter().flatten() {
        if !folder.is_dir() {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(util::long_path(&folder)) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")) {
                continue;
            }
            if budget.expired() {
                break;
            }
            let facts = lnk::resolve(&path);
            let Some(target) = facts.target else { continue };
            checked += 1;
            let text = target.to_string_lossy().into_owned();
            if text.contains('%') || util::quick_exists(Path::new(&text)) {
                continue;
            }
            let id = format!("apps.startup.{}", util::fnv8(&path.to_string_lossy()));
            items.push(
                Item::new(
                    &id,
                    "开机自启项失效（启动文件夹）",
                    Risk::Confirm,
                    Status::Warn,
                    format!("{} → {text} 不存在", path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
                    util::short(&folder),
                )
                .ev("file", util::short(&path), format!("target={text}"))
                .fix(Fix {
                    kind: "delete_file".into(),
                    target: util::short(&path),
                    impact: "删除启动文件夹里的这个快捷方式。只删 .lnk，不碰目标。删除前备份到 Dustless\\backup，可回滚。".into(),
                    reversible: true,
                    needs_admin: folder.to_string_lossy().to_lowercase().contains("programdata"),
                }),
            );
        }
    }

    if items.is_empty() {
        items.push(
            Item::new(
                "apps.startup",
                "开机自启项有效性",
                Risk::Confirm,
                Status::Ok,
                format!("{checked} 条自启项，全部落地"),
                r"HKCU/HKLM ...\CurrentVersion\Run + 启动文件夹",
            )
            .ev("registry", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", format!("checked={checked}")),
        );
    }
    items
}

fn command_exe(command: &str) -> Option<PathBuf> {
    exe_from_string(command)
}

fn scheduled_tasks(budget: &mut Budget, fresh: bool) -> Vec<Item> {
    let cap = budget.left().as_millis().min(TASKS_CAP_MS as u128) as u64;
    tasks_check_cached(fresh, cap)
}

/// 计划任务枚举的单独入口。cap_ms 是外部命令的硬上限，超时杀掉并标未知。
/// force=true 绕过缓存（给 `--health-task` 用）。
pub fn tasks_check(force: bool, cap_ms: u64) -> Vec<Item> {
    tasks_check_cached(force, cap_ms)
}

fn tasks_check_cached(force: bool, cap_ms: u64) -> Vec<Item> {
    // 三条路都试过，最后落在「schtasks 只要名字 + 自己读任务 XML」：
    //   1) 直接读 %WINDIR%\System32\Tasks 目录：普通账户 read_dir 被拒（实测 denied）。
    //   2) 读 HKLM\...\Schedule\TaskCache\Tree 拿任务名：同样被拒。
    //   3) schtasks /Query /FO CSV /V：能一次带出命令，但要为每个任务重算
    //      Last Run Time / Next Run Time，本机 257 个任务实测 15.8 s ~ 84 s。
    // 现在这条：/NH 只列名字（实测 7.7 s ~ 31 s，波动来自 Task Scheduler 的 RPC），
    // 拿到名字后按路径直接读 XML（单文件读在 Rust 里是亚毫秒级），命令与参数
    // 都在 XML 里，比 /V 更完整也更便宜。
    if !force {
        if let Some((age, items)) = tasks_cache_load() {
            if age <= TASKS_CACHE_SECS {
                let mut items = items;
                for item in items.iter_mut() {
                    item.detail
                        .push_str(&format!("（{age} 秒前的枚举结果，--health-task 可强制重查）"));
                }
                return items;
            }
        }
    }
    if cap_ms < 800 {
        return vec![Item::new(
            "apps.task",
            "计划任务失效",
            Risk::Confirm,
            Status::Unknown,
            "这一轮的时间预算没留给计划任务枚举，本次未检查".to_string(),
            "schtasks /Query /FO CSV /NH",
        )
        .ev("task", "schtasks", format!("cap_ms={cap_ms} skipped=budget"))];
    }
    // 借 cmd 先把控制台代码页切到 65001：schtasks 的 CSV 是按当前输出代码页
    // 编码的，本机默认 936，中文任务名会是 GBK 字节，按 UTF-8 解就是乱码，
    // 再拿去拼任务文件路径必然找不到（实测「InBrief RSS 本地桥接」这条就报
    // os error 2）。切到 UTF-8 后名字与路径都对得上。
    let Some((code, text, timed_out)) = util::run_within(
        "cmd",
        &[
            "/c",
            r"%SystemRoot%\System32\chcp.com 65001 >nul & %SystemRoot%\System32\schtasks.exe /Query /FO CSV /NH",
        ],
        cap_ms,
    ) else {
        return vec![Item::new(
            "apps.task",
            "计划任务失效",
            Risk::Confirm,
            Status::Unknown,
            "调不起 schtasks，拿不到任务名".to_string(),
            "schtasks /Query /FO CSV /NH",
        )];
    };
    if timed_out {
        return vec![Item::new(
            "apps.task",
            "计划任务失效",
            Risk::Confirm,
            Status::Unknown,
            format!("计划任务枚举超过 {cap_ms} ms 被中止，这次没看完；不代表任务正常"),
            "schtasks /Query /FO CSV /NH",
        )
        .ev("task", "schtasks", format!("cap_ms={cap_ms} timed_out=true"))];
    }
    if code != 0 {
        let first = text.lines().next().unwrap_or("(无输出)").trim().to_string();
        return vec![Item::new(
            "apps.task",
            "计划任务失效",
            Risk::Confirm,
            Status::Unknown,
            format!("schtasks 查询失败（exit={code}）：{first}"),
            "schtasks /Query /FO CSV /NH",
        )
        .ev("task", "schtasks", format!("exit={code} first_line={first}"))];
    }

    let tasks_dir = PathBuf::from(std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into()))
        .join("System32")
        .join("Tasks");
    let mut total = 0u64;
    let mut denied = 0u64;
    let mut bad: Vec<(String, String, String, PathBuf)> = Vec::new();
    for line in text.lines() {
        if !line.starts_with('"') {
            continue;
        }
        let fields = csv_fields(line);
        if fields.len() < 2 || fields[0] == "HostName" {
            continue;
        }
        // /NH 模式不输出 HostName 列，第一列直接是任务名（以 \ 开头）；
        // 有表头时才是 (HostName, TaskName, ...)。按「谁的第一个字符是 \」定位，
        // 不去数固定下标 —— 列顺序随语言和模式变化，数下标会静默读错列。
        let Some(raw_name) = fields
            .iter()
            .take(3)
            .find(|f| f.trim_start().starts_with('\\'))
            .cloned()
        else {
            continue;
        };
        let name = raw_name.trim_start_matches('\\').trim().to_string();
        if name.is_empty() {
            continue;
        }
        total += 1;
        let file = tasks_dir.join(name.replace('/', "\\"));
        let Ok(bytes) = std::fs::read(util::long_path(&file)) else {
            // 部分任务文件的 ACL 只给 SYSTEM，读不到就记账，不猜它坏。
            if std::env::var_os("DUSTLESS_TRACE").is_some() && denied < 5 {
                let err = std::fs::read(util::long_path(&file)).unwrap_err();
                eprintln!("[health] task read fail {} :: {err}", file.display());
            }
            denied += 1;
            continue;
        };
        let xml = decode_task_xml(&bytes);
        let command = xml_tag(&xml, "Command").unwrap_or_default();
        if command.trim().is_empty() {
            // 没有 <Command> 的是 COM handler 之类，不算失效。
            continue;
        }
        let args = xml_tag(&xml, "Arguments").unwrap_or_default();
        let Some(exe) = extract_task_exe(&command) else {
            continue;
        };
        if util::quick_exists(&exe) {
            continue;
        }
        bad.push((name, command, args, exe));
    }

    let no_bad = bad.is_empty();
    let items = if total == 0 {
        vec![Item::new(
            "apps.task",
            "计划任务失效",
            Risk::Confirm,
            Status::Unknown,
            "schtasks 返回成功但没解析出任何任务行，可能是输出格式变了".to_string(),
            "schtasks /Query /FO CSV /NH",
        )
        .ev("task", "schtasks", format!("exit={code} lines={}", text.lines().count()))]
    } else if denied > 0 && total == denied {
        vec![Item::new(
            "apps.task",
            "计划任务失效",
            Risk::Confirm,
            Status::Unknown,
            format!("{denied} 个任务定义读不到（文件 ACL 归 SYSTEM），这次看不到动作内容"),
            r"%WINDIR%\System32\Tasks",
        )
        .ev("dir", util::short(&tasks_dir), format!("listed={total} denied={denied}"))]
    } else if no_bad {
        vec![Item::new(
            "apps.task",
            "计划任务失效",
            Risk::Confirm,
            Status::Ok,
            format!("{total} 个计划任务，读到动作定义的都能落地（{denied} 个定义读不到）"),
            r"%WINDIR%\System32\Tasks",
        )
        .ev(
            "task",
            "schtasks /Query /FO CSV /NH + 直读任务 XML",
            format!("listed={total} denied={denied} bad=0"),
        )]
    } else {
        let mut items = Vec::new();
        for (name, command, args, exe) in bad.into_iter().take(20) {
            let id = format!("apps.task.{}", util::fnv8(&name));
            items.push(
                Item::new(
                    &id,
                    "计划任务指向不存在的程序",
                    Risk::Confirm,
                    Status::Warn,
                    format!("任务「{name}」执行 {} 不存在", exe.display()),
                    format!("%WINDIR%\\System32\\Tasks\\{}", name.replace('/', "\\")),
                )
                .ev(
                    "task",
                    util::short(&tasks_dir.join(name.replace('/', "\\"))),
                    format!("Command={command} Arguments={args} exe={}", exe.display()),
                )
                .fix(Fix {
                    kind: "manual".into(),
                    target: format!("schtasks /delete /tn \"{name}\" /f"),
                    impact: format!("删除计划任务「{name}」。它每次触发都会失败，删掉不影响其他功能；删除前任务定义已在 evidence 里留全。需管理员（多数任务如此）。"),
                    reversible: false,
                    needs_admin: true,
                }),
            );
        }
        items
    };
    if total > 0 {
        tasks_cache_save(&items);
    }
    items
}

/// 任务定义是 UTF-16LE（带 BOM）；个别第三方工具写成 UTF-8。两种都认。
fn decode_task_xml(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    String::from_utf8_lossy(bytes).into_owned()
}

fn xml_tag(text: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = text.find(&open)? + open.len();
    let end = text[start..].find(&close)? + start;
    let raw = &text[start..end];
    Some(
        raw.replace("&amp;", "&")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .trim()
            .to_string(),
    )
}

/// 从任务动作里抠出可执行文件路径。不判断存在性，只做解析。
/// 形状：`"D:\a b\x.exe" --flag`、`C:\windows\explorer.exe /NoUACCheck`、
/// `E:\app\Doubao\Doubao.exe --command=run_update $(Arg0)`。
fn extract_task_exe(command: &str) -> Option<PathBuf> {
    let text = expand_env(command.trim());
    let text = text.trim();
    if let Some(rest) = text.strip_prefix('"') {
        let end = rest.find('"')?;
        let path = PathBuf::from(&rest[..end]);
        return (!path.as_os_str().is_empty()).then_some(path);
    }
    let lower = text.to_lowercase();
    let end = lower.find(".exe")? + 4;
    let path = PathBuf::from(text[..end].trim());
    (!path.as_os_str().is_empty()).then_some(path)
}

/// 拆 CSV 行。schtasks 的 CSV 用双引号包字段，字段内的引号写成两个双引号。
fn csv_fields(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if in_quotes => {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cur.push('"');
                } else {
                    in_quotes = false;
                }
            }
            '"' => in_quotes = true,
            ',' if !in_quotes => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    out.push(cur);
    out
}
fn tasks_cache_path() -> PathBuf {
    crate::health::policy::dir().join("cache").join("tasks.json")
}

fn tasks_cache_load() -> Option<(u64, Vec<Item>)> {
    let bytes = std::fs::read(tasks_cache_path()).ok()?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let at = value.get("at")?.as_u64()?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    let age = now.saturating_sub(at);
    let items: Vec<Item> = serde_json::from_value(value.get("items")?.clone()).ok()?;
    Some((age, items))
}

fn tasks_cache_save(items: &[Item]) {
    let path = tasks_cache_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let payload = serde_json::json!({ "at": now, "items": items });
    if let Ok(bytes) = serde_json::to_vec(&payload) {
        let _ = std::fs::write(path, bytes);
    }
}

const TASKS_CAP_MS: u64 = 20_000;
const TASKS_CACHE_SECS: u64 = 600;

/// 从「Task To Run」列里抠出可执行文件路径。不判断存在性，只做解析。
/// 形状：`"D:\a b\x.exe" --flag`、`C:\windows\explorer.exe /NoUACCheck`、
/// `E:\app\Doubao\Doubao.exe --command=run_update $(Arg0)`。
// ── 服务 ──────────────────────────────────────────────────────────────────────

#[repr(C)]
struct ServiceStatusProcess {
    service_type: u32,
    current_state: u32,
    controls_accepted: u32,
    win32_exit_code: u32,
    service_specific_exit_code: u32,
    checkpoint: u32,
    wait_hint: u32,
    process_id: u32,
    service_flags: u32,
}

#[repr(C)]
struct EnumServiceStatusProcessW {
    service_name: *const u16,
    display_name: *const u16,
    status: ServiceStatusProcess,
}

#[repr(C)]
struct QueryServiceConfigW {
    service_type: u32,
    start_type: u32,
    error_control: u32,
    binary_path: *const u16,
    load_order_group: *const u16,
    tag_id: u32,
    dependencies: *const u16,
    service_start_name: *const u16,
    display_name: *const u16,
}

#[link(name = "advapi32")]
extern "system" {
    fn OpenSCManagerW(machine: *const u16, db: *const u16, access: u32) -> *mut std::ffi::c_void;
    fn EnumServicesStatusExW(
        scm: *mut std::ffi::c_void,
        info_level: u32,
        service_type: u32,
        service_state: u32,
        services: *mut u8,
        buf_size: u32,
        needed: *mut u32,
        returned: *mut u32,
        resume: *mut u32,
        group: *const u16,
    ) -> i32;
    fn OpenServiceW(scm: *mut std::ffi::c_void, name: *const u16, access: u32) -> *mut std::ffi::c_void;
    fn QueryServiceConfigW(service: *mut std::ffi::c_void, config: *mut u8, buf_size: u32, needed: *mut u32) -> i32;
    fn CloseServiceHandle(handle: *mut std::ffi::c_void) -> i32;
    fn GetLastError() -> u32;
}

const SC_MANAGER_ENUMERATE_SERVICE: u32 = 0x0004;
const SERVICE_WIN32: u32 = 0x0000_0030;
const SERVICE_STATE_ALL: u32 = 0x0000_0003;
const SC_ENUM_PROCESS_INFO: u32 = 0;
const SERVICE_QUERY_CONFIG: u32 = 0x0001;

fn services() -> Vec<Item> {
    let scm = unsafe { OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_ENUMERATE_SERVICE) };
    if scm.is_null() {
        return vec![Item::new(
            "apps.service",
            "服务指向不存在的 exe",
            Risk::Confirm,
            Status::Unknown,
            "打不开服务控制管理器（SCM），无法查询服务 ImagePath".to_string(),
            "OpenSCManagerW",
        )];
    }
    let mut names = Vec::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut resume = 0u32;
    let mut enum_error: Option<u32> = None;
    loop {
        let mut needed = 0u32;
        let mut returned = 0u32;
        let ok = unsafe {
            EnumServicesStatusExW(
                scm,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_STATE_ALL,
                buf.as_mut_ptr(),
                buf.len() as u32,
                &mut needed,
                &mut returned,
                &mut resume,
                std::ptr::null(),
            )
        };
        if ok == 0 {
            let err = unsafe { GetLastError() };
            // 122 = ERROR_INSUFFICIENT_BUFFER，234 = ERROR_MORE_DATA
            let more = (err == 122 || err == 234) && needed as usize > buf.len();
            if more {
                buf = vec![0u8; needed as usize + 4096];
                continue;
            }
            // 其它错误不能当成「零个服务」：以前这里直接 break，结果用
            // 「SCM 枚举 0 个服务，都能落地」报 Ok，等于把看不见说成没问题。
            enum_error = Some(err);
            break;
        }
        let entry_size = std::mem::size_of::<EnumServiceStatusProcessW>();
        for i in 0..returned as usize {
            let offset = i * entry_size;
            if offset + entry_size > buf.len() {
                break;
            }
            let ptr = buf[offset..].as_ptr() as *const EnumServiceStatusProcessW;
            let entry = unsafe { &*ptr };
            if !entry.service_name.is_null() {
                let name = unsafe { wide_string(entry.service_name) };
                if !name.is_empty() {
                    names.push(name);
                }
            }
        }
        if needed == 0 {
            break;
        }
    }
    unsafe { CloseServiceHandle(scm) };

    if let Some(err) = enum_error {
        return vec![Item::new(
            "apps.service",
            "服务指向不存在的 exe",
            Risk::Confirm,
            Status::Unknown,
            format!("枚举服务失败（Win32 错误 {err}），这次看不到服务 ImagePath；不代表服务正常"),
            "OpenSCManagerW + EnumServicesStatusExW",
        )
        .ev("service", "SCM", format!("enum_error={err}"))];
    }
    if names.is_empty() {
        return vec![Item::new(
            "apps.service",
            "服务指向不存在的 exe",
            Risk::Confirm,
            Status::Unknown,
            "EnumServicesStatusExW 返回成功但一个服务都没枚举到，无法判断".to_string(),
            "OpenSCManagerW + EnumServicesStatusExW",
        )
        .ev("service", "SCM", "enum_ok names=0".to_string())];
    }

    let mut bad = Vec::new();
    let mut checked = 0u64;
    for name in &names {
        let scm = unsafe { OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_ENUMERATE_SERVICE) };
        if scm.is_null() {
            break;
        }
        let service = unsafe { OpenServiceW(scm, util::wide(name).as_ptr(), SERVICE_QUERY_CONFIG) };
        if service.is_null() {
            unsafe { CloseServiceHandle(scm) };
            continue;
        }
        let mut cfg_buf = vec![0u8; 16 * 1024];
        let mut needed = 0u32;
        let ok = unsafe {
            QueryServiceConfigW(service, cfg_buf.as_mut_ptr(), cfg_buf.len() as u32, &mut needed)
        };
        unsafe { CloseServiceHandle(service) };
        unsafe { CloseServiceHandle(scm) };
        if ok == 0 {
            continue;
        }
        let cfg = unsafe { &*(cfg_buf.as_ptr() as *const QueryServiceConfigW) };
        if cfg.binary_path.is_null() {
            continue;
        }
        let raw = unsafe { wide_string(cfg.binary_path) };
        checked += 1;
        let exe = service_exe(&raw);
        let Some(exe) = exe else { continue };
        if util::quick_exists(&exe) {
            continue;
        }
        bad.push((name.clone(), raw, exe));
    }

    if bad.is_empty() {
        return vec![Item::new(
            "apps.service",
            "服务指向不存在的 exe",
            Risk::Confirm,
            Status::Ok,
            format!("SCM 枚举 {checked} 个服务，ImagePath 里的 exe 都能落地"),
            "OpenSCManagerW + EnumServicesStatusExW + QueryServiceConfigW",
        )
        .ev("service", "SCM", format!("checked={checked}"))];
    }
    let mut items = Vec::new();
    for (name, raw, exe) in bad.into_iter().take(20) {
        let id = format!("apps.service.{}", util::fnv8(&name));
        items.push(
            Item::new(
                &id,
                "服务指向不存在的 exe",
                Risk::Confirm,
                Status::Warn,
                format!("服务「{name}」ImagePath 里的 {} 不存在", exe.display()),
                "SCM QueryServiceConfigW",
            )
            .ev("service", name.clone(), format!("ImagePath={raw}"))
            .fix(Fix {
                kind: "manual".into(),
                target: format!("sc delete \"{name}\""),
                impact: format!("删除服务「{name}」。它每次启动都会失败并可能记事件日志；删除后无法恢复原配置。需管理员。"),
                reversible: false,
                needs_admin: true,
            }),
        );
    }
    items
}

fn service_exe(raw: &str) -> Option<PathBuf> {
    let text = expand_env(raw.trim());
    let text = text.trim();
    if let Some(rest) = text.strip_prefix('"') {
        let end = rest.find('"')?;
        return Some(PathBuf::from(&rest[..end]));
    }
    // 常见形态：C:\path\svc.exe -args
    let lower = text.to_lowercase();
    let end = if let Some(i) = lower.find(".exe") {
        i + 4
    } else if let Some(i) = lower.find(".sys") {
        i + 4
    } else {
        return Some(PathBuf::from(text.split_whitespace().next()?));
    };
    Some(PathBuf::from(text[..end].trim()))
}

unsafe fn wide_string(ptr: *const u16) -> String {
    let mut len = 0usize;
    while *ptr.add(len) != 0 && len < 4096 {
        len += 1;
    }
    let slice = std::slice::from_raw_parts(ptr, len);
    String::from_utf16_lossy(slice)
}

pub fn service_rows_for_usage() -> Vec<(String, String)> {
    // 搬迁前的占用检测要用同一份服务数据，避免两处逻辑漂移。
    let mut out = Vec::new();
    let scm = unsafe { OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_ENUMERATE_SERVICE) };
    if scm.is_null() {
        return out;
    }
    unsafe { CloseServiceHandle(scm) };
    let items = services();
    for item in items {
        if let Some(first) = item.evidence.first() {
            out.push((item.id.clone(), first.target.clone()));
        }
    }
    out
}

pub fn evidence_target(item: &Item) -> Option<String> {
    item.evidence.first().map(|e: &Evidence| e.target.clone())
}
