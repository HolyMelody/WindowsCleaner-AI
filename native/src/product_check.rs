//! Isolated product validation. All fixtures are created with create_new.
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use serde_json::{json, Value};

fn argument<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|s| s == name).and_then(|i| args.get(i + 1)).map(String::as_str)
}

pub(crate) fn cli(args: &[String]) -> Option<i32> {
    let mode = argument(args, "--product-check")?;
    Some(match run(args, mode) {
        Ok(pass) => if pass { 0 } else { 3 },
        Err(error) => { eprintln!("product-check failed {error}"); 2 }
    })
}

fn bin_count() -> io::Result<u64> {
    let mut total = 0;
    for sid in fs::read_dir(r"E:\$Recycle.Bin")? {
        let sid = sid?;
        match fs::read_dir(sid.path()) {
            Ok(entries) => { for entry in entries { entry?; total += 1; } }
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {}
            Err(error) => return Err(error),
        }
    }
    Ok(total)
}

fn environment() -> Value {
    let disks = sysinfo::Disks::new_with_refreshed_list();
    let free = disks.list().iter().find(|d| d.mount_point().to_string_lossy().eq_ignore_ascii_case("E:\\"))
        .map(|d| d.available_space());
    json!({"build": if cfg!(debug_assertions) { "debug" } else { "release" },
        "free_bytes": free, "cpu_pct": crate::bench_tax::bench_disk::sample_cpu_pct(),
        "pid": std::process::id(),
        "unix_ms": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis()})
}

fn record(out: &Arc<Mutex<File>>, ctx: &str, value: Value) -> io::Result<()> {
    let text = serde_json::to_string(&value)?;
    let line = format!("{{\"ctx\":{},{}\n", serde_json::to_string(ctx)?, &text[1..]);
    let mut file = out.lock().map_err(|_| io::Error::other("log lock poisoned"))?;
    file.write_all(line.as_bytes())?;
    file.flush()
}

fn run(args: &[String], mode: &str) -> io::Result<bool> {
    if !matches!(mode, "progress" | "locked") {
        return Err(io::Error::other("expected progress or locked"));
    }
    let output = argument(args, "--out").ok_or_else(|| io::Error::other("missing --out"))?;
    let n: u64 = argument(args, "--n").unwrap_or("6000").parse().map_err(|_|io::Error::other("invalid --n"))?;
    if !(1..=10000).contains(&n) { return Err(io::Error::other("--n must be 1..10000")); }
    let root = PathBuf::from(argument(args, "--root").ok_or_else(|| io::Error::other("missing --root"))?);
    let parent = root.parent().ok_or_else(|| io::Error::other("missing parent"))?.canonicalize()?;
    let base = Path::new(r"E:\DustlessTarget").canonicalize()?;
    if !parent.starts_with(&base) || root.file_name().is_none() {
        return Err(io::Error::other("fixture must be a new directory below E:\\DustlessTarget"));
    }
    let root = parent.join(root.file_name().unwrap());
    fs::create_dir(&root)?;
    let out = Arc::new(Mutex::new(OpenOptions::new().create_new(true).write(true).open(output)?));
    // Classify this exact executable context before using explicit recycling.
    let before = bin_count()?;
    let mut probes = Vec::new();
    for i in 0..40 {
        let path = root.join(format!("probe-{i}.dat"));
        OpenOptions::new().create_new(true).write(true).open(&path)?.write_all(&[0;1024])?;
        probes.push(path);
    }
    let started = Instant::now();
    for path in &probes { fs::remove_file(path)?; }
    let probe_ms = started.elapsed().as_secs_f64() * 1000.0;
    let after = bin_count()?;
    let delta = after as i64 - before as i64;
    let ctx = match delta { 80 => "bin", 0 => "perm", _ => {
        record(&out, "unknown", json!({"event":"probe","bin_before":before,"bin_delta":delta,"ok":40,"sys_ms":probe_ms,"per_item_ms":probe_ms/40.0,"environment":environment()}))?;
        return Err(io::Error::other("ambiguous deletion context"));
    }};
    record(&out, ctx, json!({"event":"probe","bin_before":before,"bin_delta":delta,"ok":40,"sys_ms":probe_ms,"per_item_ms":probe_ms/40.0,"environment":environment()}))?;
    if mode == "locked" { return locked(&root, &out, ctx); }
    for i in 0..n {
        let mut file = OpenOptions::new().create_new(true).write(true).open(root.join(format!("item-{i:05}.tmp")))?;
        file.write_all(&[0x5a;1024])?;
        file.sync_all()?;
    }
    let mut cp = crate::custom_paths::CustomPath::new(root.to_string_lossy(), "dir");
    cp.patterns = vec!["*.tmp".into()];
    let bus = crate::progress::Progress::new();
    bus.set_total(n * 1024);
    bus.set_total_items(n);
    bus.set_stage("删除");
    let bin_before = bin_count()?;
    record(&out, ctx, json!({"event":"start","n":n,"bin_before":bin_before,"environment":environment()}))?;
    let started = Instant::now();
    let stop = Arc::new(AtomicBool::new(false));
    let reader_stop = stop.clone();
    let reader_bus = bus.clone();
    let reader_out = out.clone();
    let samples = Arc::new(Mutex::new(Vec::<(f64, u64, Option<u32>, Option<u32>)>::new()));
    let reader_samples = samples.clone();
    let reader = std::thread::spawn(move || -> io::Result<()> {
        while !reader_stop.load(Ordering::SeqCst) {
            let snapshot = reader_bus.snapshot();
            let elapsed = started.elapsed().as_secs_f64();
            record(&reader_out, ctx, crate::progress_json(&snapshot, (elapsed * 1000.0) as u128))?;
            reader_samples.lock().unwrap().push((elapsed,snapshot.done_items,snapshot.eta_low,snapshot.eta_high));
            std::thread::sleep(Duration::from_millis(250));
        }
        Ok(())
    });
    let result = crate::custom_paths::clean_with(&[cp], Some(bus.clone()));
    let elapsed = started.elapsed().as_secs_f64();
    crate::manifest::flush();
    stop.store(true,Ordering::SeqCst);
    reader.join().map_err(|_|io::Error::other("progress writer panicked"))??;
    let result = result.map_err(io::Error::other)?;
    let sample = samples.lock().unwrap().iter().find(|(_,done,_,_)| *done >= n * 30 / 100).copied();
    let error = sample.and_then(|(at,_,lo,hi)| {
        let remaining = elapsed - at;
        Some((((lo? as f64 + hi? as f64)/2.0 - remaining)/remaining).abs())
    });
    let bin_delta = bin_count()? as i64 - bin_before as i64;
    let pass = result.moved == n && result.failed.is_empty() && bin_delta == (n * 2) as i64 && error.is_some_and(|v|v <= 0.30);
    record(&out,ctx,json!({"event":"done","ok":result.moved,"fail":result.failed,"sys_ms":elapsed*1000.0,"per_item_ms":elapsed*1000.0/result.moved.max(1) as f64,"bin_delta":bin_delta,"sample_30pct":sample,"relative_error_30pct":error,"pass":pass,"environment":environment()}))?;
    Ok(pass)
}

fn locked(root: &Path, out: &Arc<Mutex<File>>, ctx: &str) -> io::Result<bool> {
    let path = root.join("held.tmp");
    let mut held = OpenOptions::new().create_new(true).write(true).share_mode(0).open(&path)?;
    held.write_all(b"locked fixture")?;
    crate::file_cleanup::clear_locked_sample();
    crate::file_cleanup::record_locked(&path);
    let owners = crate::clean::locked_owners();
    let executable = std::env::current_exe()?.file_name().unwrap().to_string_lossy().into_owned();
    let pass = owners.iter().any(|owner|owner.to_lowercase().contains(&executable.to_lowercase()));
    record(out,ctx,json!({"event":"locked-owner","path":path,"pid":std::process::id(),"owners":owners,"pass":pass,"environment":environment()}))?;
    drop(held);
    Ok(pass)
}
