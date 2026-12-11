// 占用检测：只查、不杀。
//
// 上游这里是最伤用户的一段（L785-802 用 taskkill /F 强杀）。强杀的后果：
// 浏览器 WAL 没 checkpoint（最新登录写入丢）、Office 未保存文档丢、
// 数据库文件半写。搬迁这种「不着急」的动作没有任何理由杀进程。
//
// 所以这里只做一件事：把「谁在用这个目录」列清楚，交给用户自己关。
// 覆盖范围（比上游只比 exe 路径宽得多）：
//   1. 进程主模块路径（QueryFullProcessImageNameW）
//   2. 已加载 DLL 路径（EnumProcessModulesEx）——绿色软件常把 dll 从安装目录加载
//   3. 服务 ImagePath（SCM：EnumServicesStatusExW + QueryServiceConfigW）
//   4. 自启项（HKCU/HKLM 的 Run/RunOnce，含 Wow6432Node）
//   5. 计划任务 Action（%WINDIR%\System32\Tasks 下 XML 里的 Command/Arguments）
//   6. 兜底：Restart Manager（RmRegisterResources）——注册表/服务都查不到的文件锁

use std::path::{Path, PathBuf};

use serde::Serialize;
use winreg::enums::*;
use winreg::RegKey;

use crate::health::util;

#[derive(Debug, Clone, Serialize)]
pub struct BusyHit {
    pub kind: String,
    pub name: String,
    pub detail: String,
    pub pid: Option<u32>,
}

#[link(name = "kernel32")]
extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut std::ffi::c_void;
    fn QueryFullProcessImageNameW(h: *mut std::ffi::c_void, flags: u32, buf: *mut u16, size: *mut u32) -> i32;
    fn K32EnumProcessModules(h: *mut std::ffi::c_void, modules: *mut *mut std::ffi::c_void, size: u32, needed: *mut u32) -> i32;
    fn K32GetModuleFileNameExW(h: *mut std::ffi::c_void, module: *mut std::ffi::c_void, buf: *mut u16, size: u32) -> u32;
}

#[link(name = "advapi32")]
extern "system" {
    fn OpenSCManagerW(machine: *const u16, database: *const u16, access: u32) -> *mut std::ffi::c_void;
    fn EnumServicesStatusExW(
        mgr: *mut std::ffi::c_void,
        info_level: u32,
        service_type: u32,
        service_state: u32,
        buf: *mut u8,
        size: u32,
        needed: *mut u32,
        returned: *mut u32,
        resume: *mut u32,
        group: *const u16,
    ) -> i32;
    fn OpenServiceW(mgr: *mut std::ffi::c_void, name: *const u16, access: u32) -> *mut std::ffi::c_void;
    fn QueryServiceConfigW(svc: *mut std::ffi::c_void, buf: *mut u8, size: u32, needed: *mut u32) -> i32;
    fn CloseServiceHandle(h: *mut std::ffi::c_void) -> i32;
}

#[link(name = "rstrtmgr")]
extern "system" {
    fn RmStartSession(handle: *mut u32, flags: u32, key: *mut u16) -> u32;
    fn RmRegisterResources(
        handle: u32,
        files: u32,
        file_names: *const *const u16,
        applications: u32,
        app_names: *const *const u16,
        services: u32,
        service_names: *const *const u16,
    ) -> u32;
    fn RmGetList(
        handle: u32,
        needed: *mut u32,
        count: *mut u32,
        info: *mut RmProcessInfo,
        reboot_reasons: *mut u32,
    ) -> u32;
    fn RmEndSession(handle: u32) -> u32;
}

#[repr(C)]
struct RmUniqueProcess {
    pid: u32,
    start: u64,
}

#[repr(C)]
struct RmProcessInfo {
    process: RmUniqueProcess,
    app_name: [u16; 256],
    service_name: [u16; 64],
    app_type: u32,
    app_status: u32,
    ts_session: u32,
    restart: u32,
}

const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const PROCESS_VM_READ: u32 = 0x0010;
const SC_MANAGER_ENUMERATE_SERVICE: u32 = 0x0004;
const SERVICE_QUERY_CONFIG: u32 = 0x0001;
const SERVICE_WIN32: u32 = 0x30;
const SERVICE_STATE_ALL: u32 = 0x3;

fn normalized(text: &str) -> String {
    text.replace('/', "\\").to_lowercase()
}

/// 路径是否落在 source 里（含 source 本身）。
fn inside(candidate: &Path, source: &Path) -> bool {
    let c = normalized(&util::long_path(candidate).to_string_lossy());
    let s = normalized(&util::long_path(source).to_string_lossy());
    c.starts_with(&s)
}

fn image_path_of(pid: u32) -> Option<PathBuf> {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() || handle as isize == -1 {
        return None;
    }
    let mut buf = vec![0u16; 1024];
    let mut size = buf.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size) } != 0;
    util::close_handle(handle);
    if !ok {
        return None;
    }
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..size as usize])))
}

fn mark_hit(vec: &mut Vec<BusyHit>, kind: &str, name: String, detail: String, pid: Option<u32>) {
    if vec.iter().any(|h| h.kind == kind && h.name == name) {
        return;
    }
    vec.push(BusyHit {
        kind: kind.to_string(),
        name,
        detail,
        pid,
    });
}

/// 进程是否属于 Windows 自身组件（System32 / SysWOW64 / WinSxS）。
///
/// 为什么需要这条：模块枚举是整个占用检测里最贵的一段——每个进程要
/// EnumProcessModules 再对每个模块调一次 GetModuleFileNameExW，系统进程动辄
/// 100 到 300 个模块。实测（16 GB / i5-11300H / 本机 250 多个进程）全量扫
/// 一遍 14.9 s，而整次搬迁的准备阶段才几秒，用户看到的就是「点了没反应」。
///
/// 跳过的代价：System32 里的进程被第三方软件塞进 dll 的概率极低（唯一的现实
/// 例外是 shell 扩展和 COM 组件，它们通常落在 explorer / dllhost / rundll32
/// 里，这三个保留枚举）。svchost 里挂的第三方 ServiceDll 同样会漏，这类靠
/// services_using 与 Restart Manager 兜底。
fn system_owned(image: &Path) -> bool {
    const KEEP: [&str; 3] = ["explorer.exe", "dllhost.exe", "rundll32.exe"];
    let name = image
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if KEEP.contains(&name.as_str()) {
        return false;
    }
    let text = normalized(&image.to_string_lossy());
    let win = normalized(&std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into()));
    for sub in ["\\system32\\", "\\syswow64\\", "\\winsxs\\", "\\windowspowershell\\"] {
        let prefix = format!("{win}{sub}");
        if text.starts_with(&prefix) {
            return true;
        }
    }
    false
}

/// 在 pid 的模块列表里找第一个落在 source 里的模块。
///
/// 用 Toolhelp 模块快照而不是 EnumProcessModules + GetModuleFileNameExW：
/// 后者要跨进程读目标进程的 PEB 加载链表，对每个模块再取一次路径，进程被换出
/// 内存时每次都是缺页。本机实测（250 个进程，筛掉系统进程后）串行 6.8 s，
/// 开 6 线程也只是 5–8 s——瓶颈在跨进程读取，不在线程数。
/// Toolhelp 由内核一次性给出模块表，一次遍历拿到名字和路径。
fn first_module_in(pid: u32, source: &Path) -> Option<PathBuf> {
    #[repr(C)]
    struct ModuleEntry {
        size: u32,
        module_id: u32,
        process: u32,
        global_usage: u32,
        process_usage: u32,
        base: *mut std::ffi::c_void,
        base_size: u32,
        handle: *mut std::ffi::c_void,
        name: [u16; 256],
        path: [u16; 260],
    }
    const TH32CS_SNAPMODULE: u32 = 0x0000_0008;
    const TH32CS_SNAPMODULE32: u32 = 0x0000_0010;
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> *mut std::ffi::c_void;
        fn Module32FirstW(snap: *mut std::ffi::c_void, entry: *mut std::ffi::c_void) -> i32;
        fn Module32NextW(snap: *mut std::ffi::c_void, entry: *mut std::ffi::c_void) -> i32;
    }
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid) };
    if snap.is_null() || snap as isize == -1 {
        return None;
    }
    let mut entry: ModuleEntry = unsafe { std::mem::zeroed() };
    entry.size = std::mem::size_of::<ModuleEntry>() as u32;
    let mut found = None;
    let mut ok = unsafe { Module32FirstW(snap, (&mut entry) as *mut ModuleEntry as *mut std::ffi::c_void) } != 0;
    while ok {
        let mut end = 0usize;
        while end < entry.path.len() && entry.path[end] != 0 {
            end += 1;
        }
        let path = PathBuf::from(String::from_utf16_lossy(&entry.path[..end]));
        if inside(&path, source) {
            found = Some(path);
            break;
        }
        entry.size = std::mem::size_of::<ModuleEntry>() as u32;
        ok = unsafe { Module32NextW(snap, (&mut entry) as *mut ModuleEntry as *mut std::ffi::c_void) } != 0;
    }
    unsafe { util::close_handle(snap) };
    found
}

/// 单个线程扫描一批进程。缓冲区在线程里建一次，批内复用。
fn scan_chunk(list: &[(u32, String)], source: &Path) -> Vec<BusyHit> {
    let mut hits = Vec::new();
    for (pid, name) in list {
        if *pid == 0 {
            continue;
        }
        let image = image_path_of(*pid);
        if let Some(image) = &image {
            if inside(image, source) {
                mark_hit(
                    &mut hits,
                    "process",
                    name.clone(),
                    format!("主模块在目录里：{}", image.display()),
                    Some(*pid),
                );
                continue;
            }
            if system_owned(image) {
                continue;
            }
        }
        if let Some(module) = first_module_in(*pid, source) {
            mark_hit(
                &mut hits,
                "process-module",
                name.clone(),
                format!("加载了目录里的模块：{}", module.display()),
                Some(*pid),
            );
        }
    }
    hits
}

/// 进程：主模块 + 已加载模块。两级都查——只查主模块会漏绿色软件的 dll。
///
/// 串行扫一遍实测 6.8 s（筛掉系统进程之后的数字），这期间界面上什么都看不到；
/// 进程之间彼此独立，分 6 个线程各扫一批，墙钟时间降到 1 s 量级。
pub fn processes_using(source: &Path) -> Vec<BusyHit> {
    let list = util::process_id_names();
    let workers = 6usize;
    let chunk = list.len().div_ceil(workers).max(1);
    let mut hits: Vec<BusyHit> = Vec::new();
    std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for part in list.chunks(chunk) {
            handles.push(scope.spawn(move || scan_chunk(part, source)));
        }
        for handle in handles {
            let Ok(part) = handle.join() else { continue };
            for hit in part {
                mark_hit(&mut hits, &hit.kind, hit.name, hit.detail, hit.pid);
            }
        }
    });
    hits
}

/// 服务 ImagePath 指向目录里。
pub fn services_using(source: &Path) -> Vec<BusyHit> {
    let mut hits = Vec::new();
    let scm = unsafe { OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_ENUMERATE_SERVICE) };
    if scm.is_null() {
        return hits;
    }
    let mut needed = 0u32;
    let mut returned = 0u32;
    let mut resume = 0u32;
    let mut buf = vec![0u8; 256 * 1024];
    let mut names: Vec<(String, String)> = Vec::new();
    loop {
        let ok = unsafe {
            EnumServicesStatusExW(
                scm,
                0,
                SERVICE_WIN32,
                SERVICE_STATE_ALL,
                buf.as_mut_ptr(),
                buf.len() as u32,
                &mut needed,
                &mut returned,
                &mut resume,
                std::ptr::null(),
            )
        };
        if ok == 0 {
            break;
        }
        // ENUM_SERVICE_STATUS_PROCESSW 的真实布局：
        //   LPWSTR lpServiceName; LPWSTR lpDisplayName;
        //   SERVICE_STATUS_PROCESS { 9 × DWORD: type/state/controls/win32exit/
        //                            serviceexit/checkpoint/waithint/pid/flags }
        // x64 上 size=16+36=52，按 8 对齐到 56。多写一个字段就会读错指针，直接崩。
        #[repr(C)]
        struct Item {
            name: *const u16,
            display: *const u16,
            status: [u32; 9],
        }
        let base = buf.as_ptr() as usize;
        for i in 0..returned as usize {
            let item = unsafe { &*((base as *const Item).add(i)) };
            let name = unsafe { read_wide(item.name) };
            let display = unsafe { read_wide(item.display) };
            if !name.is_empty() {
                names.push((name, display));
            }
        }
        if resume == 0 {
            break;
        }
        buf = vec![0u8; 256 * 1024];
    }

    for (name, display) in names {
        let service = unsafe { OpenServiceW(scm, util::wide(&name).as_ptr(), SERVICE_QUERY_CONFIG) };
        if service.is_null() {
            continue;
        }
        let mut cfg_buf = vec![0u8; 16 * 1024];
        let mut cfg_needed = 0u32;
        let ok = unsafe {
            QueryServiceConfigW(
                service,
                cfg_buf.as_mut_ptr(),
                cfg_buf.len() as u32,
                &mut cfg_needed,
            )
        } != 0;
        if ok {
            #[repr(C)]
            struct Config {
                service_type: u32,
                start_type: u32,
                error_control: u32,
                binary_path: *const u16,
                load_order: *const u16,
                tag: u32,
                dependencies: *const u16,
                account: *const u16,
                display: *const u16,
            }
            let cfg = unsafe { &*(cfg_buf.as_ptr() as *const Config) };
            let bin = unsafe { read_wide(cfg.binary_path) };
            if let Some(path) = executable_from_command(&bin) {
                if inside(&path, source) {
                    mark_hit(
                        &mut hits,
                        "service",
                        name.clone(),
                        format!("服务的可执行文件在目录里：{bin}（显示名 {display}）"),
                        None,
                    );
                }
            }
        }
        unsafe { CloseServiceHandle(service) };
    }
    unsafe { CloseServiceHandle(scm) };
    hits
}

unsafe fn read_wide(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    while *ptr.add(len) != 0 && len < 4096 {
        len += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
}

/// 从 ImagePath / 命令行里取出可执行文件路径：
/// 去掉引号、去掉参数、展开 %SystemRoot% 之类。
pub fn executable_from_command(command: &str) -> Option<PathBuf> {
    let text = command.trim();
    if text.is_empty() {
        return None;
    }
    let expanded = util::expand_env(text);
    let candidate = if expanded.starts_with('"') {
        expanded[1..].split('"').next().unwrap_or("").to_string()
    } else {
        // 无引号时取第一个 ".exe" 结尾的片段
        let lower = expanded.to_lowercase();
        match lower.find(".exe") {
            Some(idx) => expanded[..idx + 4].to_string(),
            None => expanded.split_whitespace().next().unwrap_or("").to_string(),
        }
    };
    if candidate.is_empty() {
        return None;
    }
    let path = PathBuf::from(candidate);
    if path.is_absolute() {
        Some(path)
    } else {
        None
    }
}

pub fn autoruns_using(source: &Path) -> Vec<BusyHit> {
    let mut hits = Vec::new();
    for (hive, path) in [
        (HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Run"),
        (HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\RunOnce"),
        (HKEY_LOCAL_MACHINE, r"Software\Microsoft\Windows\CurrentVersion\Run"),
        (HKEY_LOCAL_MACHINE, r"Software\Microsoft\Windows\CurrentVersion\RunOnce"),
        (HKEY_LOCAL_MACHINE, r"Software\Wow6432Node\Microsoft\Windows\CurrentVersion\Run"),
    ] {
        let Ok(key) = RegKey::predef(hive).open_subkey_with_flags(path, KEY_READ) else {
            continue;
        };
        for (name, _) in key.enum_values().flatten() {
            let Some(value) = util::reg_text(&key, &name) else { continue };
            if let Some(exe) = executable_from_command(&value) {
                if inside(&exe, source) {
                    mark_hit(
                        &mut hits,
                        "autorun",
                        name,
                        format!("自启项指向目录里：{value}（{path}）"),
                        None,
                    );
                }
            }
        }
    }
    hits
}

pub fn scheduled_tasks_using(source: &Path) -> Vec<BusyHit> {
    let mut hits = Vec::new();
    let tasks_dir = PathBuf::from(std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into()))
        .join("System32")
        .join("Tasks");
    let needle = normalized(source.to_string_lossy().as_ref());
    let mut stack = vec![tasks_dir];
    let mut visited = 0u64;
    while let Some(dir) = stack.pop() {
        if visited > 200_000 {
            break;
        }
        let Ok(entries) = std::fs::read_dir(util::long_path(&dir)) else { continue };
        for entry in entries.flatten() {
            visited += 1;
            let path = entry.path();
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                stack.push(path);
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            if !normalized(&text).contains(&needle) {
                continue;
            }
            // Tasks 文件没扩展名，内容里才看得出来是不是任务定义
            let command = extract_tag(&text, "Command").unwrap_or_default();
            let args = extract_tag(&text, "Arguments").unwrap_or_default();
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            mark_hit(
                &mut hits,
                "task",
                name,
                format!("计划任务指向目录里：{} {}（{}）", command, args, path.display()),
                None,
            );
        }
    }
    hits
}

fn extract_tag(text: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = text.find(&open)? + open.len();
    let end = text[start..].find(&close)? + start;
    Some(text[start..end].trim().to_string())
}

/// Restart Manager 兜底：找出对目录里文件持有句柄的进程。
/// 只注册目录本身和少量文件——注册全部文件会慢到不可接受。
pub fn restart_manager_using(source: &Path) -> Vec<BusyHit> {
    let mut hits = Vec::new();
    let mut session = 0u32;
    let mut key = vec![0u16; 64];
    let code = unsafe { RmStartSession(&mut session, 0, key.as_mut_ptr()) };
    if code != 0 {
        return hits;
    }
    let mut files: Vec<Vec<u16>> = vec![util::wide(&util::long_path(source).to_string_lossy())];
    if let Ok(entries) = std::fs::read_dir(util::long_path(source)) {
        for entry in entries.flatten().take(24) {
            if entry.file_type().is_ok_and(|t| t.is_file()) {
                files.push(util::wide(&util::long_path(&entry.path()).to_string_lossy()));
            }
        }
    }
    let pointers: Vec<*const u16> = files.iter().map(|f| f.as_ptr()).collect();
    let code = unsafe {
        RmRegisterResources(session, pointers.len() as u32, pointers.as_ptr(), 0, std::ptr::null(), 0, std::ptr::null())
    };
    if code != 0 {
        unsafe { RmEndSession(session) };
        return hits;
    }
    let mut needed = 0u32;
    let mut count = 8u32;
    let mut infos: Vec<RmProcessInfo> = (0..count).map(|_| unsafe { std::mem::zeroed() }).collect();
    let mut reasons = 0u32;
    let mut code = unsafe { RmGetList(session, &mut needed, &mut count, infos.as_mut_ptr(), &mut reasons) };
    if code == 234 {
        // ERROR_MORE_DATA：按 needed 重来
        count = needed;
        infos = (0..needed).map(|_| unsafe { std::mem::zeroed() }).collect();
        code = unsafe { RmGetList(session, &mut needed, &mut count, infos.as_mut_ptr(), &mut reasons) };
    }
    if code == 0 {
        for info in infos.iter().take(count as usize) {
            let app: String = info
                .app_name
                .iter()
                .take_while(|c| **c != 0)
                .map(|c| char::from_u32(*c as u32).unwrap_or('?'))
                .collect();
            let service: String = info
                .service_name
                .iter()
                .take_while(|c| **c != 0)
                .map(|c| char::from_u32(*c as u32).unwrap_or('?'))
                .collect();
            if app.is_empty() && service.is_empty() {
                continue;
            }
            mark_hit(
                &mut hits,
                "restart-manager",
                app.clone(),
                format!("Restart Manager：持有目录内文件句柄（app={app} service={service}）"),
                Some(info.process.pid),
            );
        }
    }
    unsafe { RmEndSession(session) };
    hits
}

/// 汇总。返回的列表就是给用户看的「这些程序正在用这个目录，请先关掉」。
pub fn detect(source: &Path) -> Vec<BusyHit> {
    let t0 = std::time::Instant::now();
    let mut hits = processes_using(source);
    let t_proc = t0.elapsed();
    hits.extend(services_using(source));
    let t_svc = t0.elapsed();
    hits.extend(autoruns_using(source));
    let t_auto = t0.elapsed();
    hits.extend(scheduled_tasks_using(source));
    let t_task = t0.elapsed();
    let rm = restart_manager_using(source);
    let t_rm = t0.elapsed();
    if std::env::var_os("DUSTLESS_TRACE").is_some() {
        // 这行数字是给性能调优用的：哪一段慢就优化哪一段，不要凭感觉
        eprintln!(
            "busy.detect 进程 {} ms / 服务 {} ms / 自启 {} ms / 计划任务 {} ms / RM {} ms / 合计 {} ms",
            t_proc.as_millis(),
            (t_svc - t_proc).as_millis(),
            (t_auto - t_svc).as_millis(),
            (t_task - t_auto).as_millis(),
            (t_rm - t_task).as_millis(),
            t_rm.as_millis()
        );
    }
    for hit in rm {
        mark_hit(&mut hits, &hit.kind, hit.name, hit.detail, hit.pid);
    }
    hits
}
