use std::path::PathBuf;

use crate::file_cleanup::CleanupPlan;

/// 开发工具的可再生缓存。删掉只会触发重新下载/重新编译，
/// 源码、lockfile、本地仓库、全局安装的包都不碰。
/// 同一张扁平表：左边是环境变量，右边是相对路径，缺失的目录自动跳过。
const RULES: &[(&str, &str)] = &[
    // Rust / Cargo（.crate 归档缓存，删除后下次构建重新下载）
    ("USERPROFILE", ".cargo\\registry\\cache"),
    ("USERPROFILE", ".cargo\\registry\\index\\.cache"),
    // Node 生态
    ("LOCALAPPDATA", "npm-cache\\_cacache"),
    ("LOCALAPPDATA", "pnpm\\store"),
    ("LOCALAPPDATA", "pnpm-store"),
    ("LOCALAPPDATA", "Yarn\\Cache"),
    ("LOCALAPPDATA", "Yarn\\berry\\cache"),
    ("USERPROFILE", ".bun\\install\\cache"),
    ("LOCALAPPDATA", "node-gyp\\Cache"),
    // Python
    ("LOCALAPPDATA", "pip\\Cache"),
    ("USERPROFILE", ".cache\\pip"),
    ("USERPROFILE", ".cache\\uv"),
    // JVM
    ("USERPROFILE", ".gradle\\caches"),
    ("USERPROFILE", ".gradle\\daemon"),
    ("USERPROFILE", ".gradle\\native"),
    // Go
    ("LOCALAPPDATA", "go-build"),
    ("USERPROFILE", "go\\pkg\\mod\\cache\\download"),
    // 其他常见构建缓存
    ("LOCALAPPDATA", "Temp\\chocolatey"),
    ("LOCALAPPDATA", "Microsoft\\dotnet\\sdk\\NuGetFallbackFolder"),
];

pub(crate) fn append_rules(plan: &mut CleanupPlan) {
    for (variable, relative) in RULES {
        if let Some(base) = std::env::var_os(variable).filter(|value| !value.is_empty()) {
            plan.add_folder(&PathBuf::from(base).join(relative));
        }
    }
}