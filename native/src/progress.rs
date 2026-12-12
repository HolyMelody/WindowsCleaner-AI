// 清理进度总线：worker 线程只往这里写，界面每 100 ms 读一次快照。
//
// 之前每个文件都 invoke_from_event_loop 回主线程刷模型，几万个文件就是几万次排队，
// 主线程一直处理这些消息，五秒收不到窗口消息，Windows 就把窗口标成「未响应」。
// 现在删文件这条热路径只动原子量，一次内存写，不跨线程调度。

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub struct Progress {
    total_bytes: AtomicU64,
    done_bytes: AtomicU64,
    total_items: AtomicU64,
    done_items: AtomicU64,
    current: Mutex<String>,
    stage: Mutex<String>,
    cancelled: AtomicBool,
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
}

impl Progress {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn set_total(&self, bytes: u64) {
        self.total_bytes.store(bytes, Ordering::Relaxed);
    }

    pub fn set_total_items(&self, items: u64) {
        self.total_items.store(items, Ordering::Relaxed);
    }

    pub fn set_stage(&self, text: &str) {
        if let Ok(mut guard) = self.stage.lock() {
            guard.clear();
            guard.push_str(text);
        }
    }

    /// 删掉一件：热路径，只做两次原子加，名字每 64 件写一次。
    /// 名字对界面没有精度价值（每 300ms 才读一次），但每件都拼一次字符串、
    /// 抢一次 Mutex，在两万个小文件上就是两万次分配——比删除本身还贵。
    pub fn tick(&self, path: &Path, bytes: u64) {
        self.done_bytes.fetch_add(bytes, Ordering::Relaxed);
        let done = self.done_items.fetch_add(1, Ordering::Relaxed);
        if done % 64 == 0 {
            if let Ok(mut guard) = self.current.lock() {
                guard.clear();
                guard.push_str(&short_name(path));
            }
        }
    }

    /// 整项完成（自定路径按条、AI 专清按工具、规则按项）。
    pub fn finish_item(&self, bytes: u64, label: &str) {
        self.done_bytes.fetch_add(bytes, Ordering::Relaxed);
        self.done_items.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut guard) = self.current.lock() {
            guard.clear();
            guard.push_str(label);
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
        let frac = if total_bytes > 0 {
            Some((done_bytes as f32 / total_bytes as f32).clamp(0.0, 1.0))
        } else {
            None
        };
        Snapshot {
            total_bytes,
            done_bytes,
            total_items: self.total_items.load(Ordering::Relaxed),
            done_items: self.done_items.load(Ordering::Relaxed),
            current: self.current.lock().map(|s| s.clone()).unwrap_or_default(),
            stage: self.stage.lock().map(|s| s.clone()).unwrap_or_default(),
            frac,
        }
    }
}

impl Snapshot {
    /// 剩余秒数：拿「已完成的字节 / 已耗时」估，样本太少就不给。
    pub fn eta_secs(&self, elapsed_secs: f32) -> Option<u32> {
        if elapsed_secs < 1.0 || self.done_bytes < 2 * 1024 * 1024 || self.total_bytes == 0 {
            return None;
        }
        let rate = self.done_bytes as f32 / elapsed_secs;
        if rate <= 0.0 {
            return None;
        }
        let left = self.total_bytes.saturating_sub(self.done_bytes) as f32 / rate;
        Some(left.max(0.0).min(3600.0) as u32)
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
}