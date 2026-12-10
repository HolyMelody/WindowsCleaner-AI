use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use std::io::Write;

static WRITER: OnceLock<Mutex<Option<std::io::BufWriter<std::fs::File>>>> = OnceLock::new();

fn writer() -> &'static Mutex<Option<std::io::BufWriter<std::fs::File>>> {
    WRITER.get_or_init(|| {
        let file = if crate::config::manifest_enabled() {
            std::env::var_os("APPDATA").and_then(|base| {
                let dir = PathBuf::from(base).join("wc.dyblog.online");
                std::fs::create_dir_all(&dir).ok()?;
                std::fs::File::create(dir.join("last-clean.tsv")).ok()
            })
        } else {
            None
        };
        Mutex::new(file.map(std::io::BufWriter::new))
    })
}

/// Records one deleted path so a cleanup run can be audited afterwards.
pub(crate) fn record(path: &Path) {
    let Ok(mut guard) = writer().lock() else {
        return;
    };
    if let Some(file) = guard.as_mut() {
        let size = std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
        let _ = writeln!(file, "{}\t{}", size, path.display());
        // 立刻落盘，撤销功能要在同一进程内读到刚写的清单。
        let _ = file.flush();
    }
}