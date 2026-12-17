// 体检总装：按模块取数，按风险排序输出。
// 预算按模块分开给——一个模块慢不能拖死其他模块；单个目录另有独立上限（见 util::size_of）。
// 被预算截断的模块要单独列出来：报「truncated=true」而不说哪块被截，等于让人拿半份数据当全量。

use super::model::{Item, Risk, Status};
use super::util::Budget;

pub mod apps;
pub mod browser;
pub mod comm;
pub mod dev;
pub mod disk;

pub struct Outcome {
    pub items: Vec<Item>,
    pub truncated: bool,
    pub millis: u128,
    /// 每模块耗时，导出里能看到「哪一块慢」
    pub phases: Vec<(&'static str, u128)>,
    /// 实际被预算截断的模块名
    pub cut: Vec<&'static str>,
}

// 各模块预算：取「正常机器上够用、异常机器上不失控」的中间值。
// disk 最慢是因为回收站要逐卷枚举（几十万条目），其余按各自目录规模给。
// apps 给到 24 s 是因为计划任务必须借 schtasks 枚举：本机 257 个任务 /V 实测
// 15.8 s，且普通账户读不了 System32\Tasks 与 TaskCache（都被拒），没有更便宜的
// 路。这块结果单独缓存 10 分钟（cache/tasks.json），第二轮扫描就不再付这笔钱。
const DISK_MS: u64 = 20_000;
const APPS_MS: u64 = 24_000;
const BROWSER_MS: u64 = 10_000;
const COMM_MS: u64 = 8_000;
const DEV_MS: u64 = 12_000;

// ── 扫描进度：让界面说得出「正在扫哪一块、第几块、用了多久」 ──
// 只给界面读，不参与计算；用 static 是为了不改各模块的函数签名（它们是纯函数，
// 不该为了显示进度而多穿一个参数）。
pub const PHASES: [&str; 5] = ["磁盘", "软件", "浏览器", "通信", "开发"];

const SLOW_NOTE: [&str; 5] = [
    "回收站要逐卷枚举，条目多的时候这一步最慢",
    "计划任务靠 schtasks 枚举，任务多的机器要十几秒",
    "多个浏览器 Profile 逐个读，配置目录大的机器慢",
    "读各通信软件的数据目录，缓存大的机器慢",
    "node_modules 层级深，目录多的时候逐层走",
];

static P_DONE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static P_TOTAL: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static P_START: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
static P_PHASE_AT: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

fn p_begin(total: usize) {
    P_DONE.store(0, std::sync::atomic::Ordering::SeqCst);
    P_TOTAL.store(total, std::sync::atomic::Ordering::SeqCst);
    *P_START.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::time::Instant::now());
    *P_PHASE_AT.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::time::Instant::now());
}

fn p_end() {
    P_TOTAL.store(0, std::sync::atomic::Ordering::SeqCst);
    *P_START.lock().unwrap_or_else(|e| e.into_inner()) = None;
    *P_PHASE_AT.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// 界面每 250 ms 取一次。None 表示没在扫。
/// 文案只讲事实：第几块、已用几秒；慢的时候补一句「慢在哪」，
/// 不写「请稍候」这种等于没说的话。
pub fn progress_text() -> Option<String> {
    let total = P_TOTAL.load(std::sync::atomic::Ordering::SeqCst);
    if total == 0 {
        return None;
    }
    let done = P_DONE.load(std::sync::atomic::Ordering::SeqCst);
    let start = P_START.lock().unwrap_or_else(|e| e.into_inner()).unwrap_or_else(std::time::Instant::now);
    let at = P_PHASE_AT.lock().unwrap_or_else(|e| e.into_inner()).unwrap_or(start);
    let elapsed = start.elapsed().as_secs_f32();
    let here = at.elapsed().as_secs_f32();
    let idx = done.min(total - 1);
    let name = PHASES.get(idx).copied().unwrap_or("收尾");
    let mut text = format!(
        "正在扫 {name} · 第 {}/{total} 块 · 已用 {:.1} 秒",
        idx + 1,
        elapsed
    );
    if here > 3.0 {
        text.push_str("　（这一步慢：");
        text.push_str(SLOW_NOTE.get(idx).copied().unwrap_or("读取条目多"));
        text.push_str("）");
    }
    Some(text)
}

/// 进度比例，0–1；界面用来画那条墨线
pub fn progress_ratio() -> f32 {
    let total = P_TOTAL.load(std::sync::atomic::Ordering::SeqCst);
    if total == 0 {
        return 0.0;
    }
    let done = P_DONE.load(std::sync::atomic::Ordering::SeqCst);
    (done as f32 / total as f32).clamp(0.0, 1.0)
}

/// 扫描中途 panic（某模块读注册表炸了）也要把进度清掉，
/// 否则界面会永远停在「正在扫 开发」那一行。
struct PGuard;
impl Drop for PGuard {
    fn drop(&mut self) {
        p_end();
    }
}

pub fn all(_budget_ms: u64, fresh: bool) -> Outcome {
    let started = std::time::Instant::now();
    let mut items = Vec::new();
    let mut phases = Vec::new();
    let mut cut: Vec<&'static str> = Vec::new();

    // apps 需要把 fresh 传下去（计划任务那份结果单独缓存 10 分钟，
    // --health --fresh 必须能强制重查），所以不能和其余模块共用同一个函数指针数组。
    p_begin(5);
    let _guard = PGuard;
    for (name, ms) in [
        ("disk", DISK_MS),
        ("apps", APPS_MS),
        ("browser", BROWSER_MS),
        ("comm", COMM_MS),
        ("dev", DEV_MS),
    ] {
        *P_PHASE_AT.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::time::Instant::now());
        let t0 = std::time::Instant::now();
        let mut budget = Budget::new(ms);
        let got = match name {
            "disk" => disk::run(&mut budget),
            "apps" => apps::run(&mut budget, fresh),
            "browser" => browser::run(&mut budget),
            "comm" => comm::run(&mut budget),
            _ => dev::run(&mut budget),
        };
        items.extend(got);
        if budget.truncated {
            cut.push(name);
        }
        phases.push((name, t0.elapsed().as_millis()));
        P_DONE.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
    p_end();

    // id 是外部引用的键（导出、修复、UI 选中都靠它），必须唯一。
    // 各模块内部要保证不重复（注册表 32/64 视图、同一目录从两个来源枚举都是坑），
    // 这里再兜一次底：保留第一次出现的项，后面的丢弃。
    {
        let mut seen = std::collections::BTreeSet::new();
        items.retain(|item| seen.insert(item.id.clone()));
    }

    let truncated = !cut.is_empty();
    let mut note = Item::new(
        "scan.budget",
        "扫描覆盖度（哪些模块被时间预算截断）",
        Risk::Safe,
        if truncated { Status::Warn } else { Status::Ok },
        if truncated {
            format!("{} 个模块触到时间上限，相关体积/条目数只是下限：{}", cut.len(), cut.join(" / "))
        } else {
            "所有模块都在预算内跑完，数值是完整值".to_string()
        },
        "内置预算（非全盘索引）",
    );
    for (name, ms) in &phases {
        note = note.ev("phase", *name, format!("{ms} ms"));
    }
    note = note.ev(
        "phase",
        "total",
        format!("{} ms（{} 个检查项）", started.elapsed().as_millis(), items.len() + 1),
    );
    note = note.hint("被截断的项显示的是「至少这么多」，要精确值用 --health --fresh 单项复查，或直接看 evidence 里的 truncated=false。");
    items.insert(0, note);

    Outcome {
        items,
        truncated,
        millis: started.elapsed().as_millis(),
        phases,
        cut,
    }
}

/// 给导出用的可读预算表
pub fn budget_table() -> String {
    format!(
        "disk {}s / apps {}s / browser {}s / comm {}s / dev {}s",
        DISK_MS / 1000,
        APPS_MS / 1000,
        BROWSER_MS / 1000,
        COMM_MS / 1000,
        DEV_MS / 1000
    )
}
