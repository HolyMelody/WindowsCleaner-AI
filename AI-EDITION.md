# OmniSweep · 自用增强版

基于上游 [darkmatter2048/WindowsCleaner](https://github.com/darkmatter2048/WindowsCleaner) 6.6.4（Tauri 2 + Rust）改的本地增强版。给自用和朋友用，不商用、不改上游许可证。

当前版本 `v0.8.0`（tag `v6.6.4-ai.10`），清理项 28 类，附命令行与 MCP 两个只读入口。

## 这个版本多了什么

| 能力 | 说明 |
| --- | --- |
| AI 工具清理 | 豆包、豆包办公、WorkBuddy、Claude、Codex、Devin、Qwen、Trae、Kiro、Kimi、Pi、ZCode、Cursor、Windsurf、Gemini、Chatbox、Cherry Studio、Copilot CLI、LobsterAI 共 19 款客户端的缓存、日志、更新包与模型残留（105 条路径） |
| 微信 / QQ 缓存 | 只清 cache、temp、xweb、旧版 Applet 与 libcef；聊天内容（`msg\attach`、`msg\file`、`db_storage`、表情）一条都不碰 |
| 第三方软件缓存 | 网易云、QQ 音乐、酷狗、PotPlayer、VLC、迅雷、百度网盘、阿里云盘、夸克、WPS、钉钉、飞书、腾讯会议、Epic、WeGame、搜狗/微软输入法 等约 30 条规则的缓存与日志目录；Steam 着色器缓存（路径取自注册表）；字体缓存与缩略图缓存 |
| 商店应用缓存 | `%LOCALAPPDATA%\Packages\*` 下的 LocalCache / TempState，按后缀枚举所有 UWP 应用；默认不勾（个别应用把离线数据放在这里） |
| 浏览器缓存 | Chrome、Edge、Brave、Vivaldi、Opera、QQ 浏览器、360 极速、Arc、Chromium 全 Profile × 8 个缓存子目录（含 Service Worker 脚本缓存、Media Cache）；Firefox 的 cache2 / startupCache / crashes |
| 开发缓存 | npm、pnpm、Yarn、Bun、pip、uv、Cargo、Gradle、Go 的下载与构建缓存；另含 NuGet v3-cache、Maven wrapper、VS Code 系 CachedData、Unity PackageCache、安卓 `.android\cache`、vcpkg downloads。源码、lockfile、本地仓库、已装包不动 |
| 系统升级残留 | Windows.old、`$WINDOWS.~BT/~WS`、`$WinREAgent`、memory.dmp、Minidump。默认不勾，需管理员 |
| 本地模型文件 | Ollama、Hugging Face、LM Studio、Jan、GPT4All 权重。默认不勾，删了要重下 |
| 非默认安装目录 | 环境变量 + 注册表 InstallLocation/DisplayIcon + 全卷浅层探测 + 用户自定义根目录，装在 D:/E: 的客户端也能识别 |
| 绿色软件识别 | 各盘顶层 app/software/tools 类目录下带 exe 的文件夹自动成为搬家候选，免安装软件也能搬、能撤回 |
| 回收站删除 | 用户目录的东西一律先进回收站；`%WINDIR%`、`%ProgramData%` 这类回收站接不住的目录直接删，标签写「不进回收站·不可恢复」，清理结果里单独提示多少项无法撤销 |
| 一键撤销 | 每次清理写 `last-clean.tsv`，界面上点「撤销上次清理」即可还原；另有 `scripts/restore-clean.ps1` 用于离线回滚 |
| 危险项分级 | 系统还原点、休眠文件、清空回收站、系统升级残留：红色卡片 + 红色标题 + 默认不勾 + 执行前二次确认；自动清理与一键清理永远跳过；即使界面被绕开，Rust 侧 `clean_selected` 也会把未确认的危险项剔除 |
| 磁盘占用分析 | 只读扫描，列出 500 MB 以上的大文件，以及 AppData 里 90 天没动、已无可执行文件的卸载残留候选；删除进回收站 |
| 搬家可撤回 | 搬迁记录持久化在 `MovedApps\*.wc-move.json`，软件改名或注册表项丢失也能从「迁移记录」撤回；junction 不再被扫描漏掉 |
| 用户文件夹迁移 | 可选目标盘（默认剩余空间最大的），原路径持久化，重启程序也能撤回；复制失败自动重试 |
| C 盘空间体检 | 独立一页，只读：空间去向（Windows / Program Files / ProgramData / AppData / 回收站 / 页面文件）、能搬走的地方（npm、pnpm、pip、Cargo、Go、Gradle、Maven、NuGet、HuggingFace、Ollama、VS Code 扩展、Android 虚拟设备、Docker WSL、WSL vhdx）、新装软件默认位置（读注册表现值 + 一条可复制的 `reg add`）、四项只报告（Windows.old、Maven 仓库、NuGet 包、`C:\Windows\Installer`） |
| 按需建窗 | 启动只建主窗口，其余窗口点进去才建；主 JS 包从 763 KB 拆到 622 KB + 按需面板；更新检查推到启动 15 秒后 |
| 主界面（v0.10.0） | 480×640 深色极简：偈子标题、C 盘可用空间大字、D/E 次卡、一个主按钮；C 盘卡整块可点，直达「C 盘专清」并自动开扫；其余入口收进底部一行文字 |
| 托盘与单实例（v0.10.0） | 托盘左键单击直接唤回主界面（还原 + 置顶 + 聚焦），右键才是菜单；Local\OmniSweep.SingleInstance 保证只有一个进程，重复打开只把老窗口叫出来 |
| AI 分析 | 导出诊断快照给任意 AI 判断该删哪些；也可挂 MCP，让本机 AI 直接查询候选清单并提建议 |

## 命令行（首选入口）

`omnisweep-cli.exe` 把同一份数据搬到终端：任何有 shell 的 agent、定时任务、CI 都能直接取，不用挂服务、不用配协议。

| 子命令 | 作用 |
| --- | --- |
| `scan [--json] [--fresh]` | 汇总：项数、合计体积、每项状态 |
| `list [--json] [--safe-only] [--min-mb N] [--limit N]` | 按体积降序的候选清单 |
| `explain <id>` | 单项：是什么、多大、删了会怎样 |
| `propose --ids a,b --reason "..."` | 写 `ai-proposal.json`，界面读取并勾选；危险项写入前就剔除 |
| `export [--out 路径]` | 导出诊断包，与界面按钮同一份结构 |
| `disk [--json] [--force]` | C 盘体检：与界面同一份数据；默认读 24 小时缓存，`--force` 强制精算 |

命令行不执行删除：回收站、清单、撤销这三样只在主程序里齐备。退出码 `0` 正常、`1` 运行错误、`2` 参数或 id 不存在、`3` 建议全被拒。

## AI 分析（两种切口）

清理工具判断"哪些该删"依赖规则，规则之外的东西需要判断力。这里给两条路，都不把删除权交给模型。

**A. 导出快照，交给外部 AI**

自定义清理右上角点「导出 AI 诊断」，程序会写两个文件：

- `%USERPROFILE%\Desktop\wc-ai-snapshot.json`
- `%APPDATA%\wc.dyblog.online\ai-snapshot.json`

内容是一张分项清单：每项的 id、中文名、实测体积、风险等级、是否推荐、删了会怎样（`consequence`），外加一段 `instruction`，要求 AI 只回一个 JSON：

```json
{ "drop": ["recycle_bin", "user_temp"], "keep": ["ai_tools"], "reason": "一句话" }
```

把文件丢给任意 AI 即可。拿回结果后在界面点「导入 AI 建议」，程序只接受合法 id，危险项一律拒绝并回执 `rejected`，最后仍然要你在界面上确认勾选。

**B. 本机 MCP，让 AI 直接问**

`omnisweep-mcp.exe` 是一个 stdio MCP 服务器，四个工具：

| 工具 | 作用 |
| --- | --- |
| `scan_summary` | 各分项体积与风险的汇总 |
| `list_candidates` | 全部候选清单，含推荐与后果说明 |
| `explain_option` | 单项详细解释 |
| `propose_clean` | 把建议写进 `ai-proposal.json`，程序启动时读取并提示，不执行删除 |

在支持 MCP 的客户端里这样配：

```json
{
  "mcpServers": {
    "windows-cleaner": {
      "command": "D:\\Wu\\OmniSweep\\release\\omnisweep-mcp-v0.7.0.exe",
      "args": []
    }
  }
}
```

设计原则：AI 只出 id 集合，测体积、判风险、执行删除都在 Rust 里；危险项在代码层拦截，不依赖模型自觉。

## 安全模型

1. **能进回收站的一律进回收站**。只有回收站物理上接不住的目录才直接删除，界面上标琥珀色「不进回收站·不可恢复」，清理结果单独提示"其中 N 项已直接删除、无法撤销"，不假装能撤回。
2. **危险项三重约束**：默认不勾、红色标记、执行前二次确认。定时清理与一键清理在代码层再拦一次；`clean_selected` 收到未确认的请求会把危险项剔掉并写日志，界面被绕过也删不掉还原点。
3. **只删缓存与日志**。会话记录、登录状态、本地工作区、聊天内容、你写的代码与笔记都在规则之外。
4. **不自动改注册表**。高级选项里的 Defender、Windows 更新、页面文件都需要手动操作，且每项都有「恢复默认」按钮。
5. **每次清理留清单**。撤销依赖清单，不在清单里的文件不会被本工具动。
6. **AI 不能直接删**。外部 AI 与 MCP 都只能产出 id 集合，导入时校验、危险项拒绝、最终勾选和执行仍然过人手。

## 构建

源码只此一份：`D:\Wu\OmniSweep`。重新拉取用 `git clone https://github.com/HolyMelody/WindowsCleaner-AI.git`（或 Gitee 同一仓库）。

```powershell
# 需要 Rust 工具链 + MSVC + Node/pnpm
.\scripts\build-local.ps1
# 产物：src-tauri\target\release\wc.exe（便携版，无需安装）

# 只做类型/编译检查，不动产物（增量 10–60 秒）
.\scripts\check-local.ps1

# 命令行与 MCP 服务端单独构建（tauri build 只编主程序）
cargo build --release --bin wc-cli --bin wc-mcp
# 产物：src-tauri\target\release\wc-cli.exe / wc-mcp.exe
# 发布时改名 omnisweep-cli-v版本号.exe / omnisweep-mcp-v版本号.exe
```

## 配置

`%APPDATA%\wc.dyblog.online\config.json`

```json
{
  "recycle": true,
  "manifest": true,
  "exclude": ["D:\\我的资料"],
  "extra_roots": ["E:\\app", "D:\\Portable"]
}
```

`extra_roots` 里的目录会参与 AI 工具、绿色软件与开发缓存的路径解析。

## 许可证

沿用上游 `v2` 分支的 CC BY-NC-SA 4.0：可自用、可改、可分享，禁止商用；转发衍生版本需保留署名并以相同协议共享。

