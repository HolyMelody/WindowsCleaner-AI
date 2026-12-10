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

## 推荐名单（谁默认勾上，谁不勾）

推荐只有一条判据：**删掉之后你不会想要它回来**。所以进推荐的都是"删了系统或软件自己会重建"的缓存。

| 默认勾选（绿色「推荐」） | 数量 | 理由 |
| --- | --- | --- |
| 预读、用户临时、系统临时、系统日志、软件分发缓存、浏览器缓存、C 盘临时文件、C 盘日志、传递优化、缩略图、Defender 扫描记录、IE/系统缓存、错误报告、着色器缓存、NVIDIA 调试日志、Winapp2 规则 | 16 | 都是缓存或日志，删完自动重建，最多第一次打开慢一点 |
| AI 工具清理、微信/QQ 缓存、开发缓存（三项重点） | 含在上面 | 只清 cache、log、更新包、旧版插件，会话、聊天内容、代码不动 |

| 不默认勾选 | 标记 | 理由 |
| --- | --- | --- |
| 系统还原点、休眠文件、清空回收站、系统升级残留 | 红色「危险」 | 删了回不来，或让出问题时的救命手段消失。执行前还要二次确认 |
| WPS 自动备份 | 灰「不建议默认清」 | 可能是崩溃后你唯一的一份文档副本 |
| 补丁安装缓存（MSP） | 灰「不建议默认清」 | 删了以后修复、卸载补丁要重新下载 |
| 本地模型文件（Ollama / HF / LM Studio 等） | 灰「不建议默认清」 | 动辄几十 GB，删了要重新下载 |

**危险项不记忆**：界面上你手动勾了还原点，下次打开也不会继承——每次启动都把危险项从历史选择里剔除。宁可每次都问一遍，也不替你做第二次。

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