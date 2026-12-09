# AI 工具清理

在「通用清理」里新增一个清理项，专门收拾各类 AI 客户端留下的缓存、日志、临时文件和更新包。规则是一张扁平路径表，**目录不存在就跳过**，因此在任何 Windows 机器上都能直接用：装了什么清什么，没装的不会报错，也不用改配置。

## 覆盖的工具

| 工具 | 清理位置（相对环境变量） |
| --- | --- |
| 豆包 / 豆包工作 | `%LOCALAPPDATA%\Doubao(User Work)\User Data\` 下的 `Default\Cache`、`Code Cache`、`GPUCache`、`sdk_storage\log`、`sandbox_runtime\.cache` |
| WorkBuddy | `~\.workbuddy-ai\` 的 `logs` `traces` `cache`，`~\.workbuddy\` 的 `logs` `cache`，`%LOCALAPPDATA%\WorkBuddy\logs`，`@genieworkbuddy-desktop-updater` |
| Codex | `~\.codex\` 的 `.tmp` `cache` `tmp`，`%LOCALAPPDATA%\Codex\Logs`，`codex-ui-updater` |
| Claude（Code + 桌面版） | `~\.claude\` 的 `cache` `logs` `tmp`，`%APPDATA%\Claude\` 的 `Cache` `Code Cache` `GPUCache` `logs` |
| Qwen | `~\.qwenworkcn\` 的 `cache` `logs` `tmp`，`qwen-work-cn-updater` |
| Trae | `%APPDATA%\Trae\` 的 `Cache` `Code Cache` `CachedData` `GPUCache` `CachedExtensionVSIXs` `Crashpad` `logs` |
| Kiro | `%APPDATA%\Kiro\` 的 `Cache` `CachedData` `GPUCache` `GrShaderCache` `ShaderCache` `logs` |
| Kimi | `%APPDATA%\Kimi\` 与 `~\.kimi\` 的缓存、日志 |
| Pi | `%APPDATA%\Pi\` 与 `~\.pi\` 的缓存、日志 |
| ZCode | `%APPDATA%\ZCode\` 与 `~\.zcode\` 的缓存、日志 |
| Cursor | `%APPDATA%\Cursor\` 的 6 类缓存，`cursor-updater` |
| Windsurf（含星火版） | `%APPDATA%\Windsurf\`、`xinghuowindsurf\` 的缓存，`xinghuowindsurf-updater` |
| Gemini | `%APPDATA%\gemini\` 的 `Cache` `Code Cache` `GPUCache` `logs` |
| Chatbox | `%APPDATA%\xyz.chatboxapp.app\` 的 `Cache` `DawnCache` `GPUCache`，`xyz.chatboxapp.app-updater` |
| Cherry Studio | `%APPDATA%\CherryStudio\` 的缓存、日志 |
| GitHub Copilot CLI | `~\.copilot\` 的 `cache` `logs` |

合计 18 个工具、97 条路径。

## 不会碰的东西

清理范围严格限定在缓存、日志、临时文件、下载的更新包。以下内容一律不在规则里：

- 会话与历史：`User Data\Default\IndexedDB`、`Local Storage`、`Default\.doubao`、`.codex\sessions`、`.claude\projects`
- 工作成果：`.workbuddy\projects`、`blobs`、`file-history`、`.workbuddy-ai\workspace`
- 程序本体与可再下载组件：`~\.qwenworkcn\bin`、`~\.codeium\bin`、`%APPDATA%\Devin\cli`、`.codex\packages`
- 登录态、账号配置、插件目录

## 卸载残留（可选，默认关闭）

`scripts/ai-cache-clean.ps1 -Residue` 会对「程序确实不在了」的客户端整目录处理。判定需要三重证据同时成立：

1. 没有同名进程在跑；
2. `Programs\`、`LocalAppData\`、`Program Files` 下找不到该程序的可执行文件；
3. 数据目录 90 天内没有被写入过。

任一条不成立就当作仍在使用，只清缓存。整目录处理时仍会保留 `sessions`、`projects`、`blobs`、`file-history`、`User`、`.doubao`、`skills` 这些承载会话与成果的子目录。

## 命令行脚本

`scripts/ai-cache-clean.ps1` 使用与程序内完全相同的规则表：

```powershell
.\scripts\ai-cache-clean.ps1 -DryRun              # 只统计，不删除
.\scripts\ai-cache-clean.ps1 -DryRun -Residue     # 额外统计卸载残留
.\scripts\ai-cache-clean.ps1 -Yes                 # 直接清理
```

## 自行编译

`scripts/build-local.ps1` 记录了一份不依赖 Visual Studio 安装器的本地构建方式（复用便携 MSVC + Windows SDK 构造 INCLUDE/LIB，再跑 `pnpm build` 与 `pnpm tauri build --no-bundle`）。`pnpm install` 需要允许 esbuild 的安装脚本，仓库里的 `pnpm-workspace.yaml` 已经声明。

## 许可证

本项目派生自 [darkmatter2048/WindowsCleaner](https://github.com/darkmatter2048/WindowsCleaner)，遵循上游 **CC BY-NC-SA 4.0**：可以修改和分发，必须署名原作者、禁止商业使用、衍生作品需以相同协议共享。