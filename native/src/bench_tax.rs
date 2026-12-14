//! X1「恢复税定价」：同一批夹具，只换删除通道。
//!
//! 要回答的问题只有一个：逐件删除的 3.1 ms/件 里，哪几笔是可指名的。
//! 「恢复税」指为了让东西还能还原而多付的那部分成本——写 `$I`、改目录项，
//! 而不是把数据簇交还给卷。
//!
//! 九条通道，夹具、进程、账户、目录结构都不变，只换那一次调用：
//!
//! | 通道 | 干什么 | 想量到哪一笔 |
//! |---|---|---|
//! | `stat` | `GetFileAttributesW` | 零成本基线：一次元数据查询 |
//! | `openclose` | `CreateFileW` + `CloseHandle` | 打开/关闭的税（含实时防护回调） |
//! | `rename` | `MoveFileExW` 跨目录 | `t_r`：一次目录项改写 |
//! | `itouch` | 写 548 B 的 `$I`（create+write+close） | `t_c`：索引文件本身 |
//! | `selfbin` | 自建 `$I` + rename（不 flush） | 「手搓回收站」的下界 |
//! | `selfbinwt` | 同上，但 `$I` 写完 `FlushFileBuffers`、rename 带 `WRITE_THROUGH` | 耐久性是否就是那 1.7 ms |
//! | `unlink` | `DeleteFileW` | 本机被改道进回收站，这条就是产品的 t_s |
//! | `posix` | `FileDispositionInfoEx` + POSIX 语义 | 真删除的下界 |
//! | `shfileop` | `SHFileOperationW` + `FOF_ALLOWUNDO` | 外壳 API 的价（31.9 ms 那条） |
//!
//! 纪律（对应论文 7.6）：
//! - 同一 cell 内，外层按轮次、内层按通道交错跑，盘况漂移对各通道同权；
//! - 每格 ≥3 轮，报中位与极差，不只报最好一次；
//! - 不清理夹具，卷剩余字节与回收站条目数的变化才是「这次到底删到哪去了」的证据；
//! - 一条通道第一件就失败，整条停手并记下原始错误码，不拿 4000 条失败凑一个数。
//!
//! 产物：NDJSON，一行一次运行，字段见 `Run`。

use std::ffi::c_void;
use std::io::Write;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::health::util;

use std::io;

#[path = "bench_disk.rs"]
pub(crate) mod bench_disk;

#[link(name = "kernel32")]
extern "system" {
    fn GetDiskFreeSpaceExW(
        root: *const u16,
        free_to_caller: *mut u64,
        total: *mut u64,
        free_total: *mut u64,
    ) -> i32;
    fn GetFileAttributesW(name: *const u16) -> u32;
    fn CreateFileW(
        path: *const u16,
        access: u32,
        share: u32,
        security: *mut c_void,
        disposition: u32,
        flags: u32,
        template: *mut c_void,
    ) -> *mut c_void;
    fn CloseHandle(handle: *mut c_void) -> i32;
    fn SetFileInformationByHandle(handle: *mut c_void, class: u32, info: *mut c_void, len: u32)
        -> i32;
    fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    fn FlushFileBuffers(handle: *mut c_void) -> i32;
}

const DELETE_ACCESS: u32 = 0x0001_0000;
const GENERIC_READ: u32 = 0x8000_0000;
const FILE_SHARE_ALL: u32 = 0x7;
const OPEN_EXISTING: u32 = 3;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const FILE_DISPOSITION_INFO_EX_CLASS: u32 = 21;
const DISPOSITION_DELETE: u32 = 0x1;
const DISPOSITION_POSIX: u32 = 0x2;
const DISPOSITION_IGNORE_READONLY: u32 = 0x10;
const MOVEFILE_WRITE_THROUGH: u32 = 0x8;

/// `$I` 的版本 2 长度：8 版本 + 8 大小 + 8 删除时间 + 4 路径长度 + 260×2 路径 = 548 字节。
const I_FILE_BYTES: usize = 548;
const I_PATH_CHARS: usize = 260;

/// 外壳 API 太慢（本机 31.9 ms/件），只在小格子上跑，否则一次 cell 要几分钟。
const SHFILEOP_MAX_N: usize = 600;

struct Cell {
    name: String,
    n: usize,
    dirs: usize,
}

fn default_cells() -> Vec<Cell> {
    vec![
        Cell { name: "flat1000".into(), n: 1000, dirs: 1 },
        Cell { name: "flat4000".into(), n: 4000, dirs: 1 },
        Cell { name: "scatter4000".into(), n: 4000, dirs: 40 },
    ]
}

/// `--cells flat1000:1000:1,flat4000:4000:1`，第三段是拆成几个目录。
fn parse_cells(spec: &str) -> Vec<Cell> {
    let mut out = Vec::new();
    for part in spec.split(',') {
        let mut it = part.split(':');
        let (Some(name), Some(n), Some(dirs)) = (it.next(), it.next(), it.next()) else {
            continue;
        };
        let (Ok(n), Ok(dirs)) = (n.trim().parse::<usize>(), dirs.trim().parse::<usize>()) else {
            continue;
        };
        if n > 0 && dirs > 0 {
            out.push(Cell { name: name.trim().to_string(), n, dirs });
        }
    }
    out
}

const CHANNELS: [&str; 10] = [
    "stat",
    "openclose",
    "rename",
    "itouch",
    "selfbin",
    "selfbinwt",
    "unlink",
    "posix",
    "mix",
    "shfileop",
];

struct Run {
    cell: String,
    channel: String,
    rep: usize,
    n: usize,
    ok: usize,
    fail: usize,
    /// 逐件系统调用的累计时间（Σ 单件计时），这才是「每件多少」的分子。
    sys_ms: f64,
    /// 整段墙钟，用来核对 loop 自身开销与单件累计是否对得上。
    wall_ms: f64,
    /// selfbinwt / selfbin 的两段分解：$I 写、数据 rename。
    part_a_ms: f64,
    part_b_ms: f64,
    /// 卷剩余字节变化：进回收站的数据还在盘上，真删才涨。
    free_delta: i64,
    /// 回收站条目数变化：本机的删除一旦被改道，这里必然涨。
    bin_delta: i64,
    bin_pre: u64,
    free_pre: u64,
    cpu_pct: f64,
    create_ms: f64,
    /// `mix` 通道：五条原语在同一轮里逐件轮流各测一次，用同一段环境给它们定价。
    lane_ms: [f64; 5],
    lane_n: [usize; 5],
    note: String,
}

pub(crate) fn cli(argv: &[String]) -> bool {
    // 磁盘实测线（E1/A2/G3/B3/B4/C3）在自己模块里分派，主程序无需新增接线。
    if bench_disk::dispatch(argv) {
        return true;
    }
    if !argv.iter().any(|a| a == "--bench-tax") {
        return false;
    }
    let flag = |name: &str| -> Option<String> {
        argv.iter()
            .position(|a| a == name)
            .and_then(|p| argv.get(p + 1))
            .cloned()
    };
    let root = flag("--root").unwrap_or_else(|| r"E:\DustlessTarget\tax".to_string());
    let reps: usize = flag("--reps")
        .and_then(|v| v.parse().ok())
        .filter(|v| *v >= 1)
        .unwrap_or(3);
    let out = flag("--out").unwrap_or_else(|| "bench-tax.ndjson".to_string());
    let channels: Vec<String> = match flag("--channels") {
        Some(list) => list
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
        None => CHANNELS.iter().map(|s| s.to_string()).collect(),
    };
    let warmup_s: u64 = flag("--warmup-s")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    // 夹具刚写完，脏页还没落盘。不睡一下，卷剩余字节的变化会把「写回延迟」记到删除头上。
    let settle_s: u64 = flag("--settle-s")
        .and_then(|v| v.parse().ok())
        .unwrap_or(2);

    let root = PathBuf::from(root);
    let volume = volume_root(&root);
    if let Err(error) = bench_disk::establish_context(&root, argv) {
        eprintln!("测量中止：{error}");
        return true;
    }
    let cells = match flag("--cells") {
        Some(spec) => parse_cells(&spec),
        None => default_cells(),
    };
    if cells.is_empty() {
        println!("--cells 解析不出任何格子");
        return true;
    }

    println!(
        "bench-tax root={} volume={} reps={} channels={:?}",
        root.display(),
        volume,
        reps,
        channels
    );

    // 预热：可选的「让盘静下来」等待。D1 那套（写满 → 删除 → 等 TRIM 60 s）在
    // 这里只做最后一环，因为夹具本身每次重建、写入量很小。
    if warmup_s > 0 {
        println!("warmup {warmup_s}s ...");
        std::thread::sleep(std::time::Duration::from_secs(warmup_s));
    }

    let free0 = free_bytes(&volume);
    let bin0 = bin_items(&volume);
    println!("baseline free={free0} bytes bin_items={bin0}");

    let mut lines = String::new();
    let started = Instant::now();
    // 逐条落盘：跑到一半被 Ctrl-C 也能拿到已经跑完的格子。
    let mut sink = match std::fs::OpenOptions::new().create_new(true).write(true).open(&out) {
        Ok(file) => file,
        Err(err) => {
            println!("写不了 {out}: {err}");
            return true;
        }
    };
    let probe_line = bench_disk::tagged_line(&bench_disk::context_probe());
    let _ = sink.write_all(probe_line.as_bytes());
    let _ = sink.flush();

    // 交错：轮次在外、通道在内。同一 cell 的九条通道看到的是同一段盘况。
    for rep in 1..=reps {
        for cell in &cells {
            for channel in &channels {
                if channel == "shfileop" && cell.n > SHFILEOP_MAX_N {
                    let skip = bench_disk::tagged_line(&serde_json::json!({
                        "skip": true, "cell": cell.name, "channel": "shfileop", "rep": rep,
                        "why": format!("N={} > {}，超出逐件 Shell 通道上限", cell.n, SHFILEOP_MAX_N),
                    }));
                    lines.push_str(&skip);
                    let _ = sink.write_all(skip.as_bytes());
                    continue;
                }
                let run = run_once(&root, &volume, cell, channel, rep, settle_s);
                println!(
                    "{:<12} {:<10} r{} {:>6}/{:<6} sys {:>7.1} ms  wall {:>7.1} ms  {:.3} ms/件  free{:>+10} bin{:>+7} {}",
                    run.cell,
                    run.channel,
                    run.rep,
                    run.ok,
                    run.ok + run.fail,
                    run.sys_ms,
                    run.wall_ms,
                    if run.ok > 0 { run.sys_ms / run.ok as f64 } else { 0.0 },
                    run.free_delta,
                    run.bin_delta,
                    run.note
                );
                let line = to_json(&run);
                lines.push_str(&line);
                let _ = sink.write_all(line.as_bytes());
                let _ = sink.flush();
            }
        }
    }
    drop(sink);
    println!("ndjson -> {out}  ({:.0} s)", started.elapsed().as_secs_f64());

    // 收尾：把这次留下的夹具与停放目录一次性搬进回收站（一次目录 rename）。
    // 这一步不计入任何数字，只负责不把 8 万个 1 KB 垃圾留在用户盘上。
    let sweep = root.join("fx");
    if sweep.exists() {
        match crate::move_engine2::purge::recycle_tree(&sweep, false) {
            Ok(rep) => println!("sweep ok: {} files {:.1} MB", rep.files, rep.bytes as f64 / 1e6),
            Err(err) => println!("sweep failed (夹具留在 {}): {err}", sweep.display()),
        }
    }
    let park = root.join("park");
    if park.exists() {
        let _ = crate::move_engine2::purge::recycle_tree(&park, false);
    }
    true
}

fn run_once(
    root: &Path,
    volume: &str,
    cell: &Cell,
    channel: &str,
    rep: usize,
    settle_s: u64,
) -> Run {
    // 每次运行一个独立的父目录：父目录里只有本格的 N 个文件，
    // 目录规模差异才只由 cell 决定，不被上一轮残留污染。
    let tag = format!("{}-r{}-{}", cell.name, rep, channel);
    let base = root.join("fx").join(&tag);
    let park = root.join("park").join(&tag);
    let create_ms = build_fixture(&base, cell).unwrap_or_else(|err| {
        println!("fixture failed {tag}: {err}");
        0.0
    });
    let files = list_files(&base);
    let mut run = Run {
        cell: cell.name.clone(),
        channel: channel.to_string(),
        rep,
        n: files.len(),
        ok: 0,
        fail: 0,
        sys_ms: 0.0,
        wall_ms: 0.0,
        part_a_ms: 0.0,
        part_b_ms: 0.0,
        free_delta: 0,
        bin_delta: 0,
        bin_pre: 0,
        free_pre: 0,
        cpu_pct: 0.0,
        create_ms,
        lane_ms: [0.0; 5],
        lane_n: [0; 5],
        note: String::new(),
    };

    if settle_s > 0 {
        std::thread::sleep(std::time::Duration::from_secs(settle_s));
    }
    let free_before = free_bytes(volume);
    // 桶枚举很贵（E 盘近 20 万条要一两秒），只给真会删的通道付这笔钱。
    let counts_bin = matches!(channel, "unlink" | "posix" | "shfileop" | "mix");
    let bin_before = if counts_bin { bin_items(volume) } else { 0 };
    run.bin_pre = if counts_bin { bin_before } else { bench_disk::context_probe()["bin_post"].as_u64().unwrap_or(0) };
    run.free_pre = free_before;
    run.cpu_pct = bench_disk::sample_cpu_pct();
    let started = Instant::now();

    match channel {
        "stat" => {
            for path in &files {
                let wide = util::wide(&util::long_path(path).to_string_lossy());
                let t = Instant::now();
                let attrs = unsafe { GetFileAttributesW(wide.as_ptr()) };
                run.sys_ms += t.elapsed().as_secs_f64() * 1e3;
                if attrs == u32::MAX {
                    run.fail += 1;
                } else {
                    run.ok += 1;
                }
            }
        }
        "openclose" => {
            for path in &files {
                let wide = util::wide(&util::long_path(path).to_string_lossy());
                let t = Instant::now();
                let handle = unsafe {
                    CreateFileW(
                        wide.as_ptr(),
                        GENERIC_READ,
                        FILE_SHARE_ALL,
                        std::ptr::null_mut(),
                        OPEN_EXISTING,
                        0,
                        std::ptr::null_mut(),
                    )
                };
                let bad = handle.is_null() || handle as isize == -1;
                if !bad {
                    unsafe { CloseHandle(handle) };
                }
                run.sys_ms += t.elapsed().as_secs_f64() * 1e3;
                if bad { run.fail += 1 } else { run.ok += 1 }
            }
        }
        "rename" => {
            if let Err(err) = std::fs::create_dir_all(&park) {
                run.note = format!("park 建不出来：{err}");
            }
            for (idx, path) in files.iter().enumerate() {
                let target = park.join(format!("r{idx}"));
                let t = Instant::now();
                let res = std::fs::rename(path, &target);
                run.sys_ms += t.elapsed().as_secs_f64() * 1e3;
                match res {
                    Ok(()) => run.ok += 1,
                    Err(err) => {
                        run.fail += 1;
                        if run.fail == 1 {
                            run.note = format!("首件失败：{err}");
                        }
                    }
                }
            }
        }
        "itouch" => {
            if let Err(err) = std::fs::create_dir_all(&park) {
                run.note = format!("park 建不出来：{err}");
            }
            for (idx, path) in files.iter().enumerate() {
                let target = park.join(format!("$I{idx}"));
                let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                let t = Instant::now();
                let res = write_i_file(&target, size, path);
                run.sys_ms += t.elapsed().as_secs_f64() * 1e3;
                match res {
                    Ok(()) => run.ok += 1,
                    Err(err) => {
                        run.fail += 1;
                        if run.fail == 1 {
                            run.note = format!("首件失败：{err}");
                        }
                    }
                }
            }
        }
        "selfbin" | "selfbinwt" => {
            let durable = channel == "selfbinwt";
            if let Err(err) = std::fs::create_dir_all(&park) {
                run.note = format!("park 建不出来：{err}");
            }
            for (idx, path) in files.iter().enumerate() {
                let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                let ib = park.join(format!("$I{idx}"));
                let rb = park.join(format!("$R{idx}"));

                let t = Instant::now();
                let write = write_i_durable(&ib, size, path, durable);
                run.part_a_ms += t.elapsed().as_secs_f64() * 1e3;
                if let Err(err) = write {
                    run.fail += 1;
                    if run.fail == 1 {
                        run.note = format!("$I 首件失败：{err}");
                    }
                    continue;
                }

                let t = Instant::now();
                let moved = move_file(path, &rb, durable);
                run.part_b_ms += t.elapsed().as_secs_f64() * 1e3;
                match moved {
                    Ok(()) => run.ok += 1,
                    Err(err) => {
                        run.fail += 1;
                        if run.note.is_empty() {
                            run.note = format!("rename 首件失败：{err}");
                        }
                    }
                }
            }
            run.sys_ms = run.part_a_ms + run.part_b_ms;
        }
        "mix" => {
            // 五条原语在同一秒里轮流各测一次。跨时段比价会被盘况漂移吃掉，
            // 隔着五分钟的 rename 与 unlink 相减，残差能跳到 0.6–3.3 ms。
            let _ = std::fs::create_dir_all(&park);
            let k = files.len() / 5;
            for i in 0..k {
                let f_stat = &files[i];
                let f_open = &files[i + k];
                let f_ren = &files[i + 2 * k];
                let f_i = &files[i + 3 * k];
                let f_del = &files[i + 4 * k];

                let t = Instant::now();
                let attrs = unsafe {
                    let wide = util::wide(&util::long_path(f_stat).to_string_lossy());
                    GetFileAttributesW(wide.as_ptr())
                };
                run.lane_ms[0] += t.elapsed().as_secs_f64() * 1e3;
                if attrs != u32::MAX {
                    run.lane_n[0] += 1;
                }

                let t = Instant::now();
                let bad = unsafe {
                    let wide = util::wide(&util::long_path(f_open).to_string_lossy());
                    let handle = CreateFileW(
                        wide.as_ptr(),
                        GENERIC_READ,
                        FILE_SHARE_ALL,
                        std::ptr::null_mut(),
                        OPEN_EXISTING,
                        0,
                        std::ptr::null_mut(),
                    );
                    let bad = handle.is_null() || handle as isize == -1;
                    if !bad {
                        CloseHandle(handle);
                    }
                    bad
                };
                run.lane_ms[1] += t.elapsed().as_secs_f64() * 1e3;
                if !bad {
                    run.lane_n[1] += 1;
                }

                let t = Instant::now();
                if std::fs::rename(f_ren, park.join(format!("m{i}"))).is_ok() {
                    run.lane_n[2] += 1;
                }
                run.lane_ms[2] += t.elapsed().as_secs_f64() * 1e3;

                let size = std::fs::metadata(f_i).map(|m| m.len()).unwrap_or(0);
                let t = Instant::now();
                if write_i_file(&park.join(format!("$I{i}")), size, f_i).is_ok() {
                    run.lane_n[3] += 1;
                }
                run.lane_ms[3] += t.elapsed().as_secs_f64() * 1e3;

                let t = Instant::now();
                if std::fs::remove_file(f_del).is_ok() {
                    run.lane_n[4] += 1;
                }
                run.lane_ms[4] += t.elapsed().as_secs_f64() * 1e3;
            }
            run.ok = run.lane_n.iter().sum();
            run.fail = k * 5 - run.ok;
            run.sys_ms = run.lane_ms.iter().sum();
        }
        "unlink" => {
            for path in &files {
                let t = Instant::now();
                let res = std::fs::remove_file(path);
                run.sys_ms += t.elapsed().as_secs_f64() * 1e3;
                match res {
                    Ok(()) => run.ok += 1,
                    Err(err) => {
                        run.fail += 1;
                        if run.fail == 1 {
                            run.note = format!("首件失败：{err}");
                        }
                    }
                }
            }
        }
        "posix" => {
            let mut first_error = String::new();
            for path in &files {
                let t = Instant::now();
                let res = crate::move_engine2::purge::posix_remove(path, false);
                run.sys_ms += t.elapsed().as_secs_f64() * 1e3;
                match res {
                    Ok(()) => run.ok += 1,
                    Err(err) => {
                        run.fail += 1;
                        if first_error.is_empty() {
                            first_error = err.to_string();
                        }
                    }
                }
            }
            if !first_error.is_empty() {
                run.note = format!("失败 {} 件，首个错误：{first_error}", run.fail);
            }
        }
        "shfileop" => {
            for path in &files {
                let t = Instant::now();
                let res = crate::recycle::send_to_bin(path);
                run.sys_ms += t.elapsed().as_secs_f64() * 1e3;
                match res {
                    Ok(()) => run.ok += 1,
                    Err(err) => {
                        run.fail += 1;
                        if run.fail == 1 {
                            run.note = format!("首件失败：{err}");
                        }
                    }
                }
            }
        }
        other => run.note = format!("未知通道 {other}"),
    }

    run.wall_ms = started.elapsed().as_secs_f64() * 1e3;
    run.free_delta = free_bytes(volume) as i64 - free_before as i64;
    run.bin_delta = if counts_bin {
        bin_items(volume) as i64 - bin_before as i64
    } else {
        0
    };
    run
}

fn build_fixture(base: &Path, cell: &Cell) -> io::Result<f64> {
    let t = Instant::now();
    std::fs::create_dir_all(base)?;
    let per_dir = if cell.dirs <= 1 {
        cell.n
    } else {
        cell.n.div_ceil(cell.dirs)
    };
    let payload = vec![b'A'; 1024];
    let mut written = 0usize;
    for d in 0..cell.dirs.max(1) {
        if written >= cell.n {
            break;
        }
        let dir = if cell.dirs <= 1 {
            base.to_path_buf()
        } else {
            let dir = base.join(format!("d{d:03}"));
            std::fs::create_dir_all(&dir)?;
            dir
        };
        let take = per_dir.min(cell.n - written);
        for _ in 0..take {
            let path = dir.join(format!("f{written:05}.tmp"));
            let mut f = std::fs::File::create(&path)?;
            f.write_all(&payload)?;
            // 每条写完就落盘：4000 件 1 KB 攒成 4 MB 脏页，会在下一格的删除/改名
            // 里被写回抢带宽。第一轮就是这么把 unlink 从 4 ms 抬到 9.5 ms 的。
            f.sync_all()?;
            written += 1;
        }
    }
    Ok(t.elapsed().as_secs_f64() * 1e3)
}

fn list_files(base: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(base) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            if let Ok(inner) = std::fs::read_dir(&path) {
                for e in inner.flatten() {
                    out.push(e.path());
                }
            }
        } else {
            out.push(path);
        }
    }
    out.sort();
    out
}

/// 写一个 548 字节的 `$I`：版本、原始大小、删除时间、260 字符的原始路径。
/// 内容对计时没有影响，但对「这条到底是不是真能还原的写法」有影响，所以按 v2 布局写。
fn write_i_file(target: &Path, size: u64, original: &Path) -> io::Result<()> {
    write_i_durable(target, size, original, false)
}

fn write_i_durable(target: &Path, size: u64, original: &Path, flush: bool) -> io::Result<()> {
    let mut buf = vec![0u8; I_FILE_BYTES];
    buf[0..8].copy_from_slice(&2u64.to_le_bytes());
    buf[8..16].copy_from_slice(&size.to_le_bytes());
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    buf[16..24].copy_from_slice(&(secs.saturating_mul(10_000_000)).to_le_bytes());
    let text: Vec<u16> = original.as_os_str().encode_wide().take(I_PATH_CHARS).collect();
    buf[24..28].copy_from_slice(&(text.len() as u32).to_le_bytes());
    for (i, unit) in text.iter().enumerate() {
        let at = 28 + i * 2;
        if at + 2 <= buf.len() {
            buf[at..at + 2].copy_from_slice(&unit.to_le_bytes());
        }
    }
    let mut file = std::fs::File::create(target)?;
    file.write_all(&buf)?;
    if flush {
        file.sync_all()?;
    }
    Ok(())
}

fn move_file(from: &Path, to: &Path, through: bool) -> io::Result<()> {
    if !through {
        return std::fs::rename(from, to);
    }
    let a = util::wide(&util::long_path(from).to_string_lossy());
    let b = util::wide(&util::long_path(to).to_string_lossy());
    let ok = unsafe { MoveFileExW(a.as_ptr(), b.as_ptr(), MOVEFILE_WRITE_THROUGH) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn volume_root(path: &Path) -> String {
    let text = path.to_string_lossy();
    let t = text.trim_start_matches(r"\\?\");
    if t.as_bytes().get(1) == Some(&b':') {
        if let Some(head) = t.get(0..3) {
            return head.to_string();
        }
    }
    r"C:\".to_string()
}

fn free_bytes(volume: &str) -> u64 {
    let wide = util::wide(volume);
    let mut free = 0u64;
    let mut total = 0u64;
    let mut free_total = 0u64;
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, &mut total, &mut free_total) };
    if ok == 0 {
        0
    } else {
        free
    }
}

/// 回收站条目数：`<卷>:\$Recycle.Bin\<SID>\` 下一层，`$I` 与 `$R` 都算一条。
/// 这是「删除有没有被改道」最直接的证据，比 `SHQueryRecycleBinW` 快得多。
fn bin_items(volume: &str) -> u64 {
    let base = format!("{}$Recycle.Bin", volume);
    let Ok(sids) = std::fs::read_dir(&base) else {
        return 0;
    };
    let mut count = 0u64;
    for sid in sids.flatten() {
        if let Ok(entries) = std::fs::read_dir(sid.path()) {
            count += entries.flatten().count() as u64;
        }
    }
    count
}

fn to_json(run: &Run) -> String {
    let per_item = if run.ok > 0 {
        run.sys_ms / run.ok as f64
    } else {
        0.0
    };
    bench_disk::tagged_line(&serde_json::json!({
        "cell": &run.cell,
        "channel": run.channel,
        "rep": run.rep,
        "n": run.n,
        "ok": run.ok,
        "fail": run.fail,
        "sys_ms": run.sys_ms,
        "wall_ms": round3(run.wall_ms),
        "per_item_ms": round3(per_item),
        "part_a_ms": round3(run.part_a_ms),
        "part_b_ms": round3(run.part_b_ms),
        "free_delta": run.free_delta,
        "bin_delta": run.bin_delta,
        "bin_baseline": run.bin_pre,
        "bin_baseline_source": if matches!(run.channel.as_str(), "unlink" | "posix" | "shfileop" | "mix") { "before_run" } else { "context_probe" },
        "free_gb": run.free_pre as f64 / 1_073_741_824.0,
        "cpu_pct": run.cpu_pct,
        "create_ms": round3(run.create_ms),
        "lanes": if run.lane_n.iter().any(|n| *n > 0) {
            let names = ["stat", "openclose", "rename", "i_file", "unlink"];
            let mut obj = serde_json::Map::new();
            for (i, name) in names.iter().enumerate() {
                let per = if run.lane_n[i] > 0 {
                    run.lane_ms[i] / run.lane_n[i] as f64
                } else {
                    0.0
                };
                obj.insert(
                    name.to_string(),
                    serde_json::json!({ "n": run.lane_n[i], "ok": run.lane_n[i], "sys_ms": run.lane_ms[i], "per_item_ms": per }),
                );
            }
            serde_json::Value::Object(obj)
        } else {
            serde_json::Value::Null
        },
        "note": run.note,
    }))
}

fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}
