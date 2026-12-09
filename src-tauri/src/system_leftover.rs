use std::path::PathBuf;

use crate::file_cleanup::CleanupPlan;

fn windows_dir() -> PathBuf {
    PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into()))
}

fn system_drive() -> PathBuf {
    let root = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    PathBuf::from(format!("{}\\", root))
}

/// 系统升级与转储残留：全部需要管理员权限，删除失败会计入「权限不足」而不是报错中断。
pub(crate) fn append_rules(plan: &mut CleanupPlan) {
    // 升级前的旧系统（用完即废，但删除需要管理员 + 取得所有权）
    plan.add_folder(&system_drive().join("Windows.old"));
    // 升级临时目录
    plan.add_folder(&system_drive().join("$WINDOWS.~BT"));
    plan.add_folder(&system_drive().join("$WINDOWS.~WS"));
    plan.add_folder(&system_drive().join("$WinREAgent"));
    // 内核转储与崩溃转储，动辄数 GB
    plan.add_rule(
        &windows_dir(),
        crate::file_cleanup::FileFilter::Pattern("*.dmp".into()),
        false,
        false,
        true,
    );
    plan.add_folder(&windows_dir().join("Minidump"));
    plan.add_folder(&windows_dir().join("LiveKernelReports"));
}