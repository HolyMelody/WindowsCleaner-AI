//! Read-only design review helpers. These never wire cleaning, restore, or move actions.
use super::*;
use std::io::Write;
static CAPTURE_FAILED: AtomicBool = AtomicBool::new(false);
static CAP_START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

fn trace_enabled() -> bool { std::env::var_os("DUSTLESS_PREVIEW_TRACE").is_some() }
macro_rules! cap_trace { ($t0:expr, $($arg:tt)*) => { if trace_enabled() { eprintln!("[cap +{}ms] {}", $t0.elapsed().as_millis(), format!($($arg)*)); } } }

pub(crate) fn finish(result: Result<(), slint::PlatformError>) -> Result<(), slint::PlatformError> {
    if let Some(t0) = CAP_START.get() {
        cap_trace!(*t0, "event loop returned");
    }
    result?;
    if CAPTURE_FAILED.load(Ordering::Relaxed) {
        Err("Preview capture failed; see stderr".into())
    } else { Ok(()) }
}

pub(crate) fn configure_motion(ui: &Shell) {
    #[link(name = "user32")]
    extern "system" {
        fn SystemParametersInfoW(action: u32, param: u32, value: *mut i32, flags: u32) -> i32;
    }
    let mut animations = 1i32;
    // SPI_GETCLIENTAREAANIMATION: follow Windows' accessibility animation preference.
    if unsafe { SystemParametersInfoW(0x1042, 0, &mut animations, 0) } != 0 {
        ui.set_reduce_motion(animations == 0);
    }
}

pub(crate) fn home_fixture(ui: &Shell) {
    ui.set_home_frac(0.58);
    ui.set_home_left("39.0".into());
    ui.set_home_used("53.9".into());
    ui.set_home_total("92.9".into());
    ui.set_home_used_share("58%".into());
    ui.set_home_free_share("42%".into());
    ui.set_home_capacity_valid(true);
    ui.set_home_cleanable("99 MB".into());
    ui.set_home_hint("只读设计预览 · 容量为示例数据".into());
    ui.set_home_lotuses(ModelRc::new(VecModel::from(
        [("D:", 0.83), ("E:", 0.78)].into_iter().map(|(letter, ratio)| {
            let (live, dead) = gauge::lotus(ratio);
            LotusRow { letter: letter.into(), live: live.into(), dead: dead.into(), used: format!("{:.0}%", ratio * 100.0).into() }
        }).collect::<Vec<_>>()
    )));
}

pub(crate) fn rules_fixture(ui: &Shell) {
    ui.set_zidu_ready(true);
    ui.set_zidu_measure_state("只读预览 · 数值为示例，不代表本机扫描结果".into());
    ui.set_zidu_detected("3.84 GB · 示例范围".into());
    ui.set_zidu_recommended("2.10 GB · 示例建议".into());
    ui.set_zidu_rule_visible_summary("3 个示例应用 · 扫描后显示建议".into());
    ui.set_zidu_active_app("Google Chrome".into());
    ui.set_zidu_active_summary("有安装记录 · 使用时间未知 · 示例范围".into());
    ui.set_zidu_hint("只读界面示例 · 不扫描、不清理".into());
    let apps = ["Google Chrome", "Microsoft Edge", "网易云音乐"].into_iter().enumerate()
        .map(|(n, title)| RuleRow { id: format!("preview-app-{n}").into(), kind: 0,
            expanded: n == 0, title: title.into(), size: "建议 待扫描".into(),
            note: if n == 2 { "应用缓存".into() } else { "浏览器缓存".into() },
            checked: false, danger: false, tier: 0, status: "".into() }).collect::<Vec<_>>();
    ui.set_zidu_rule_apps(ModelRc::new(VecModel::from(apps)));
    ui.set_zidu_rules(ModelRc::new(VecModel::from(vec![
        RuleRow { id: "preview-purpose-cache".into(), kind: 1, expanded: true,
            title: "可再生成的缓存".into(), size: "2.10 GB".into(), note: "".into(),
            checked: false, danger: false, tier: 0, status: "".into() },
        RuleRow { id: "preview-rule-cache".into(), kind: 2, expanded: false,
            title: "Chrome 临时缓存".into(), size: "1.24 GB".into(),
            note: "仅处理内置定义列出的缓存目录。下次使用可能重新生成缓存，首次加载可能变慢。".into(),
            checked: false, danger: false, tier: 0, status: "待扫描".into() },
    ])));
}

pub(crate) fn disk_fixture(ui: &Shell, busy: bool) {
    ui.set_disk_scanned(true);
    ui.set_disk_busy(busy);
    ui.set_disk_left("39.0".into());
    ui.set_disk_sub("92.9 GB · 示例磁盘".into());
    ui.set_disk_pct(58.0);
    ui.set_disk_hint("只读预览 · 示例数据".into());
    ui.set_disk_count(3);
    ui.set_disk_selection("已选 3 项 · 2.4 GB".into());
    ui.set_disk_progress(0.42);
    ui.set_disk_progress_text("已处理 1.0 GB / 2.4 GB · 约剩 18–26 秒".into());
    ui.set_disk_speed("200 MB/s · 1,280 项/s".into());
    ui.set_disk_current(r"C:\Users\…\Cache\very-long-name-that-should-never-overlap-the-speed-label.cache".into());
    let rows = ["回收站", "用户临时文件", "Windows 临时文件", "浏览器缓存", "缩略图缓存", "着色器缓存", "开发工具缓存", "应用日志", "Windows 错误报告", "下载优化缓存", "AI 工具缓存", "微软商店缓存"];
    ui.set_disk_rows(ModelRc::new(VecModel::from(rows.into_iter().enumerate().map(|(index, title)| CleanRow {
        title: title.into(), size: "240 MB".into(),
        note: if index == 0 { "清空后无法恢复 · 需手动选择".into() } else { "已核实的示例范围 · 不执行文件操作".into() },
        checked: index > 0 && index < 4, danger: false, tier: 0, key: index as i32, bytes: 0.0,
    }).collect::<Vec<_>>())));
    ui.set_disk_areas(ModelRc::new(VecModel::from(["系统与应用", "个人文件", "其他占用"].into_iter().map(|title| CleanRow {
        title: title.into(), size: "18.0 GB".into(), ..Default::default()
    }).collect::<Vec<_>>())));
}

pub(crate) fn wire_navigation(ui: &Shell, args: &[String]) {
    let dimension = |flag: &str, fallback: f32| args.iter().position(|arg| arg == flag)
        .and_then(|i| args.get(i + 1)).and_then(|s| s.parse::<f32>().ok())
        .filter(|n| n.is_finite()).unwrap_or(fallback);
    ui.window().set_size(slint::LogicalSize::new(
        dimension("--preview-width", 1200.0).clamp(960.0, 2560.0),
        dimension("--preview-height", 800.0).clamp(620.0, 1600.0),
    ));
    let weak = ui.as_weak();
    ui.on_goto(move |page| {
        let Some(ui) = weak.upgrade() else { return; };
        let name = match page {
            PAGE_HOME => "概览", PAGE_DISK => "文件与空间", PAGE_ZIDU => "应用与自定义",
            PAGE_GUIZANG => "清理记录", PAGE_SETTINGS => "设置", PAGE_ABOUT => "关于",
            PAGE_HEALTH => "体检", PAGE_MOVE2 => "搬迁", _ => return,
        };
        ui.set_page(page);
        ui.set_page_name(format!("{name} · 只读预览").into());
    });
    let weak = ui.as_weak();
    ui.on_home_pick(move |mode| {
        if let Some(ui) = weak.upgrade() {
            ui.set_home_mode(mode.clamp(0, 2));
            apply_gauge(&ui, 0.58, 0.0);
        }
    });
}

/// Capture the actual renderer output, without foreground input or desktop screenshots.
/// A new BMP is required; existing files are never overwritten.
pub(crate) fn schedule_capture(ui: &Shell, args: &[String]) {
    let Some(path) = args.iter().position(|arg| arg == "--preview-capture")
        .and_then(|i| args.get(i + 1)).cloned() else { return; };
    let frames = args.iter().position(|arg| arg == "--preview-capture-frames")
        .and_then(|i| args.get(i + 1)).and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(1).clamp(1, 4);
    let captured = Rc::new(Cell::new(0u32));
    let next_capture = Rc::new(Cell::new(Instant::now()));
    let ready = Rc::new(Cell::new(false));
    let complete = Rc::new(Cell::new(false));
    let weak = ui.as_weak();
    let capture_ready = ready.clone();
    let capture_complete = complete.clone();
    let t0 = *CAP_START.get_or_init(Instant::now);
    // FemtoVG reads the back buffer. Capture after drawing, before presentation;
    // a timer alone can read an empty buffer after the surface has been swapped.
    let notifier = ui.window().set_rendering_notifier(move |state, _| {
        if trace_enabled() && matches!(state, slint::RenderingState::AfterRendering) {
            cap_trace!(t0, "frame after-rendering ready={} captured={}", capture_ready.get(), captured.get());
        }
        if !matches!(state, slint::RenderingState::AfterRendering)
            || !capture_ready.get() || capture_complete.get()
            || Instant::now() < next_capture.get() { return; }
        let frame_path = if captured.get() == 0 { std::path::PathBuf::from(&path) }
            else {
                let base = std::path::Path::new(&path);
                base.with_file_name(format!("{}.frame-{:03}.bmp",
                    base.file_stem().unwrap_or_default().to_string_lossy(), captured.get() + 1))
            };
        cap_trace!(t0, "snapshot start");
        let result = weak.upgrade().ok_or_else(|| "preview window closed".to_string())
            .and_then(|ui| ui.window().take_snapshot().map_err(|error| error.to_string()))
            .and_then(|pixels| {
                if !pixels.as_slice().iter().any(|p| p.r > 8 || p.g > 8 || p.b > 8) {
                    return Err("renderer returned an empty frame".into());
                }
                write_bitmap(&frame_path.to_string_lossy(), &pixels).map_err(|error| error.to_string())
            });
        cap_trace!(t0, "write done ok={}", result.is_ok());
        if let Err(error) = result {
            CAPTURE_FAILED.store(true, Ordering::Relaxed);
            eprintln!("Preview capture failed: {error}");
            capture_complete.set(true);
        } else {
            captured.set(captured.get() + 1);
            capture_complete.set(captured.get() >= frames);
            next_capture.set(Instant::now() + Duration::from_millis(700));
        }
        if capture_complete.get() {
            cap_trace!(t0, "quit_event_loop");
            let _ = slint::quit_event_loop();
        }
        else {
            let weak = weak.clone();
            slint::Timer::single_shot(Duration::from_millis(720), move || {
                if let Some(ui) = weak.upgrade() { ui.window().request_redraw(); }
            });
        }
    });
    if let Err(error) = notifier {
        CAPTURE_FAILED.store(true, Ordering::Relaxed);
        eprintln!("Preview capture notifier failed: {error}");
    }
    let weak = ui.as_weak();
    let delay = if ui.get_page() == PAGE_ZIDU { 5000 } else { 1400 };
    cap_trace!(t0, "scheduled delay={}ms page={}", delay, ui.get_page());
    slint::Timer::single_shot(Duration::from_millis(delay), move || {
        ready.set(true);
        cap_trace!(t0, "delay elapsed, request_redraw");
        if let Some(ui) = weak.upgrade() { ui.window().request_redraw(); }
    });
    slint::Timer::single_shot(Duration::from_secs(20), move || {
        if !complete.get() {
            CAPTURE_FAILED.store(true, Ordering::Relaxed);
            eprintln!("Preview capture timed out waiting for a rendered frame");
            let _ = slint::quit_event_loop();
        }
    });
}

fn write_bitmap(path: &str, pixels: &slint::SharedPixelBuffer<slint::Rgba8Pixel>) -> std::io::Result<()> {
    let width = pixels.width();
    let height = pixels.height();
    let bytes = width.checked_mul(height).and_then(|n| n.checked_mul(4))
        .filter(|n| *n <= u32::MAX - 54)
        .ok_or_else(|| std::io::Error::other("preview image is too large"))?;
    let mut data = Vec::with_capacity(54 + bytes as usize);
    data.extend_from_slice(b"BM");
    data.extend_from_slice(&(54 + bytes).to_le_bytes());
    data.extend_from_slice(&[0; 4]);
    data.extend_from_slice(&54u32.to_le_bytes());
    data.extend_from_slice(&40u32.to_le_bytes());
    data.extend_from_slice(&(width as i32).to_le_bytes());
    data.extend_from_slice(&(-(height as i32)).to_le_bytes());
    data.extend_from_slice(&1u16.to_le_bytes());
    data.extend_from_slice(&32u16.to_le_bytes());
    data.extend_from_slice(&[0; 24]);
    // 整幅先排进内存再一次写出：逐像素 write_all 要 2 百万次调用，这里一次就完。
    let src = pixels.as_slice();
    let mut dst = vec![0u8; src.len() * 4];
    for (i, pixel) in src.iter().enumerate() {
        let o = i * 4;
        dst[o] = pixel.b;
        dst[o + 1] = pixel.g;
        dst[o + 2] = pixel.r;
        dst[o + 3] = 255;
    }
    data.extend_from_slice(&dst);
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(&data)?;
    file.flush()
}
