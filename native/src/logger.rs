//! 极简日志：只追加，不轮转。位置 %APPDATA%\wc.dyblog.online\logs\native.log

use std::io::Write;

fn write_line(level: &str, area: &str, title: &str, detail: &str) {
    let Some(base) = std::env::var_os("APPDATA") else {
        return;
    };
    let dir = std::path::PathBuf::from(base)
        .join("wc.dyblog.online")
        .join("logs");
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let line = if detail.is_empty() {
        format!("{stamp} {level} [{area}] {title}\n")
    } else {
        format!("{stamp} {level} [{area}] {title} | {detail}\n")
    };
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("native.log"))
    {
        let _ = file.write_all(line.as_bytes());
    }
}

pub(crate) fn info(area: &str, title: &str, detail: &str) {
    write_line("INFO", area, title, detail);
}

pub(crate) fn error(area: &str, title: &str, detail: &str) {
    write_line("ERR ", area, title, detail);
}
