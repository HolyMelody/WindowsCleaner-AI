// 磁盘与系统：卷、回收站、休眠、页面文件、还原点、Windows.old、临时堆积、更新缓存、
// PATH、快捷方式。全部只读，唯一的写动作都放在 fix.rs 里。

use crate::health::lnk;
use crate::health::model::{Fix, Item, Risk, Status};
use crate::health::util::{
    self, expand_env, human, is_dir, is_symlink_like, logical_drives, size_within, Budget,
};
use std::path::{Path, PathBuf};
use winreg::enums::*;
use winreg::RegKey;

#[link(name = "kernel32")]
extern "system" {
    fn GetPhysicallyInstalledSystemMemory(kb: *mut u64) -> i32;
}

fn ram_bytes() -> u64 {
    let mut kb = 0u64;
    let ok = unsafe { GetPhysicallyInstalledSystemMemory(&mut kb) };
    if ok != 0 && kb > 0 {
        kb * 1024
    } else {
        0
    }
}

fn windows_dir() -> PathBuf {
    PathBuf::from(std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_string()))
}

pub fn run(budget: &mut Budget) -> Vec<Item> {
    // 每一项单独计时，摸清慢在哪。设 DUSTLESS_TRACE=1 时打到 stderr，不影响正常输出。
    let trace = std::env::var("DUSTLESS_TRACE").is_ok();
    let mut out = Vec::new();
    for (name, f) in [
        ("volumes", volumes as fn(&mut Budget) -> Vec<Item>),
        ("recycle_bin", recycle_bin),
        ("hibernation", hibernation),
        ("paging_file", paging_file),
        ("system_restore", |_b: &mut Budget| system_restore()),
        ("windows_old", windows_old),
        ("temp_pile", temp_pile),
        ("update_cache", update_cache),
        ("path_entries", |_b: &mut Budget| path_entries()),
        ("broken_shortcuts", broken_shortcuts),
    ] {
        let t0 = std::time::Instant::now();
        out.extend(f(budget));
        if trace {
            eprintln!("disk.{name} {}ms", t0.elapsed().as_millis());
        }
    }
    out
}

// ── 卷 ────────────────────────────────────────────────────────────────────────

fn volumes(budget: &mut Budget) -> Vec<Item> {
    let mut out = Vec::new();
    for letter in logical_drives() {
        if budget.expired() {
            break;
        }
        let root = PathBuf::from(&letter);
        if !util::is_fixed_volume(Path::new(&format!("{letter}\\"))) {
            continue;
        }
        let Some(facts) = util::volume_facts(&root) else {
            continue;
        };
        let pct = if facts.total == 0 {
            0.0
        } else {
            facts.free as f64 / facts.total as f64 * 100.0
        };
        let status = if pct < 5.0 {
            Status::Bad
        } else if pct < 15.0 {
            Status::Warn
        } else {
            Status::Ok
        };
        let item = Item::new(
            &format!("disk.volume.{letter}", letter = letter.trim_end_matches(':').to_lowercase()),
            &format!("{letter} 剩余空间"),
            Risk::Safe,
            status,
            format!(
                "剩 {:.1}%（{} 可用 / {} 共）",
                pct,
                human(facts.free),
                human(facts.total)
            ),
            r"GetDiskFreeSpaceExW",
        )
        .ev("volume", format!("{letter}\\"),
            format!("fs={} label={} serial={:08x} free={} total={}", facts.filesystem, facts.label, facts.serial, facts.free, facts.total));
        out.push(item);

        // 卷健康：文件系统名 + 脏标记。脏标记读不到就报 Unknown，不替系统下结论。
        let dirty = util::volume_dirty(&root);
        let (status, detail, dirty_detail) = match dirty {
            Some(true) => (
                Status::Bad,
                "卷被标记为脏：上次卸载/关机不干净，NTFS 可能在下次开机重放日志".to_string(),
                "dirty=1".to_string(),
            ),
            Some(false) => (
                if facts.filesystem.eq_ignore_ascii_case("NTFS") { Status::Ok } else { Status::Warn },
                format!("文件系统 {}，无脏标记", facts.filesystem),
                "dirty=0".to_string(),
            ),
            None => (
                Status::Unknown,
                "无法读取卷脏标记（需要管理员或卷为只读）".to_string(),
                "dirty=读取失败".to_string(),
            ),
        };
        out.push(
            Item::new(
                &format!("disk.volume_health.{}", letter.trim_end_matches(':').to_lowercase()),
                &format!("{letter} 卷健康"),
                Risk::Safe,
                status,
                detail,
                r"GetVolumeInformationW + FSCTL_IS_VOLUME_DIRTY",
            )
            .ev("volume", format!("{letter}\\"), dirty_detail)
            .ev("volume", format!("{letter}\\"), format!("fs={} total={}", facts.filesystem, facts.total)),
        );
    }
    out
}

// ── 回收站 ────────────────────────────────────────────────────────────────────

fn recycle_bin(budget: &mut Budget) -> Vec<Item> {
    let mut total = 0u64;
    let mut files = 0u64;
    let mut ev = Vec::new();
    for letter in logical_drives() {
        if !util::is_fixed_volume(Path::new(&format!("{letter}\\"))) {
            continue;
        }
        let bin = PathBuf::from(format!("{letter}\\$Recycle.Bin"));
        if !is_dir(&bin) {
            continue;
        }
        let size = size_within(&bin, 1200, budget);
        if size.bytes == 0 && size.files == 0 {
            continue;
        }
        total += size.bytes;
        files += size.files;
        ev.push(format!(
            "{letter} {} / {} 个文件{}{}",
            human(size.bytes),
            size.files,
            if size.truncated { "（计数被时间上限截断，是下限）" } else { "" },
            if size.denied > 0 { format!("（{} 个目录无权限，未计入）", size.denied) } else { String::new() }
        ));
    }
    let status = if total >= 5 * 1024 * 1024 * 1024 {
        Status::Warn
    } else {
        Status::Ok
    };
    let mut item = Item::new(
        "disk.recycle_bin",
        "回收站占用",
        Risk::Confirm,
        status,
        format!("合计 {}，{} 个文件", human(total), files),
        r"X:\$Recycle.Bin 目录体积",
    );
    for line in ev {
        let letter = line.split(' ').next().unwrap_or("?").to_string();
        item.evidence.push(crate::health::model::Evidence::new("dir", format!("{letter}\\$Recycle.Bin"), line));
    }
    if total > 0 {
        item = item.fix(Fix {
            kind: "empty_recycle".into(),
            target: "all-fixed-volumes".into(),
            impact: format!(
                "清空所有固定盘回收站，删除 {} 个文件共 {}。清空后不可恢复；只删本账户能访问的部分。",
                files,
                human(total)
            ),
            reversible: false,
            needs_admin: false,
        });
    }
    vec![item]
}

// ── 休眠文件 ──────────────────────────────────────────────────────────────────

fn hibernation(budget: &mut Budget) -> Vec<Item> {
    let path = windows_dir().join("hiberfil.sys");
    let exists = util::exists(&path);
    let size = std::fs::metadata(util::long_path(&path)).map(|m| m.len()).ok();
    let enabled = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(r"SYSTEM\CurrentControlSet\Control\Power", KEY_READ)
        .ok()
        .and_then(|k| k.get_value::<u32, _>("HibernateEnabled").ok());
    let mut item = Item::new(
        "disk.hiberfil",
        "休眠文件 hiberfil.sys",
        Risk::Confirm,
        Status::Ok,
        match (exists, size) {
            (true, Some(s)) => format!("占用 {}（约等于内存的一部分）", human(s)),
            (true, None) => "存在，但大小读不到（可能被系统独占）".to_string(),
            (false, _) => "不存在（休眠已关闭或系统盘未启用）".to_string(),
        },
        r"HKLM\SYSTEM\CurrentControlSet\Control\Power\HibernateEnabled + C:\hiberfil.sys",
    )
    .ev("file", util::short(&path), match size { Some(s) => format!("bytes={s}"), None => "bytes=读取失败".into() })
    .ev("registry", r"HKLM\SYSTEM\CurrentControlSet\Control\Power", format!("HibernateEnabled={:?}", enabled));
    if exists && size.unwrap_or(0) >= 4 * 1024 * 1024 * 1024 {
        item.status = Status::Warn;
        item = item.fix(Fix {
            kind: "manual".into(),
            target: "powercfg /h off".into(),
            impact: format!(
                "关闭休眠并删除 hiberfil.sys，腾出 {}。副作用：休眠、快速启动不可用；随时可用 powercfg /h on 恢复。需管理员。",
                human(size.unwrap_or(0))
            ),
            reversible: true,
            needs_admin: true,
        });
    }
    item.evidence.push(crate::health::model::Evidence::new(
        "volume",
        util::short(&windows_dir()),
        format!("ram={}", human(ram_bytes())),
    ));
    let _ = budget;
    vec![item]
}

// ── 页面文件 ──────────────────────────────────────────────────────────────────

fn paging_file(budget: &mut Budget) -> Vec<Item> {
    let key = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management", KEY_READ)
        .ok();
    let entries = key
        .as_ref()
        .map(|k| util::reg_multi(k, "PagingFiles"))
        .unwrap_or_default();
    let ram = ram_bytes();
    let mut total = 0u64;
    let mut evs = Vec::new();
    for entry in &entries {
        let mut parts = entry.split_whitespace();
        let Some(raw) = parts.next() else { continue };
        if raw.eq_ignore_ascii_case("?") {
            continue;
        }
        let path = PathBuf::from(expand_env(raw));
        let size = std::fs::metadata(util::long_path(&path)).map(|m| m.len()).ok();
        total += size.unwrap_or(0);
        evs.push((path.clone(), size, entry.clone()));
    }
    let status = if total > 0 && ram > 0 && total > ram {
        Status::Warn
    } else {
        Status::Ok
    };
    let detail = if entries.is_empty() {
        "注册表没有页面文件配置（可能由系统托管）".to_string()
    } else {
        format!("{} 个页面文件，合计 {}", evs.len(), human(total))
    };
    let mut item = Item::new(
        "disk.pagefile",
        "页面文件占用",
        Risk::Confirm,
        status,
        detail,
        r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management\PagingFiles",
    )
    .ev("registry", r"HKLM\...\Memory Management", format!("PagingFiles={:?}", entries));
    for (path, size, raw) in evs {
        item = item.ev("file", util::short(&path), match size { Some(s) => format!("bytes={s} cfg={raw}"), None => format!("bytes=读取失败 cfg={raw}") });
    }
    item = item.ev("volume", "ram", format!("physical_ram={}", human(ram)));
    if total > 0 {
        item = item.fix(Fix {
            kind: "manual".into(),
            target: "系统属性 → 高级 → 虚拟内存".into(),
            impact: format!("把页面文件从系统盘移走可腾出 {}。页面文件不能跨盘共享，改动需重开机生效；内存不足的应用会变慢。需管理员。", human(total)),
            reversible: true,
            needs_admin: true,
        });
    }
    let _ = budget;
    vec![item]
}

// ── 系统还原 ──────────────────────────────────────────────────────────────────

fn system_restore() -> Vec<Item> {
    let root = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\SystemRestore", KEY_READ)
        .ok();
    let disabled = root
        .as_ref()
        .and_then(|k| k.get_value::<u32, _>("DisableSR").ok());
    let session = root
        .as_ref()
        .and_then(|k| k.get_value::<u32, _>("RPSessionInterval").ok());
    // vssadmin 在非管理员下必然 exit=2，而且启动子进程要 2 秒以上。没提权就别跑，
    // 直接报 Unknown 并说清原因——这正是「无管理员权限时不崩、不误报 Bad」的要求。
    let vss = if util::is_elevated() {
        util::run("vssadmin", &["list", "shadowstorage"])
    } else {
        None
    };
    let (status, detail) = match (disabled, &vss) {
        (Some(1), _) => (Status::Ok, "系统还原已关闭（DisableSR=1）".to_string()),
        (_, Some((code, text))) if *code == 0 => (
            Status::Ok,
            format!("还原点占用可读，vssadmin 输出 {} 行", text.lines().count()),
        ),
        _ => (
            Status::Unknown,
            if util::is_elevated() {
                "占用读不到：vssadmin 未返回可用数据；不是异常".to_string()
            } else {
                "占用读不到：本次未以管理员运行，vssadmin 跳过；不是异常".to_string()
            },
        ),
    };
    let mut item = Item::new(
        "disk.system_restore",
        "系统还原占用",
        Risk::Confirm,
        status,
        detail,
        r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\SystemRestore + vssadmin list shadowstorage",
    )
    .ev("registry", r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\SystemRestore", format!("DisableSR={:?} RPSessionInterval={:?}", disabled, session));
    if let Some((code, text)) = vss {
        let first = text.lines().take(3).collect::<Vec<_>>().join(" | ");
        item = item.ev("command", "vssadmin list shadowstorage", format!("exit={code} out={first}"));
    }
    vec![item]
}

// ── Windows.old ───────────────────────────────────────────────────────────────

fn windows_old(budget: &mut Budget) -> Vec<Item> {
    let path = PathBuf::from(r"C:\Windows.old");
    if !is_dir(&path) {
        return vec![Item::new(
            "disk.windows_old",
            "Windows.old 残留",
            Risk::Confirm,
            Status::Ok,
            "不存在，说明升级残留已清掉",
            "C:\\Windows.old",
        )
        .ev("dir", r"C:\Windows.old", "exists=0")];
    }
    let size = size_within(&path, 3000, budget);
    vec![Item::new(
        "disk.windows_old",
        "Windows.old 残留",
        Risk::Confirm,
        Status::Bad,
        format!("{} / {} 个文件，通常是上次系统升级的旧副本", human(size.bytes), size.files),
        "C:\\Windows.old 目录体积",
    )
    .ev("dir", r"C:\Windows.old", format!("bytes={} files={} denied={} truncated={}", size.bytes, size.files, size.denied, size.truncated))
    .fix(Fix {
        kind: "manual".into(),
        target: "设置 → 系统 → 存储 → 临时文件 → 以前的 Windows 安装".into(),
        impact: format!("删除 Windows.old 可腾出 {}。删除后无法回滚到上一个 Windows 版本，也无法再用「回退」功能。需管理员。", human(size.bytes)),
        reversible: false,
        needs_admin: true,
    })]
}

// ── 临时目录 ──────────────────────────────────────────────────────────────────

fn temp_pile(budget: &mut Budget) -> Vec<Item> {
    let temp = std::env::var("TEMP").unwrap_or_else(|_| r"C:\Windows\Temp".to_string());
    let path = PathBuf::from(&temp);
    let mut item = Item::new(
        "disk.temp",
        "临时目录堆积",
        Risk::Safe,
        Status::Ok,
        String::new(),
        r"%TEMP% 目录体积 + 7 天以上文件数",
    );
    if !is_dir(&path) {
        item.detail = "临时目录不存在".into();
        item = item.ev("dir", temp, "exists=0");
        return vec![item];
    }
    let size = size_within(&path, 3000, budget);
    let old = count_old_files(&path, 7, budget);
    let status = if size.bytes >= 1024 * 1024 * 1024 {
        Status::Warn
    } else {
        Status::Ok
    };
    item.status = status;
    item.detail = format!(
        "{} / {} 个文件，其中 7 天以上未动 {} 个",
        human(size.bytes),
        size.files,
        old
    );
    item = item
        .ev("dir", temp.clone(), format!("bytes={} files={} dirs={} denied={}", size.bytes, size.files, size.dirs, size.denied))
        .ev("dir", temp, format!("older_than_7d={old}"))
        .fix(Fix {
            kind: "temp_cleanup".into(),
            target: std::env::var("TEMP").unwrap_or_default(),
            impact: format!(
                "删除临时目录里 7 天以上未修改的文件（本次约 {} 个，合计 {}）。仍在使用的进程会跳过；被跳过的不会强删。删除的是临时文件，程序会自行重建。",
                old,
                human(size.bytes)
            ),
            reversible: false,
            needs_admin: false,
        });
    vec![item]
}

fn count_old_files(dir: &Path, days: u64, budget: &mut Budget) -> u64 {
    let cutoff = std::time::SystemTime::now() - std::time::Duration::from_secs(days * 86_400);
    let mut count = 0u64;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        if budget.expired() {
            break;
        }
        let Ok(entries) = std::fs::read_dir(util::long_path(&cur)) else { continue };
        for entry in entries.flatten() {
            let child = entry.path();
            if util::is_reparse(&child) {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                stack.push(child);
            } else if meta.modified().map(|t| t < cutoff).unwrap_or(false) {
                count += 1;
            }
        }
    }
    count
}

// ── 更新缓存 ──────────────────────────────────────────────────────────────────

fn update_cache(budget: &mut Budget) -> Vec<Item> {
    let path = windows_dir().join("SoftwareDistribution").join("Download");
    if !is_dir(&path) {
        return vec![Item::new(
            "disk.update_cache",
            "Windows 更新缓存",
            Risk::Confirm,
            Status::Ok,
            "缓存目录不存在",
            r"C:\Windows\SoftwareDistribution\Download",
        )
        .ev("dir", util::short(&path), "exists=0")];
    }
    let size = size_within(&path, 3000, budget);
    let status = if size.bytes >= 1024 * 1024 * 1024 {
        Status::Warn
    } else {
        Status::Ok
    };
    let mut item = Item::new(
        "disk.update_cache",
        "Windows 更新缓存",
        Risk::Confirm,
        status,
        format!("{} / {} 个文件", human(size.bytes), size.files),
        r"C:\Windows\SoftwareDistribution\Download 目录体积",
    )
    .ev("dir", util::short(&path), format!("bytes={} files={} denied={}", size.bytes, size.files, size.denied));
    if size.bytes > 0 {
        item = item.fix(Fix {
            kind: "manual".into(),
            target: "net stop wuauserv && rd /s /q C:\\Windows\\SoftwareDistribution\\Download".into(),
            impact: format!(
                "删除 {} 的更新下载缓存。要先停 wuauserv/wuservicetranscription 服务，否则文件被占用。删完下一次更新会重新下载。需管理员。",
                human(size.bytes)
            ),
            reversible: false,
            needs_admin: true,
        });
    }
    vec![item]
}

// ── PATH ──────────────────────────────────────────────────────────────────────

fn path_entries() -> Vec<Item> {
    let mut out = Vec::new();
    let hives = [
        ("HKLM", HKEY_LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment"),
        ("HKCU", HKEY_CURRENT_USER, r"Environment"),
    ];
    for (tag, hive, sub) in hives {
        let Ok(key) = RegKey::predef(hive).open_subkey_with_flags(sub, KEY_READ) else {
            continue;
        };
        let Some(raw) = util::reg_text(&key, "Path") else {
            continue;
        };
        for entry in raw.split(';') {
            let trimmed = entry.trim();
            if trimmed.is_empty() {
                continue;
            }
            let expanded = expand_env(trimmed);
            if expanded.contains('%') {
                // 变量解不开，不能断言目录不存在 → 不算失效项。
                continue;
            }
            if is_dir(Path::new(&expanded)) {
                continue;
            }
            let id = format!("disk.path.{}", util::fnv8(&format!("{tag}|{trimmed}")));
            let mut item = Item::new(
                &id,
                &format!("PATH 指向不存在的目录（{tag}）"),
                Risk::Confirm,
                Status::Warn,
                format!("{trimmed} → {expanded} 不存在"),
                format!("HKEY_{tag}\\{sub}\\Path"),
            )
            .ev("registry", format!("HKEY_{tag}\\{sub}\\Path"), format!("entry={trimmed} expanded={expanded} exists=0"));
            item = item.fix(Fix {
                kind: "path_entry_remove".into(),
                target: format!("{tag}|{trimmed}"),
                impact: format!(
                    "从 {tag} 的 Path 里删掉这一段「{trimmed}」。改动前会备份整条 Path 原值；回滚可原样写回。"
                ),
                reversible: true,
                needs_admin: tag == "HKLM",
            });
            out.push(item);
        }
    }
    if out.is_empty() {
        out.push(
            Item::new(
                "disk.path",
                "PATH 项有效性",
                Risk::Confirm,
                Status::Ok,
                "HKLM/HKCU 的 Path 里没有指向不存在目录的段",
                r"HKLM\...\Environment\Path + HKCU\Environment\Path",
            )
            .ev("registry", r"HKCU\Environment\Path", "checked=1"),
        );
    }
    out
}

// ── 快捷方式 ──────────────────────────────────────────────────────────────────

fn broken_shortcuts(budget: &mut Budget) -> Vec<Item> {
    let mut roots = Vec::new();
    for var in ["APPDATA", "PROGRAMDATA", "USERPROFILE", "PUBLIC"] {
        if let Ok(v) = std::env::var(var) {
            roots.push(PathBuf::from(v));
        }
    }
    let mut dirs = Vec::new();
    for root in roots {
        dirs.push(root.join("Microsoft\\Windows\\Start Menu"));
        dirs.push(root.join("Desktop"));
    }
    let mut broken = Vec::new();
    let mut parsed = 0u64;
    let mut unparsed = 0u64;
    let mut truncated = false;
    let mut seen: u64 = 0;
    let mut stack: Vec<PathBuf> = dirs.into_iter().filter(|d| is_dir(d)).collect();
    while let Some(cur) = stack.pop() {
        if budget.expired() {
            truncated = true;
            break;
        }
        let Ok(entries) = std::fs::read_dir(util::long_path(&cur)) else { continue };
        for entry in entries.flatten() {
            // 目录树可能很大，逐条也要能被打断，否则预算只在「换目录」时生效。
            seen += 1;
            if seen % 128 == 0 && budget.expired() {
                truncated = true;
                break;
            }
            let name = entry.file_name();
            let is_lnk = std::path::Path::new(&name)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
            // 先按扩展名筛，再取元数据：每个 entry 都取 metadata 会多一次系统调用，
            // 几千个非 .lnk 文件就能白花好几秒。
            if !is_lnk {
                if entry.file_type().is_ok_and(|t| t.is_dir()) {
                    stack.push(entry.path());
                }
                continue;
            }
            let child = entry.path();
            if util::is_reparse(&child) {
                continue;
            }
            if util::attrs(&child).is_some_and(|a| a & 0x10 != 0) {
                stack.push(child);
                continue;
            }
            // 一个快捷方式解析要读整文件 + 对目标做一次 stat，量大时会很慢。
            // 超过 3000 个就停，并如实标成「只看了前 3000 个」。
            if parsed + unparsed >= 3000 {
                truncated = true;
                break;
            }
            let facts = lnk::resolve(&child);
            match facts.target {
                Some(target) => {
                    parsed += 1;
                    let target_text = target.to_string_lossy().into_owned();
                    if target_text.contains('%') {
                        // 目标里还有未展开的变量，判定不了。
                        unparsed += 1;
                        continue;
                    }
                    if Path::new(&target_text).exists() {
                        continue;
                    }
                    broken.push((child, target_text, facts.note));
                }
                None => unparsed += 1,
            }
        }
    }
    let mut out = Vec::new();
    if broken.is_empty() {
        out.push(
            Item::new(
                "disk.shortcut",
                "失效的快捷方式",
                Risk::Safe,
                Status::Ok,
                format!("扫描 {} 个 .lnk，可解析 {} 个，没有失效项（{} 个无法解析，未计入）{}", parsed + unparsed, parsed, unparsed, if truncated { "；树太大，没扫完（下限）" } else { "" }),
                r"%APPDATA%/%PROGRAMDATA%/%USERPROFILE%/%PUBLIC% 下的 Start Menu 与 Desktop",
            )
            .ev("dir", r"%APPDATA%\Microsoft\Windows\Start Menu", format!("lnk_parsed={parsed} lnk_unparsed={unparsed} truncated={truncated}")),
        );
        return out;
    }
    for (path, target, note) in broken.into_iter().take(40) {
        let id = format!("disk.shortcut.{}", util::fnv8(&path.to_string_lossy()));
        let mut item = Item::new(
            &id,
            "失效的快捷方式",
            Risk::Safe,
            Status::Warn,
            format!("{} 指向的目标不存在：{target}", path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
            "%APPDATA%/%PROGRAMDATA%/%USERPROFILE%/%PUBLIC% 下的 Start Menu 与 Desktop",
        )
        .ev("file", util::short(&path), format!("target={target} 解析说明={note} exists=0"));
        item = item.fix(Fix {
            kind: "delete_file".into(),
            target: util::short(&path),
            impact: format!(
                "删除快捷方式文件「{}」。只删 .lnk 本身，不碰它指向的目标（目标本来就不存在）。{} 以内会先备份到 Dustless\\backup，可回滚。",
                path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                "100 MB"
            ),
            reversible: true,
            needs_admin: path.to_string_lossy().to_lowercase().contains("programdata"),
        });
        out.push(item);
    }
    if out.len() == 40 {
        out.push(
            Item::new(
                "disk.shortcut.more",
                "失效的快捷方式（截断）",
                Risk::Safe,
                Status::Warn,
                "失效项超过 40 个，只列了前 40 个；其余请重跑 --health 看证据总数".to_string(),
                "自检上限",
            )
            .ev(
                "dir",
                "%USERPROFILE%\\Desktop 与各盘根、开始菜单\\Programs",
                "listed=40 cap=40 其余项未列出（每条都独立可修，不做批量）",
            ),
        );
    }
    let _ = is_symlink_like;
    out
}
