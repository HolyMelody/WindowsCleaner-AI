use std::path::PathBuf;

use crate::file_cleanup::CleanupPlan;

/// 环境变量 + 相对路径。缺失的目录由 CleanupPlan::add_folder 自动跳过，
/// 所以同一份清单在任何 Windows 机器上都能直接用。
/// 只清缓存、日志、临时文件、更新包；会话/项目/插件/登录态一律不碰。
const RULES: &[(&str, &str)] = &[
    // 豆包 / 豆包工作
    ("LOCALAPPDATA", "Doubao\\User Data\\Default\\Cache"),
    ("LOCALAPPDATA", "Doubao\\User Data\\Default\\Code Cache"),
    ("LOCALAPPDATA", "Doubao\\User Data\\Default\\GPUCache"),
    ("LOCALAPPDATA", "Doubao\\User Data\\sdk_storage\\log"),
    ("LOCALAPPDATA", "Doubao\\User Data\\sandbox_runtime\\.cache"),
    ("LOCALAPPDATA", "DoubaoWork\\User Data\\Default\\Cache"),
    ("LOCALAPPDATA", "DoubaoWork\\User Data\\Default\\Code Cache"),
    ("LOCALAPPDATA", "DoubaoWork\\User Data\\Default\\GPUCache"),
    ("LOCALAPPDATA", "DoubaoWork\\User Data\\sdk_storage\\log"),
    ("LOCALAPPDATA", "DoubaoWork\\User Data\\sandbox_runtime\\.cache"),
    // 网易 LobsterAI（Electron，userData 直接在 %APPDATA%\LobsterAI）
    ("APPDATA", "LobsterAI\\Cache"),
    ("APPDATA", "LobsterAI\\Code Cache"),
    ("APPDATA", "LobsterAI\\GPUCache"),
    ("APPDATA", "LobsterAI\\DawnGraphiteCache"),
    ("APPDATA", "LobsterAI\\DawnWebGPUCache"),
    ("APPDATA", "LobsterAI\\logs"),
    ("APPDATA", "LobsterAI\\remote-telemetry"),
    ("LOCALAPPDATA", "LobsterAI\\Cache"),
    ("LOCALAPPDATA", "LobsterAI\\logs"),
    // WorkBuddy    ("USERPROFILE", ".workbuddy-ai\\logs"),
    ("USERPROFILE", ".workbuddy-ai\\traces"),
    ("USERPROFILE", ".workbuddy-ai\\cache"),
    ("USERPROFILE", ".workbuddy\\logs"),
    ("USERPROFILE", ".workbuddy\\cache"),
    ("LOCALAPPDATA", "WorkBuddy\\logs"),
    ("LOCALAPPDATA", "@genieworkbuddy-desktop-updater"),
    // Devin
    ("APPDATA", "Devin\\Cache"),
    ("APPDATA", "Devin\\CachedData"),
    ("APPDATA", "Devin\\Code Cache"),
    ("APPDATA", "Devin\\GPUCache"),
    ("APPDATA", "Devin\\Crashpad"),
    ("APPDATA", "Devin\\logs"),
    // Codex
    ("USERPROFILE", ".codex\\.tmp"),
    ("USERPROFILE", ".codex\\cache"),
    ("USERPROFILE", ".codex\\tmp"),
    ("LOCALAPPDATA", "Codex\\Logs"),
    ("LOCALAPPDATA", "codex-ui-updater"),
    // Claude Code / Claude 桌面版
    ("USERPROFILE", ".claude\\cache"),
    ("USERPROFILE", ".claude\\logs"),
    ("USERPROFILE", ".claude\\tmp"),
    ("APPDATA", "Claude\\Cache"),
    ("APPDATA", "Claude\\Code Cache"),
    ("APPDATA", "Claude\\GPUCache"),
    ("APPDATA", "Claude\\logs"),
    // Qwen（通义千问 / Qwen Code）
    ("USERPROFILE", ".qwenworkcn\\cache"),
    ("USERPROFILE", ".qwenworkcn\\logs"),
    ("USERPROFILE", ".qwenworkcn\\tmp"),
    ("LOCALAPPDATA", "qwen-work-cn-updater"),
    // Trae
    ("APPDATA", "Trae\\Cache"),
    ("APPDATA", "Trae\\Code Cache"),
    ("APPDATA", "Trae\\CachedData"),
    ("APPDATA", "Trae\\GPUCache"),
    ("APPDATA", "Trae\\CachedExtensionVSIXs"),
    ("APPDATA", "Trae\\Crashpad"),
    ("APPDATA", "Trae\\logs"),
    // Kiro（用户口中的 kira）
    ("APPDATA", "Kiro\\Cache"),
    ("APPDATA", "Kiro\\CachedData"),
    ("APPDATA", "Kiro\\GPUCache"),
    ("APPDATA", "Kiro\\GrShaderCache"),
    ("APPDATA", "Kiro\\ShaderCache"),
    ("APPDATA", "Kiro\\logs"),
    // Kimi
    ("APPDATA", "Kimi\\Cache"),
    ("APPDATA", "Kimi\\Code Cache"),
    ("APPDATA", "Kimi\\GPUCache"),
    ("APPDATA", "Kimi\\logs"),
    ("USERPROFILE", ".kimi\\cache"),
    ("USERPROFILE", ".kimi\\logs"),
    // Pi
    ("APPDATA", "Pi\\Cache"),
    ("APPDATA", "Pi\\logs"),
    ("USERPROFILE", ".pi\\cache"),
    ("USERPROFILE", ".pi\\logs"),
    // ZCode / 智谱
    ("APPDATA", "ZCode\\Cache"),
    ("APPDATA", "ZCode\\GPUCache"),
    ("APPDATA", "ZCode\\logs"),
    ("USERPROFILE", ".zcode\\cache"),
    ("USERPROFILE", ".zcode\\logs"),
    // Cursor
    ("APPDATA", "Cursor\\Cache"),
    ("APPDATA", "Cursor\\Code Cache"),
    ("APPDATA", "Cursor\\CachedData"),
    ("APPDATA", "Cursor\\CachedExtensionVSIXs"),
    ("APPDATA", "Cursor\\GPUCache"),
    ("APPDATA", "Cursor\\logs"),
    ("LOCALAPPDATA", "cursor-updater"),
    // Windsurf
    ("APPDATA", "Windsurf\\Cache"),
    ("APPDATA", "Windsurf\\Code Cache"),
    ("APPDATA", "Windsurf\\CachedData"),
    ("APPDATA", "Windsurf\\GPUCache"),
    ("APPDATA", "xinghuowindsurf\\Cache"),
    ("APPDATA", "xinghuowindsurf\\Code Cache"),
    ("APPDATA", "xinghuowindsurf\\CachedData"),
    ("APPDATA", "xinghuowindsurf\\GPUCache"),
    ("LOCALAPPDATA", "xinghuowindsurf-updater"),
    // Gemini
    ("APPDATA", "gemini\\Cache"),
    ("APPDATA", "gemini\\Code Cache"),
    ("APPDATA", "gemini\\GPUCache"),
    ("APPDATA", "gemini\\logs"),
    // Chatbox
    ("APPDATA", "xyz.chatboxapp.app\\Cache"),
    ("APPDATA", "xyz.chatboxapp.app\\DawnCache"),
    ("APPDATA", "xyz.chatboxapp.app\\GPUCache"),
    ("LOCALAPPDATA", "xyz.chatboxapp.app-updater"),
    // Cherry Studio
    ("APPDATA", "CherryStudio\\Cache"),
    ("APPDATA", "CherryStudio\\Code Cache"),
    ("APPDATA", "CherryStudio\\GPUCache"),
    ("APPDATA", "CherryStudio\\logs"),
    // GitHub Copilot CLI
    ("USERPROFILE", ".copilot\\cache"),
    ("USERPROFILE", ".copilot\\logs"),
];

pub(crate) fn append_rules(plan: &mut CleanupPlan) {
    for (variable, relative) in RULES {
        if let Some(base) = std::env::var_os(variable).filter(|value| !value.is_empty()) {
            plan.add_folder(&PathBuf::from(base).join(relative));
        }
    }
}