// 索引基准：--bench-index <盘符>
//
// 一份卷上同时跑两条路，数放在同一张表里：
//   MFT：读 \$MFT 建索引（没有管理员时会退回遍历，note 里写明）
//   遍历：并行 FindFirstFileExW 走全卷
// 然后拿 MFT 的子树和与遍历的总量对账，差多少直接写进 CSV——这是这套东西唯一能自证的地方。
//
// 只读：不写盘、不改属性、不做任何移动。

use std::path::PathBuf;

use crate::health::util;
use crate::move_engine2::index;

pub fn run(args: &[String]) -> i32 {
    let vol = args
        .iter()
        .skip_while(|a| !a.eq_ignore_ascii_case("--bench-index"))
        .nth(1)
        .map(|s| s.chars().next().unwrap_or('C'))
        .unwrap_or('C');
    let out = args
        .iter()
        .position(|a| a.eq_ignore_ascii_case("--out"))
        .and_then(|i| args.get(i + 1).cloned())
        .unwrap_or_else(|| "testlogs/bench-index.csv".to_string());

    println!("bench-index 卷 {vol}:");
    let t0 = std::time::Instant::now();
    let stats = match index::index_volume(vol) {
        Ok(s) => s,
        Err(e) => {
            println!("  失败：{e}");
            return 1;
        }
    };
    let index_ms = t0.elapsed().as_millis() as u64;
    println!(
        "  索引 {} 条（{} 目录 / {} 文件），{}，内存约 {}，{} ms，模式={}",
        stats.entries,
        stats.dirs,
        stats.files,
        util::human(stats.bytes),
        util::human(stats.mem_bytes),
        index_ms,
        stats.mode
    );
    if !stats.note.is_empty() {
        println!("  备注：{}", stats.note);
    }

    // 目录大小查询：抽 200 个已知目录，量单次查询的延迟
    let keys = index::sample_keys(vol, 200);
    let mut lookup_total = 0f64;
    let mut lookup_n = 0u32;
    let mut worst_us = 0f64;
    for key in keys.iter() {
        let path = PathBuf::from(key);
        let t = std::time::Instant::now();
        let _ = index::dir_size(&path);
        let us = t.elapsed().as_secs_f64() * 1e6;
        lookup_total += us;
        lookup_n += 1;
        if us > worst_us {
            worst_us = us;
        }
    }
    let avg_us = if lookup_n > 0 { lookup_total / lookup_n as f64 } else { 0.0 };

    // 遍历：同一卷再来一遍，作为「改动前」的对照
    println!("  现在用并行遍历跑同一个卷（对照）……");
    let t1 = std::time::Instant::now();
    let walked = crate::move_engine2::index::walk::read_volume(vol.to_ascii_uppercase(), &format!("{}:", vol.to_ascii_uppercase()));
    let walk_ms = t1.elapsed().as_millis() as u64;
    let (walk_total, walk_files, walk_dirs) = match &walked {
        Ok(w) => (w.stats.bytes, w.stats.files, w.stats.dirs),
        Err(e) => {
            println!("  遍历失败：{e}");
            (0, 0, 0)
        }
    };
    println!(
        "  遍历 {} 目录 / {} 文件，{}，{} ms",
        walk_dirs,
        walk_files,
        util::human(walk_total),
        walk_ms
    );
    let diff = if walk_total > 0 && stats.mode == "index" {
        (stats.bytes as f64 - walk_total as f64) / walk_total as f64 * 100.0
    } else {
        0.0
    };
    if stats.mode == "index" {
        println!("  对账：索引 {} vs 遍历 {}，差 {:.2}%", util::human(stats.bytes), util::human(walk_total), diff);
    }

    let line = format!(
        "{},{vol},{},{},{},{},{},{},{},{:.1},{:.0},{},{},{}\n",
        util::format_epoch(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
        ),
        stats.mode,
        stats.entries,
        stats.dirs,
        stats.files,
        stats.bytes,
        index_ms,
        walk_ms,
        avg_us,
        worst_us,
        stats.mem_bytes,
        walk_dirs,
        walk_files,
    );
    let path = PathBuf::from(&out);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let header = "ts,volume,mode,entries,dirs,files,bytes,index_ms,walk_ms,lookup_avg_us,lookup_worst_us,mem_bytes,walk_dirs,walk_files\n";
    let needs_header = !path.exists() || std::fs::metadata(&path).map(|m| m.len() == 0).unwrap_or(true);
    let _ = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .and_then(|mut f| {
            use std::io::Write;
            if needs_header {
                f.write_all(header.as_bytes())?;
            }
            f.write_all(line.as_bytes())
        });
    println!("  CSV：{}", path.display());
    0
}
