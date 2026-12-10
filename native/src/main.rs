slint::include_modules!();

use std::os::windows::ffi::OsStrExt;
use std::rc::Rc;
use std::time::Instant;

#[link(name = "kernel32")]
extern "system" {
    fn GetLogicalDrives() -> u32;
    fn GetDriveTypeW(root: *const u16) -> u32;
    fn GetDiskFreeSpaceExW(
        dir: *const u16,
        free_to_caller: *mut u64,
        total: *mut u64,
        free: *mut u64,
    ) -> i32;
}

const DRIVE_FIXED: u32 = 3;
const GB: f64 = 1024.0 * 1024.0 * 1024.0;

fn wide(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

struct Disk {
    letter: String,
    used: f64,
    total: f64,
}

fn read_disks() -> Vec<Disk> {
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let letter = format!("{}:", (b'A' + i as u8) as char);
        let root = wide(&format!("{}\\", letter));
        if unsafe { GetDriveTypeW(root.as_ptr()) } != DRIVE_FIXED {
            continue;
        }
        let (mut free_to_caller, mut total, mut free) = (0u64, 0u64, 0u64);
        let ok = unsafe {
            GetDiskFreeSpaceExW(root.as_ptr(), &mut free_to_caller, &mut total, &mut free)
        };
        if ok == 0 || total == 0 {
            continue;
        }
        out.push(Disk {
            letter,
            used: (total - free) as f64 / GB,
            total: total as f64 / GB,
        });
    }
    out
}

fn main() -> Result<(), slint::PlatformError> {
    let ui = MainWindow::new()?;

    let disks = read_disks();
    let system = disks
        .iter()
        .find(|d| d.letter == "C:")
        .or_else(|| disks.first());
    let others: Vec<DriveRow> = disks
        .iter()
        .filter(|d| Some(d.letter.as_str()) != system.map(|s| s.letter.as_str()))
        .map(|d| DriveRow {
            letter: d.letter.clone().into(),
            used: format!("{:.0}", d.used).into(),
            total: format!("{:.0}", d.total).into(),
            pct: (d.used / d.total * 100.0) as f32,
        })
        .collect();

    if let Some(s) = system {
        ui.set_c_used(format!("{:.1}", s.used).into());
        ui.set_c_total(format!("{:.1}", s.total).into());
        ui.set_c_pct((s.used / s.total * 100.0) as f32);
        ui.set_c_pct_label(format!("{:.0}%", s.used / s.total * 100.0).into());
    }
    ui.set_others(slint::ModelRc::new(slint::VecModel::from(others)));

    let started = Instant::now();
    ui.set_foot_note(
        format!(
            "原生预览版 0.1.0 · 盘符数据实时读取，用时 {} ms · 清理动作尚未接回",
            started.elapsed().as_millis().max(1)
        )
        .into(),
    );

    {
        let weak = ui.as_weak();
        ui.on_clean_clicked(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_busy(true);
                ui.set_foot_note("清理引擎还没接回原生界面，下一步接 C 盘专清（含回收站撤销）".into());
                ui.set_busy(false);
            }
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_open_pane(move |pane| {
            if let Some(ui) = weak.upgrade() {
                ui.set_foot_note(format!("入口已接：{pane}（页面还没做）").into());
            }
        });
    }

    // 让回调的 Rc 生命周期跟随窗口
    let _keep: Rc<()> = Rc::new(());
    ui.run()
}