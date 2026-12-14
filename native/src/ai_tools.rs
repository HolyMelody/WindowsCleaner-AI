// AI 客户端专清：按工具分组，界面上一家一行。
//
// 只清缓存、日志、临时文件、更新包；会话、项目、插件、登录态一律不碰。
// 每组的路径都用「环境变量 + 相对路径」写，缺失的目录自动跳过，
// 同一份清单在任何 Windows 机器上都能直接用。

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::file_cleanup::CleanupPlan;

type Rule = (&'static str, &'static str);

struct Group {
    name: &'static str,
    note: &'static str,
    rules: &'static [Rule],
}

const GROUPS: &[Group] = &[
    Group {
        name: "豆包",
        note: "缓存 · 日志 · 沙箱临时文件",
        rules: &[
            ("LOCALAPPDATA", r"Doubao\User Data\Default\Cache"),
            ("LOCALAPPDATA", r"Doubao\User Data\Default\Code Cache"),
            ("LOCALAPPDATA", r"Doubao\User Data\Default\GPUCache"),
            ("LOCALAPPDATA", r"Doubao\User Data\sdk_storage\log"),
            ("LOCALAPPDATA", r"Doubao\User Data\sandbox_runtime\.cache"),
        ],
    },
    Group {
        name: "豆包工作",
        note: "缓存 · 日志 · 沙箱临时文件",
        rules: &[
            ("LOCALAPPDATA", r"DoubaoWork\User Data\Default\Cache"),
            ("LOCALAPPDATA", r"DoubaoWork\User Data\Default\Code Cache"),
            ("LOCALAPPDATA", r"DoubaoWork\User Data\Default\GPUCache"),
            ("LOCALAPPDATA", r"DoubaoWork\User Data\sdk_storage\log"),
            ("LOCALAPPDATA", r"DoubaoWork\User Data\sandbox_runtime\.cache"),
        ],
    },
    Group {
        name: "LobsterAI",
        note: "Electron 缓存 · 遥测 · 日志",
        rules: &[
            ("APPDATA", r"LobsterAI\Cache"),
            ("APPDATA", r"LobsterAI\Code Cache"),
            ("APPDATA", r"LobsterAI\GPUCache"),
            ("APPDATA", r"LobsterAI\DawnGraphiteCache"),
            ("APPDATA", r"LobsterAI\DawnWebGPUCache"),
            ("APPDATA", r"LobsterAI\logs"),
            ("APPDATA", r"LobsterAI\remote-telemetry"),
            ("LOCALAPPDATA", r"LobsterAI\Cache"),
            ("LOCALAPPDATA", r"LobsterAI\logs"),
        ],
    },
    Group {
        name: "WorkBuddy",
        note: "缓存 · 日志 · 更新包",
        rules: &[
            ("USERPROFILE", r".workbuddy-ai\traces"),
            ("USERPROFILE", r".workbuddy-ai\cache"),
            ("USERPROFILE", r".workbuddy\logs"),
            ("USERPROFILE", r".workbuddy\cache"),
            ("LOCALAPPDATA", r"WorkBuddy\logs"),
            ("LOCALAPPDATA", r"@genieworkbuddy-desktop-updater"),
        ],
    },
    Group {
        name: "Devin",
        note: "缓存 · 崩溃转储 · 日志",
        rules: &[
            ("APPDATA", r"Devin\Cache"),
            ("APPDATA", r"Devin\CachedData"),
            ("APPDATA", r"Devin\Code Cache"),
            ("APPDATA", r"Devin\GPUCache"),
            ("APPDATA", r"Devin\Crashpad"),
            ("APPDATA", r"Devin\logs"),
        ],
    },
    Group {
        name: "Codex",
        note: "临时文件 · 缓存 · 日志",
        rules: &[
            ("USERPROFILE", r".codex\.tmp"),
            ("USERPROFILE", r".codex\cache"),
            ("USERPROFILE", r".codex\tmp"),
            ("LOCALAPPDATA", r"Codex\Logs"),
            ("LOCALAPPDATA", "codex-ui-updater"),
        ],
    },
    Group {
        name: "Claude",
        note: "缓存 · 日志 · 崩溃转储",
        rules: &[
            ("USERPROFILE", r".claude\cache"),
            ("USERPROFILE", r".claude\logs"),
            ("USERPROFILE", r".claude\tmp"),
            ("APPDATA", r"Claude\Cache"),
            ("APPDATA", r"Claude\Code Cache"),
            ("APPDATA", r"Claude\GPUCache"),
            ("APPDATA", r"Claude\logs"),
        ],
    },
    Group {
        name: "通义千问",
        note: "缓存 · 日志 · 临时文件",
        rules: &[
            ("USERPROFILE", r".qwenworkcn\cache"),
            ("USERPROFILE", r".qwenworkcn\logs"),
            ("USERPROFILE", r".qwenworkcn\tmp"),
            ("LOCALAPPDATA", "qwen-work-cn-updater"),
        ],
    },
    Group {
        name: "Trae",
        note: "缓存 · 插件安装包 · 日志",
        rules: &[
            ("APPDATA", r"Trae\Cache"),
            ("APPDATA", r"Trae\Code Cache"),
            ("APPDATA", r"Trae\CachedData"),
            ("APPDATA", r"Trae\GPUCache"),
            ("APPDATA", r"Trae\CachedExtensionVSIXs"),
            ("APPDATA", r"Trae\Crashpad"),
            ("APPDATA", r"Trae\logs"),
        ],
    },
    Group {
        name: "Kiro",
        note: "缓存 · 着色器缓存 · 日志",
        rules: &[
            ("APPDATA", r"Kiro\Cache"),
            ("APPDATA", r"Kiro\CachedData"),
            ("APPDATA", r"Kiro\GPUCache"),
            ("APPDATA", r"Kiro\GrShaderCache"),
            ("APPDATA", r"Kiro\ShaderCache"),
            ("APPDATA", r"Kiro\logs"),
        ],
    },
    Group {
        name: "Kimi",
        note: "缓存 · 日志",
        rules: &[
            ("APPDATA", r"Kimi\Cache"),
            ("APPDATA", r"Kimi\Code Cache"),
            ("APPDATA", r"Kimi\GPUCache"),
            ("APPDATA", r"Kimi\logs"),
            ("USERPROFILE", r".kimi\cache"),
            ("USERPROFILE", r".kimi\logs"),
        ],
    },
    Group {
        name: "Pi",
        note: "缓存 · 日志",
        rules: &[
            ("APPDATA", r"Pi\Cache"),
            ("APPDATA", r"Pi\logs"),
            ("USERPROFILE", r".pi\cache"),
            ("USERPROFILE", r".pi\logs"),
        ],
    },
    Group {
        name: "ZCode",
        note: "缓存 · 日志",
        rules: &[
            ("APPDATA", r"ZCode\Cache"),
            ("APPDATA", r"ZCode\GPUCache"),
            ("APPDATA", r"ZCode\logs"),
            ("USERPROFILE", r".zcode\cache"),
            ("USERPROFILE", r".zcode\logs"),
        ],
    },
    Group {
        name: "Cursor",
        note: "缓存 · 插件安装包 · 日志",
        rules: &[
            ("APPDATA", r"Cursor\Cache"),
            ("APPDATA", r"Cursor\Code Cache"),
            ("APPDATA", r"Cursor\CachedData"),
            ("APPDATA", r"Cursor\CachedExtensionVSIXs"),
            ("APPDATA", r"Cursor\GPUCache"),
            ("APPDATA", r"Cursor\logs"),
            ("LOCALAPPDATA", "cursor-updater"),
        ],
    },
    Group {
        name: "Windsurf",
        note: "缓存 · 日志 · 更新包",
        rules: &[
            ("APPDATA", r"Windsurf\Cache"),
            ("APPDATA", r"Windsurf\Code Cache"),
            ("APPDATA", r"Windsurf\CachedData"),
            ("APPDATA", r"Windsurf\GPUCache"),
            ("APPDATA", r"xinghuowindsurf\Cache"),
            ("APPDATA", r"xinghuowindsurf\Code Cache"),
            ("APPDATA", r"xinghuowindsurf\CachedData"),
            ("APPDATA", r"xinghuowindsurf\GPUCache"),
            ("LOCALAPPDATA", "xinghuowindsurf-updater"),
        ],
    },
    Group {
        name: "Gemini",
        note: "缓存 · 日志",
        rules: &[
            ("APPDATA", r"gemini\Cache"),
            ("APPDATA", r"gemini\Code Cache"),
            ("APPDATA", r"gemini\GPUCache"),
            ("APPDATA", r"gemini\logs"),
        ],
    },
    Group {
        name: "Chatbox",
        note: "缓存 · 更新包",
        rules: &[
            ("APPDATA", r"xyz.chatboxapp.app\Cache"),
            ("APPDATA", r"xyz.chatboxapp.app\DawnCache"),
            ("APPDATA", r"xyz.chatboxapp.app\GPUCache"),
            ("LOCALAPPDATA", "xyz.chatboxapp.app-updater"),
        ],
    },
    Group {
        name: "Cherry Studio",
        note: "缓存 · 日志",
        rules: &[
            ("APPDATA", r"CherryStudio\Cache"),
            ("APPDATA", r"CherryStudio\Code Cache"),
            ("APPDATA", r"CherryStudio\GPUCache"),
            ("APPDATA", r"CherryStudio\logs"),
        ],
    },
    Group {
        name: "GitHub Copilot",
        note: "缓存 · 日志",
        rules: &[
            ("USERPROFILE", r".copilot\cache"),
            ("USERPROFILE", r".copilot\logs"),
        ],
    },
];

/// 本机装了哪几个：目录存在才算，量到的体积是估算（带预算，量不完就少报）。
#[derive(Clone)]
pub struct Tool {
    pub id: usize,
    pub name: &'static str,
    pub note: &'static str,
    pub dirs: Vec<PathBuf>,
    pub bytes: u64,
}

impl Tool {
    /// 这一组所有目录都在，才算「装了」。
    pub fn present(&self) -> bool {
        !self.dirs.is_empty()
    }
}

fn resolve(rules: &[Rule]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for (variable, relative) in rules {
        if let Some(base) = std::env::var_os(variable).filter(|value| !value.is_empty()) {
            let path = PathBuf::from(base).join(relative);
            if path.is_dir() {
                out.push(path);
            }
        }
    }
    out
}

/// 量一棵目录的账，带截止时间；超时只报已经量到的部分。
fn measure(root: &Path, deadline: Instant) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if Instant::now() > deadline {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if Instant::now() > deadline {
                break;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                stack.push(entry.path());
            } else {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

/// 只把「本机装了哪几个」列出来，不量体积：进页面先看这个，点「量体积」再算数字。
pub fn list() -> Vec<Tool> {
    let mut out = Vec::new();
    for (id, group) in GROUPS.iter().enumerate() {
        let dirs = resolve(group.rules);
        if dirs.is_empty() {
            continue;
        }
        out.push(Tool {
            id,
            name: group.name,
            note: group.note,
            dirs,
            bytes: 0,
        });
    }
    out
}

/// 扫一遍本机：只返回真正存在的工具，体积按每组预算估。
pub fn detect(budget_per_tool: Duration) -> Vec<Tool> {
    let mut out = Vec::new();
    for (id, group) in GROUPS.iter().enumerate() {
        let dirs = resolve(group.rules);
        if dirs.is_empty() {
            continue;
        }
        let deadline = Instant::now() + budget_per_tool;
        let mut bytes = 0u64;
        for dir in &dirs {
            bytes = bytes.saturating_add(measure(dir, deadline));
        }
        out.push(Tool {
            id,
            name: group.name,
            note: group.note,
            dirs,
            bytes,
        });
    }
    out
}

/// 把选中的工具整目录搬进回收站，逐条记清单，归藏能按「自度」整批撤回。
/// 返回 (件数, 字节, 失败清单)。
pub fn clean_tools(
    tools: &[Tool],
    progress: Option<std::sync::Arc<crate::progress::Progress>>,
) -> (u64, u64, Vec<(String, String)>) {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

    let mut moved = 0u64;
    let mut bytes = 0u64;
    let mut failed: Vec<(String, String)> = Vec::new();

    for tool in tools {
        for dir in &tool.dirs {
            if progress.as_ref().is_some_and(|p| p.is_cancelled()) { return (moved, bytes, failed); }
            let Ok(meta) = std::fs::symlink_metadata(dir) else {
                continue;
            };
            if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                continue;
            }
            let size = measure(dir, Instant::now() + Duration::from_secs(5));
            if crate::recycle::bin_has_room(dir, size) == Some(false) {
                failed.push((
                    dir.display().to_string(),
                    "超出回收站容量，已跳过".to_string(),
                ));
                continue;
            }
            if progress.as_ref().is_some_and(|p| p.is_cancelled()) { return (moved, bytes, failed); }
            match crate::custom_paths::send_to_bin(dir) {
                Ok(()) => {
                    crate::manifest::record_sized(dir, size);
                    moved += 1;
                    bytes = bytes.saturating_add(size);
                    if let Some(p) = &progress {
                        p.tick(dir, size);
                    }
                }
                Err(error) => failed.push((
                    dir.display().to_string(),
                    format!("回收站拒绝：{error}"),
                )),
            }
        }
        if let Some(p) = &progress {
            p.finish_item(0, tool.name);
        }
    }
    (moved, bytes, failed)
}

/// 黄庭那面的「AI 客户端缓存」选项还走这一条：一次性挂上所有规则。
pub(crate) fn append_rules(plan: &mut CleanupPlan) {
    for (variable, relative) in GROUPS
        .iter()
        .flat_map(|group| group.rules.iter())
        .collect::<Vec<_>>()
    {
        if let Some(base) = std::env::var_os(*variable).filter(|value| !value.is_empty()) {
            plan.add_folder(&PathBuf::from(base).join(relative));
        }
    }
}