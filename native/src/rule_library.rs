//! Cached application cleaning model. Filtering and selection never perform disk I/O.
use super::*;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::OnceLock;
static PATHS: Mutex<Vec<custom_paths::CustomPath>> = Mutex::new(Vec::new());
static ITEMS: OnceLock<Vec<Item>> = OnceLock::new();
static BUILTINS: OnceLock<Vec<apps::CacheGroup>> = OnceLock::new();
static READY: AtomicBool = AtomicBool::new(false);
static INVALIDATED: AtomicBool = AtomicBool::new(false);
static REFRESH_PENDING: AtomicBool = AtomicBool::new(false);
static MEASURED_AT: Mutex<Option<Instant>> = Mutex::new(None);
static MEASUREMENT_GATE: Mutex<()> = Mutex::new(());
static CANCEL: OnceLock<Arc<AtomicBool>> = OnceLock::new();
static RUN_PROGRESS: Mutex<Option<Arc<progress::Progress>>> = Mutex::new(None);
static SCAN_NOTE: Mutex<String> = Mutex::new(String::new());
static OWNER_INDEX: Mutex<Option<Arc<OwnerIndex>>> = Mutex::new(None);
#[derive(Default)]
struct OwnerIndex {
    bytes: Vec<u64>,
    by_owner: HashMap<u64, Vec<usize>>,
}
impl OwnerIndex {
    fn from_sets(sets: &HashMap<Vec<u64>, u64>) -> Self {
        let mut index = Self::default();
        index.bytes.reserve(sets.len());
        for (owners, bytes) in sets {
            let bucket = index.bytes.len();
            index.bytes.push(*bytes);
            for owner in owners {
                index.by_owner.entry(*owner).or_default().push(bucket);
            }
        }
        index
    }
    fn union<'a>(&self, owners: impl Iterator<Item = &'a u64>) -> u64 {
        let mut seen = vec![false; self.bytes.len()];
        let mut total = 0u64;
        for owner in owners {
            if let Some(buckets) = self.by_owner.get(owner) {
                for &bucket in buckets {
                    if !seen[bucket] {
                        seen[bucket] = true;
                        total = total.saturating_add(self.bytes[bucket]);
                    }
                }
            }
        }
        total
    }
}
#[derive(Clone, Copy)]
enum Source {
    Rule(u64),
    Ai(usize),
    BuiltIn(usize),
    Evidence,
}
struct Item {
    source: Source,
    owner: u64,
    id: String,
    app: String,
    purpose: String,
    title: String,
    note: String,
    impact: String,
    details: String,
    search: String,
    category: i32,
    tier: i32,
    disabled: bool,
    installation: String,
}
#[derive(Default)]
struct View {
    closed: HashSet<String>,
    search: String,
    active_app: String,
    model: Option<Rc<VecModel<RuleRow>>>,
    apps_model: Option<Rc<VecModel<RuleRow>>>,
    review_model: Option<Rc<VecModel<RuleRow>>>,
    timer: slint::Timer,
    expiry: slint::Timer,
    order: Vec<String>,
    order_key: String,
    extras: (u64, i32, bool),
}
thread_local! { static VIEW: RefCell<View> = RefCell::new(View::default()); }
pub(crate) fn cached_paths() -> Vec<custom_paths::CustomPath> {
    PATHS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}
pub(crate) fn reload_paths() {
    let paths = custom_paths::load();
    *PATHS.lock().unwrap_or_else(|e| e.into_inner()) = paths;
}
pub(crate) fn cancel_flag() -> Arc<AtomicBool> {
    CANCEL
        .get_or_init(|| Arc::new(AtomicBool::new(false)))
        .clone()
}
pub(crate) fn set_progress(p: Option<Arc<progress::Progress>>) {
    *RUN_PROGRESS.lock().unwrap_or_else(|e| e.into_inner()) = p;
}
pub(crate) fn clear_aggregate() {
    *OWNER_INDEX.lock().unwrap_or_else(|e| e.into_inner()) = None;
}
pub(crate) fn clear_timestamp() {
    INVALIDATED.store(false, Ordering::Relaxed);
    *MEASURED_AT.lock().unwrap_or_else(|e| e.into_inner()) = None;
}
pub(crate) fn mark_measured() {
    let _guard = MEASUREMENT_GATE.lock().unwrap_or_else(|e| e.into_inner());
    if INVALIDATED.load(Ordering::Relaxed) {
        discard_sizes();
    } else {
        *MEASURED_AT.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    }
}
fn discard_sizes() {
    *MEASURED_AT.lock().unwrap_or_else(|e| e.into_inner()) = None;
    ZIDU_MEASURED.store(false, Ordering::Relaxed);
    ZIDU_RULE_SCAN_COMPLETE.store(false, Ordering::Relaxed);
    zidu_rule_sizes().lock().unwrap_or_else(|e| e.into_inner()).clear();
    clear_aggregate();
    zidu_sizes().lock().unwrap_or_else(|e| e.into_inner()).clear();
    for tool in zidu_tools_state().lock().unwrap_or_else(|e| e.into_inner()).iter_mut() {
        tool.bytes = 0;
    }
}
pub(crate) fn invalidate_measurement() {
    let _guard = MEASUREMENT_GATE.lock().unwrap_or_else(|e| e.into_inner());
    INVALIDATED.store(true, Ordering::Relaxed);
    cancel_flag().store(true, Ordering::Relaxed);
    discard_sizes();
}
fn items() -> &'static [Item] {
    ITEMS.get().map(Vec::as_slice).unwrap_or(&[])
}
fn installed_label(app: &str, inventory: &app_inventory::Inventory) -> String {
    if inventory.names.contains(&app_inventory::normalize(app)) {
        "有安装记录 · 使用时间未知".into()
    } else {
        "检测到规则范围 · 安装/使用状态未知".into()
    }
}
fn make_items(tools: &[ai_tools::Tool], inventory: &app_inventory::Inventory) -> Vec<Item> {
    let mut out: Vec<_> = winapp2::cached_catalog()
        .iter()
        .map(|info| Item {
            source: Source::Rule(info.id),
            owner: info.id,
            id: option_id(CleanOption::Winapp2Item(info.id)),
            app: info.presentation.app.clone(),
            title: info.presentation.title.clone(),
            purpose: info.presentation.purpose.into(),
            note: info.presentation.summary.into(),
            impact: info.presentation.impact.into(),
            details: info.scope.clone(),
            search: info.search.clone(),
            category: info.group as i32 + 1,
            tier: info.tier as i32,
            disabled: !info.enabled,
            installation: installed_label(&info.presentation.app, inventory),
        })
        .collect();
    let mut owners: HashSet<_> = out.iter().map(|i| i.owner).collect();
    for tool in tools {
        // Measurement ownership is session-local; selection uses the stable source/name key.
        let mut owner = u64::MAX - tool.id as u64;
        while !owners.insert(owner) {
            owner = owner.wrapping_sub(1);
        }
        let scope = tool
            .dirs
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join("\n");
        out.push(Item { source: Source::Ai(tool.id), owner, id: format!("ai:{}", tool.name.to_lowercase()),
            app: tool.name.into(), title: "应用缓存与日志".into(), purpose: "缓存与诊断".into(),
            note: tool.note.into(), impact: "缓存可能重新生成；日志清理后无法用于排查旧问题。".into(),
            details: format!("来源：内置 AI 应用规则\n清理目录及其内容：\n{scope}\n不把未列出的会话、项目及模型目录纳入本项。日志不保证可再生。"),
            search: format!("{} ai 缓存 日志 {}", tool.name, tool.note).to_lowercase(), category: 6,
            tier: 1, disabled: false, installation: installed_label(tool.name, inventory), });
    }
    for (index, group) in BUILTINS.get().into_iter().flatten().enumerate() {
        let mut owner = u64::MAX - 10000 - index as u64;
        while !owners.insert(owner) {
            owner = owner.wrapping_sub(1);
        }
        let scope = group
            .dirs
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join("\n");
        let browser = [
            "Google Chrome",
            "Microsoft Edge",
            "Brave",
            "Vivaldi",
            "360Chrome",
            "360ChromeX",
            "QQBrowser",
            "SogouExplorer",
            "Yandex",
            "Chromium",
            "Opera",
            "Opera GX",
            "Mozilla Firefox",
        ]
        .contains(&group.name);
        out.push(Item { source: Source::BuiltIn(index), owner, id: format!("builtin:cache:{}",group.name),
            app:group.name.into(),title:"可再生成的缓存".into(),purpose:"缓存与临时文件".into(),
            note:"仅处理内置定义列出的缓存目录。".into(),impact:"下次使用可能重新下载或生成缓存，首次加载可能变慢。".into(),
            details:format!("来源：正式桌面清理器的应用/浏览器缓存定义\n目录及其内容：\n{scope}\n不包含其他应用数据目录，不包含账号、浏览历史、下载文件或网站离线存储。"),
            search:format!("{} 内置 缓存 cache",group.name).to_lowercase(),category:if browser {2}else{3},tier:0,disabled:false,installation:installed_label(group.name,inventory) });
    }
    for evidence in &inventory.residuals {
        out.push(Item {
            source: Source::Evidence,
            owner: 0,
            id: evidence.id.clone(),
            app: evidence.name.clone(),
            title: "失效安装记录线索".into(),
            purpose: "残留线索".into(),
            note: "至少两个安装目标路径不存在；仍需人工复核。".into(),
            impact: "只读诊断，不加入清理清单；不据此删除应用数据或注册表。".into(),
            details: evidence.evidence.clone(),
            search: format!("{} 卸载 残留 注册表", evidence.name).to_lowercase(),
            category: 4,
            tier: 3,
            disabled: true,
            installation: "疑似失效记录 · 未确认卸载".into(),
        });
    }
    out
}
fn all_checks() -> HashMap<String, bool> {
    let mut checks = zidu_rules_state().lock().unwrap_or_else(|e| e.into_inner()).clone();
    let ai = zidu_ai_check().lock().unwrap_or_else(|e| e.into_inner()).clone();
    for item in items() {
        if let Source::Ai(id) = item.source {
            checks.insert(item.id.clone(), *ai.get(&id).unwrap_or(&false));
        }
    }
    checks
}
fn checked(item: &Item, checks: &HashMap<String, bool>) -> bool {
    !item.disabled && checks.get(&item.id).copied().unwrap_or(false)
}
fn set_checked(item: &Item, on: bool) {
    if item.disabled {
        return;
    }
    match item.source {
        Source::Rule(_) | Source::BuiltIn(_) => {
            zidu_rules_state()
                .lock()
                .unwrap()
                .insert(item.id.clone(), on);
        }
        Source::Ai(id) => {
            zidu_ai_check().lock().unwrap_or_else(|e| e.into_inner()).insert(id, on);
        }
        Source::Evidence => {}
    }
}
pub(crate) fn toggle_key(id: &str) {
    if let Some(path_id) = id.strip_prefix("path:") {
        let mut checks = zidu_path_checks().lock().unwrap_or_else(|e| e.into_inner());
        let on = !checks.get(path_id).copied().unwrap_or(true);
        checks.insert(path_id.into(), on);
        return;
    }
    if let Some(item) = items().iter().find(|i| i.id == id) {
        set_checked(item, !checked(item, &all_checks()));
    }
}
pub(crate) fn measurement_plan(cancel: Arc<AtomicBool>) -> file_cleanup::CleanupPlan {
    let mut plan = file_cleanup::CleanupPlan::default();
    plan.set_cancel(cancel.clone());
    let tools = zidu_tools_state().lock().unwrap_or_else(|e| e.into_inner()).clone();
    for item in items().iter().filter(|i| !i.disabled) {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        match item.source {
            Source::Rule(id) => winapp2::append_file_rules_item(&mut plan, id),
            Source::BuiltIn(index) => {
                if let Some(group) = BUILTINS.get().and_then(|groups| groups.get(index)) {
                    for path in &group.dirs {
                        plan.add_rule_owned(
                            path,
                            file_cleanup::FileFilter::Pattern("*".into()),
                            true,
                            true,
                            false,
                            Some(item.owner),
                        );
                    }
                }
            }
            Source::Ai(id) => {
                if let Some(tool) = tools.iter().find(|t| t.id == id) {
                    for path in &tool.dirs {
                        plan.add_rule_owned(
                            path,
                            file_cleanup::FileFilter::Pattern("*".into()),
                            true,
                            true,
                            false,
                            Some(item.owner),
                        );
                    }
                }
            }
            Source::Evidence => {}
        }
    }
    plan
}
pub(crate) fn publish_measurement(report: &file_cleanup::OwnerMeasure) {
    let _guard = MEASUREMENT_GATE.lock().unwrap_or_else(|e| e.into_inner());
    if INVALIDATED.load(Ordering::Relaxed) {
        return;
    }
    let mut sizes = zidu_rule_sizes().lock().unwrap_or_else(|e| e.into_inner());
    for item in items().iter().filter(|i| !i.disabled) {
        sizes.insert(
            item.id.clone(),
            report.owners.get(&item.owner).copied().unwrap_or(0),
        );
    }
    drop(sizes);
    let mut tools = zidu_tools_state().lock().unwrap_or_else(|e| e.into_inner());
    for item in items() {
        if let Source::Ai(id) = item.source {
            if let Some(t) = tools.iter_mut().find(|t| t.id == id) {
                t.bytes = report.owners.get(&item.owner).copied().unwrap_or(0);
            }
        }
    }
    drop(tools);
    let owner_index = Arc::new(OwnerIndex::from_sets(&report.owner_sets));
    *OWNER_INDEX.lock().unwrap_or_else(|e| e.into_inner()) = Some(owner_index);
    *SCAN_NOTE.lock().unwrap_or_else(|e| e.into_inner()) = format!(
        "扫描范围 {}/{} · 匹配 {} 个文件 · {} 处未完整",
        report.roots_done, report.roots_total, report.files, report.skipped
    );
    ZIDU_RULE_SCAN_COMPLETE.store(report.complete, Ordering::Relaxed);
    ZIDU_MEASURED.store(true, Ordering::Relaxed);
}
pub(crate) fn queue_refresh(weak: slint::Weak<Shell>, hint: impl Into<String>, progress: f32) {
    if REFRESH_PENDING.swap(true, Ordering::Relaxed) {
        return;
    }
    let hint = hint.into();
    if slint::invoke_from_event_loop(move || {
        REFRESH_PENDING.store(false, Ordering::Relaxed);
        if let Some(ui) = weak.upgrade() {
            if ui.get_zidu_measuring() {
                ui.set_zidu_hint(hint.into());
                ui.set_zidu_progress(progress);
                if ui.get_page() == PAGE_ZIDU { refresh(&ui); }
            }
        }
    })
    .is_err()
    {
        REFRESH_PENDING.store(false, Ordering::Relaxed);
    }
}
pub(crate) fn wire(ui: &Shell) {
    let weak = ui.as_weak();
    ui.on_zidu_pick_app(move |id| {
        VIEW.with(|v| v.borrow_mut().active_app = id.to_string());
        if let Some(ui) = weak.upgrade() {
            refresh(&ui);
        }
    });
    let weak = ui.as_weak();
    ui.on_zidu_pick_view(move |mode| {
        if let Some(ui) = weak.upgrade() {
            ui.set_zidu_library_view(mode.clamp(0, 3));
            refresh(&ui);
        }
    });
    let weak = ui.as_weak();
    ui.on_zidu_pick_sort(move |sort| {
        if let Some(ui) = weak.upgrade() {
            ui.set_zidu_sort(sort.clamp(0, 2));
            refresh(&ui);
        }
    });
    let weak = ui.as_weak();
    ui.on_zidu_search_rules(move |text| {
        let weak = weak.clone();
        let query = text.to_lowercase();
        VIEW.with(|v| {
            v.borrow().timer.start(
                slint::TimerMode::SingleShot,
                Duration::from_millis(180),
                move || {
                    VIEW.with(|v| v.borrow_mut().search = query.trim().into());
                    if let Some(ui) = weak.upgrade() {
                        refresh(&ui);
                    }
                },
            )
        });
    });
    let weak = ui.as_weak();
    ui.on_zidu_expand_rule_group(move |id| {
        VIEW.with(|v| {
            let mut v = v.borrow_mut();
            if !v.closed.remove(id.as_str()) {
                v.closed.insert(id.to_string());
            }
        });
        if let Some(ui) = weak.upgrade() {
            refresh(&ui);
        }
    });
    let weak = ui.as_weak();
    ui.on_zidu_rule_details(move |id| {
        if let Some(ui) = weak.upgrade() {
            if id == "coverage" {
                let supported = items().iter().filter(|i| !i.disabled).count();
                let blocked = items().iter().filter(|i| i.disabled && !matches!(i.source, Source::Evidence)).count();
                ui.set_zidu_detail_title("扫描覆盖与计量口径".into());
                ui.set_zidu_detail_text(format!("{}\n启用范围 {supported} 项；限制不受支持的规则 {blocked} 项。\n全部发现：受支持的应用规则和 AI 缓存范围，按文件路径去重。不是应用安装大小，也不是全盘垃圾总量。\n建议清理：仅低风险且语义已核实的缓存规则。其他数据需手动确认。\n自定义路径单独计量，和应用范围可能重叠，汇总标为估算。\n扫描可停止；权限错误、深度限制等会标部分结果，不把未知当成零。快照五分钟后过期。\n未按文件硬链接身份去重；逻辑文件字节不保证等于实际释放的磁盘空间。\n没有可靠的使用时间数据，不显示多久未用，也不据此推荐删除。", SCAN_NOTE.lock().unwrap_or_else(|e| e.into_inner())).into());
            } else if let Some(item) = items().iter().find(|i| i.id == id.as_str()) {
                ui.set_zidu_detail_title(format!("{} · {}", item.app, item.title).into());
                ui.set_zidu_detail_text(format!("{}\n{}\n{}\n\n{}", item.installation, item.note, item.impact, item.details).into());
            } else if let Some(path_id) = id.strip_prefix("path:") {
                if let Some(path) = cached_paths().iter().find(|p| p.id == path_id) {
                    ui.set_zidu_detail_title("自定义清理范围".into());
                    ui.set_zidu_detail_text(format!("路径：{}\n类型：{}\n递归：{}\n匹配：{}\n{}\n用户指定的范围不等于缓存；执行前核对需要保留的数据。", path.path, path.kind, path.recursive, if path.patterns.is_empty() { "全部文件".into() } else { path.patterns.join("; ") }, path.note).into());
                }
            }
            ui.set_zidu_detail_on(true);
        }
    });
    let weak = ui.as_weak();
    ui.on_zidu_cancel(move || {
        cancel_flag().store(true, Ordering::Relaxed);
        // 先把 Arc 克隆出来再释放锁：guard 不跨 p.cancel() 调用，持锁 panic 也不会毒化 RUN_PROGRESS。
        let progress = RUN_PROGRESS.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(p) = progress.as_ref() {
            p.cancel();
        }
        if let Some(ui) = weak.upgrade() {
            ui.set_zidu_hint("正在停止；已发现的结果保留为下限".into());
        }
    });
    let weak = ui.as_weak();
    VIEW.with(|v| {
        v.borrow().expiry.start(
            slint::TimerMode::Repeated,
            Duration::from_secs(60),
            move || {
                if let Some(ui) = weak.upgrade() {
                    if ui.get_page() == PAGE_ZIDU && !ui.get_zidu_busy() {
                        refresh(&ui);
                    }
                }
            },
        )
    });
    let weak = ui.as_weak();
    ui.set_zidu_hint("正在后台识别清理范围与安装记录…".into());
    std::thread::spawn(move || {
        reload_paths();
        let tools = std::panic::catch_unwind(ai_tools::list).unwrap_or_default();
        *zidu_tools_state().lock().unwrap_or_else(|e| e.into_inner()) = tools.clone();
        let _ = winapp2::catalog();
        let _ = BUILTINS.set(apps::list_application_caches());
        let inventory = std::panic::catch_unwind(app_inventory::discover).unwrap_or_default();
        let _ = ITEMS.set(make_items(&tools, &inventory));
        READY.store(true, Ordering::Release);
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_zidu_ready(true);
                ui.set_zidu_hint("识别完成；点击扫描清理建议，测量全部受支持范围".into());
                fill_zidu(&ui);
            }
        });
    });
}
fn filter_items<'a>(
    source: &'a [Item],
    checks: &HashMap<String, bool>,
    category: i32,
    selected: bool,
    query: &str,
) -> Vec<&'a Item> {
    source
        .iter()
        .filter(|i| {
            (category == 0 || i.category == category)
                && (!selected || checked(i, checks))
                && query.split_whitespace().all(|term| i.search.contains(term))
        })
        .collect()
}
fn suggested(i: &Item) -> bool {
    !i.disabled && i.tier == 0 && i.purpose != "需确认的数据"
}
fn mode_items<'a>(
    source: Vec<&'a Item>,
    mode: i32,
    checks: &HashMap<String, bool>,
    sizes: &HashMap<String, u64>,
    measured: bool,
    complete: bool,
) -> Vec<&'a Item> {
    source
        .into_iter()
        .filter(|i| match mode {
            0 => {
                suggested(i)
                    && (!measured || !complete || sizes.get(&i.id).copied().unwrap_or(0) > 0)
            }
            2 => matches!(i.source, Source::Evidence),
            3 => checked(i, checks),
            _ => true,
        })
        .collect()
}
fn bulk_toggle(checks: &mut HashMap<String, bool>, candidates: &[&Item]) {
    let safe: Vec<_> = candidates
        .iter()
        .copied()
        .filter(|i| suggested(i))
        .collect();
    let all_on = !safe.is_empty() && safe.iter().all(|i| checked(i, checks));
    for i in safe {
        checks.insert(i.id.clone(), !all_on);
    }
}
fn bulk_candidates<'a>(
    source: &[&'a Item],
    sizes: &HashMap<String, u64>,
    usable: bool,
) -> Vec<&'a Item> {
    source
        .iter()
        .copied()
        .filter(|i| usable && suggested(i) && sizes.get(&i.id).is_some_and(|b| *b > 0))
        .collect()
}
pub(crate) fn select_filtered(ui: &Shell) {
    if ui.get_zidu_busy() || !measurement_is_fresh() {
        ui.set_zidu_hint("请先完成扫描，再批选当前范围内的建议；原有勾选保留".into());
        return;
    }
    let mut checks = all_checks();
    let sizes = zidu_rule_sizes().lock().unwrap_or_else(|e| e.into_inner()).clone();
    let query = ui.get_zidu_rule_search().to_lowercase();
    let source = filter_items(
        items(),
        &checks,
        ZIDU_RULE_CAT.load(Ordering::Relaxed),
        false,
        &query,
    );
    let visible = mode_items(
        source,
        ui.get_zidu_library_view(),
        &checks,
        &sizes,
        ZIDU_MEASURED.load(Ordering::Relaxed),
        ZIDU_RULE_SCAN_COMPLETE.load(Ordering::Relaxed),
    );
    let eligible = bulk_candidates(&visible, &sizes, true);
    bulk_toggle(&mut checks, &eligible);
    for i in eligible {
        set_checked(i, checks.get(&i.id).copied().unwrap_or(false));
    }
}
pub(crate) fn select_all_recommended(ui: &Shell) {
    if ui.get_zidu_busy() || !measurement_is_fresh() {
        ui.set_zidu_hint("请先完成扫描，再全选已发现的低风险建议；原有勾选保留".into());
        return;
    }
    let mut checks = all_checks();
    let sizes = zidu_rule_sizes().lock().unwrap_or_else(|e| e.into_inner()).clone();
    let all = items();
    let refs: Vec<_> = all.iter().collect();
    let eligible = bulk_candidates(&refs, &sizes, true);
    bulk_toggle(&mut checks, &eligible);
    for item in eligible {
        set_checked(item, checks.get(&item.id).copied().unwrap_or(false));
    }
}
fn amount(group: &[&Item], index: &OwnerIndex) -> u64 {
    index.union(group.iter().filter(|item| !item.disabled).map(|item| &item.owner))
}
fn size_text(bytes: u64, measured: bool, complete: bool) -> String {
    if !measured {
        "待扫描".into()
    } else if !complete && bytes == 0 {
        "未完整".into()
    } else if !complete {
        format!("至少 {}", human(bytes))
    } else {
        human(bytes)
    }
}
fn row(
    i: &Item,
    checks: &HashMap<String, bool>,
    sizes: &HashMap<String, u64>,
    measured: bool,
    complete: bool,
) -> RuleRow {
    RuleRow {
        id: i.id.clone().into(),
        kind: 2,
        expanded: false,
        title: i.title.clone().into(),
        size: if i.disabled {
            "—".into()
        } else {
            size_text(sizes.get(&i.id).copied().unwrap_or(0), measured, complete).into()
        },
        note: format!("{} {}", i.note, i.impact).into(),
        checked: checked(i, checks),
        danger: i.disabled,
        tier: i.tier,
        status: if matches!(i.source, Source::Evidence) {
            "只读线索 · 不执行删除"
        } else if i.disabled {
            "范围条件未支持 · 不参与扫描"
        } else if !measured {
            "未扫描"
        } else if !complete {
            "测量未完整 · 不能视为零"
        } else if sizes.get(&i.id).copied().unwrap_or(0) == 0 {
            "已测 · 未发现匹配文件"
        } else {
            "扫描快照 · 实际释放以执行结果为准"
        }
        .into(),
    }
}
pub(crate) fn render(ui: &Shell, paths: u64, _ai: u64, count: i32, partial: bool) {
    VIEW.with(|v| v.borrow_mut().extras = (paths, count, partial));
    refresh(ui);
}
pub(crate) fn selected_bytes() -> u64 {
    let checks = all_checks();
    let group: Vec<_> = items().iter().filter(|i| checked(i, &checks)).collect();
    let index = OWNER_INDEX.lock().unwrap_or_else(|e| e.into_inner()).clone();
    index.as_deref().map_or(0, |index| amount(&group, index))
}
fn measurement_is_fresh() -> bool {
    ZIDU_MEASURED.load(Ordering::Relaxed)
        && !MEASURED_AT
            .lock()
            .unwrap()
            .is_some_and(|at| at.elapsed() > Duration::from_secs(300))
}
pub(crate) fn refresh(ui: &Shell) {
    if !READY.load(Ordering::Acquire) {
        return;
    }
    let expired = MEASURED_AT
        .lock()
        .unwrap()
        .is_some_and(|at| at.elapsed() > Duration::from_secs(300));
    let measured = ZIDU_MEASURED.load(Ordering::Relaxed) && !expired;
    let complete = ZIDU_RULE_SCAN_COMPLETE.load(Ordering::Relaxed) && !ui.get_zidu_measuring();
    ui.set_zidu_recommendations_ready(measured && complete && !ui.get_zidu_busy());
    let checks = all_checks();
    let sizes = zidu_rule_sizes().lock().unwrap_or_else(|e| e.into_inner()).clone();
    let index = OWNER_INDEX.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default();
    let (query, closed, extras) = VIEW.with(|v| {
        let v = v.borrow();
        (v.search.clone(), v.closed.clone(), v.extras)
    });
    let all: Vec<_> = items().iter().collect();
    let safe: Vec<_> = all.iter().copied().filter(|i| suggested(i)).collect();
    let all_eligible = bulk_candidates(&all, &sizes, measured && complete && !ui.get_zidu_busy());
    let all_on = !all_eligible.is_empty() && all_eligible.iter().all(|i| checked(i, &checks));
    ui.set_zidu_recommendation_selection_state(if all_eligible.is_empty() { -1 } else if all_on { 2 } else { 0 });
    let selected: Vec<_> = all
        .iter()
        .copied()
        .filter(|i| checked(i, &checks))
        .collect();
    let total_found = amount(&all, &index);
    let recommended = amount(&safe, &index);
    let selected_size = amount(&selected, &index);
    ui.set_zidu_detected(size_text(total_found, measured, complete).into());
    ui.set_zidu_recommended(size_text(recommended, measured, complete).into());
    ui.set_zidu_measure_state(if expired {
        "结果已过期，请重新扫描".into()
    } else if ui.get_zidu_measuring() {
        format!("正在扫描 · {}", SCAN_NOTE.lock().unwrap_or_else(|e| e.into_inner())).into()
    } else if !measured {
        "尚未扫描 · 数量代表识别范围，不是可清空间".into()
    } else if complete {
        format!("应用范围扫描完成 · {}", SCAN_NOTE.lock().unwrap_or_else(|e| e.into_inner())).into()
    } else {
        format!("部分结果 · {}", SCAN_NOTE.lock().unwrap_or_else(|e| e.into_inner())).into()
    });
    let mode = ui.get_zidu_library_view();
    // The selected view is global: no hidden category or search can conceal pending work.
    let filtered = if mode == 3 {
        selected.clone()
    } else {
        filter_items(
            items(),
            &checks,
            ZIDU_RULE_CAT.load(Ordering::Relaxed),
            false,
            &query,
        )
    };
    let visible = mode_items(filtered, mode, &checks, &sizes, measured, complete);
    let safe_visible = bulk_candidates(&visible, &sizes, measured && !ui.get_zidu_busy());
    let safe_on = safe_visible.iter().filter(|i| checked(i, &checks)).count();
    ui.set_zidu_rule_selection_state(
        if !safe_visible.is_empty() && safe_on == safe_visible.len() {
            2
        } else if safe_on > 0 {
            1
        } else if safe_visible.is_empty() {
            -1
        } else {
            0
        },
    );
    ui.set_zidu_rule_visible_summary(
        if !measured {
            format!(
                "当前 {} 项 · 扫描完成后可批选建议 · 原有勾选保留",
                visible.len()
            )
        } else {
            format!(
                "当前 {} 项 · {} 项有可批选建议 · 列表体积不受勾选影响",
                visible.len(),
                safe_visible.len()
            )
        }
        .into(),
    );
    ui.set_zidu_rule_total(
        items()
            .iter()
            .filter(|i| !matches!(i.source, Source::Evidence))
            .count() as i32,
    );
    let mut groups: BTreeMap<&str, Vec<&Item>> = BTreeMap::new();
    for i in &visible {
        groups.entry(&i.app).or_default().push(i);
    }
    // Compute each subtotal once, not once per comparison during sorting.
    let totals: HashMap<&str, (u64, u64)> = groups
        .iter()
        .map(|(&app, group)| {
            let recommended: Vec<_> = group.iter().copied().filter(|i| suggested(i)).collect();
            (app, (amount(group, &index), amount(&recommended, &index)))
        })
        .collect();
    let mut ranked: Vec<_> = groups.keys().copied().collect();
    let sort = ui.get_zidu_sort();
    ranked.sort_by(|a, b| {
        let av = if sort == 0 { totals[a].1 } else { totals[a].0 };
        let bv = if sort == 0 { totals[b].1 } else { totals[b].0 };
        if sort == 2 {
            a.to_lowercase().cmp(&b.to_lowercase())
        } else {
            bv.cmp(&av)
                .then_with(|| a.to_lowercase().cmp(&b.to_lowercase()))
        }
    });
    let key = format!("{mode}/{sort}/{query}/{}", ui.get_zidu_rule_cat());
    VIEW.with(|v| {
        let mut v = v.borrow_mut();
        if !ui.get_zidu_measuring() || v.order_key != key {
            v.order = ranked.iter().map(|s| s.to_string()).collect();
            v.order_key = key;
        } else {
            ranked.sort_by_key(|a| v.order.iter().position(|s| s == a).unwrap_or(usize::MAX));
        }
    });
    let active = VIEW.with(|v| {
        let mut v = v.borrow_mut();
        if !groups.contains_key(v.active_app.as_str()) {
            v.active_app = ranked.first().copied().unwrap_or("").into();
        }
        v.active_app.clone()
    });
    ui.set_zidu_active_app(if active.is_empty() {
        "清理内容".into()
    } else {
        active.clone().into()
    });
    let mut apps = Vec::new();
    let mut rows = Vec::new();
    for app in ranked {
        let group = &groups[app];
        let (bytes, rec_bytes) = totals[app];
        let n = group.iter().filter(|i| checked(i, &checks)).count();
        apps.push(RuleRow {
            id: app.into(),
            kind: 0,
            expanded: false,
            title: app.into(),
            size: if mode == 2 {
                "只读残留线索".into()
            } else {
                format!(
                    "{} {}",
                    if mode == 0 { "建议" } else { "发现" },
                    size_text(
                        if mode == 0 { rec_bytes } else { bytes },
                        measured,
                        complete
                    )
                )
                .into()
            },
            note: format!("{} 项范围 · 已选 {n} 项", group.len()).into(),
            checked: app == active,
            danger: false,
            tier: 1,
            status: group[0].installation.clone().into(),
        });
        if app != active {
            continue;
        }
        ui.set_zidu_active_summary(
            format!(
                "{} · 发现 {} · 建议 {}",
                group[0].installation,
                size_text(bytes, measured, complete),
                size_text(rec_bytes, measured, complete)
            )
            .into(),
        );
        let mut purposes: BTreeMap<&str, Vec<&Item>> = BTreeMap::new();
        for i in group {
            purposes.entry(&i.purpose).or_default().push(i);
        }
        for (purpose, mut members) in purposes {
            members.sort_by_key(|i| {
                (
                    i.tier,
                    std::cmp::Reverse(sizes.get(&i.id).copied().unwrap_or(0)),
                )
            });
            let id = format!("purpose:{app}/{purpose}");
            let expanded = !closed.contains(&id);
            if members.len() > 1 {
                rows.push(RuleRow {
                    id: id.into(),
                    kind: 1,
                    expanded,
                    title: format!("{purpose} · {} 项", members.len()).into(),
                    size: size_text(amount(&members, &index), measured, complete).into(),
                    note: "".into(),
                    checked: false,
                    danger: false,
                    tier: 1,
                    status: "".into(),
                });
            }
            if expanded || members.len() == 1 {
                rows.extend(
                    members
                        .iter()
                        .map(|i| row(i, &checks, &sizes, measured, complete)),
                );
            }
        }
    }
    if active.is_empty() {
        ui.set_zidu_active_summary(
            match mode {
                0 => "扫描后显示有明确建议的缓存；其他内容保留在全部应用中",
                2 => "只展示明确失效路径的安装记录线索；没有线索不代表没有残留",
                _ => "当前没有匹配项目",
            }
            .into(),
        );
    }
    let mut review = Vec::new();
    for i in &selected {
        let mut r = row(i, &checks, &sizes, measured, complete);
        r.title = format!("{} · {}", i.app, i.title).into();
        review.push(r);
    }
    let path_checks = zidu_path_checks().lock().unwrap_or_else(|e| e.into_inner()).clone();
    let path_sizes = zidu_sizes().lock().unwrap_or_else(|e| e.into_inner()).clone();
    for p in cached_paths()
        .iter()
        .filter(|p| path_checks.get(&p.id).copied().unwrap_or(true))
    {
        review.push(RuleRow {
            id: format!("path:{}", p.id).into(),
            kind: 2,
            expanded: false,
            title: "自定义路径 · 手动指定".into(),
            size: path_sizes
                .get(&p.id)
                .filter(|b| **b > 0)
                .map(|b| format!("至少 {}", human(*b)))
                .unwrap_or_else(|| "未确认".into())
                .into(),
            note: p.path.clone().into(),
            checked: true,
            danger: false,
            tier: 2,
            status: "独立计量，可能与应用范围重叠".into(),
        });
    }
    ui.set_zidu_count(review.len() as i32);
    let total = selected_size.saturating_add(extras.0);
    ui.set_zidu_total(if review.is_empty() {
        "尚未选择清理内容".into()
    } else if !measured {
        "已选范围待测量".into()
    } else if extras.1 > 0 {
        format!("所选分项估算 {} · 自定义路径可能重叠", human(total)).into()
    } else {
        format!(
            "所选匹配文件 {}",
            size_text(selected_size, measured, complete)
        )
        .into()
    });
    VIEW.with(|v| {
        let mut v = v.borrow_mut();
        update_model(&mut v.apps_model, apps, |m| ui.set_zidu_rule_apps(m));
        update_model(&mut v.model, rows, |m| ui.set_zidu_rules(m));
        update_model(&mut v.review_model, review, |m| ui.set_zidu_review_rows(m));
    });
}
fn update_model(
    slot: &mut Option<Rc<VecModel<RuleRow>>>,
    rows: Vec<RuleRow>,
    set: impl FnOnce(ModelRc<RuleRow>),
) {
    if let Some(model) = slot.as_ref() {
        if model.row_count() == rows.len()
            && model
                .iter()
                .zip(&rows)
                .all(|(a, b)| a.id == b.id && a.kind == b.kind)
        {
            for (i, row) in rows.into_iter().enumerate() {
                if model.row_data(i).as_ref() != Some(&row) {
                    model.set_row_data(i, row);
                }
            }
            return;
        }
    }
    let model = Rc::new(VecModel::from(rows));
    set(ModelRc::from(model.clone()));
    *slot = Some(model);
}
#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(id: u64, tier: i32, disabled: bool) -> Item {
        Item {
            source: Source::Rule(id),
            owner: id,
            id: format!("winapp2:{id}"),
            app: "Opera".into(),
            purpose: "缓存".into(),
            title: "test".into(),
            note: "".into(),
            impact: "".into(),
            details: "".into(),
            search: "opera".into(),
            category: 1,
            tier,
            disabled,
            installation: "未知".into(),
        }
    }
    #[test]
    fn overlapping_rule_totals_use_the_same_union_at_every_level() {
        let sets = HashMap::from([(vec![1, 2], 100), (vec![2], 30), (vec![3], 20)]);
        let index = OwnerIndex::from_sets(&sets);
        assert_eq!(index.union([1, 2].iter()), 130);
        assert_eq!(index.union([2].iter()), 130);
        assert_eq!(index.union([3].iter()), 20);
    }
    #[test]
    fn rule_reverse_index_matches_reference_for_overlapping_groups_and_saturation() {
        let mut sets = HashMap::new();
        for n in 0..512u64 {
            let mut owners = vec![n % 47, (n * 7) % 47, (n * 19) % 47];
            owners.sort_unstable();
            owners.dedup();
            *sets.entry(owners).or_insert(0u64) += n * 101;
        }
        sets.insert(vec![91, 92], u64::MAX - 10);
        sets.insert(vec![92], 20);
        let index = OwnerIndex::from_sets(&sets);
        for seed in 0..128u64 {
            let selected: HashSet<u64> = (0..100).filter(|owner| (owner * 13 + seed) % 11 < seed % 12).collect();
            let reference = sets.iter().filter(|(owners, _)| owners.iter().any(|owner| selected.contains(owner)))
                .fold(0u64, |sum, (_, bytes)| sum.saturating_add(*bytes));
            assert_eq!(index.union(selected.iter()), reference, "selection seed {seed}");
        }
    }
    #[test]
    fn app_totals_do_not_depend_on_selection() {
        let items = [fixture(1, 0, false), fixture(2, 2, false)];
        let sets = HashMap::from([(vec![1, 2], 100), (vec![2], 30)]);
        let all: Vec<_> = items.iter().collect();
        let index = OwnerIndex::from_sets(&sets);
        assert_eq!(amount(&all, &index), 130);
        assert_eq!(
            amount(
                &all.iter()
                    .copied()
                    .filter(|i| suggested(i))
                    .collect::<Vec<_>>(),
                &index
            ),
            100
        );
    }
    #[test]
    fn bulk_selection_refuses_uncertain_and_disabled_rules() {
        let items = [
            fixture(1, 0, false),
            fixture(2, 2, false),
            fixture(3, 0, true),
        ];
        let mut checks = HashMap::from([("hidden".into(), true)]);
        bulk_toggle(&mut checks, &items.iter().collect::<Vec<_>>());
        assert_eq!(checks.get("winapp2:1"), Some(&true));
        assert!(!checks.contains_key("winapp2:2"));
        assert!(!checks.contains_key("winapp2:3"));
        assert_eq!(checks.get("hidden"), Some(&true));
    }
    #[test]
    fn partial_zero_is_unknown_and_does_not_disappear() {
        let items = [fixture(1, 0, false)];
        let checks = HashMap::new();
        let sizes = HashMap::from([("winapp2:1".into(), 0)]);
        assert_eq!(
            mode_items(items.iter().collect(), 0, &checks, &sizes, true, false).len(),
            1
        );
        assert!(mode_items(items.iter().collect(), 0, &checks, &sizes, true, true).is_empty());
        assert_eq!(size_text(0, true, false), "未完整");
    }
    #[test]
    fn expired_or_busy_measurement_does_not_offer_bulk_advice_or_drop_selection() {
        let items = [
            fixture(1, 0, false),
            fixture(2, 2, false),
            fixture(3, 0, false),
        ];
        let rows: Vec<_> = items.iter().collect();
        let sizes = HashMap::from([
            ("winapp2:1".into(), 100),
            ("winapp2:2".into(), 200),
            ("winapp2:3".into(), 0),
        ]);
        let mut checks = HashMap::from([("winapp2:1".into(), true), ("hidden".into(), true)]);
        let before = checks.clone();
        let stale = bulk_candidates(&rows, &sizes, false);
        assert!(stale.is_empty());
        bulk_toggle(&mut checks, &stale);
        assert_eq!(checks, before);
        let fresh = bulk_candidates(&rows, &sizes, true);
        assert_eq!(fresh.len(), 1);
        assert_eq!(fresh[0].id, "winapp2:1");
    }
}

/// Existing recycle/manifest service accepts these cache groups just like AI cache groups.
pub(crate) fn selected_builtin_tools() -> Vec<ai_tools::Tool> {
    let checks = all_checks();
    let sizes = zidu_rule_sizes().lock().unwrap_or_else(|e| e.into_inner()).clone();
    items()
        .iter()
        .filter_map(|item| {
            let Source::BuiltIn(index) = item.source else {
                return None;
            };
            if !checked(item, &checks) {
                return None;
            }
            let group = BUILTINS.get()?.get(index)?;
            Some(ai_tools::Tool {
                id: usize::MAX - index,
                name: group.name,
                note: "内置应用缓存",
                dirs: group.dirs.clone(),
                bytes: sizes.get(&item.id).copied().unwrap_or(0),
            })
        })
        .collect()
}
