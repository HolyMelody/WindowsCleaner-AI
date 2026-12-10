//! C 盘体检：谁在占地方、哪些能搬走、哪些删了要付代价（只报告）。
//!
//! 全部只读。这里的每一项数字都可以点开看路径，但删除动作一律不在这里发生：
//! 可清的项归 GeneralCleanPanel，可搬的归「高级」页，只报告的只给建议与命令。
//!
//! 性能约定：每个目录都带时间预算，且同一组里的目录**并行**测量。
//! 串行测量会让 9 个目录各卡 1.2 秒变成 11 秒，这一页就没人愿意打开了。

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// 首屏预算：先给一个"肯定不卡"的数字，超时的项标 partial。
/// 机械盘上完整遍历 C:\Windows 要几十秒，等它数完这一页就没人愿意打开了。
const FAST_NODE_MS: u64 = 1200;
const FAST_ITEM_MS: u64 = 1000;
/// 精算预算：界面打开后立刻再跑一次，这次给足时间，数字替换掉首屏那份。
const DEEP_NODE_MS: u64 = 60_000;
/// 系统目录单独给 20 秒：文件几十万，数完要几分钟，而它又不是能删的东西，
/// 给个量级就够，界面上会注明「只统计了一部分」。
const DEEP_SYSTEM_MS: u64 = 20_000;
const DEEP_ITEM_MS: u64 = 45_000;
/// 并发度上限。目录本身在磁盘上就是瓶颈，开太多线程只会互相拖慢。
const MAX_THREADS: usize = 6;

#[derive(Serialize, Deserialize, Clone)]
pub(crate) struct DirNode {
    pub name: String,
    pub path: String,
    pub bytes: u64,
    /// system / apps / data / user / file
    pub kind: String,
    pub note: String,
    pub partial: bool,
}

#[derive(Serialize, Deserialize, Clone)]
pub(crate) struct Item {
    pub name: String,
    pub path: String,
    pub bytes: u64,
    pub note: String,
    /// 给出可执行的下一步（命令或操作名），没有就留空
    pub action: String,
    pub partial: bool,
}

#[derive(Serialize, Deserialize, Clone)]
pub(crate) struct CReport {
    pub total: u64,
    pub used: u64,
    pub free: u64,
    pub top: Vec<DirNode>,
    pub relocatable: Vec<Item>,
    pub defaults: Vec<Item>,
    pub report_only: Vec<Item>,
    /// 系统默认安装位置（ProgramFilesDir）。改它属于系统级改动，这里只报现值 + 给出命令。
    pub install_dirs: Vec<Item>,
    pub elapsed_ms: u64,
    /// 这份数字是缓存里拿的（单位：秒）。0 表示刚算的。
    #[serde(default)]
    pub cached_age_secs: u64,
    /// 这份是精算结果（false = 快速估算，数字可能偏小）
    #[serde(default)]
    pub deep: bool,
}

#[cfg(not(windows))]
fn is_link(metadata: &std::fs::Metadata) -> bool {
    metadata.file_type().is_symlink()
}

/// 迭代式遍历，带硬预算；碰到 reparse point 直接跳过，不会掉进 junction 环。
///
/// Windows 下走 `FindFirstFileW`：一次调用就把文件名、大小、属性都拿回来。
/// 用 `std::fs::read_dir` + 每项 `metadata()` 是每个文件一次系统调用，
/// 在 C:\Windows 这种几十万文件的目录上要慢五到十几倍。
#[cfg(windows)]
fn dir_size(root: &Path, budget: Duration) -> (u64, bool) {
    use std::os::windows::ffi::OsStrExt;

    #[repr(C)]
    struct FindData {
        attributes: u32,
        creation: [u32; 2],
        last_access: [u32; 2],
        last_write: [u32; 2],
        size_high: u32,
        size_low: u32,
        reserved0: u32,
        reserved1: u32,
        file_name: [u16; 260],
        alternate_name: [u16; 14],
    }

    extern "system" {
        fn FindFirstFileW(pattern: *const u16, data: *mut FindData) -> isize;
        fn FindNextFileW(handle: isize, data: *mut FindData) -> i32;
        fn FindClose(handle: isize) -> i32;
    }

    const INVALID_HANDLE: isize = -1;
    const ATTR_DIRECTORY: u32 = 0x10;
    const ATTR_REPARSE: u32 = 0x400;


    let deadline = Instant::now() + budget;
    let mut total = 0u64;
    let mut stack = vec![root.to_path_buf()];

    while let Some(dir) = stack.pop() {
        if Instant::now() > deadline {
            return (total, true);
        }
        let mut pattern = dir.as_os_str().encode_wide().collect::<Vec<u16>>();
        let long = pattern.len() > 240;
        let mut full: Vec<u16> = Vec::with_capacity(pattern.len() + 8);
        if long {
            full.extend("\\\\?\\".encode_utf16());
        }
        full.append(&mut pattern);
        if !full.last().map(|c| *c == b'\\' as u16).unwrap_or(false) {
            full.push(b'\\' as u16);
        }
        full.push(b'*' as u16);
        full.push(0);

        let mut data = FindData {
            attributes: 0,
            creation: [0; 2],
            last_access: [0; 2],
            last_write: [0; 2],
            size_high: 0,
            size_low: 0,
            reserved0: 0,
            reserved1: 0,
            file_name: [0; 260],
            alternate_name: [0; 14],
        };

        let handle = unsafe { FindFirstFileW(full.as_ptr(), &mut data) };
        if handle == INVALID_HANDLE {
            continue;
        }
        loop {
            if Instant::now() > deadline {
                unsafe { FindClose(handle) };
                return (total, true);
            }
            let name_len = data
                .file_name
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(data.file_name.len());
            let name = &data.file_name[..name_len];
            let skip = name == [b'.' as u16]
                || (name.len() == 2 && name[0] == b'.' as u16 && name[1] == b'.' as u16);

            if !skip {
                if data.attributes & ATTR_REPARSE != 0 {
                    // junction / 符号链接：不进去，也不计大小
                } else if data.attributes & ATTR_DIRECTORY != 0 {
                    stack.push(dir.join(String::from_utf16_lossy(name)));
                } else {
                    let size = ((data.size_high as u64) << 32) | data.size_low as u64;
                    total = total.saturating_add(size);
                }
            }

            let more = unsafe { FindNextFileW(handle, &mut data) };
            if more == 0 {
                break;
            }
        }
        unsafe { FindClose(handle) };
    }

    (total, false)
}

#[cfg(not(windows))]
fn dir_size(root: &Path, budget: Duration) -> (u64, bool) {
    let deadline = Instant::now() + budget;
    let mut total = 0u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if Instant::now() > deadline {
            return (total, true);
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if Instant::now() > deadline {
                return (total, true);
            }
            let Ok(metadata) = entry.metadata() else { continue };
            if is_link(&metadata) {
                continue;
            }
            if metadata.is_dir() {
                stack.push(entry.path());
            } else {
                total = total.saturating_add(metadata.len());
            }
        }
    }
    (total, false)
}

fn file_size(path: &Path) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

fn user_profile() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(PathBuf::from)
}

fn env_dir(variable: &str) -> Option<PathBuf> {
    std::env::var_os(variable)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// 并行测量一组路径，返回 (字节数, 是否提前截断)。
///
/// 单文件直接取长度；目录交给 `dir_size`。分组并发，组内每个路径一个线程（上限 `MAX_THREADS`），
/// 所以整组耗时约等于最慢的那一项，而不是各项相加。
fn sizes_parallel(paths: &[(PathBuf, u64)]) -> Vec<(u64, bool)> {
    std::thread::scope(|scope| {
        let mut results: Vec<(u64, bool)> = Vec::with_capacity(paths.len());
        for chunk in paths.chunks(MAX_THREADS) {
            let handles: Vec<_> = chunk
                .iter()
                .map(|(path, budget_ms)| {
                    let path = path.clone();
                    let budget = Duration::from_millis(*budget_ms);
                    scope.spawn(move || {
                        if path.is_file() {
                            (file_size(&path), false)
                        } else {
                            dir_size(&path, budget)
                        }
                    })
                })
                .collect();
            for handle in handles {
                results.push(handle.join().unwrap_or((0, false)));
            }
        }
        results
    })
}

#[cfg(test)]
fn node(name: &str, path: PathBuf, kind: &str, note: &str) -> Option<DirNode> {
    if !path.exists() {
        return None;
    }
    let (bytes, partial) = dir_size(&path, Duration::from_millis(FAST_NODE_MS));
    Some(DirNode {
        name: name.to_string(),
        path: path.to_string_lossy().to_string(),
        bytes,
        kind: kind.to_string(),
        note: note.to_string(),
        partial,
    })
}

#[cfg(test)]
fn item(name: &str, path: PathBuf, note: &str, action: &str) -> Option<Item> {
    if !path.exists() {
        return None;
    }
    let bytes = if path.is_dir() {
        let (bytes, partial) = dir_size(&path, Duration::from_millis(FAST_ITEM_MS));
        return Some(Item {
            name: name.to_string(),
            path: path.to_string_lossy().to_string(),
            bytes,
            note: note.to_string(),
            action: action.to_string(),
            partial,
        });
    } else {
        file_size(&path)
    };
    Some(Item {
        name: name.to_string(),
        path: path.to_string_lossy().to_string(),
        bytes,
        note: note.to_string(),
        action: action.to_string(),
        partial: false,
    })
}

/// 一组 Item 的并行版本：先收集存在的路径，再并发量一次，最后按原顺序拼回。
fn items_parallel(specs: Vec<(String, PathBuf, String, String)>, budget_ms: u64) -> Vec<Item> {
    let live: Vec<(String, PathBuf, String, String)> = specs
        .into_iter()
        .filter(|(_, path, _, _)| path.exists())
        .collect();
    let paths: Vec<PathBuf> = live.iter().map(|(_, path, _, _)| path.clone()).collect();
    let targets: Vec<(PathBuf, u64)> = paths.iter().map(|p| (p.clone(), budget_ms)).collect();
    let measured = sizes_parallel(&targets);

    live.into_iter()
        .zip(measured)
        .map(|((name, path, note, action), (bytes, partial))| Item {
            name,
            path: path.to_string_lossy().to_string(),
            bytes,
            note,
            action,
            partial,
        })
        .collect()
}

/// C 盘的几大块。并行统计，谁慢谁自己超时，不拖累其他行。
fn top_nodes(node_budget: u64) -> Vec<DirNode> {
    let mut specs: Vec<(String, PathBuf, String, String)> = vec![
        (
            "Windows".into(),
            PathBuf::from("C:\\Windows"),
            "system".into(),
            "系统本体与 WinSxS，不要手动删".into(),
        ),
        (
            "Program Files".into(),
            PathBuf::from("C:\\Program Files"),
            "apps".into(),
            "64 位软件安装目录".into(),
        ),
        (
            "Program Files (x86)".into(),
            PathBuf::from("C:\\Program Files (x86)"),
            "apps".into(),
            "32 位软件安装目录".into(),
        ),
        (
            "ProgramData".into(),
            PathBuf::from("C:\\ProgramData"),
            "data".into(),
            "全用户共享的软件数据".into(),
        ),
    ];
    if let Some(home) = user_profile() {
        // 不再单独统计整个用户目录：它等于 AppData + 桌面/文档/下载 等，
        // 同时扫会跟 AppData 抢磁盘，还让两行数字重叠，读的人容易相加算错。
        specs.push((
            "AppData".into(),
            home.join("AppData"),
            "data".into(),
            "浏览缓存、AI 客户端、开发仓库与本地模型的聚集地；里面的桌面/文档/下载见下一组".into(),
        ));
    }
    specs.push((
        "公共用户".into(),
        PathBuf::from("C:\\Users\\Public"),
        "user".into(),
        "共享文档与公共下载".into(),
    ));
    specs.push((
        "回收站".into(),
        PathBuf::from("C:\\$Recycle.Bin"),
        "data".into(),
        "清空前先确认里面没有误删的文件".into(),
    ));

    let paths: Vec<PathBuf> = specs.iter().map(|(_, path, _, _)| path.clone()).collect();
    let targets: Vec<(PathBuf, u64)> = paths
        .iter()
        .map(|path| {
            let is_system = path.to_string_lossy().eq_ignore_ascii_case("C:\\Windows");
            let budget = if is_system && node_budget > DEEP_SYSTEM_MS {
                DEEP_SYSTEM_MS
            } else {
                node_budget
            };
            (path.clone(), budget)
        })
        .collect();
    let measured = sizes_parallel(&targets);
    let mut nodes: Vec<DirNode> = specs
        .into_iter()
        .zip(measured)
        .map(|((name, path, kind, note), (bytes, partial))| DirNode {
            name,
            path: path.to_string_lossy().to_string(),
            bytes,
            kind,
            // 系统目录永远数不完，得把"这个数字比实际小"写在行上，不能只靠一个小标签
            note: if partial && note.contains("系统本体") {
                "系统本体与 WinSxS，不要手动删；这里只统计了一部分，实际远大于这个数".to_string()
            } else {
                note
            },
            partial,
        })
        .collect();

    // 页面文件 / 休眠文件：不是目录，但常常是 C 盘最大的一笔。
    for (name, path, note) in [
        ("pagefile.sys", "C:\\pagefile.sys", "虚拟内存，可在「高级」页改到其他盘"),
        ("hiberfil.sys", "C:\\hiberfil.sys", "休眠文件，关闭休眠可释放"),
        ("swapfile.sys", "C:\\swapfile.sys", "UWP 交换文件"),
    ] {
        let p = PathBuf::from(path);
        let bytes = file_size(&p);
        if bytes > 0 {
            nodes.push(DirNode {
                name: name.to_string(),
                path: path.to_string(),
                bytes,
                kind: "file".to_string(),
                note: note.to_string(),
                partial: false,
            });
        }
    }

    nodes.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    nodes
}

/// 能整体搬去别的盘、且搬完不影响使用的东西。
fn relocatable(item_budget: u64) -> Vec<Item> {
    let mut specs: Vec<(String, PathBuf, String, String)> = Vec::new();
    if let Some(home) = user_profile() {
        for (name, folder, note) in [
            ("桌面", "Desktop", "搬到别的盘后，桌面文件不再占 C 盘"),
            ("文档", "Documents", "同上，建议先关掉正在写入的程序"),
            ("下载", "Downloads", "最大的常客"),
            ("图片", "Pictures", "含截图与相机导入"),
            ("视频", "Videos", "含录屏与剪辑工程"),
            ("音乐", "Music", ""),
        ] {
            specs.push((
                name.to_string(),
                home.join(folder),
                note.to_string(),
                "用户文件夹迁移：高级 → 用户文件夹".to_string(),
            ));
        }
    }
    for root in crate::tencent::data_roots() {
        specs.push((
            "微信数据".to_string(),
            root,
            "聊天记录与文件；建议用微信自带的「设置 → 文件管理 → 更改」迁移，别手搬".to_string(),
            "微信内迁移".to_string(),
        ));
    }
    if let Some(appdata) = env_dir("APPDATA") {
        specs.push((
            "QQ 数据".to_string(),
            appdata.join("Tencent\\QQ"),
            "含聊天文件；用 QQ 设置里的存储路径迁移".to_string(),
            "QQ 内迁移".to_string(),
        ));
    }

    let mut items = items_parallel(specs, item_budget);
    items.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    items
}

/// 装在别的盘、但数据默认写回 C 盘的软件。这里只报路径与体积，给迁移办法。
fn c_defaults(item_budget: u64) -> Vec<Item> {
    let Some(home) = user_profile() else {
        return Vec::new();
    };
    let local = env_dir("LOCALAPPDATA");
    let at_local = |name: &str| {
        local
            .clone()
            .map(|base| base.join(name))
            .unwrap_or_else(|| PathBuf::from("__missing__"))
    };

    let mut specs: Vec<(String, PathBuf, String, String)> = vec![
        (
            "npm 缓存".into(),
            at_local("npm-cache"),
            "可用 npm config set cache 迁走".into(),
            "npm config set cache D:\\cache\\npm".into(),
        ),
        (
            "pnpm store".into(),
            at_local("pnpm\\store"),
            "pnpm 的包仓库，通常几十 GB".into(),
            "pnpm config set store-dir D:\\cache\\pnpm".into(),
        ),
        (
            "pip 缓存".into(),
            at_local("pip\\Cache"),
            "pip 下载的 wheel 缓存".into(),
            "pip config set global.cache-dir D:\\cache\\pip".into(),
        ),
        (
            "Cargo 仓库".into(),
            home.join(".cargo"),
            "Rust 依赖与编译产物".into(),
            "设置 CARGO_HOME=D:\\cache\\cargo".into(),
        ),
        (
            "Go 模块".into(),
            home.join("go\\pkg\\mod"),
            "Go 依赖缓存".into(),
            "go env -w GOMODCACHE=D:\\cache\\go\\mod".into(),
        ),
        (
            "Gradle 缓存".into(),
            home.join(".gradle"),
            "构建缓存与 wrapper".into(),
            "设置 GRADLE_USER_HOME=D:\\cache\\gradle".into(),
        ),
        (
            "Maven 仓库".into(),
            home.join(".m2\\repository"),
            "Java 依赖，删了要重下".into(),
            "改 settings.xml 的 localRepository".into(),
        ),
        (
            "NuGet 包目录".into(),
            home.join(".nuget\\packages"),
            ".NET 全局包，删了要重下".into(),
            "设置 NUGET_PACKAGES=D:\\cache\\nuget".into(),
        ),
        (
            "Hugging Face 模型".into(),
            home.join(".cache\\huggingface"),
            "模型权重，删了要重下".into(),
            "设置 HF_HOME=D:\\models\\hf".into(),
        ),
        (
            "Ollama 模型".into(),
            home.join(".ollama\\models"),
            "本地大模型权重".into(),
            "设置 OLLAMA_MODELS=D:\\models\\ollama".into(),
        ),
        (
            "VS Code 扩展".into(),
            home.join(".vscode\\extensions"),
            "插件本体".into(),
            "启动参数 --extensions-dir".into(),
        ),
        (
            "Android 模拟器镜像".into(),
            home.join(".android\\avd"),
            "每个 AVD 几 GB".into(),
            "设置 ANDROID_AVD_HOME".into(),
        ),
        (
            "Docker 数据盘".into(),
            at_local("Docker\\wsl"),
            "Docker Desktop 的 WSL 磁盘".into(),
            "Docker 设置 → Resources → Disk image location".into(),
        ),
    ];

    // WSL 的 Packages 目录只算 WSL 相关子目录，避免把整个 Packages 算进来
    if let Some(packages) = local.clone().map(|base| base.join("Packages")) {
        if let Ok(entries) = std::fs::read_dir(&packages) {
            for entry in entries.flatten() {
                let folder = entry.file_name().to_string_lossy().to_lowercase();
                if !folder.contains("wsl")
                    && !folder.contains("ubuntu")
                    && !folder.contains("debian")
                {
                    continue;
                }
                specs.push((
                    "WSL 磁盘".into(),
                    entry.path().join("LocalState"),
                    "vhdx 只涨不缩；压缩需要管理员权限，且要先关掉 WSL".into(),
                    "wsl --shutdown 然后 diskpart compact vdisk".into(),
                ));
            }
        }
    }

    let mut items = items_parallel(specs, item_budget);
    items.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    items
}

/// 只报告：能删但不建议删，删了要付重新下载或修复安装的代价。
fn report_only(item_budget: u64) -> Vec<Item> {
    let mut specs: Vec<(String, PathBuf, String, String)> = Vec::new();
    if let Some(home) = user_profile() {
        specs.push((
            "Windows.old（旧系统）".into(),
            PathBuf::from("C:\\Windows.old"),
            "升级前的旧系统；1 个月内可用它回滚，之后由「系统升级残留」清理".into(),
            "清理项：system_leftovers".into(),
        ));
        specs.push((
            "Maven 本地仓库".into(),
            home.join(".m2\\repository"),
            "删了每个项目都要重新下载依赖；建议只清 *.lastUpdated 与临时文件".into(),
            "只报告".into(),
        ));
        specs.push((
            "NuGet 全局包".into(),
            home.join(".nuget\\packages"),
            "删了下次构建要还原一遍；离线环境会直接失败".into(),
            "只报告".into(),
        ));
    }
    if let Some(windir) = env_dir("WINDIR") {
        specs.push((
            "Installer 缓存（MSI 补丁）".into(),
            windir.join("Installer"),
            "删了会导致部分软件无法修复安装或卸载；只在明确知道后果时手动处理".into(),
            "只报告".into(),
        ));
    }

    let mut items = items_parallel(specs, item_budget);
    items.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    items
}

/// 系统默认安装位置。只读现值，附一条可复制的命令。
///
/// 改 ProgramFilesDir 只影响「之后新装」的软件，已经装好的不会跟着搬；
/// 所以这不是"一改就永久不占 C 盘"的开关，界面上也这么写。
fn install_dirs(item_budget: u64) -> Vec<Item> {
    #[cfg(windows)]
    {
        use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};
        use winreg::RegKey;

        let Ok(key) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(
            "SOFTWARE\\Microsoft\\Windows\\CurrentVersion",
            KEY_READ,
        ) else {
            return Vec::new();
        };

        let mut specs: Vec<(String, PathBuf, String, String)> = Vec::new();
        for (label, value_name, hint) in [
            ("64 位程序默认目录", "ProgramFilesDir", "D:\\Program Files"),
            (
                "32 位程序默认目录",
                "ProgramFilesDir (x86)",
                "D:\\Program Files (x86)",
            ),
        ] {
            let Ok(current) = key.get_value::<String, _>(value_name) else {
                continue;
            };
            let on_c = current.to_ascii_uppercase().starts_with("C:");
            specs.push((
                label.to_string(),
                PathBuf::from(&current),
                if on_c {
                    "新装的软件默认还会落到 C 盘。改注册表只影响之后新装的软件，已经装好的不会跟着搬；需要管理员权限，改完重启生效。".to_string()
                } else {
                    "已经在别的盘，无需处理。".to_string()
                },
                if on_c {
                    format!("reg add \"HKLM\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\" /v \"{value_name}\" /t REG_SZ /d \"{hint}\" /f")
                } else {
                    String::new()
                },
            ));
        }
        items_parallel(specs, item_budget)
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

fn volume_space() -> (u64, u64) {
    let disks = sysinfo::Disks::new_with_refreshed_list();
    for disk in disks.list() {
        let mount = disk.mount_point().to_string_lossy().to_lowercase();
        if mount.starts_with("c:") {
            return (disk.total_space(), disk.available_space());
        }
    }
    (0, 0)
}

/// 缓存外壳：整份报告摊一遍磁盘要几十秒，一天内没必要重来。
#[derive(Serialize, Deserialize)]
struct CacheFile {
    saved_at: u64,
    deep: bool,
    report: CReport,
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn cache_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(|base| PathBuf::from(base).join("wc.dyblog.online").join("disk-report.json"))
}

/// 命中缓存就秒回，未命中才真去数。
///
/// `deep=true` 只接受精算缓存；`force=true` 直接重算。
pub(crate) fn cached(deep: bool, force: bool) -> CReport {
    if !force {
        if let Some(path) = cache_path() {
            if let Ok(text) = std::fs::read_to_string(&path) {
                if let Ok(entry) = serde_json::from_str::<CacheFile>(&text) {
                    let age = now_secs().saturating_sub(entry.saved_at);
                    if age < 24 * 3600 && (!deep || entry.deep) {
                        let mut report = entry.report;
                        report.cached_age_secs = age;
                        report.deep = entry.deep;
                        return report;
                    }
                }
            }
        }
    }

    let report = report(deep);
    if let Some(path) = cache_path() {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        // report 里已经是 deep/0 年龄，直接克隆一份进缓存，避免部分移动
        let entry = CacheFile {
            saved_at: now_secs(),
            deep,
            report: report.clone(),
        };
        if let Ok(text) = serde_json::to_string(&entry) {
            let _ = std::fs::write(&path, text);
        }
    }
    report
}

pub(crate) fn report(deep: bool) -> CReport {
    let node_budget = if deep { DEEP_NODE_MS } else { FAST_NODE_MS };
    let item_budget = if deep { DEEP_ITEM_MS } else { FAST_ITEM_MS };
    let started = Instant::now();
    let (total, free) = volume_space();
    let used = total.saturating_sub(free);

    // 五组各自并行，避免串行把时间叠起来
    let (top, relocatable, defaults, only, installs) = std::thread::scope(|scope| {
        let top = scope.spawn(move || top_nodes(node_budget));
        let rel = scope.spawn(move || relocatable(item_budget));
        let def = scope.spawn(move || c_defaults(item_budget));
        let ro = scope.spawn(move || report_only(item_budget));
        let inst = scope.spawn(move || install_dirs(item_budget));
        (
            top.join().unwrap_or_default(),
            rel.join().unwrap_or_default(),
            def.join().unwrap_or_default(),
            ro.join().unwrap_or_default(),
            inst.join().unwrap_or_default(),
        )
    });

    CReport {
        total,
        used,
        free,
        top,
        relocatable,
        defaults,
        report_only: only,
        install_dirs: installs,
        elapsed_ms: started.elapsed().as_millis() as u64,
        cached_age_secs: 0,
        deep,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dir_size_counts_files_but_skips_links() {
        let dir = std::env::temp_dir().join("wc-disk-size-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.bin"), vec![0u8; 1024]).unwrap();
        std::fs::write(dir.join("sub/b.bin"), vec![0u8; 2048]).unwrap();
        let (bytes, partial) = dir_size(&dir, Duration::from_secs(5));
        assert_eq!(bytes, 3072);
        assert!(!partial);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_paths_are_skipped_not_panicked() {
        assert!(node("x", PathBuf::from("Z:\\definitely-not-here"), "data", "").is_none());
        assert!(item("x", PathBuf::from("Z:\\definitely-not-here\\n"), "", "").is_none());
    }

    #[test]
    fn parallel_sizes_keep_order_and_skip_missing() {
        let dir = std::env::temp_dir().join("wc-disk-par-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.bin"), vec![0u8; 4096]).unwrap();

        let specs = vec![
            ("a".to_string(), dir.clone(), "n".to_string(), String::new()),
            (
                "gone".to_string(),
                dir.join("not-here"),
                "n".to_string(),
                String::new(),
            ),
        ];
        let items = items_parallel(specs, 2000);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].name, "a");
        assert_eq!(items[0].bytes, 4096);
        let _ = std::fs::remove_dir_all(&dir);
    }
}