# Windows Cleaner · 增强自用版

基于上游 [darkmatter2048/WindowsCleaner](https://github.com/darkmatter2048/WindowsCleaner) 6.6.4（Tauri 2 + Rust）改的本地增强版。给自用和朋友用，不商用、不改上游许可证。

## 这个版本多了什么

| 能力 | 说明 |
| --- | --- |
| AI 工具清理 | 豆包、豆包办公、WorkBuddy、Claude、Codex、Devin、Qwen、Trae、Kiro、Kimi、Pi、ZCode、Cursor、Windsurf、Gemini、Chatbox、Cherry Studio、Copilot CLI 共 18 款客户端的缓存、日志、更新包与模型残留 |
| 微信 / QQ 缓存 | 只清 cache、temp、xweb、旧版 Applet 与 libcef；聊天内容（`msg\attach`、`msg\file`、`db_storage`、表情）一条都不碰 |
| 开发缓存 | npm、pnpm、Yarn、Bun、pip、uv、Cargo、Gradle、Go 的下载与构建缓存；源码、lockfile、本地仓库、已装包不动 |
| 系统升级残留 | Windows.old、`$WINDOWS.~BT/~WS`、`$WinREAgent`、memory.dmp、Minidump。默认不勾，需管理员 |
| 本地模型文件 | Ollama、Hugging Face、LM Studio、Jan、GPT4All 权重。默认不勾，删了要重下 |
| 非默认安装目录 | 环境变量 + 注册表 InstallLocation/DisplayIcon + 全卷浅层探测 + 用户自定义根目录，装在 D:/E: 的客户端也能识别 |
| 绿色软件识别 | 各盘顶层 app/software/tools 类目录下带 exe 的文件夹自动成为搬家候选，免安装软件也能搬、能撤回 |
| 回收站删除 | 用户目录的东西一律先进回收站；`%WINDIR%`、`%ProgramData%` 这类回收站接不住的目录直接删并在界面标注 |
| 一键撤销 | 每次清理写 `last-clean.tsv`，界面上点「撤销上次清理」即可还原；另有 `scripts/restore-clean.ps1` 用于离线回滚 |
| 危险项分级 | 系统还原点、休眠文件、清空回收站、系统升级残留：红色卡片 + 红色标题 + 默认不勾 + 执行前二次确认；自动清理与一键清理永远跳过 |
| 磁盘占用分析 | 只读扫描，列出 500 MB 以上的大文件（可按视频/安装包/压缩包筛类型），以及 AppData 里 90 天没动、已无可执行文件的卸载残留候选；删除进回收站 |
| 扫描外包 | 大文件榜交给本机索引工具（Win顺优先，其次 Everything），没有索引才用内置遍历；界面标注本次扫描来源，不伪装 |
| 搬家可撤回 | 搬迁记录持久化在 `MovedApps\*.wc-move.json`，软件改名或注册表项丢失也能从「迁移记录」撤回；junction 不再被扫描漏掉 |
| 用户文件夹迁移 | 可选目标盘（默认剩余空间最大的），原路径持久化，重启程序也能撤回；复制失败自动重试 |

## 外部工具（外包清单）

扫描和卸载这类专业活外包给机器上已有的工具，删什么、怎么删、能不能撤销由本工具自己管。探测不到就逐级降级，功能不缺失只是变慢。完整清单与原始仓库地址见 [README.md](README.md#外部工具外包说明)。

- 索引 / 大文件榜：WinShun（MIT，https://github.com/LingCore/WinShun ）→ Everything `es.exe`（https://www.voidtools.com/ ）→ 内置遍历
- 卸载与残留交叉校验：Bulk Crap Uninstaller（Apache-2.0，https://github.com/Klocman/Bulk-Crap-Uninstaller ）
- 可视化深链：MangoDisk（GPL-3.0，https://github.com/harry0703/MangoDisk ）、SpaceSniffer
- 组件清理：系统自带 DISM

## 安全模型

1. **能进回收站的一律进回收站**。只有回收站物理上接不住的目录才直接删除，界面上有灰色「不进回收站」标签。
2. **危险项三重约束**：默认不勾、红色标记、执行前二次确认。定时清理与一键清理在代码层再拦一次，不依赖界面状态。
3. **只删缓存与日志**。会话记录、登录状态、本地工作区、聊天内容、你写的代码与笔记都在规则之外。
4. **不自动改注册表**。高级选项里的 Defender、Windows 更新、页面文件都需要手动操作，且每项都有「恢复默认」按钮。
5. **每次清理留清单**。撤销依赖清单，不在清单里的文件不会被本工具动。

## 构建

```powershell
# 需要 Rust 工具链 + MSVC + Node/pnpm
.\scripts\build-local.ps1
# 产物：src-tauri\target\release\wc.exe（便携版，无需安装）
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