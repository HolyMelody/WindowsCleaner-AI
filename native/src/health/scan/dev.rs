// 开发环境：node_modules Top N、pip/npm/cargo 缓存、Docker 占用、JDK/Python 多版本。
// node_modules 那一条必须带时间预算：不做全盘索引，扫到预算用完就停并如实标注截断。

use crate::health::model::{Evidence, Fix, Item, Risk, Status};
use crate::health::util::{self, human, is_dir, size_within, Budget};
use std::path::{Path, PathBuf};

const SYSTEM_SKIP: &[&str] = &[
    "windows",
    "program files",
    "program files (x86)",
    "programdata",
    "$recycle.bin",
    "system volume information",
    "appdata",
    "node_modules",
    ".git",
];

pub fn run(budget: &mut Budget) -> Vec<Item> {
    let mut out = Vec::new();
    out.extend(node_modules(budget));
    out.extend(pip_cache(budget));
    out.extend(npm_cache(budget));
    out.extend(cargo_cache(budget));
    out.extend(docker(budget));
    out.extend(jdk_python());
    out
}

fn node_modules(budget: &mut Budget) -> Vec<Item> {
    // 不做全盘索引。只走两个范围：
    //   1) 用户目录，深度 5 —— 项目通常在这里（含 Desktop/Documents/Downloads 子层）
    //   2) 固定盘根，深度 2 —— 只抓 D:\proj\xxx 这类平铺放法，不下潜整盘
    // 另加 visited 上限，保证慢盘上也能在固定代价内收敛。
    let mut roots: Vec<(PathBuf, u32)> = Vec::new();
    if let Ok(profile) = std::env::var("USERPROFILE") {
        roots.push((PathBuf::from(profile), 5));
    }
    for letter in util::logical_drives() {
        let root = PathBuf::from(format!("{letter}\\"));
        if util::is_fixed_volume(&root) {
            roots.push((root, 2));
        }
    }
    const VISIT_CAP: u64 = 60_000;
    let mut found: Vec<(PathBuf, u64, u64)> = Vec::new();
    let mut visited = 0u64;
    let mut truncated = false;
    for (root, max_depth) in roots {
        let mut stack = vec![(root.clone(), 0u32)];
        while let Some((dir, depth)) = stack.pop() {
            if budget.expired() || visited >= VISIT_CAP {
                truncated = true;
                break;
            }
            if depth > max_depth {
                continue;
            }
            let Ok(entries) = std::fs::read_dir(util::long_path(&dir)) else { continue };
            for entry in entries.flatten() {
                visited += 1;
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().to_lowercase();
                if util::is_reparse(&path) {
                    continue;
                }
                let Ok(meta) = entry.metadata() else { continue };
                if !meta.is_dir() {
                    continue;
                }
                if name == "node_modules" {
                    let size = size_within(&path, 700, budget);
                    found.push((path, size.bytes, size.files));
                    continue;
                }
                if SYSTEM_SKIP.iter().any(|s| name == *s) {
                    continue;
                }
                stack.push((path, depth + 1));
            }
        }
        if truncated {
            break;
        }
    }
    found.sort_by(|a, b| b.1.cmp(&a.1));
    let total: u64 = found.iter().map(|(_, b, _)| *b).sum();
    let top = found.iter().take(20);
    let mut item = Item::new(
        "dev.node_modules",
        "node_modules 占用 Top N",
        Risk::Safe,
        if total >= 5 * 1024 * 1024 * 1024 { Status::Warn } else { Status::Ok },
        format!(
            "找到 {} 个 node_modules，合计 {}{}",
            found.len(),
            human(total),
            if truncated { "（扫描被时间预算截断，实际更多）" } else { "" }
        ),
        "固定盘根目录（深度 2）+ 用户目录（深度 5），跳过系统目录与重解析点",
    )
    .ev("dir", "scan", format!("visited_entries={visited} found={} truncated={truncated}", found.len()));
    for (path, bytes, files) in top {
        item = item.ev("dir", util::short(&path), format!("bytes={bytes} files={files}"));
    }
    if let Some((path, bytes, _)) = found.first() {
        item.status = Status::Warn;
        item = item.fix(Fix {
            kind: "delete_dir".into(),
            target: util::short(path),
            impact: format!(
                "只处理最大的这一个：删 {}（{}）。node_modules 可从 package-lock.json 重新 install；源码不在里面。{} 以内先备份，超过不备份并在此声明。",
                util::short(path),
                human(*bytes),
                "64 MB"
            ),
            reversible: false,
            needs_admin: false,
        });
        item = item.hint("逐个删，别批量。列表里的每个目录都可能是你正在改的项目，删了要重装依赖。");
    }
    vec![item]
}

fn cache_item(id: &str, name: &str, paths: &[&str], risk: Risk, budget: &mut Budget) -> Item {
    let mut found = Vec::new();
    let mut total = 0u64;
    for raw in paths {
        let path = PathBuf::from(util::expand_env(raw));
        if !is_dir(&path) {
            continue;
        }
        let size = size_within(&path, 700, budget);
        total += size.bytes;
        found.push((path, size.bytes, size.files));
    }
    let mut item = Item::new(
        id,
        name,
        risk,
        if total >= 1024 * 1024 * 1024 { Status::Warn } else { Status::Ok },
        if found.is_empty() {
            "未发现缓存目录".to_string()
        } else {
            format!("合计 {}", human(total))
        },
        paths.join(" / "),
    );
    for (path, bytes, files) in &found {
        item = item.ev("dir", util::short(path), format!("bytes={bytes} files={files}"));
    }
    if let Some((path, bytes, _)) = found.first() {
        item = item.fix(Fix {
            kind: "delete_dir".into(),
            target: util::short(path),
            impact: format!("删除 {}（{}）。这是下载缓存，删掉后下一次装包会重新下载；不影响已装好的环境。", util::short(path), human(*bytes)),
            reversible: false,
            needs_admin: false,
        });
    }
    item
}

fn pip_cache(budget: &mut Budget) -> Vec<Item> {
    vec![cache_item(
        "dev.cache_pip",
        "pip 缓存",
        &["%LOCALAPPDATA%\\pip\\cache", "%APPDATA%\\pip\\cache"],
        Risk::Safe,
        budget,
    )]
}

fn npm_cache(budget: &mut Budget) -> Vec<Item> {
    vec![cache_item(
        "dev.cache_npm",
        "npm 缓存",
        &["%LOCALAPPDATA%\\npm-cache", "%APPDATA%\\npm-cache"],
        Risk::Safe,
        budget,
    )]
}

fn cargo_cache(budget: &mut Budget) -> Vec<Item> {
    vec![cache_item(
        "dev.cache_cargo",
        "cargo registry 缓存",
        &["%USERPROFILE%\\.cargo\\registry", "%USERPROFILE%\\.cargo\\git"],
        Risk::Confirm,
        budget,
    )]
}

fn docker(budget: &mut Budget) -> Vec<Item> {
    let candidates = [
        "%LOCALAPPDATA%\\Docker\\wsl",
        "%LOCALAPPDATA%\\Docker\\Docker\\caches",
        "%PROGRAMDATA%\\DockerDesktop",
        "%USERPROFILE%\\.docker",
    ];
    let mut total = 0u64;
    let mut item = Item::new(
        "dev.docker",
        "Docker 占用",
        Risk::Confirm,
        Status::Ok,
        String::new(),
        candidates.join(" / "),
    );
    let mut any = false;
    for raw in candidates {
        let path = PathBuf::from(util::expand_env(raw));
        if !is_dir(&path) {
            continue;
        }
        any = true;
        let size = size_within(&path, 700, budget);
        total += size.bytes;
        item = item.ev("dir", util::short(&path), format!("bytes={} files={}", size.bytes, size.files));
        // 镜像盘单独点名，它才是大头
        let vhdx = path.join("data").join("ext4.vhdx");
        if vhdx.exists() {
            let bytes = std::fs::metadata(util::long_path(&vhdx)).map(|m| m.len()).unwrap_or(0);
            item = item.ev("file", util::short(&vhdx), format!("bytes={bytes}"));
        }
    }
    if !any {
        item.detail = "未发现 Docker 数据目录".into();
        return vec![item];
    }
    item.detail = format!("合计 {}", human(total));
    item.status = if total >= 5 * 1024 * 1024 * 1024 { Status::Warn } else { Status::Ok };
    item = item.fix(Fix {
        kind: "manual".into(),
        target: "docker system prune（需要 Docker 在跑）".into(),
        impact: format!("清未使用镜像/容器可腾出空间，合计占用 {}。prune 会删掉未运行的容器与未使用的镜像层，不可恢复；正在用的镜像不受影响。", human(total)),
        reversible: false,
        needs_admin: false,
    });
    vec![item]
}

fn jdk_python() -> Vec<Item> {
    let jdk_roots = [
        "%PROGRAMFILES%\\Java",
        "%PROGRAMFILES%\\Eclipse Adoptium",
        "%PROGRAMFILES%\\Microsoft",
        "%PROGRAMFILES(X86)%\\Java",
        "%LOCALAPPDATA%\\Programs\\Eclipse Adoptium",
    ];
    let python_roots = [
        "%LOCALAPPDATA%\\Programs\\Python",
        "%PROGRAMFILES%\\Python311",
        "%PROGRAMFILES%\\Python312",
        "%PROGRAMFILES%\\Python313",
        "%PROGRAMFILES%\\Python310",
    ];
    let mut jdks = Vec::new();
    for raw in jdk_roots {
        let path = PathBuf::from(util::expand_env(raw));
        if !is_dir(&path) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(util::long_path(&path)) else { continue };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let lower = name.to_lowercase();
            if !entry.path().is_dir() {
                continue;
            }
            if lower.contains("jdk") || lower.contains("java") || lower.starts_with("jre")
                || lower.contains("temurin") || lower.contains("openjdk")
            {
                jdks.push(entry.path());
            }
        }
    }
    let mut pythons = Vec::new();
    for raw in python_roots {
        let path = PathBuf::from(util::expand_env(raw));
        if is_dir(&path) {
            pythons.push(path);
            continue;
        }
        if !is_dir(&path) {
            continue;
        }
    }
    if let Ok(entries) = std::fs::read_dir(util::long_path(&PathBuf::from(util::expand_env("%PROGRAMFILES%")))) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_uppercase();
            if name.starts_with("PYTHON") && entry.path().is_dir() {
                pythons.push(entry.path());
            }
        }
    }
    let mut out = Vec::new();
    let mut item = Item::new(
        "dev.jdk",
        "JDK 多版本",
        Risk::Safe,
        if jdks.len() >= 2 { Status::Warn } else { Status::Ok },
        format!("本机 JDK 目录 {} 个", jdks.len()),
        "Program Files\\Java 等常见根目录",
    );
    for path in &jdks {
        item = item.ev("dir", util::short(path), "candidate=1");
    }
    if jdks.is_empty() {
        // 0 个也要有出处：写清楚查了哪些根，别让人只能信「没找到」三个字
        item = item.ev(
            "dir",
            "%PROGRAMFILES%\\Java、%PROGRAMFILES%\\Eclipse Adoptium、%PROGRAMFILES%\\Microsoft、%PROGRAMFILES(X86)%\\Java、%LOCALAPPDATA%\\Programs\\Eclipse Adoptium",
            "checked_roots=5 found=0",
        );
    }
    if jdks.len() >= 2 {
        item = item.hint("多个 JDK 本身正常（项目各用各的）。删旧版前确认 IDEA/构建脚本里没引用它；程序不代删。");
    }
    out.push(item);

    let mut item = Item::new(
        "dev.python",
        "Python 多版本",
        Risk::Safe,
        if pythons.len() >= 2 { Status::Warn } else { Status::Ok },
        format!("本机 Python 目录 {} 个", pythons.len()),
        "%LOCALAPPDATA%\\Programs\\Python 等常见根目录",
    );
    for path in &pythons {
        item = item.ev("dir", util::short(path), "candidate=1");
    }
    if pythons.len() >= 2 {
        item = item.hint("多版本共存常见；virtualenv 与 PATH 里哪一个是默认，程序不去改。");
    }
    out.push(item);
    out
}

