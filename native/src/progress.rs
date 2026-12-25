// 清理进度总线：worker 线程只往这里写，界面每 100 ms 读一次快照。
//
// 之前每个文件都 invoke_from_event_loop 回主线程刷模型，几万个文件就是几万次排队，
// 主线程一直处理这些消息，五秒收不到窗口消息，Windows 就把窗口标成「未响应」。
// 现在删文件这条热路径只动原子量，一次内存写，不跨线程调度。
//
// 剩余时间按 7.7 的三条做：单位成本取最近一段的滑动中位、对外只报区间、
// 中位相邻两次变化超过 2 倍就退回「正在估算」；阶段切换/总量重设会清空窗口。
// 采样挂在 tick 上，每 16 件才锁一次窗口，热路径仍然是两次原子加。

use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// 每 16 件采一次：本机 release 进桶约 60 ms/件，64 件一个点会让 8 秒窗口只剩 2 个点，
// 中位算不出来，界面长期停在「正在估算」。16 件约 1 秒一个点，12 秒窗口有 12 个点。
const SAMPLE_EVERY: u64 = 16;
const MAX_POINTS: usize = 64;
const MIN_POINTS: usize = 3;
const MIN_SPAN: Duration = Duration::from_millis(750);
const WINDOW_SECS: f64 = 12.0;
const HOLD_AFTER_JUMP: Duration = Duration::from_secs(1);

#[derive(Clone, Copy)]
struct RatePoint {
    at: Instant,
    items: u64,
    bytes: u64,
}

struct RateState {
    points: VecDeque<RatePoint>,
    throughput_points: VecDeque<RatePoint>,
    stage: u64,
    last_median: Option<f64>,
    last_items: u64,
    hold_until: Option<Instant>,
}

impl RateState {
    fn new() -> Self {
        Self {
            points: VecDeque::new(),
            throughput_points: VecDeque::from([RatePoint { at: Instant::now(), items: 0, bytes: 0 }]),
            stage: 0,
            last_median: None,
            last_items: 0,
            hold_until: None,
        }
    }
}

pub struct Progress {
    total_bytes: AtomicU64,
    done_bytes: AtomicU64,
    total_items: AtomicU64,
    done_items: AtomicU64,
    current: Mutex<String>,
    stage: Mutex<String>,
    cancelled: AtomicBool,
    stage_seq: AtomicU64,
    rate: Mutex<RateState>,
    /// 创建时刻；`beat_at` 里的毫秒相对它计。
    clock: Instant,
    /// 最后一次「有进展」的时刻（距 `clock` 毫秒）。看门狗靠它判挂起。
    beat_at: AtomicU64,
}

pub struct Snapshot {
    pub total_bytes: u64,
    pub done_bytes: u64,
    pub total_items: u64,
    pub done_items: u64,
    pub current: String,
    pub stage: String,
    /// 0..1；总量未知时返回 None，界面画不确定进度
    pub frac: Option<f32>,
    /// 剩余秒数区间（慢端、快端）；还在估算或样本不足时为 None
    pub eta_low: Option<u32>,
    pub eta_high: Option<u32>,
    /// 样本不足或速率突变，界面应显示「正在估算」而不是数字
    pub estimating: bool,
    /// Recent successful logical bytes/s; this is not physical disk write bandwidth.
    pub bytes_per_sec: Option<f64>,
    /// Recent completed items/s, including failed/skipped items.
    pub items_per_sec: Option<f64>,
}

impl Default for Progress {
    fn default() -> Self {
        Self {
            total_bytes: AtomicU64::new(0),
            done_bytes: AtomicU64::new(0),
            total_items: AtomicU64::new(0),
            done_items: AtomicU64::new(0),
            current: Mutex::new(String::new()),
            stage: Mutex::new(String::new()),
            cancelled: AtomicBool::new(false),
            stage_seq: AtomicU64::new(0),
            rate: Mutex::new(RateState::new()),
            clock: Instant::now(),
            beat_at: AtomicU64::new(0),
        }
    }
}

impl Progress {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn set_total(&self, bytes: u64) {
        self.total_bytes.store(bytes, Ordering::Relaxed);
        self.beat();
        self.reset_rate();
    }

    pub fn set_total_items(&self, items: u64) {
        self.total_items.store(items, Ordering::Relaxed);
        self.beat();
        self.reset_rate();
    }

    pub fn set_stage(&self, text: &str) {
        if let Ok(mut guard) = self.stage.lock() {
            guard.clear();
            guard.push_str(text);
        }
        self.beat();
        self.reset_rate();
    }

    /// 记一次「有进展」。看门狗拿它判挂起：很久没有 beat 且进程 CPU 时间也不涨，
    /// 才判定为卡在系统调用里（例如回收站的模态等待），而不是慢盘上的长单步。
    pub fn beat(&self) {
        self.beat_at
            .store(self.clock.elapsed().as_millis() as u64, Ordering::Relaxed);
    }

    /// 距最后一次进展过了多久。
    pub fn stalled_for(&self) -> Duration {
        let now = self.clock.elapsed().as_millis() as u64;
        Duration::from_millis(now.saturating_sub(self.beat_at.load(Ordering::Relaxed)))
    }

    /// 起一个后台看门狗：连续 `limit` 没有进展、且进程 CPU 时间也停住时，调一次 `on_stall`。
    ///
    /// `on_stall` 跑在看门狗线程上，不要在里面做重活；CLI 用它打印一行原因并退出，
    /// 界面用它把状态改成「正在等系统响应」，两者都不会让调用方无限期挂起。
    pub fn spawn_stall_watch(
        self: &Arc<Self>,
        limit: Duration,
        on_stall: impl FnOnce(Duration) + Send + 'static,
    ) -> StallWatch {
        // 检查间隔取阈值的四分之一，夹在 250 ms – 2 s：既不会明显拖慢，也不会漏掉短挂起。
        let interval = (limit / 4).clamp(Duration::from_millis(250), Duration::from_secs(2));
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = stop.clone();
        let bus = self.clone();
        let _ = std::thread::Builder::new()
            .name("stall-watch".to_string())
            .spawn(move || {
                let mut reported = false;
                let mut on_stall = Some(on_stall);
                loop {
                    if stop_thread.load(Ordering::SeqCst) {
                        return;
                    }
                    std::thread::sleep(interval);
                    if stop_thread.load(Ordering::SeqCst) || reported {
                        continue;
                    }
                    let stalled = bus.stalled_for();
                    if stalled < limit {
                        continue;
                    }
                    // 超时了还要再确认一次：单核满载的长单步（大目录整棵搬运、慢盘）
                    // 也会长时间没有 tick，但 CPU 时间在涨，那不是挂死。
                    let cpu_before = cpu_ms();
                    std::thread::sleep(Duration::from_millis(1500));
                    if bus.stalled_for() < stalled {
                        continue;
                    }
                    let cpu_after = cpu_ms();
                    let busy = match (cpu_before, cpu_after) {
                        // 判「是不是还在干活」的门槛：1.5 秒窗口里至少 700 ms CPU（≈47%）。
                        // 原来是 100 ms（≈6.7%），等于只要别的线程有零星进度就把报警压掉——
                        // 2026-12-25 实测：单测并发跑时这条 watchdog 永远不响，测试红，
                        // 而真实场景里「一个 worker 卡死、另一个还在跑」也会被静默吞掉。
                        // 长单步（整棵目录搬运、慢盘顺序读）是单线程吃满 CPU，远超这个门槛。
                        (Some(before), Some(after)) => after.saturating_sub(before) > busy_cpu_ms(),
                        _ => true,
                    };
                    if busy {
                        continue;
                    }
                    reported = true;
                    if let Some(callback) = on_stall.take() {
                        callback(bus.stalled_for());
                    }
                }
            });
        StallWatch { stop }
    }

    /// 阶段或分母变了，旧样本作废：扫描的单价不能记到删除头上。
    fn reset_rate(&self) {
        self.stage_seq.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut rate) = self.rate.lock() {
            rate.points.clear();
            rate.throughput_points.clear();
            rate.throughput_points.push_back(RatePoint {
                at: Instant::now(),
                items: self.done_items.load(Ordering::Relaxed),
                bytes: self.done_bytes.load(Ordering::Relaxed),
            });
            rate.last_median = None;
            rate.last_items = 0;
            rate.hold_until = None;
        }
    }

    /// 处理完一件（含失败/跳过）：bytes 仅传实际成功处理的字节，失败传 0。
    /// 热路径只做两次原子加，名字与速率每 64 件写一次。
    /// 名字对界面没有精度价值（每 300ms 才读一次），但每件都拼一次字符串、
    /// 抢一次 Mutex，在两万个小文件上就是两万次分配——比删除本身还贵。
    pub fn tick(&self, path: &Path, bytes: u64) {
        self.beat();
        let bytes_now = self
            .done_bytes
            .fetch_add(bytes, Ordering::Relaxed)
            .saturating_add(bytes);
        let done = self.done_items.fetch_add(1, Ordering::Relaxed) + 1;
        if done % SAMPLE_EVERY == 0 {
            self.sample(done, bytes_now);
        }
        if done % 64 == 0 {
            if let Ok(mut guard) = self.current.lock() {
                guard.clear();
                guard.push_str(&short_name(path));
            }
        }
    }

    /// 整项完成（自定路径按条、AI 专清按工具、规则按项）。
    pub fn finish_item(&self, bytes: u64, label: &str) {
        self.beat();
        let bytes_now = self
            .done_bytes
            .fetch_add(bytes, Ordering::Relaxed)
            .saturating_add(bytes);
        let done = self.done_items.fetch_add(1, Ordering::Relaxed) + 1;
        self.sample(done, bytes_now);
        if let Ok(mut guard) = self.current.lock() {
            guard.clear();
            guard.push_str(label);
        }
    }

    fn sample(&self, items: u64, bytes: u64) {
        self.sample_at(Instant::now(), items, bytes);
    }

    /// 采样点由调用方给时间，单测可以喂合成时间轴，不必真睡。
    fn sample_at(&self, at: Instant, items: u64, bytes: u64) {
        let seq = self.stage_seq.load(Ordering::Relaxed);
        let Ok(mut rate) = self.rate.lock() else {
            return;
        };
        if rate.stage != seq {
            rate.points.clear();
            rate.stage = seq;
            rate.last_median = None;
            rate.last_items = 0;
            rate.hold_until = None;
        }
        if let Some(last) = rate.points.back() {
            if at.saturating_duration_since(last.at) < Duration::from_millis(40) {
                return;
            }
        }
        rate.points.push_back(RatePoint { at, items, bytes });
        while rate.points.len() > MAX_POINTS {
            rate.points.pop_front();
        }
        // 按时间窗裁掉旧点，但至少留两个，否则一次长时间停顿会把窗口清空。
        while rate.points.len() > 2 {
            let Some(front) = rate.points.front() else { break };
            if at.saturating_duration_since(front.at).as_secs_f64() <= WINDOW_SECS {
                break;
            }
            rate.points.pop_front();
        }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    pub fn snapshot(&self) -> Snapshot {
        let total_bytes = self.total_bytes.load(Ordering::Relaxed);
        let done_bytes = self.done_bytes.load(Ordering::Relaxed);
        let total_items = self.total_items.load(Ordering::Relaxed);
        let done_items = self.done_items.load(Ordering::Relaxed);
        // 与 ETA 保持同一口径：已知件数时按已处理项推进，失败不计成功字节。
        let frac = if total_items > 0 {
            Some((done_items as f32 / total_items as f32).clamp(0.0, 1.0))
        } else if total_bytes > 0 {
            Some((done_bytes as f32 / total_bytes as f32).clamp(0.0, 1.0))
        } else {
            None
        };
        let (eta_low, eta_high, estimating) =
            self.eta(done_bytes, done_items, total_bytes, total_items);
        let (bytes_per_sec, items_per_sec) =
            self.throughput_at(Instant::now(), done_items, done_bytes);
        Snapshot {
            total_bytes,
            done_bytes,
            total_items,
            done_items,
            current: self.current.lock().map(|s| s.clone()).unwrap_or_default(),
            stage: self.stage.lock().map(|s| s.clone()).unwrap_or_default(),
            frac,
            eta_low,
            eta_high,
            estimating,
            bytes_per_sec,
            items_per_sec,
        }
    }

    /// The UI timer samples counters, so pauses decay to zero without adding locks
    /// or messages to the per-file worker path. A two-second window smooths bursts.
    fn throughput_at(&self, now: Instant, items: u64, bytes: u64) -> (Option<f64>, Option<f64>) {
        let Ok(mut rate) = self.rate.lock() else { return (None, None) };
        let points = &mut rate.throughput_points;
        if points.back().is_none_or(|last| now.saturating_duration_since(last.at) >= Duration::from_millis(100)) {
            points.push_back(RatePoint { at: now, items, bytes });
        }
        while points.len() > 2 && points.get(1).is_some_and(|point|
            now.saturating_duration_since(point.at) >= Duration::from_secs(2)) {
            points.pop_front();
        }
        let Some(first) = points.front().copied() else { return (None, None) };
        let span = now.saturating_duration_since(first.at).as_secs_f64();
        if span < 0.25 { return (None, None) }
        (Some(bytes.saturating_sub(first.bytes) as f64 / span),
         Some(items.saturating_sub(first.items) as f64 / span))
    }

    /// 剩余时间：用最近 12 秒内的分段速度取中位，区间取 25/75 分位。
    /// 优先按件（删除成本与体积无关），只有件数分母不可信时才退回字节。
    fn eta(
        &self,
        done_bytes: u64,
        done_items: u64,
        total_bytes: u64,
        total_items: u64,
    ) -> (Option<u32>, Option<u32>, bool) {
        // 已知计数达到分母时可以直接报告完成，不依赖速率窗口。
        if total_items > 0 && done_items >= total_items {
            return (Some(0), Some(0), false);
        }
        if total_items == 0 && total_bytes > 0 && done_bytes >= total_bytes {
            return (Some(0), Some(0), false);
        }
        let Ok(mut rate) = self.rate.lock() else {
            return (None, None, true);
        };
        if rate.points.len() < MIN_POINTS {
            return (None, None, true);
        }
        let Some(first) = rate.points.front().copied() else {
            return (None, None, true);
        };
        let Some(last) = rate.points.back().copied() else {
            return (None, None, true);
        };
        if last.at.saturating_duration_since(first.at) < MIN_SPAN {
            return (None, None, true);
        }
        if let Some(hold) = rate.hold_until {
            if Instant::now() < hold {
                return (None, None, true);
            }
            rate.hold_until = None;
        }

        // 一旦提供了件数分母，就保持件数口径，即使当前已到末尾。
        // bytes 仅用于调用方没有提供有效件数分母的任务。
        let use_items = total_items > 0;
        let (total, done) = if use_items {
            (total_items as f64, done_items as f64)
        } else if total_bytes > 0 {
            (total_bytes as f64, done_bytes as f64)
        } else {
            return (None, None, true);
        };
        if done >= total {
            return (Some(0), Some(0), false);
        }

        let points: Vec<RatePoint> = rate.points.iter().copied().collect();
        let mut speeds: Vec<f64> = Vec::with_capacity(points.len().saturating_sub(1));
        for pair in points.windows(2) {
            let dt = pair[1].at.saturating_duration_since(pair[0].at).as_secs_f64();
            if dt <= 0.0 {
                continue;
            }
            let dv = if use_items {
                pair[1].items.saturating_sub(pair[0].items) as f64
            } else {
                pair[1].bytes.saturating_sub(pair[0].bytes) as f64
            };
            if dv > 0.0 {
                speeds.push(dv / dt);
            }
        }
        if speeds.len() < 2 {
            return (None, None, true);
        }
        speeds.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let median = median_sorted(&speeds);
        if rate.last_items != last.items {
            let jumped = rate
                .last_median
                .map(|prev| median / prev > 2.0 || median / prev < 0.5)
                .unwrap_or(false);
            rate.last_median = Some(median);
            rate.last_items = last.items;
            if jumped {
                rate.hold_until = Some(Instant::now() + HOLD_AFTER_JUMP);
                return (None, None, true);
            }
        }
        let q1 = percentile_sorted(&speeds, 0.25).max(1e-9);
        let q3 = percentile_sorted(&speeds, 0.75).max(1e-9);
        let rem = total - done;
        let low = clamp_secs(rem / q3);
        let high = clamp_secs(rem / q1);
        (Some(low.min(high)), Some(low.max(high)), false)
    }
}

/// 看门狗句柄：drop 掉就通知线程退出。
pub struct StallWatch {
    stop: Arc<AtomicBool>,
}

impl Drop for StallWatch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// 本进程累计 CPU 时间（内核 + 用户，毫秒）。拿不到就返回 None，
/// 看门狗此时按「还在忙」处理，宁可漏报也不误报。
#[cfg(windows)]
fn cpu_ms() -> Option<u64> {
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct FileTime {
        low: u32,
        high: u32,
    }
    extern "system" {
        fn GetCurrentProcess() -> *mut std::ffi::c_void;
        fn GetProcessTimes(
            process: *mut std::ffi::c_void,
            creation: *mut FileTime,
            exit: *mut FileTime,
            kernel: *mut FileTime,
            user: *mut FileTime,
        ) -> i32;
    }
    unsafe {
        let mut creation = FileTime::default();
        let mut exit = FileTime::default();
        let mut kernel = FileTime::default();
        let mut user = FileTime::default();
        if GetProcessTimes(
            GetCurrentProcess(),
            &mut creation,
            &mut exit,
            &mut kernel,
            &mut user,
        ) == 0
        {
            return None;
        }
        let ticks = |ft: FileTime| ((ft.high as u64) << 32) | ft.low as u64;
        // FILETIME 单位是 100 ns。
        Some((ticks(kernel) + ticks(user)) / 10_000)
    }
}

#[cfg(not(windows))]
fn cpu_ms() -> Option<u64> {
    None
}

/// 判「还在干活」的 CPU 门槛（1.5 秒窗口内累计）。默认 700 ms ≈ 47% 单核占用。
///
/// 为什么不是 100 ms：watchdog 的语义是「没 tick 且没在耗 CPU = 卡死」。
/// 100 ms 的门槛等于只要进程里有**任何**背景线程在跑就把报警压掉，
/// 实测（2026-12-25）并发单测时 `stall_watch_reports_when_nothing_beats` 永远是红的；
/// 换成真实现场就是「一个 worker 卡住、另一个 worker 还在推」被静默忽略。
/// 单测要确定性，可以用 `DUSTLESS_STALL_BUSY_CPU_MS` 把这个门槛抬到不可达。
fn busy_cpu_ms() -> u64 {
    std::env::var("DUSTLESS_STALL_BUSY_CPU_MS")
        .ok()
        .and_then(|raw| raw.trim().parse::<u64>().ok())
        .unwrap_or(700)
}

fn median_sorted(values: &[f64]) -> f64 {
    let n = values.len();
    if n == 0 {
        return 0.0;
    }
    if n % 2 == 1 {
        values[n / 2]
    } else {
        (values[n / 2 - 1] + values[n / 2]) / 2.0
    }
}

fn percentile_sorted(values: &[f64], p: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let idx = ((values.len() - 1) as f64 * p.clamp(0.0, 1.0)).round() as usize;
    values[idx.min(values.len() - 1)]
}

fn clamp_secs(secs: f64) -> u32 {
    secs.clamp(0.0, 86_400.0).round() as u32
}

impl Snapshot {
    /// 兼容旧调用（--progress-test / 日志）：给稳定区间的中点。
    pub fn eta_secs(&self, _elapsed_secs: f32) -> Option<u32> {
        if let (Some(low), Some(high)) = (self.eta_low, self.eta_high) {
            return Some((low / 2).saturating_add(high / 2));
        }
        None
    }
}

/// 路径太长时只留头尾两段，中间的目录压成省略号。
fn short_name(path: &Path) -> String {
    let text = path.to_string_lossy().replace('/', "\\");
    let parts: Vec<&str> = text.split('\\').filter(|s| !s.is_empty()).collect();
    if parts.len() <= 3 {
        return text;
    }
    let head = parts.first().copied().unwrap_or("");
    let tail: Vec<&str> = parts[parts.len().saturating_sub(2)..].to_vec();
    format!("{head}\\…\\{}", tail.join("\\"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortens_deep_paths() {
        let s = short_name(Path::new(r"C:\Users\me\AppData\Local\Temp\a\b\cache.dat"));
        assert!(s.starts_with("C:"));
        assert!(s.ends_with(r"b\cache.dat"));
        assert!(s.contains('…'));
    }

    #[test]
    fn keeps_short_paths() {
        let s = short_name(Path::new(r"D:\tmp\x.log"));
        assert_eq!(s, r"D:\tmp\x.log");
    }

    #[test]
    fn frac_is_none_without_total() {
        let p = Progress::new();
        p.tick(Path::new(r"D:\a"), 10);
        assert!(p.snapshot().frac.is_none());
        p.set_total(100);
        assert!(p.snapshot().frac.is_some());
    }

    #[test]
    fn frac_uses_item_counts_when_byte_total_is_unknown() {
        let p = Progress::new();
        p.set_total_items(10);
        for _ in 0..3 {
            p.tick(Path::new(r"D:a"), 0);
        }
        assert_eq!(p.snapshot().frac, Some(0.3));
    }

    #[test]
    fn completed_item_total_has_zero_eta_without_rate_samples() {
        let p = Progress::new();
        p.set_total_items(2);
        p.tick(Path::new(r"D:a"), 0);
        p.tick(Path::new(r"D:\c"), 0);
        let snap = p.snapshot();
        assert_eq!(snap.eta_low, Some(0));
        assert_eq!(snap.eta_high, Some(0));
        assert!(!snap.estimating);
    }

    #[test]
    fn failed_items_finish_progress_without_claiming_successful_bytes() {
        let p = Progress::new();
        p.set_total_items(3);
        p.set_total(300);
        p.tick(Path::new(r"D:\success"), 100);
        p.tick(Path::new(r"D:\failed"), 0);
        assert_eq!(p.snapshot().frac, Some(2.0 / 3.0));
        p.tick(Path::new(r"D:\skipped"), 0);
        let snap = p.snapshot();
        assert_eq!(snap.done_items, 3);
        assert_eq!(snap.done_bytes, 100);
        assert_eq!(snap.frac, Some(1.0));
        assert_eq!(snap.eta_low, Some(0));
        assert_eq!(snap.eta_high, Some(0));
    }

    #[test]
    fn eta_secs_does_not_bypass_estimating_state() {
        let snap = Snapshot {
            total_bytes: 10 * 1024 * 1024,
            done_bytes: 3 * 1024 * 1024,
            total_items: 0,
            done_items: 0,
            current: String::new(),
            stage: String::new(),
            frac: Some(0.3),
            eta_low: None,
            eta_high: None,
            estimating: true,
            bytes_per_sec: None,
            items_per_sec: None,
        };
        assert_eq!(snap.eta_secs(30.0), None);
    }

    #[test]
    fn eta_waits_for_enough_samples_then_gives_interval() {
        let p = Progress::new();
        p.set_total_items(1000);
        p.set_total(1000);
        let t0 = Instant::now();
        // 每 500 ms 完成 100 件 = 200 件/秒；剩 700 件，约 3.5 秒。
        p.sample_at(t0, 100, 100);
        assert!(p.snapshot().estimating);
        p.sample_at(t0 + Duration::from_millis(500), 200, 200);
        p.sample_at(t0 + Duration::from_millis(1000), 300, 300);
        p.sample_at(t0 + Duration::from_millis(1500), 400, 400);
        let snap = p.snapshot();
        assert!(!snap.estimating, "four stable samples should estimate");
        let low = snap.eta_low.expect("low eta");
        let high = snap.eta_high.expect("high eta");
        assert!(low <= high);
        assert!((2..=5).contains(&low), "low eta {low} out of range");
    }

    #[test]
    fn stage_reset_drops_old_samples() {
        let p = Progress::new();
        p.set_total_items(1000);
        let t0 = Instant::now();
        p.sample_at(t0, 100, 100);
        p.sample_at(t0 + Duration::from_millis(500), 200, 200);
        p.sample_at(t0 + Duration::from_millis(1000), 300, 300);
        assert!(!p.snapshot().estimating);
        p.set_stage("删除");
        assert!(p.snapshot().estimating);
    }

    #[test]
    fn stall_watch_reports_when_nothing_beats() {
        // 并发单测时本进程 CPU 一直在涨，busy 门槛会把报警压掉（这本身是设计）。
        // 这条测的是「真没动静就要报」，所以把门槛抬到不可达，让判定只看 stalled_for。
        std::env::set_var("DUSTLESS_STALL_BUSY_CPU_MS", "999999");
        let p = Progress::new();
        let (tx, rx) = std::sync::mpsc::channel();
        let watch = p.spawn_stall_watch(Duration::from_millis(100), move |stalled| {
            let _ = tx.send(stalled);
        });
        let stalled = rx
            .recv_timeout(Duration::from_secs(6))
            .expect("watchdog should report a stall");
        assert!(stalled >= Duration::from_millis(100));
        drop(watch);
        std::env::remove_var("DUSTLESS_STALL_BUSY_CPU_MS");
    }

    #[test]
    fn beat_resets_the_stall_clock() {
        let p = Progress::new();
        p.tick(Path::new(r"D:\a"), 0);
        let before = p.stalled_for();
        std::thread::sleep(Duration::from_millis(120));
        assert!(p.stalled_for() > before);
        p.beat();
        assert!(p.stalled_for() < Duration::from_millis(60));
    }

    #[test]
    fn throughput_tracks_success_bytes_and_decays_during_stalls() {
        let p = Progress::new();
        let t0 = Instant::now();
        p.rate.lock().unwrap_or_else(|e| e.into_inner()).throughput_points.clear();
        assert_eq!(p.throughput_at(t0, 0, 0), (None, None));
        let sample = p.throughput_at(t0 + Duration::from_secs(1), 20, 2 * 1024 * 1024);
        assert_eq!(sample, (Some(2.0 * 1024.0 * 1024.0), Some(20.0)));
        p.throughput_at(t0 + Duration::from_secs(2), 20, 2 * 1024 * 1024);
        let stalled = p.throughput_at(t0 + Duration::from_secs(4), 20, 2 * 1024 * 1024);
        assert_eq!(stalled, (Some(0.0), Some(0.0)));
        p.set_stage("next");
        assert_eq!(p.snapshot().bytes_per_sec, None);
    }
}
