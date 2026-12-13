use std::collections::HashMap;
use std::path::Path;

use crate::file_cleanup::{CleanupPlan, FileFilter};

// ─── INI Parsing ───

#[allow(dead_code)]
struct Entry {
    name: String,
    /// CCleaner 的 LangSecRef 大类编号（3021 浏览器 / 3022 应用 / 3023 工具 / 3024 Windows / 3025 其他）。
    /// 2,175 条有它；剩下 1,539 条只有 Section。
    lang_sec: Option<u32>,
    /// 较新格式的分类名（如 "Google Chrome Web Browser"、"Games"），1,539 条有它。
    section: Option<String>,
    detects: Vec<String>,            // registry keys that must exist
    detect_files: Vec<String>,       // files/folders that must exist
    file_keys: Vec<String>,          // "path|pattern|options"
    reg_keys: Vec<(String, String)>, // (key, value_name)
}

/// Parse winapp2.ini into entries. Returns entries whose Detect conditions pass.
fn parse_and_detect(ini_content: &str) -> Vec<Entry> {
    parse_all(ini_content).into_iter().filter(detect).collect()
}

/// 只解析、不做 Detect 过滤。分组报告需要知道「库里一共有多少条」，而不是「本机命中多少条」。
fn parse_all(ini_content: &str) -> Vec<Entry> {
    let mut entries: Vec<Entry> = Vec::new();
    let mut current: Option<Entry> = None;

    for line in ini_content.lines() {
        let trimmed = line.trim();

        // Skip comments and blanks
        if trimmed.is_empty() || trimmed.starts_with(';') {
            continue;
        }

        // Section header: [App Name *]
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            // Save previous entry
            if let Some(entry) = current.take() {
                entries.push(entry);
            }
            let name = &trimmed[1..trimmed.len() - 1];
            current = Some(Entry {
                name: name.to_string(),
                lang_sec: None,
                section: None,
                detects: Vec::new(),
                detect_files: Vec::new(),
                file_keys: Vec::new(),
                reg_keys: Vec::new(),
            });
            continue;
        }

        // Key=Value within a section
        if let Some(ref mut entry) = current {
            if let Some((key, value)) = trimmed.split_once('=') {
                let key = key.trim();
                let value = value.trim();

                if key.starts_with("DetectFile") {
                    entry.detect_files.push(expand_env(value));
                } else if key.starts_with("Detect") && !key.starts_with("DetectOS") {
                    entry.detects.push(value.to_string());
                } else if key.starts_with("FileKey") {
                    entry.file_keys.push(value.to_string());
                } else if key.starts_with("RegKey") {
                    if let Some((k, v)) = value.split_once('|') {
                        entry.reg_keys.push((k.to_string(), v.to_string()));
                    } else {
                        entry.reg_keys.push((value.to_string(), String::new()));
                    }
                } else if key == "LangSecRef" {
                    entry.lang_sec = value.parse().ok();
                } else if key == "Section" {
                    entry.section = Some(value.to_string());
                }
            }
        }
    }

    // Don't forget the last entry
    if let Some(entry) = current.take() {
        entries.push(entry);
    }

    entries
}

// ─── Environment variable expansion ───

/// 大小写不敏感地展开 CCleaner 的变量。
/// 原来只认 9 个驼峰写法，`%ProgramFiles(x86)%`、`%Public%` 这类一律原样留着，
/// 于是 DetectFile 永远判「不存在」，规则被静默丢掉。
fn expand_env(s: &str) -> String {
    const MAP: [(&str, &str); 18] = [
        ("%localappdatalow%", "LOCALAPPDATA"),
        ("%localappdata%", "LOCALAPPDATA"),
        ("%appdata%", "APPDATA"),
        ("%commonprogramfiles(x86)%", "CommonProgramFiles(x86)"),
        ("%commonprogramfiles%", "CommonProgramFiles"),
        ("%programfiles(x86)%", "ProgramFiles(x86)"),
        ("%programfiles%", "ProgramFiles"),
        ("%commonappdata%", "ProgramData"),
        ("%allusersprofile%", "ProgramData"),
        ("%programdata%", "ProgramData"),
        ("%windir%", "SystemRoot"),
        ("%systemroot%", "SystemRoot"),
        ("%systemdrive%", "SystemDrive"),
        ("%userprofile%", "USERPROFILE"),
        ("%public%", "PUBLIC"),
        ("%temp%", "TEMP"),
        ("%tmp%", "TMP"),
        ("%documents%", "USERPROFILE"),
    ];
    let mut out = s.to_string();
    for (placeholder, env_var) in MAP {
        loop {
            let lower = out.to_ascii_lowercase();
            let Some(pos) = lower.find(placeholder) else {
                break;
            };
            let value = std::env::var(env_var).unwrap_or_default();
            let replacement = if placeholder == "%documents%" {
                format!("{value}\\Documents")
            } else {
                value
            };
            out.replace_range(pos..pos + placeholder.len(), &replacement);
            if replacement.is_empty() {
                break;
            }
        }
    }
    out
}

// ─── Detection ───

fn detect(entry: &Entry) -> bool {
    if entry.detects.is_empty() && entry.detect_files.is_empty() {
        return false; // no detection = skip (avoids false positives)
    }

    // Winapp2/CCleaner 的语义是「任一 Detect 条件成立即认为本机装了它」，不是全部成立。
    // 之前的实现用了 AND：3,714 条里只有 91 条通过（2.4%），大量已装软件的规则被饿死。
    // 改成 OR 不会误删——真正的护栏在 add_rule 里（目录不存在、或落在保护区，一律不挂）。
    for reg_key in &entry.detects {
        if reg_exists(reg_key) {
            return true;
        }
    }
    for file_path in &entry.detect_files {
        if detect_file_exists(file_path) {
            return true;
        }
    }
    false
}

/// DetectFile 的路径里经常带通配符（`%LocalAppData%\Packages\*.LibreWolf_*`、
/// `%LocalAppData%\Microsoft\Edge*`）。`Path::exists()` 对带 `*` 的串永远返回 false，
/// 于是这些条目在本机一直被判定「没装」。
/// 只处理「通配符出现在最后一段」这种写法；父目录也带星就放弃——宁可漏，不可错。
fn detect_file_exists(value: &str) -> bool {
    let path = Path::new(value);
    if !value.contains('*') && !value.contains('?') {
        return path.exists();
    }
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let Some(parent) = path.parent() else {
        return false;
    };
    if parent.to_string_lossy().contains('*') {
        return false;
    }
    let Ok(entries) = std::fs::read_dir(parent) else {
        return false;
    };
    for entry in entries.flatten() {
        if wildmatch(&entry.file_name().to_string_lossy(), name) {
            return true;
        }
    }
    false
}

fn reg_exists(key: &str) -> bool {
    let hkey = match key {
        k if k.starts_with("HKCU\\") => (winreg::enums::HKEY_CURRENT_USER, &k[5..]),
        k if k.starts_with("HKLM\\") => (winreg::enums::HKEY_LOCAL_MACHINE, &k[5..]),
        k if k.starts_with("HKU\\") => {
            // HKU detection is rare; skip for now
            return false;
        }
        _ => return false,
    };

    winreg::RegKey::predef(hkey.0).open_subkey(hkey.1).is_ok()
}

// ─── Execution ───

fn add_file_key(raw: &str, plan: &mut CleanupPlan) {
    let mut parts = raw.splitn(3, '|');
    let (Some(base), Some(pattern)) = (parts.next(), parts.next()) else {
        return;
    };
    let options = parts.next().unwrap_or("");
    let recurse = options.contains("RECURSE");
    let remove_self = options.contains("REMOVESELF");
    let base = expand_env(base);
    let base = Path::new(&base);
    if pattern == "*" && recurse {
        plan.add_rule(
            base,
            FileFilter::Pattern("*".into()),
            true,
            true,
            remove_self,
        );
    } else {
        plan.add_rule(
            base,
            FileFilter::Pattern(pattern.into()),
            recurse,
            false,
            remove_self,
        );
    }
}

/// Simple wildcard match: supports * and ?
pub(crate) fn wildmatch(name: &str, pattern: &str) -> bool {
    let name = name.to_lowercase();
    let pattern = pattern.to_lowercase();

    // Fast path: exact match or single *
    if pattern == "*" || pattern == "*.*" {
        return true;
    }

    // Multiple semicolon-separated patterns
    for pat in pattern.split(';') {
        let pat = pat.trim();
        if pat.is_empty() {
            continue;
        }
        if wildmatch_single(&name, pat) {
            return true;
        }
    }
    false
}

fn wildmatch_single(name: &str, pattern: &str) -> bool {
    let n: Vec<char> = name.chars().collect();
    let p: Vec<char> = pattern.chars().collect();
    let mut dp = vec![vec![false; p.len() + 1]; n.len() + 1];
    dp[0][0] = true;

    for j in 1..=p.len() {
        if p[j - 1] == '*' {
            dp[0][j] = dp[0][j - 1];
        }
    }

    for i in 1..=n.len() {
        for j in 1..=p.len() {
            if p[j - 1] == '*' {
                dp[i][j] = dp[i - 1][j] || dp[i][j - 1];
            } else if p[j - 1] == '?' || p[j - 1] == n[i - 1] {
                dp[i][j] = dp[i - 1][j - 1];
            }
        }
    }

    dp[n.len()][p.len()]
}

fn exec_reg_key(key: &str, value: &str) {
    let hkey = if key.starts_with("HKCU\\") {
        (winreg::enums::HKEY_CURRENT_USER, &key[5..])
    } else if key.starts_with("HKLM\\") {
        (winreg::enums::HKEY_LOCAL_MACHINE, &key[5..])
    } else {
        return;
    };

    if let Ok(k) = winreg::RegKey::predef(hkey.0).open_subkey_with_flags(
        hkey.1,
        winreg::enums::KEY_SET_VALUE | winreg::enums::KEY_QUERY_VALUE,
    ) {
        if value.is_empty() {
            // Delete the entire subkey
            let _ = winreg::RegKey::predef(hkey.0).delete_subkey_all(hkey.1);
        } else {
            let _ = k.delete_value(value);
        }
    }
}

// ─── Public API ───

const WINAPP2_INI: &str = include_str!("../resources/Winapp2.ini");

/// Add detected file rules before the shared cleanup traversal starts.
pub(crate) fn append_file_rules(plan: &mut CleanupPlan) -> Vec<(String, String)> {
    append_file_rules_group(plan, None)
}

/// 只挂五大类里的一类（`None` = 全类）。规则库是一个 1.4 MB 的 INI，
/// 每类各解一次是这一步唯一的成本；界面按类勾选时必须能只挂一类。
pub(crate) fn append_file_rules_group(
    plan: &mut CleanupPlan,
    group: Option<usize>,
) -> Vec<(String, String)> {
    let mut registry_keys = Vec::new();
    for entry in parse_and_detect(WINAPP2_INI) {
        if let Some(want) = group {
            if group_of(&entry) != want {
                continue;
            }
        }
        for key in &entry.file_keys {
            add_file_key(key, plan);
        }
        registry_keys.extend(entry.reg_keys);
    }
    registry_keys
}

pub(crate) fn clean_registry_keys(keys: &[(String, String)]) {
    for (key, value) in keys {
        exec_reg_key(key, value);
    }
}

// ─── 分类与风险（分组报告） ───
//
// 这份规则库原本被压成「一个 Winapp2 选项」，3,714 个应用的 11,057 条规则在界面上
// 只有一行，用户看不出哪一块是浏览器缓存、哪一块是游戏存档。这里把 CCleaner 的两套
// 分类字段（LangSecRef 与 Section）还原成五个大类，并给每条规则判一个风险级。

/// 五个大类，顺序即界面 tab 顺序。
pub(crate) const GROUP_NAMES: [&str; 5] = ["Windows", "浏览器", "应用", "工具", "其他"];

fn group_of(entry: &Entry) -> usize {
    match entry.lang_sec {
        Some(3024) => 0,
        Some(3021) => 1,
        Some(3022) => 2,
        Some(3023) => 3,
        Some(3025) => 4,
        // 没有 LangSecRef 的 1,539 条只能看 Section：含 Browser 的归浏览器，其余（Games 等）归应用。
        _ => {
            let section = entry.section.as_deref().unwrap_or("");
            if section.contains("Browser") {
                1
            } else {
                2
            }
        }
    }
}

/// 0 安全（可重建）/ 1 可选 / 2 慎用（可能是排查依据）。
/// 判据只看路径形态，不看应用名——应用名不能说明删掉会不会出事。
fn rule_tier(key: &str) -> u8 {
    let base = key.split('|').next().unwrap_or(key).to_ascii_lowercase();
    const SAFE: [&str; 13] = [
        "\\cache",
        "\\temp",
        "\\tmp",
        "\\crashdumps",
        "\\prefetch",
        "\\thumbcache",
        "\\inetcache",
        "\\d3dscache",
        "\\shadercache",
        "\\webcache",
        "\\code cache",
        "\\gpucache",
        "\\$patchcache$",
    ];
    if SAFE.iter().any(|marker| base.contains(marker)) {
        return 0;
    }
    const CAUTION: [&str; 8] = [
        "\\logs",
        "\\log",
        "history",
        "report",
        "\\dump",
        "\\wer",
        "\\backup",
        "\\journal",
    ];
    if CAUTION.iter().any(|marker| base.contains(marker)) {
        return 2;
    }
    1
}

pub(crate) struct CategoryStat {
    pub group: usize,
    pub name: &'static str,
    /// 规则库里该类的条目总数（不论本机是否装了）。
    pub entries: usize,
    /// Detect 条件在本机成立、真正会被挂上计划的条目数。
    pub detected: usize,
    /// 该类 FileKey 条数。
    pub rules: usize,
    /// 真正挂上计划的规则数（目录存在且不在保护区）。这才是「能清」的部分。
    pub usable: usize,
    /// measure 出来的可清字节（未量时为 0）。
    pub bytes: u64,
    /// 按风险分的规则条数：[安全, 可选, 慎用]。取最大值会让整类都变「慎用」，
    /// 只要有一条日志规则就把一整个类染红，那个数字没有信息量。
    pub tier_counts: [usize; 3],
}

/// 按五类聚合。`score_bytes` 为真时逐类建计划并 measure，慢；否则只数条数，毫秒级。
pub(crate) fn report(score_bytes: bool, budget_per_group: std::time::Duration) -> Vec<CategoryStat> {
    let all = parse_all(WINAPP2_INI);
    let mut out = Vec::with_capacity(GROUP_NAMES.len());
    for (group, name) in GROUP_NAMES.iter().enumerate() {
        let mut entries = 0usize;
        let mut detected = 0usize;
        let mut rules = 0usize;
        let mut tier_counts = [0usize; 3];
        let mut plan = CleanupPlan::default();
        for entry in all.iter().filter(|entry| group_of(entry) == group) {
            entries += 1;
            if !detect(entry) {
                continue;
            }
            detected += 1;
            for key in &entry.file_keys {
                rules += 1;
                tier_counts[rule_tier(key) as usize] += 1;
                // 总是挂上：add_rule 内部会 stat + canonicalize，不存在的根直接丢弃，
                // 于是 usable 反映的是「本机真能清多少条」，而不是「库里写了多少条」。
                add_file_key(key, &mut plan);
            }
        }
        let bytes = if score_bytes && rules > 0 {
            plan.measure_within(budget_per_group)
        } else {
            0
        };
        out.push(CategoryStat {
            group,
            name,
            entries,
            detected,
            rules,
            usable: plan.rule_count(),
            bytes,
            tier_counts,
        });
    }
    out
}

pub(crate) fn risk_label(tier: u8) -> &'static str {
    match tier {
        0 => "安全",
        1 => "可选",
        _ => "慎用",
    }
}