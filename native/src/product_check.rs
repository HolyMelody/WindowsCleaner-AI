//! Isolated product validation. All fixtures are created with create_new.
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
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
        Err(error) => {
            let backup = argument(args, "--root").and_then(|value| {
                let root = Path::new(value);
                Some(root.parent()?.join(format!("{}.backup", root.file_name()?.to_string_lossy())))
            });
            if let Some(path) = backup.filter(|path| path.exists()) {
                eprintln!("product-check failed {error}; backup retained at {}", path.display());
            } else {
                eprintln!("product-check failed {error}");
            }
            2
        }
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

fn comparable_path(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{}", rest).to_lowercase()
    } else {
        raw.strip_prefix(r"\\?\").unwrap_or(raw).to_lowercase()
    }
}

fn bin_records() -> io::Result<std::collections::HashSet<PathBuf>> {
    let mut paths = std::collections::HashSet::new();
    for sid in fs::read_dir(r"E:\$Recycle.Bin")? {
        let entries = match fs::read_dir(sid?.path()) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => continue,
            Err(error) => return Err(error),
        };
        for entry in entries {
            let entry = entry?;
            if entry.file_name().to_string_lossy().starts_with("$I") { paths.insert(entry.path()); }
        }
    }
    Ok(paths)
}

fn recycle_record_for(path: &Path, before: &std::collections::HashSet<PathBuf>) -> io::Result<Option<PathBuf>> {
    let wanted = comparable_path(&path.to_string_lossy());
    for sid in fs::read_dir(r"E:\$Recycle.Bin")? {
        let sid = sid?;
        let entries = match fs::read_dir(sid.path()) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => continue,
            Err(error) => return Err(error),
        };
        for entry in entries {
            let entry = entry?;
            if !entry.file_name().to_string_lossy().starts_with("$I") { continue; }
            if before.contains(&entry.path()) { continue; }
            let Ok(bytes) = fs::read(entry.path()) else { continue; };
            let Some((original, _)) = crate::undo::parse_record(&bytes) else { continue; };
            if comparable_path(&original) == wanted { return Ok(Some(entry.path())); }
        }
    }
    Ok(None)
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

#[link(name = "bcrypt")]
unsafe extern "system" {
    fn BCryptOpenAlgorithmProvider(algorithm: *mut *mut std::ffi::c_void,
        algorithm_id: *const u16, implementation: *const u16, flags: u32) -> i32;
    fn BCryptGetProperty(object: *mut std::ffi::c_void, property: *const u16,
        output: *mut u8, output_len: u32, result_len: *mut u32, flags: u32) -> i32;
    fn BCryptCreateHash(algorithm: *mut std::ffi::c_void, hash: *mut *mut std::ffi::c_void,
        hash_object: *mut u8, hash_object_len: u32, secret: *mut u8, secret_len: u32, flags: u32) -> i32;
    fn BCryptHashData(hash: *mut std::ffi::c_void, input: *mut u8, input_len: u32, flags: u32) -> i32;
    fn BCryptFinishHash(hash: *mut std::ffi::c_void, output: *mut u8, output_len: u32, flags: u32) -> i32;
    fn BCryptDestroyHash(hash: *mut std::ffi::c_void) -> i32;
    fn BCryptCloseAlgorithmProvider(algorithm: *mut std::ffi::c_void, flags: u32) -> i32;
}

fn ntstatus(result: i32, operation: &str) -> io::Result<()> {
    if result >= 0 { Ok(()) } else { Err(io::Error::other(format!("{operation} failed with NTSTATUS 0x{:08X}", result as u32))) }
}

pub(crate) fn sha256_file(path: &Path) -> io::Result<String> {
    let mut algorithm = std::ptr::null_mut();
    let mut hash = std::ptr::null_mut();
    let mut hash_created = false;
    let mut hash_object = Vec::new();
    let result = (|| {
        let algorithm_id: Vec<u16> = "SHA256".encode_utf16().chain([0]).collect();
        ntstatus(unsafe { BCryptOpenAlgorithmProvider(&mut algorithm, algorithm_id.as_ptr(), std::ptr::null(), 0) }, "BCryptOpenAlgorithmProvider")?;
        let object_length_name: Vec<u16> = "ObjectLength".encode_utf16().chain([0]).collect();
        let hash_length_name: Vec<u16> = "HashDigestLength".encode_utf16().chain([0]).collect();
        let mut object_length = 0u32;
        let mut returned = 0u32;
        ntstatus(unsafe { BCryptGetProperty(algorithm, object_length_name.as_ptr(), &mut object_length as *mut _ as *mut u8, 4, &mut returned, 0) }, "BCryptGetProperty(ObjectLength)")?;
        let mut hash_length = 0u32;
        ntstatus(unsafe { BCryptGetProperty(algorithm, hash_length_name.as_ptr(), &mut hash_length as *mut _ as *mut u8, 4, &mut returned, 0) }, "BCryptGetProperty(HashDigestLength)")?;
        if hash_length != 32 { return Err(io::Error::other(format!("unexpected SHA-256 length {hash_length}"))); }
        hash_object.resize(object_length as usize, 0);
        ntstatus(unsafe { BCryptCreateHash(algorithm, &mut hash, hash_object.as_mut_ptr(), object_length, std::ptr::null_mut(), 0, 0) }, "BCryptCreateHash")?;
        hash_created = true;
        let mut input = File::open(path)?;
        let mut buffer = [0u8; 64 * 1024];
        loop {
            let count = input.read(&mut buffer)?;
            if count == 0 { break; }
            ntstatus(unsafe { BCryptHashData(hash, buffer.as_mut_ptr(), count as u32, 0) }, "BCryptHashData")?;
        }
        let mut digest = [0u8; 32];
        ntstatus(unsafe { BCryptFinishHash(hash, digest.as_mut_ptr(), digest.len() as u32, 0) }, "BCryptFinishHash")?;
        Ok(digest.iter().map(|byte| format!("{byte:02x}")).collect())
    })();
    if hash_created { unsafe { BCryptDestroyHash(hash); } }
    if !algorithm.is_null() { unsafe { BCryptCloseAlgorithmProvider(algorithm, 0); } }
    result
}

fn backup_fixture(source: &Path, backup: &Path) -> io::Result<String> {
    let mut input = File::open(source)?;
    let mut output = OpenOptions::new().create_new(true).write(true).open(backup)?;
    io::copy(&mut input, &mut output)?;
    output.sync_all()?;
    drop(output);
    sha256_file(backup).map_err(|error| io::Error::other(format!(
        "SHA-256 failed for retained backup {}: {error}", backup.display()
    )))
}

#[cfg(test)]
mod hash_tests {
    #[test]
    fn bcrypt_sha256_matches_known_vector() {
        let root = std::env::temp_dir().join(format!("dustless-sha256-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let path = root.join("abc");
        std::fs::write(&path, b"abc").unwrap();
        assert_eq!(super::sha256_file(&path).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        // This disposable fixture is intentionally retained for inspection.
    }
}

fn run(args: &[String], mode: &str) -> io::Result<bool> {
    if !matches!(mode, "progress" | "locked" | "recycle") {
        return Err(io::Error::other("expected progress, locked, or recycle"));
    }
    let output = argument(args, "--out").ok_or_else(|| io::Error::other("missing --out"))?;
    let default_n = if mode == "recycle" { "1" } else { "6000" };
    let n: u64 = argument(args, "--n").unwrap_or(default_n).parse().map_err(|_|io::Error::other("invalid --n"))?;
    if !(1..=10000).contains(&n) { return Err(io::Error::other("--n must be 1..10000")); }
    let root = PathBuf::from(argument(args, "--root").ok_or_else(|| io::Error::other("missing --root"))?);
    let parent = root.parent().ok_or_else(|| io::Error::other("missing parent"))?.canonicalize()?;
    let base = Path::new(r"E:\DustlessTarget").canonicalize()?;
    if !parent.starts_with(&base) || root.file_name().is_none() {
        return Err(io::Error::other("fixture must be a new directory below E:\\DustlessTarget"));
    }
    let root = parent.join(root.file_name().unwrap());
    fs::create_dir(&root)?;
    let backup_root = parent.join(format!("{}.backup", root.file_name().unwrap().to_string_lossy()));
    fs::create_dir(&backup_root)?;
    let out = Arc::new(Mutex::new(OpenOptions::new().create_new(true).write(true).open(output)?));
    record(&out, "unknown", json!({"event":"backup-root","path":backup_root}))?;
    // Classify this exact executable context before using explicit recycling.
    let before = bin_count()?;
    let mut probes = Vec::new();
    for i in 0..40 {
        let path = root.join(format!("probe-{i}.dat"));
        OpenOptions::new().create_new(true).write(true).open(&path)?.write_all(&[0;1024])?;
        let backup = backup_root.join(format!("probe-{i}.dat.backup"));
        let sha256 = backup_fixture(&path, &backup)?;
        record(&out, "unknown", json!({"event":"backup","source":path,"path":backup,"sha256":sha256}))?;
        probes.push(path);
    }
    let started = Instant::now();
    for path in &probes { fs::remove_file(path)?; }
    let probe_ms = started.elapsed().as_secs_f64() * 1000.0;
    let after = bin_count()?;
    let delta = after as i64 - before as i64;
    let ctx = match delta { 80 => "bin", 0 => "perm", _ => {
        record(&out, "unknown", json!({"event":"probe","bin_before":before,"bin_delta":delta,"ok":40,"sys_ms":probe_ms,"per_item_ms":probe_ms/40.0,"backup_path":backup_root,"environment":environment()}))?;
        eprintln!("deletion-context probe failed; backups retained at {}", backup_root.display());
        return Err(io::Error::other("ambiguous deletion context"));
    }};
    record(&out, ctx, json!({"event":"probe","bin_before":before,"bin_delta":delta,"ok":40,"sys_ms":probe_ms,"per_item_ms":probe_ms/40.0,"environment":environment()}))?;
    if mode == "locked" { return locked(&root, &backup_root, &out, ctx); }
    for i in 0..n {
        let path = root.join(format!("item-{i:05}.tmp"));
        let mut file = OpenOptions::new().create_new(true).write(true).open(&path)?;
        file.write_all(&[0x5a;1024])?;
        file.sync_all()?;
        drop(file);
        let backup = backup_root.join(format!("item-{i:05}.tmp.backup"));
        let sha256 = backup_fixture(&path, &backup)?;
        record(&out, ctx, json!({"event":"backup","source":path,"path":backup,"sha256":sha256}))?;
    }
    let mut cp = crate::custom_paths::CustomPath::new(root.to_string_lossy(), "dir");
    cp.patterns = vec!["*.tmp".into()];
    let bus = crate::progress::Progress::new();
    bus.set_total(n * 1024);
    bus.set_total_items(n);
    bus.set_stage("删除");
    let bin_before = bin_count()?;
    let records_before = if mode == "recycle" { bin_records()? } else { Default::default() };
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
            reader_samples.lock().unwrap_or_else(|e| e.into_inner()).push((elapsed,snapshot.done_items,snapshot.eta_low,snapshot.eta_high));
            std::thread::sleep(Duration::from_millis(250));
        }
        Ok(())
    });
    let result = crate::custom_paths::clean_with(&[cp], Some(bus.clone()));
    let elapsed = started.elapsed().as_secs_f64();
    crate::manifest::flush();
    stop.store(true,Ordering::SeqCst);
    reader.join().map_err(|_|io::Error::other("progress writer panicked"))??;
    record(&out, ctx, crate::progress_json(&bus.snapshot(), (elapsed * 1000.0) as u128))?;
    let result = result.map_err(io::Error::other)?;
    if mode == "recycle" {
        let bin_delta = bin_count()? as i64 - bin_before as i64;
        let backup = backup_root.join("item-00000.tmp.backup");
        let expected_hash = sha256_file(&backup)?;
        let restored = if bin_delta == 2 {
            recycle_record_for(&root.join("item-00000.tmp"), &records_before)?
                .and_then(|record| crate::undo::restore_record(&record).ok())
                .is_some_and(|(path, _)| {
                    let restored = PathBuf::from(path);
                    comparable_path(&restored.to_string_lossy())
                        == comparable_path(&root.join("item-00000.tmp").to_string_lossy())
                        && sha256_file(&restored).is_ok_and(|hash| hash == expected_hash)
                })
        } else {
            false
        };
        let pass = result.moved == 1 && result.failed.is_empty() && bin_delta == 2 && restored;
        if !pass { eprintln!("recycle smoke failed; backup retained at {}", backup_root.display()); }
        record(&out, ctx, json!({"event":"recycle-smoke","product_route":"send_to_bin","ok":result.moved,"fail":result.failed,"sys_ms":elapsed*1000.0,"per_item_ms":elapsed*1000.0,"bin_delta":bin_delta,"restore_verified":restored,"pass":pass,"backup_path":backup_root,"environment":environment()}))?;
        return Ok(pass);
    }
    let sample = samples.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(_,done,_,_)| *done >= n * 30 / 100).copied();
    let error = sample.and_then(|(at,_,lo,hi)| {
        let remaining = elapsed - at;
        Some((((lo? as f64 + hi? as f64)/2.0 - remaining)/remaining).abs())
    });
    let bin_delta = bin_count()? as i64 - bin_before as i64;
    let pass = result.moved == n && result.failed.is_empty() && bin_delta == (n * 2) as i64 && error.is_some_and(|v|v <= 0.30);
    if !pass { eprintln!("product smoke failed; backup retained at {}", backup_root.display()); }
    record(&out,ctx,json!({"event":"done","ok":result.moved,"fail":result.failed,"sys_ms":elapsed*1000.0,"per_item_ms":elapsed*1000.0/result.moved.max(1) as f64,"bin_delta":bin_delta,"sample_30pct":sample,"relative_error_30pct":error,"pass":pass,"backup_path":backup_root,"environment":environment()}))?;
    Ok(pass)
}

fn locked(root: &Path, backup_root: &Path, out: &Arc<Mutex<File>>, ctx: &str) -> io::Result<bool> {
    let path = root.join("held.tmp");
    {
        let mut fixture = OpenOptions::new().create_new(true).write(true).open(&path)?;
        fixture.write_all(b"locked fixture")?;
        fixture.sync_all()?;
    }
    let backup = backup_root.join("held.tmp.backup");
    let sha256 = backup_fixture(&path, &backup)?;
    record(out, ctx, json!({"event":"backup","source":path,"path":backup,"sha256":sha256}))?;
    let held = OpenOptions::new().write(true).share_mode(0).open(&path)?;
    crate::file_cleanup::clear_locked_sample();
    crate::file_cleanup::record_locked(&path);
    let owners = crate::clean::locked_owners();
    let executable = std::env::current_exe()?.file_name().unwrap().to_string_lossy().into_owned();
    let pass = owners.iter().any(|owner|owner.to_lowercase().contains(&executable.to_lowercase()));
    if !pass { eprintln!("locked smoke failed; backup retained at {}", backup_root.display()); }
    record(out,ctx,json!({"event":"locked-owner","path":path,"pid":std::process::id(),"owners":owners,"pass":pass,"backup_path":backup_root,"environment":environment()}))?;
    drop(held);
    Ok(pass)
}
