// 复制 / 删除基准的 CLI。只负责「跑一次、如实报数」，多次对照由外面的脚本拼。
//
//   --bench-copy <src> <dst> [--profile data|install] [--verify size|sample|full]
//                            [--legacy] [--workers N] [--cancel-after N]
//   --bench-delete <dir> --mode recycle|posix|legacy|parallel
//
// --legacy 走改动前那条单线程路（同一份二进制、同一份数据，用来做「改动前后」对比）。
// --cancel-after N：N 秒后按停，走的是真事务（prepare + execute），不是复制函数裸跑，
// 这样才能验证「半截暂存被清、源目录复原、journal 记 cancelled」三件事同时成立。

use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Instant;

use super::{copy, purge};
use crate::health::util;

fn value_of(args: &[String], flag: &str) -> Option<String> {
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a.eq_ignore_ascii_case(flag) {
            return it.next().cloned();
        }
    }
    None
}

fn has(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a.eq_ignore_ascii_case(flag))
}

pub fn positional_after(args: &[String], flag: &str, take: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut started = false;
    for a in args {
        if !started {
            if a.eq_ignore_ascii_case(flag) {
                started = true;
            }
            continue;
        }
        if a.starts_with("--") {
            break;
        }
        if out.len() < take {
            out.push(a.clone());
        }
    }
    out
}

fn csv_append(path: &Path, header: &str, line: &str) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let needs_header = !path.exists() || std::fs::metadata(path).map(|m| m.len() == 0).unwrap_or(true);
    let _ = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut f| {
            use std::io::Write;
            if needs_header {
                f.write_all(header.as_bytes())?;
            }
            f.write_all(line.as_bytes())
        });
}

fn now_text() -> String {
    util::format_epoch(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
    )
}

pub fn copy_cli(args: &[String]) {
    let pos = positional_after(args, "--bench-copy", 2);
    let (Some(src), Some(dst)) = (pos.first(), pos.get(1)) else {
        println!("用法：--bench-copy <源目录> <目标目录> [--profile data|install] [--verify size|sample|full] [--legacy] [--workers N] [--cancel-after N]");
        return;
    };
    let src_path = PathBuf::from(src);
    let dst_root = PathBuf::from(dst);
    if !src_path.is_dir() {
        println!("源不是目录：{src}");
        return;
    }

    // 取消语义：走真事务，2 秒后按停，然后检查三件事
    if let Some(secs) = value_of(args, "--cancel-after").and_then(|v| v.parse::<f64>().ok()) {
        cancel_case(&src_path, &dst_root, secs);
        return;
    }

    let legacy = has(args, "--legacy");
    let mut opts = copy::CopyOptions::from_env();
    opts.legacy = legacy;
    opts.cancel = None;
    if let Some(p) = value_of(args, "--profile").and_then(|v| copy::Profile::parse(&v)) {
        opts.profile = p;
    } else if !legacy {
        opts.profile = copy::tree_profile(&src_path);
    }
    if let Some(v) = value_of(args, "--verify").and_then(|v| copy::Verify::parse(&v)) {
        opts.verify = v;
    }
    if let Some(n) = value_of(args, "--workers").and_then(|v| v.parse::<usize>().ok()) {
        opts.workers = n.clamp(1, 32);
    }
    // 复制是不动源的操作，默认宽容：一条读不动的目录不该废掉整份结果。
    // 要复现「严格模式」就加 --strict。
    opts.tolerant = !has(args, "--strict");
    // 跳过清单收集口：复制阶段记下每条跳过的源路径，校验阶段据此把
    // 「明确跳过」与「真的没搬」分开，避免「跳过 478 件」被算成 478 处不一致。
    let sink: std::sync::Arc<std::sync::Mutex<Vec<PathBuf>>> =
        std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    opts.skip_sink = Some(std::sync::Arc::clone(&sink));

    let tag = format!(
        "{}-{}-{}-{}",
        if legacy { "legacy" } else { "engine" },
        opts.profile.text(),
        opts.verify.text(),
        if legacy { 1 } else { opts.workers }
    );
    let dest = dst_root.join(format!("bench-{tag}"));
    let _ = std::fs::remove_dir_all(util::long_path(&dest));

    println!(
        "bench-copy 源={} 目标={} 档={} 校验={} 线程={} 路={}",
        src,
        dest.display(),
        opts.profile.text(),
        opts.verify.text(),
        if legacy { 1 } else { opts.workers },
        if legacy { "legacy" } else { "engine" }
    );

    let mut stats = copy::CopyStats::default();
    let t0 = Instant::now();
    let copy_res = copy::copy_tree_opts(&src_path, &dest, &mut stats, &opts);
    let copy_ms = t0.elapsed().as_millis() as u64;
    if let Err(e) = &copy_res {
        println!("  复制失败：{e}");
        std::process::exit(1);
    }
    let vopts = copy::CopyOptions { legacy: false, ..opts.clone() };
    let t1 = Instant::now();
    let verify_res = copy::verify_tree_opts(&src_path, &dest, &vopts);
    let verify_ms = t1.elapsed().as_millis() as u64;
    let total_ms = copy_ms + verify_ms;

    let files = stats.files.max(1);
    let bytes = stats.bytes;
    let fps = files as f64 / (copy_ms.max(1) as f64 / 1000.0);
    let mbps = bytes as f64 / 1e6 / (copy_ms.max(1) as f64 / 1000.0);
    println!(
        "  复制 {} 文件 / {}，{} ms，{:.0} 文件/秒，{:.1} MB/秒（线程 {}，大文件通道 {}）",
        stats.files,
        util::human(bytes),
        copy_ms,
        fps,
        mbps,
        stats.workers,
        stats.big_files
    );
    if stats.skipped > 0 {
        println!("  ！跳过 {} 条（读不动/没权限/链接，复制不完整）", stats.skipped);
        for note in stats.skip_sample.iter().take(4) {
            println!("    - {note}");
        }
    }
    let mut code = 0i32;
    match verify_res {
        Ok(r) => {
            println!(
                "  校验 {} 文件 / {}，{} ms，{}（读回 {}，档 {}）",
                r.files_src,
                util::human(r.bytes_src),
                verify_ms,
                if verify_ms > 0 { util::human(r.bytes_src / (verify_ms as u64).max(1) * 1000) } else { "—".into() },
                util::human(r.checked_bytes),
                r.mode
            );
            if r.skipped_ok > 0 {
                println!("    {}", r.note);
            }
            if r.skipped_ok > 0 || stats.skipped > 0 {
                code = 3;
            }
        }
        Err(e) => {
            println!("  校验失败：{e}");
            // 宽容模式下「复制完成、但有跳过、校验把跳过算成缺件」属于「不完整但可解释」，
            // 按 3 报；严格模式或没有任何跳过记录时才是硬失败 1。
            code = if opts.tolerant && (stats.skipped > 0 || sink.lock().map(|v| !v.is_empty()).unwrap_or(false)) {
                3
            } else {
                1
            };
        }
    }
    print_breakdown(&stats, copy_ms);
    println!("{}", time_sniff(&src_path, &dest, 8));
    println!("  合计 {} ms", total_ms);

    let line = format!(
        "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{:.0},{:.1},{},{},{},{},{},{},{},{}\n",
        now_text(),
        src,
        dest.display(),
        if legacy { "legacy" } else { "engine" },
        opts.profile.text(),
        opts.verify.text(),
        if legacy { 1 } else { opts.workers },
        stats.files,
        bytes,
        stats.dirs,
        stats.streams,
        copy_ms,
        verify_ms,
        total_ms,
        fps,
        mbps,
        stats.produce_us,
        stats.wait_us / stats.workers.max(1),
        stats.open_us / stats.workers.max(1),
        stats.io_us / stats.workers.max(1),
        stats.meta_us / stats.workers.max(1),
        stats.stat_us / stats.workers.max(1),
        stats.tick_us / stats.workers.max(1),
        stats.finish_us
    );
    csv_append(
        Path::new("testlogs/bench-copy.csv"),
        "ts,src,dst,engine,profile,verify,workers,files,bytes,dirs,streams,copy_ms,verify_ms,total_ms,fps,mbps,produce_us,wait_us,open_us,io_us,meta_us,stat_us,tick_us,finish_us\n",
        &line,
    );

    let _ = std::fs::remove_dir_all(util::long_path(&dest));

    // 退出码分层（决策 2 / 2026-12-24）：0 = 干净通过；3 = 完成但有跳过（不完整、可解释）；
    // 1 = 硬失败。以前一律 0，脚本拿不到「这次到底完整不完整」。
    println!(
        "  退出码 {code}（0=干净 / 3=有跳过 / 1=失败），跳过 {} 条",
        stats.skipped
    );
    std::process::exit(code);
}

/// 把分段计时折算成「占墙钟多少」：worker 段是累加值，除以线程数才是墙钟口径。
/// 收尾抽样核对时间戳：只比修改时间（创建时间系统不复制，资源管理器也不保留，我们跟它一致）。
/// 为什么放在复制结束之后才做：「刚写完的文件」第一次被碰到要等缓存落盘，
/// 在 worker 里逐件核对，量到的是测量工具自己的成本（实测 25 ms/件），不是被测对象。
fn time_sniff(src: &Path, dest: &Path, want: usize) -> String {
    // 自己带着相对路径往下走，不靠 strip_prefix——src 传进来可能是带 \\?\ 的、
    // 也可能是大小写不同的写法，字符串前缀一比就假性不匹配（踩过一次）。
    let mut stack = vec![(src.to_path_buf(), std::path::PathBuf::new())];
    let mut seen = 0usize;
    let mut same = 0usize;
    while let Some((dir, rel_dir)) = stack.pop() {
        if seen >= want {
            break;
        }
        let Ok(rd) = std::fs::read_dir(util::long_path(&dir)) else {
            continue;
        };
        let mut entries: Vec<(std::path::PathBuf, std::ffi::OsString)> = rd
            .flatten()
            .map(|e| (e.path(), e.file_name()))
            .collect();
        entries.sort();
        for (p, name) in entries {
            if seen >= want {
                break;
            }
            let Ok(m) = std::fs::metadata(&p) else {
                continue;
            };
            let rel = rel_dir.join(&name);
            if m.is_dir() {
                stack.push((p, rel));
                continue;
            }
            if !m.is_file() {
                continue;
            }
            seen += 1;
            if !copy::times_differ(&dest.join(&rel), &m) {
                same += 1;
            }
        }
    }
    if seen == 0 {
        return "  时间戳抽样（修改时间）：没有可核对的文件".into();
    }
    format!("  时间戳抽样（修改时间）：{same}/{seen} 与源一致")
}

fn print_breakdown(stats: &copy::CopyStats, copy_ms: u64) {
    let wall = (copy_ms as f64).max(1.0);
    let w = stats.workers.max(1) as f64;
    let pct = |us: u64, divide: f64| us as f64 / 1000.0 / divide / wall * 100.0;
    println!(
        "  分段（占墙钟）：生产 {:.0}% · 空等 {:.0}% · 存在检查 {:.0}% · 读写 {:.0}% · 元数据 {:.0}% · 读属性 {:.0}% · 回调 {:.0}% · 收尾 {:.0}% · 时间戳收尾 {:.0}% · 任务总时长 {:.0}%",
        pct(stats.produce_us, 1.0),
        pct(stats.wait_us, w),
        pct(stats.open_us, w),
        pct(stats.io_us, w),
        pct(stats.meta_us, w),
        pct(stats.stat_us, w),
        pct(stats.tick_us, w),
        pct(stats.finish_us, 1.0),
        pct(stats.times_all_us, 1.0),
        pct(stats.task_us, w)
    );
    println!(
        "  时间戳判定：需要补设 {} 件 · 系统已设对跳过 {} 件",
        stats.times_hit, stats.times_fit
    );
    println!(
        "  分段（原值，µs）：生产 {} · 空等 {} · 存在检查 {} · 读写 {} · 元数据 {} · 读属性 {} · 回调 {} · 收尾 {}（worker 项已 ÷{}）",
        stats.produce_us,
        stats.wait_us / stats.workers.max(1),
        stats.open_us / stats.workers.max(1),
        stats.io_us / stats.workers.max(1),
        stats.meta_us / stats.workers.max(1),
        stats.stat_us / stats.workers.max(1),
        stats.tick_us / stats.workers.max(1),
        stats.finish_us,
        stats.workers.max(1)
    );
}

/// 取消：用真事务（prepare + execute），N 秒后按停。
fn cancel_case(src: &Path, dst_root: &Path, secs: f64) {
    super::clear_cancel();
    let plan = match super::prepare(src, Some(dst_root)) {
        Ok(p) => p,
        Err(e) => {
            println!("取消用例：prepare 被拒：{e}");
            return;
        }
    };
    println!("取消用例：{} → {}，{:.1} 秒后按停", plan.source, plan.dest, secs);
    let flag = super::cancel_flag();
    flag.store(false, Ordering::Relaxed);
    let t = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs_f64(secs));
        flag.store(true, Ordering::Relaxed);
    });
    let started = Instant::now();
    let res = super::execute(&plan);
    let _ = t.join();
    let ms = started.elapsed().as_millis() as u64;
    match res {
        Ok(()) => println!("  取消用例失败：{ms} ms 就搬完了，取消没赶上（换更大的源或更短的 --cancel-after）"),
        Err(e) => {
            println!("  execute 返回：{e}（{ms} ms）");
            let journal = super::Journal::for_id(&plan.id);
            let stage = journal.last_stage().unwrap_or_default();
            let has_cancel = journal.records().iter().any(|r| r.stage == "cancelled");
            let staged_gone = !util::exists(Path::new(&plan.staged));
            let source_back = util::exists(Path::new(&plan.source));
            let staging_gone = !util::exists(Path::new(&plan.dest_staging));
            let src_size = util::size_of(Path::new(&plan.source), 60_000);
            println!(
                "  账：最后阶段={stage} cancelled 记录={} 暂存已清={} 源已复原={}（{} 文件 / {}） 目标暂存已清={}",
                has_cancel,
                staged_gone,
                source_back,
                src_size.files,
                util::human(src_size.bytes),
                staging_gone
            );
            let ok = has_cancel && staged_gone && source_back && staging_gone;
            println!("  结论：{}", if ok { "取消语义成立" } else { "取消语义不成立，见上" });
        }
    }
    super::clear_cancel();
}

/// 同卷 / 跨卷移动：直接调 `rename_or_copy`，把判卷结果和耗时一起打出来。
/// 这条口子存在的意义只有一个——「同卷移动到底走没走 rename」以前只能靠猜。
///
///   --bench-move <源目录> <目标路径>
pub fn move_cli(args: &[String]) {
    let pos = positional_after(args, "--bench-move", 2);
    let (Some(src), Some(dst)) = (pos.first(), pos.get(1)) else {
        println!("用法：--bench-move <源目录> <目标路径>");
        return;
    };
    let from = PathBuf::from(src);
    let to = PathBuf::from(dst);
    if !util::exists(&from) {
        println!("源不在：{src}");
        return;
    }
    let facts = util::size_of(&from, 60_000);
    let route = if super::same_volume(&from, &to) { "rename" } else { "copy" };
    println!(
        "bench-move {} → {}（{} 文件 / {}）判定={}",
        from.display(),
        to.display(),
        facts.files,
        util::human(facts.bytes),
        route
    );
    let t0 = Instant::now();
    let res = super::rename_or_copy(&from, &to);
    let micros = t0.elapsed().as_micros();
    let ms = (micros / 1000) as u64;
    let ok = res.is_ok();
    match res {
        Ok(()) => {
            let back = util::size_of(&to, 60_000);
            println!(
                "  完成 {ms} ms（{micros} µs）· 目标 {} 文件 / {} · {}",
                back.files,
                util::human(back.bytes),
                if back.files == facts.files { "文件数一致" } else { "文件数对不上" }
            );
        }
        Err(e) => println!("  失败：{e}"),
    }
    csv_append(
        Path::new("testlogs/bench-move.csv"),
        "ts,from,to,route,files,bytes,ms,micros,ok\n",
        &format!(
            "{},{},{},{},{},{},{},{},{}\n",
            now_text(),
            from.display(),
            to.display(),
            route,
            facts.files,
            facts.bytes,
            ms,
            micros,
            ok
        ),
    );
}

pub fn delete_cli(args: &[String]) {
    let pos = positional_after(args, "--bench-delete", 1);
    let Some(dir) = pos.first() else {
        println!("用法：--bench-delete <目录> --mode recycle|posix|legacy|parallel");
        std::process::exit(2);
    };
    let mode = value_of(args, "--mode")
        .and_then(|v| purge::Mode::parse(&v))
        .unwrap_or(purge::Mode::Posix);
    let path = PathBuf::from(dir);
    if !util::exists(&path) {
        println!("不存在：{dir}");
        std::process::exit(2);
    }
    let bytes_hint = util::size_of(&path, 60_000);
    println!(
        "bench-delete {} 档={} 预估 {} 文件 / {}",
        dir,
        mode.text(),
        bytes_hint.files,
        util::human(bytes_hint.bytes)
    );
    let t0 = Instant::now();
    let res = purge::delete_tree(&path, mode, None);
    let ms = t0.elapsed().as_millis() as u64;
    // 退出码要用到的两个现场量：收尾还剩多少件、删失败多少条。
    let mut left_after = 0u64;
    let mut failed_after = 0usize;
    match res {
        Ok(r) => {
            failed_after = r.failed.len();
            let fps = r.files as f64 / (ms.max(1) as f64 / 1000.0);
            println!(
                "  完成 {} 文件 / {}，失败 {}，{} ms，{:.0} 文件/秒，可恢复={}，去向={}",
                r.files,
                util::human(r.bytes),
                r.failed.len(),
                ms,
                fps,
                r.recoverable,
                if r.where_to.is_empty() { "—" } else { &r.where_to }
            );
            if !r.note.is_empty() {
                println!("  备注：{}", r.note);
            }
            // 删除调用说成功，不代表文件真没了：本机 E 盘就是 200 件「删完」一件没少。
            // 这里数一次现场，把这种谎报直接打出来，别让假数字进 CSV。
            let left = count_left(&path, 1_000_000);
            left_after = left;
            if left > 0 {
                println!(
                    "  ！实际还剩 {left} 件：删除调用返回成功但文件仍在（卷级删除被拦截），这组不能算删除性能"
                );
                println!("  不记账：这组数字拒绝写入 testlogs/bench-delete.csv，先修删除路径再重跑");
                // 退出码 3 = 完成但不完整（有件没删掉）。脚本拿这个码就能判"这组数字不可用"，
                // 不必再去 grep 输出文字。
                std::process::exit(3);
            }
            let line = format!(
                "{},{},{},{},{},{},{},{},{},{},{:.0}\n",
                now_text(),
                dir,
                mode.text(),
                r.files,
                r.dirs,
                r.bytes,
                ms,
                r.failed.len(),
                r.recoverable,
                r.one_shot,
                fps
            );
            csv_append(
                Path::new("testlogs/bench-delete.csv"),
                "ts,dir,mode,files,dirs,bytes,ms,failed,recoverable,one_shot,fps\n",
                &line,
            );
        }
        Err(e) => {
            println!("  失败：{e}");
            std::process::exit(1);
        }
    }
    // 退出码：0 = 真删干净（现场已空、无失败件）；3 = 完成但不完整。
    if left_after > 0 || failed_after > 0 {
        std::process::exit(3);
    }
    std::process::exit(0);
}

/// 规则清理的分段基准：先纯枚举一遍（只数，不匹配不删），再按真实规则清理一遍，
/// 最后报出「枚举 / 扫描+匹配 / 整搬 / 逐件删除」各花了多少。
/// 存在的意义：清 4000 个文件 1.47 秒，如果不知道这 1.47 秒里枚举占多少，
/// 就没法判断该优化扫描器还是该优化删除。
pub fn clean_cli(args: &[String]) {
    let pos = positional_after(args, "--bench-clean", 1);
    let Some(dir) = pos.first() else {
        println!("用法：--bench-clean <目录> [--mode recycle|direct] [--pattern <通配符>]");
        return;
    };
    let path = PathBuf::from(dir);
    if !util::exists(&path) {
        println!("不存在：{dir}");
        return;
    }
    let direct = value_of(args, "--mode").is_some_and(|v| v.eq_ignore_ascii_case("direct"));
    println!("bench-clean {dir} 档={}", if direct { "direct" } else { "recycle" });

    // 第一遍：纯枚举。只数目录项，不做路径拼接、不做规则匹配、不删任何东西。
    // 这一遍量的是「Windows 把目录列出来」本身的价格，是清理耗时的地板。
    let mut stack = vec![path.clone()];
    let mut enum_dirs = 0u64;
    let mut enum_files = 0u64;
    let mut enum_bytes = 0u64;
    let enum_started = Instant::now();
    while let Some(dir_now) = stack.pop() {
        enum_dirs += 1;
        let _ = crate::scan::for_each_entry(&dir_now, |name, attrs, size| {
            if name.len() == 1 && name[0] == b'.' as u16 {
                return;
            }
            if name.len() == 2 && name[0] == b'.' as u16 && name[1] == b'.' as u16 {
                return;
            }
            if attrs & crate::scan::ATTR_DIRECTORY != 0 {
                let mut child = dir_now.clone();
                child.push(std::ffi::OsString::from_wide(name));
                stack.push(child);
            } else {
                enum_files += 1;
                enum_bytes += size;
            }
        });
    }
    let enum_ms = enum_started.elapsed().as_millis() as u64;
    println!(
        "  纯枚举 {} 目录 / {} 文件 / {}，{} ms（{:.0} 文件/秒）",
        enum_dirs,
        enum_files,
        util::human(enum_bytes),
        enum_ms,
        enum_files as f64 / (enum_ms.max(1) as f64 / 1000.0)
    );

    // 第二遍：真实清理。规则 = 该目录下全部文件。
    crate::file_cleanup::stages_reset();
    let mut plan = crate::file_cleanup::CleanupPlan::default();
    match value_of(args, "--pattern") {
        Some(pat) => plan.add_rule(
            &path,
            crate::file_cleanup::FileFilter::Pattern(pat.to_string()),
            true,
            true,
            false,
        ),
        None => plan.add_folder(&path),
    }
    plan.set_direct(direct);
    let started = Instant::now();
    let result = plan.run_observed(&|_| {}, &|_, _| {});
    let wall_ms = started.elapsed().as_millis() as u64;
    let stages = crate::file_cleanup::stages_text();
    println!("  规则清理 墙钟 {wall_ms} ms");
    println!("  分段 {stages}");
    println!(
        "  错误 {} 条，剩余存在={}",
        result.errors.len(),
        util::exists(&path)
    );
    let numbers: Vec<String> = ["dirs=", "files=", "scan=", "whole=", "delete="]
        .iter()
        .map(|key| {
            stages
                .split_whitespace()
                .find(|part| part.starts_with(key))
                .unwrap_or(key)
                .trim_end_matches("ms")
                .to_string()
        })
        .collect();
    let line = format!(
        "{},{},{},{},{},{},{},{},{}\n",
        now_text(),
        dir,
        if direct { "direct" } else { "recycle" },
        enum_files,
        enum_bytes,
        wall_ms,
        enum_ms,
        numbers.join(","),
        result.errors.len()
    );
    csv_append(
        Path::new("testlogs/bench-clean.csv"),
        "ts,dir,mode,files,bytes,wall_ms,enum_ms,dirs,files_seen,scan_ms,whole_ms,delete_ms,errors\n",
        &line,
    );
}

#[link(name = "shell32")]
extern "system" {
    fn SHEmptyRecycleBinW(hwnd: isize, root: *const u16, flags: u32) -> i32;
}

/// 系统通道：SHEmptyRecycleBinW。0x1 不确认 / 0x2 不显示进度 / 0x4 静音。
unsafe fn empty_via_shell(root: &str) -> i32 {
    let wide: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
    SHEmptyRecycleBinW(0, wide.as_ptr(), 0x1 | 0x2 | 0x4)
}

/// `--bench-empty <卷> [--sys]`：清一卷回收站，报墙钟与项均。
/// 不带 `--sys` 走产品里那条路径（逐项 remove_file / remove_dir_all），
/// 带 `--sys` 走系统的 SHEmptyRecycleBinW，用来量「系统自带」这一行。
/// 这个动作不可逆，所以只按卷跑，一次一卷。
pub fn empty_cli(args: &[String]) {
    let pos = positional_after(args, "--bench-empty", 1);
    let Some(raw) = pos.first() else {
        println!("用法：--bench-empty <卷，如 E:> [--sys]");
        return;
    };
    let letter = if raw.ends_with(':') { raw.clone() } else { format!("{raw}:") };
    let sys = has(args, "--sys");
    println!(
        "bench-empty {letter} 通道={}",
        if sys { "系统 SHEmptyRecycleBinW" } else { "本实现 并行删（$I 侧车取大小）" }
    );
    let started = Instant::now();
    let mut files = 0u64;
    let mut dirs = 0u64;
    let mut skipped = 0u64;
    let mut bytes = 0u64;
    if sys {
        let hr = unsafe { empty_via_shell(&format!("{letter}\\")) };
        println!("  返回 {hr:#010x}（0 = S_OK，负数 = HRESULT 失败）");
    } else {
        // 走产品那条路（clean::purge_recycle_volume），不再调 health 那一份复刻实现：
        // 基准量的必须是用户真正在跑的那条代码，否则数字赢了自己也没意义。
        //
        // 这里曾经写成 `letter.trim_end_matches(':')` 再拼一个反斜杠，
        // 得到的根是 `C\`（冒号被 trim 掉了），拼出 `C\$Recycle.Bin` 这个非法路径，
        // 于是清空 C/D 两盘都打「回收站本来就是空的 / 0 条目 / 0 ms」并以退出码 0 结束。
        // 2026-12-24 提权实测（日志 rb-empty-c-fix.txt）靠新加的「过程说明」抓到
        // 「读不到属性：os error 3」，才定位到这里。`letter` 本身就是 `C:`，
        // 直接拼反斜杠即可。
        let root = format!("{letter}\\");
        // 28 万条要跑几分钟，期间一句话都不给就等于用户说的「在那删半天」。
        // 每 5 秒打一行：已删多少、多少项/秒。
        let p = crate::progress::Progress::new();
        p.set_stage(&format!("清空 {root} 回收站"));
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (watch, halt) = (p.clone(), stop.clone());
        let beat = std::thread::spawn(move || {
            use std::io::Write;
            while !halt.load(std::sync::atomic::Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_secs(5));
                if halt.load(std::sync::atomic::Ordering::Relaxed) { break; }
                let snap = watch.snapshot();
                println!(
                    "  … 已删 {} 项 / {}，{:.0} 项/秒",
                    snap.done_items,
                    util::human(snap.done_bytes),
                    snap.items_per_sec.unwrap_or(0.0)
                );
                let _ = std::io::stdout().flush();
            }
        });
        let out = crate::clean::purge_recycle_volume(&root, Some(p.as_ref()));
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = beat.join();
        files = out.files;
        dirs = out.dirs;
        skipped = out.skipped;
        bytes = out.bytes;
        println!("  {}", crate::clean::recycle_report_line(&root, &out));
        println!(
            "  账目：条目 {}（文件 {} + 目录 {}）· 跳过 {} · {} · 墙钟 {} ms",
            out.removed,
            out.files,
            out.dirs,
            out.skipped,
            util::human(out.bytes),
            out.ms
        );
        let per_sec = out.removed as f64 / (out.ms.max(1) as f64 / 1000.0);
        let file_per_sec = out.files as f64 / (out.ms.max(1) as f64 / 1000.0);
        println!(
            "  速率：{:.0} 条目/秒 · {:.0} 文件/秒（条目含 $I 侧车，文件才是磁盘上的活）",
            per_sec, file_per_sec
        );
        if out.skipped > 0 {
            // 「跳过 N 条」必须给前几条原因，否则又是「删半天、全部跳过、不知道为什么」。
            println!("  跳过原因（最多前 4 条）：");
            for reason in &out.reasons {
                println!("    - {reason}");
            }
        }
        if !out.notes.is_empty() {
            // 枚举失败、SID 桶列不出来这类过程说明必须打出来：
            // 否则「0 条目 0 ms」会被读成「桶是空的」，实际是根本没列出来。
            println!("  过程说明：");
            for note in &out.notes {
                println!("    - {note}");
            }
        }
    }
    let ms = started.elapsed().as_millis() as u64;
    println!("  墙钟 {ms} ms");
    let line = format!(
        "{},{},{},{},{},{},{},{},{}\n",
        now_text(),
        letter,
        if sys { "sys" } else { "ours" },
        ms,
        files,
        dirs,
        skipped,
        bytes,
        if ms > 0 { (files as f64 * 1000.0 / ms as f64).round() as u64 } else { 0 }
    );
    csv_append(
        Path::new("testlogs/bench-empty.csv"),
        "ts,volume,channel,wall_ms,payload_files,dirs,skipped,bytes,payload_files_per_sec\n",
        &line,
    );
}


/// 数一遍现场还剩多少件（含子目录）。`budget` 是上限，防止在坏盘上数到天荒地老。
fn count_left(root: &std::path::Path, budget: u64) -> u64 {
    let mut stack = vec![root.to_path_buf()];
    let mut files = 0u64;
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            files += 1;
            if files >= budget {
                return files;
            }
            if entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
                stack.push(entry.path());
            }
        }
    }
    files
}

