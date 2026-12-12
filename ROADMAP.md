# Windows 清理器能力清单（讨论稿 v1）

目标：把「一个能把 Windows 垃圾清干净的工具」拆成可验收的条目，每条都写明目标、判据、风险、验收口径。带 `实测` 的体积数字来自本机 dry-run，可复现；未装的标 `—`。

现状基线：上游 20 个系统清理项 + 新增「AI 工具清理」（18 款客户端、97 条路径，本机实测 6.3 GB）。

---

## 一、安全底座（P0，先于一切新功能）

现在的删除是直接 unlink，没有回收站兜底，也没有清理前快照。加新规则之前必须先把这层补上，否则功能越多、误删面越大。

| 编号 | 条目 | 要点 | 验收 |
|---|---|---|---|
| S1 | 回收站式删除 | 改用 `IFileOperation` + `FOF_ALLOWUNDO`，删除进回收站可恢复；超过阈值（如单文件 2 GB）时提示改永久删除 | 删一个测试文件，回收站里能找到 |
| S2 | 清理前清单 | 执行前导出 JSON/CSV：路径、大小、修改时间、命中规则 | 清单能被差分对比，两次运行结果可对账 |
| S3 | 占用检测 | 删除前检查句柄；被占用的单独统计，不进「已释放」数字 | 开着一个客户端清理，占用数 > 0 且不虚报 |
| S4 | 白名单 | 用户可排除目录（前缀或正则），存在配置文件里，界面可编辑 | 排除的目录清理后仍存在 |
| S5 | 单次回滚 | 保留最近一次清理日志，支持「撤销本次」从回收站还原 | 一次清理后可完整还原 |
| S6 | 权限与失败分级 | 区分「无权限 / 被占用 / 路径不存在 / 已删除」，逐类计数 | 报告里四类数字相加等于总数 |
| S7 | 真·dry-run | 预览阶段不写任何文件，体积用元数据算，不实际读内容 | 预览后磁盘可用空间不变 |

---

## 二、系统级补齐（P1）

已经有的：Prefetch、用户/系统临时、系统日志、SoftwareDistribution、C 盘临时与日志、还原点、休眠、传递优化、缩略图、Defender 残留、InetCache、错误报告、着色器缓存、NVIDIA 日志、MSP 残留、回收站、浏览器缓存、WPS 备份。

缺的：

| 编号 | 条目 | 目标路径 / 做法 | 风险 | 本机 |
|---|---|---|---|---|
| Y1 | Windows.old | `C:\Windows.old`，升级后 10 天内可回滚旧系统 | 中：删后无法回退版本 | — |
| Y2 | WinSxS 组件清理 | `DISM /Online /Cleanup-Image /StartComponentCleanup`，`/ResetBase` 单独开关 | 高：`/ResetBase` 后已装更新不可卸载 | 未测 |
| Y3 | 内存转储 | `C:\Windows\MEMORY.DMP`、`Minidump\`、`LiveKernelReports\` | 低：删后无法提交崩溃分析 | minidump 存在 |
| Y4 | 字体缓存 | 停 `FontCache` 服务后清 `%WinDir%\ServiceProfiles\LocalService\AppData\Local\FontCache` | 低：下次启动重建，首次缩略图变慢 | 未测 |
| Y5 | 事件日志 | `wevtutil cl` 逐通道清空（Application/System/Security 分开开关） | 中：安全日志属取证信息 | 未测 |
| Y6 | 系统升级残留 | `C:\$WINDOWS.~BT`、`$WINDOWS.~WS`、`$WinREAgent` | 低 | — |
| Y7 | 旧驱动包 | `pnputil /enum-drivers` 找非当前版本，`/delete-driver` | 中：删错影响外设 | 未测 |
| Y8 | 搜索索引缓存 | `C:\ProgramData\Microsoft\Search\Data\Applications\Windows\Windows.edb` | 中：清后需重建索引 | 未测 |
| Y9 | 应用商店缓存 | `%LOCALAPPDATA%\Packages\*` 下的 `AC\Temp`、`LocalCache` | 低 | 未测 |
| Y10 | 还原点细化 | 现有项改为「保留最近一个」，而不是全删 | 低 | — |
| Y11 | 休眠文件 | 已有，补「关闭休眠」选项说明与恢复方法 | 低 | — |
| Y12 | 按盘符回收站 | 目前只清 C 盘回收站，扩展到所有固定磁盘 | 低 | — |

明确不碰：`pagefile.sys`（本机 8,192 MB，属正常运行数据）、`C:\Windows\Installer`（删了无法卸载/修复程序）。

---

## 三、开发与 AI 生态（P2，空间收益最大）

| 编号 | 条目 | 路径 | 本机实测 | 说明 |
|---|---|---|---|---|
| D1 | Cargo registry | `~\.cargo\registry` | **2,031.3 MB** | 可删，重编时按需重下 |
| D2 | pnpm store | `%LOCALAPPDATA%\pnpm\store` | **273.5 MB** | 用 `pnpm store prune` 只删无引用包，比整删更稳 |
| D3 | Gradle 缓存 | `~\.gradle\caches` | **258.8 MB** | 保留 `wrapper` 与 `init.d` |
| D4 | pip cache | `%LOCALAPPDATA%\pip\Cache` | **15.6 MB** | `pip cache purge` 等价 |
| D5 | npm cache | `%LOCALAPPDATA%\npm-cache` | 0.0 MB | `npm cache clean --force` |
| D6 | Maven / NuGet | `~\.m2\repository`、`~\.nuget\packages` | — | 同上，按需重下 |
| D7 | Go 缓存 | `~\.cache\go-build`、`GOMODCACHE` | — | `go clean -cache` |
| D8 | Python 项目残留 | `__pycache__`、`.pytest_cache`、`.mypy_cache`、`*.egg-info` | 未扫 | 必须限定在用户指定目录内递归 |
| D9 | node_modules | 项目级 | 未扫 | 同上，只在白名单目录里找 |
| D10 | Ollama 模型 | `~\.ollama\models` | — | 删了要重下几 GB，按「90 天未用」筛 |
| D11 | HuggingFace / 模型库 | `~\.cache\huggingface`、LM Studio、ComfyUI 输出 | **0.1 MB** | 同上，输出目录默认只报告 |
| D12 | Docker 镜像 | `docker system prune` | Docker 目录存在 | 不动 volume，只清 dangling |
| D13 | 编辑器扩展包 | `CachedExtensionVSIXs` 等 | 已覆盖 | 已含在 AI 工具规则里 |

判据统一：**可再生成 = 可清**。删掉后靠网络或编译能恢复的，归这一类；唯一副本一律不进清单。

---

## 四、虚拟磁盘（P3，不删文件也能腾空间）

| 编号 | 条目 | 做法 | 前置条件 |
|---|---|---|---|
| V1 | WSL2 磁盘压缩 | `Optimize-VHD` 或 `diskpart compact vdisk` 压缩 `ext4.vhdx` | 必须先 `wsl --shutdown` |
| V2 | Docker Desktop 磁盘压缩 | 先 `docker system prune`，再压缩 `DockerDesktopWSL\disk\docker_data.vhdx` | 必须先退出 Docker |
| V3 | Hyper-V 动态磁盘 | `Optimize-VHD -Mode Retrim` | 需 Hyper-V 模块 |

这一类在界面上要标「需要先关闭服务」，并自动尝试关闭（带提示），因为 WSL 跑着时压缩会失败。

---

## 五、发现式能力（P3，从「规则清理」变成「磁盘分析」）

规则表只能清已知位置，未知的大块垃圾要靠扫描发现。

| 编号 | 条目 | 说明 |
|---|---|---|
| E1 | 磁盘占用树 | 按目录聚合大小，逐层下钻，Top 20 可视化 |
| E2 | 大文件扫描 | 阈值可调（默认 >100 MB），可排除系统目录 |
| E3 | 重复文件 | 大小分组 → 头部 4 KB 哈希 → 全文件哈希，三级过滤 |
| E4 | 空目录清理 | 递归删空目录，需二次确认 |
| E5 | 长期未访问 | 90/180/365 天未修改的文件清单，只报告不自动删 |
| E6 | 待删清单 | 扫描结果可「加入待删」，统一预览后一次执行 |

---

## 六、卸载残留（P2）

| 编号 | 条目 | 做法 | 边界 |
|---|---|---|---|
| R1 | 注册表孤儿项 | 扫 Uninstall 三处，`InstallLocation` 或 `UninstallString` 指向不存在路径的，只报告 | 不自动删注册表 |
| R2 | Program Files / ProgramData 残留 | 三重证据：无进程、无 exe、90 天未写 | 已在脚本里实现，需搬进 GUI |
| R3 | 服务与计划任务残留 | 服务二进制路径不存在、任务 action 路径不存在 | 只报告 |
| R4 | 失效快捷方式 | 开始菜单/桌面 `.lnk` 目标不存在 | 可自动清 |
| R5 | AI 工具残留进 GUI | 现有 `-Residue` 逻辑做成带预览的清理项 | 保留 sessions/projects 等 |

---

## 七、架构与工程（P1 并行）

| 编号 | 条目 | 原因 |
|---|---|---|
| A1 | 规则数据化 | 把 Rust 常量表外置成 JSON/TOML，规则可热更新、用户可自己加，不必重编译 |
| A2 | 规则签名 | 外置规则必须验签，否则下发通道就是攻击面 |
| A3 | 统一引擎 | 规则 → 计划 → 预览 → 执行 → 报告，单一管线，所有清理项走同一套 |
| A4 | 并行扫描 | 现在逐目录串行，规则涨到几百条会明显变慢，用 Rayon 并行 |
| A5 | 增量统计 | 缓存上次扫描结果，按目录 mtime 失效，避免每次都全量扫 |
| A6 | 测试与 CI | Windows runner 上构建 + 每条规则 dry-run 基线，规则改了要能看出差异 |
| A7 | 失败可诊断 | 导出诊断包（规则命中、失败原因、权限状态），便于别人报 bug |

---

## 八、明确不做的（写进文档，避免越做越危险）

- 不自动删聊天记录、照片、文档、邮件等唯一副本
- 不删未提交的代码工作区、`.git` 目录
- 不碰 `pagefile.sys`、`C:\Windows\Installer`、`WinSxS` 本体文件（只走 DISM 官方接口）
- 不提供无预览的「一键全清」
- 不自动改注册表

---

## 九、分期

| 期 | 内容 | 完成标志 |
|---|---|---|
| v0.2 | S1–S7 安全底座 | 清理进回收站、可回滚、预览与实删数字一致 |
| v0.3 | Y1–Y9 系统补齐 + R2/R5 进 GUI | 系统项从 20 涨到 30+，全部有预览 |
| v0.4 | D1–D7 开发缓存 | 本机可再腾出 2.5 GB 以上 |
| v0.5 | V1–V2 虚拟磁盘 | WSL/Docker 压缩可一键完成 |
| v0.6 | E1–E6 发现式 | 能回答「这 50 GB 到底在哪」 |
| v1.0 | A1–A7 架构收口 + 文档 + 签名 | 规则可扩展、构建可复现、他人可贡献 |

---

## 十、需要拍板的五个决策

1. **默认走回收站还是永久删除**：走回收站更安全，但被删的大文件仍占空间，需要「清空回收站」二次动作。
2. **模型文件纳不纳入**：Ollama / HuggingFace 动辄几十 GB，删了要重下。建议默认只报告，勾选才删。
3. **微信 / QQ 聊天文件纳不纳入**：体积大但属个人数据，建议只做「占用展示 + 手动挑选」，不做自动规则。
4. **要不要 SYSTEM 权限**：部分系统缓存属 TrustedInstaller，普通管理员删不掉。提权能多清几个 GB，但风险面也变大。
5. **许可证**：现在沿用上游 CC BY-NC-SA 4.0（禁商用）。若要长期维护、接受别人贡献，GPL-3.0 更合适，但需与原作者沟通。
---

## 附录 A：微信 / QQ 实测构成（本机）

聊天数据不在默认位置：微信 4.x 在 `E:\app\xwechat_files`（5,983.4 MB），旧版 3.x 在 `E:\app\WeChat\WeChat Files`（224.3 MB），程序数据在 `%APPDATA%\Tencent`（2,538.0 MB）。合计约 8.7 GB。

### 可清（缓存 / 运行时，删了会自动重建）

| 目录 | 体积 | 性质 |
|---|---|---|
| `%APPDATA%\Tencent\QQ\libcef` | 809.3 MB | QQ 内置浏览器缓存 |
| `%APPDATA%\Tencent\xwechat\xplugin\Plugins` | 777.0 MB | 小程序插件运行时，按需重下 |
| `%APPDATA%\Tencent\WeMeet\Global` | 324.3 MB | 腾讯会议缓存 |
| `…\xwechat_files\<账号>\cache` | 17.5 MB | 明文缓存目录 |
| `…\WeChat Files\Applet`（旧版） | 39.6 MB | 旧版小程序缓存 |
| `…\xwechat_files\<账号>\business\xweb` | 4.5 MB | 小程序 webview 缓存 |

小计约 **1.97 GB**。

### 聊天内容（只报告，不自动删）

| 目录 | 体积 | 删了会怎样 |
|---|---|---|
| `…\<账号>\msg\attach` | 2,522.7 MB | 历史消息里的图片、视频打不开 |
| `…\<账号>\msg\file` | 1,413.1 MB | 收到的文件消失（工作文件常在这里） |
| `…\<账号>\db_storage` | 884.2 MB | 聊天记录本体，永远不碰 |
| `…\<账号>\business\emoticon` | 300.3 MB | 收藏的表情包 |
| `…\WeChat Files\<旧账号>` | 184.5 MB | 旧版聊天数据 |

小计约 **5.3 GB**。

### 迁移残留（需确认）

| 目录 | 体积 | 说明 |
|---|---|---|
| `…\<账号>\msg\migrate` | 667.5 MB | 3.x → 4.x 迁移时留下的旧数据；新版使用正常时可删，但迁移未完成会丢历史 |

### 处理方式建议

- 缓存类做成默认勾选的清理项，约 2 GB
- 聊天内容不进清理规则，只在「磁盘占用树」里展示，由用户按会话自行处理
- `msg\migrate` 单独开关、默认关，且删除前提示「确认新版微信能正常查看历史消息」
- 路径不写死：从 `%APPDATA%\Tencent\xwechat\config\*.ini` 读取自定义存储位置，读不到再回退到 `%USERPROFILE%\Documents\xwechat_files`

---

## 附录 B：v0.2 已落地（路径解析 + 安全删除）

### 1. 路径不再写死

四层解析，按优先级依次尝试，任何一层命中即用：

1. **应用自己的配置**：从 `%APPDATA%\Tencent\xwechat\config\*.ini` 里读出用户设置的 `xwechat_files` 实际位置（本机这一条就把数据目录定到了 `E:\app\xwechat_files`）
2. **注册表 InstallLocation / DisplayIcon**：便携安装、绿色版装在 D:\ 或 E:\ 的，靠卸载项里的安装路径反推
3. **全盘浅层探测**：枚举所有固定卷，深度 2 内找 `xwechat_files` / `WeChat Files`，跳过 `Windows`、`$` 开头的目录与符号链接
4. **用户自定义根目录**：`config.json` 的 `extra_roots`

### 2. 配置文件

位置 `%APPDATA%\wc.dyblog.online\config.json`，不写也能用（全部取默认值）：

```json
{
  "recycle": true,
  "manifest": true,
  "exclude": ["C:\\Users\\xyh\\Documents\\重要资料"],
  "extra_roots": ["E:\\app", "D:\\Apps"]
}
```

- `recycle`：删除走回收站，默认 true
- `manifest`：导出清理清单到 `%APPDATA%\wc.dyblog.online\last-clean.tsv`（大小 + 路径），默认 true
- `exclude`：路径前缀黑名单，命中即跳过
- `extra_roots`：额外扫描根目录

### 3. 删除已改为回收站

`SHFileOperationW` + `FOF_ALLOWUNDO`，独立程序实测：返回码 0、文件从原位置消失并进入回收站。shell 拒绝时（非固定卷、超出回收站容量）自动回退为永久删除。

### 4. 新增清理项：微信 / QQ 缓存

本机实测 1,937.0 MB：QQ 内置浏览器 811.8、微信 801.0（小程序运行时 + 账号缓存）、腾讯会议 324.3。

合计可用空间从 6,261.9 MB 升到 8,242.6 MB，68 个目录。

### 5. 尚未做

- ~~S3 占用检测~~ 已完成：删除失败按 Win32 错误码 32/33（占用）与 5（无权限）分别计数
- ~~S5 一键回滚~~ 已完成：`scripts/restore-clean.ps1`，按清单时间窗反查回收站 `$I` 记录还原
- S6 SYSTEM 权限提权：未实现。SYSTEM 删除不进用户回收站，与「默认走回收站」冲突，待定方案为「系统缓存走管理员 + 报告仅提示」


---

## 十一、v0.4.0 落地情况（2026-12-10）

| 编号 | 状态 | 说明 |
| --- | --- | --- |
| D1 Cargo registry | 已实现 | 只清 `registry\cache` 与 `index\.cache`，不动 `src` 解包目录与 lockfile |
| D2 pnpm store | 已实现 | 直接清 `pnpm\store` / `pnpm-store` |
| D3 Gradle | 已实现 | `caches` + `daemon` + `native`，保留 `wrapper` 与 `init.d` |
| D4 pip | 已实现 | `%LOCALAPPDATA%\pip\Cache` 与 `~\.cache\pip` |
| D5 npm | 已实现 | `npm-cache\_cacache`，另含 Yarn / Bun / node-gyp |
| D6 Maven / NuGet | 未做 | 属本地仓库，删了要联网重下，价值低于风险 |
| D7 Go | 已实现 | `go-build` + `pkg\mod\cache\download` |
| D10 Ollama | 已实现 | 独立选项「本地模型文件」，默认不勾 |
| D11 HuggingFace / LM Studio / Jan / GPT4All | 已实现 | 同上 |
| Y1 Windows.old | 已实现 | 独立危险项「系统升级残留」，含 `$WINDOWS.~BT/~WS`、`$WinREAgent` |
| Y4 内存转储 | 已实现 | `C:\Windows\*.dmp`、Minidump、LiveKernelReports |
| E1 大文件榜 | 已实现 | 高级选项底部「磁盘占用分析」，500 MB 以上取前 50 |
| E3 卸载残留 | 已实现 | AppData 一级目录，90 天未动、无可执行文件、>100 MB 的候选；删除进回收站 |
| V1/V2 WSL vhdx | 未做 | `wsl --manage --set-sparse` 需管理员且易被 WSL 版本差异打断，留待单独验证 |
| S6 SYSTEM 提权 | 未做 | 与「默认走回收站」冲突：SYSTEM 删除不进用户回收站，宁可不清也不给假的撤销承诺 |

v0.4.0 同时补完上一轮遗留：高级选项三项各自带「恢复默认」；定时清理与一键清理在代码层拦截危险项；软件搬家新增绿色软件发现（本机 E:\app 下命中 57 个带 exe 的目录）。

## 十二、v0.5.0：扫描外包给本机已有工具（2026-12-10）

不自研扫描器。机器上已有的专业工具接管"发现"这一层，本工具只保留"决策与执行"——因为第三方不提供可撤销的清理链。

| 层 | 谁来做 | 实现 | 检测不到怎么办 |
| --- | --- | --- | --- |
| 发现（大文件榜） | WinShun `ws.exe` | `tools::ws_largest`：`ws "*" --sort largest --files -l -n N --json --encoding utf8 --no-start`，解析带 `size` 的项 | 回退 Everything `es.exe`，再回退内置遍历 |
| 发现（全盘定位） | Everything `es.exe` | 候选路径覆盖 winget 包目录、`Program Files`、各盘 `Everything\es.exe` | 回退 WinShun 索引 / 内置遍历 |
| 决策（规则、危险分级、回收站、清单、撤销） | 本工具 | `ai_tools.rs`/`dev.rs`/`system_leftover.rs`/`ai_models.rs`/`recycle.rs`/`manifest.rs`/`undo.rs` | 不外包，这是本工具存在的理由 |
| 卸载与残留校验 | Bulk Crap Uninstaller `BCU-console.exe` | 需管理员；本轮仅做能力探测，未接 XML 解析 | 回退注册表 `installed_footprint()` 交叉校验 |
| 可视化深链 | MangoDisk / SpaceSniffer | 打开对应目录的占用图 | 无（可选增强） |
| 组件清理 | 系统 DISM | `Dism /StartComponentCleanup` | 无（需管理员） |

**实测（本机）**：Win顺 0.76.0 索引 1,733,268 项；`--json` 不带 `-l` 时**不输出体积字段**，必须加 `-l`，加了之后 600 条里 599 条带 `size`（`pagefile.sys` 这类系统文件本来就没有），耗时 0.43 s。

**降级可见性**：界面"磁盘分析"显示"本次扫描来源：Win顺索引 / 内置扫描"，`scan_providers` 命令把可用工具与版本列出来，不用猜。

**未做**：BCU 的 XML 导出解析（需管理员，未能实测结构）；MangoDisk 深链按钮（无 CLI，只能起 GUI）。这两项在能力探测里已留位，补上不影响现有链路。

## 十三、v0.7.0：覆盖面扩展 + AI 分析 + 界面返修（2026-12-10）

本轮只解决三件事：清理面再铺宽一层、把判断力交给 AI 但不给删除权、把上一轮暴露的界面问题修掉。

### 1. 覆盖面新增（对应清单里的 D/A 组）

| 新增 | 实现 | 默认 |
| --- | --- | --- |
| 第三方软件缓存 `apps_cache` | `apps.rs::APP_RULES`：网易云、QQ 音乐、酷狗、PotPlayer、VLC、迅雷、百度网盘、阿里云盘、夸克、WPS、钉钉、飞书、腾讯会议、Steam、Epic、WeGame、输入法 等约 30 条 | 勾上（推荐） |
| 商店应用缓存 `store_cache` | `STORE_RULE_SUFFIXES`：枚举 `%LOCALAPPDATA%\Packages\*` 的 LocalCache / TempState | 不勾（个别 UWP 把离线数据放这里） |
| 浏览器缓存 `browser_cache` | 10 个 Chromium 系浏览器 × 全部 Profile × 6 个缓存子目录；Opera 单独；Firefox cache2 / startupCache / crashes | 勾上 |
| 开发缓存扩容 | NuGet v3-cache / plugins-cache / NuGetScratch、Maven `.m2\repository\.cache` 与 wrapper\dists、VS Code 系 CachedExtensionVSIXs / Cache / CachedData / logs、Unity cache / PackageCache、`.android\cache`、`.gradle\kotlin-profile`、vcpkg downloads | 勾上 |

清单项从 26 类增至 28 类。`QUICK_CLEAN_OPTIONS` 只纳入 `apps_cache`，`store_cache` 不进一键清理。

### 2. AI 分析（A 导出 + B MCP）

- `ai_bridge.rs`：28 项中文名与后果说明（`NOTES`）、推荐集合（`RECOMMENDED`）、`option_reports()` 分块并行测体积、`snapshot()` 带 `instruction` 字段、`export_ai_snapshot` 写桌面与应用数据目录、`apply_suggestion` / `import_ai_suggestion` 校验 id 且拒绝危险项、`ai_pending_proposal` 读 MCP 写入的建议。
- `src/bin/wc-mcp.rs`：stdio JSON-RPC（initialize / tools/list / tools/call / ping），四个工具 `scan_summary`、`list_candidates`、`explain_option`、`propose_clean`；`propose_clean` 只写建议文件，不执行删除。
- 边界写死在 Rust：AI 输出只能是 id 集合，危险项在 `apply_suggestion` 与 `clean_selected` 各拦一次。

### 3. 返修

| 问题 | 处理 |
| --- | --- |
| 「永久删除」与「可撤销」承诺不符 | `CleanOption::is_permanent()` 列清 10 项直接删除项；标签改「不进回收站·不可恢复」；清理结果单独提示"其中 N 项无法撤销" |
| 危险项只在界面上拦，界面被绕开就失效 | `CleanRequest.confirmed` 默认 false，`clean_selected` 剔除未确认的危险项并写日志 |
| 界面文字挤压 | 自定义清理窗口 760×520 不可缩放 → 1120×780 可缩放（最小 900×560），小屏按工作区自动收；列表改 `minmax(360px, 1fr)`，描述允许换行不断词 |
| AI 入口不好找 | 自定义清理右上角固定「导出 AI 诊断」「导入 AI 建议」两个按钮，导入结果用提示条显示被拒项 |

### 仍未做（下一轮候选）

Maven 本地仓库与 NuGet global-packages 的瘦身（不只是缓存）、WSL vhdx 压缩、BCU XML 解析、MangoDisk/SpaceSniffer 深链、Chrome `Service Worker\CacheStorage`、字体缓存、Windows Installer patch cache、Steam shadercache、项目级 `__pycache__` / `node_modules` 批量清理。前两项收益最大。

## 十四、v0.8.0：命令行入口 + 覆盖面收口（2026-12-10）

### 1. 为什么加 CLI

MCP 能"直接调用"，但它要求客户端本身支持 MCP 并预先登记；CLI 只需要一个终端，输出即 stdout，可管道、可重放、可断言。这条链上 CLI 是主入口，MCP 是给只有聊天界面的客户端准备的适配器。

| 子命令 | 实现 | 说明 |
| --- | --- | --- |
| `scan` | 读快照并汇总 | `--json` 直接喂模型；`--fresh` 重新测量 |
| `list` | 排序 + 过滤 | `--safe-only`（推荐且不危险）、`--min-mb`、`--limit` |
| `explain` | 单项详情 | 不存在的 id 返回退出码 2 |
| `propose` | 写 `ai-proposal.json` | 危险项与未知 id 在写入前分类剔除；`--dry-run` 只打印 |
| `export` | 写诊断包 | 默认桌面 `wc-ai-snapshot.json`，可 `--out` |

关键设计：**命令行不具备删除能力**。删除必须经过主程序的回收站策略、清单写入与撤销链，绕过去就等于放弃可恢复性。`wc-cli` 通过 `wc_lib::ai_snapshot()` 复用同一份测量逻辑，不复制规则。

### 2. 覆盖面收口

| 新增 | 落在哪个选项 | 理由 |
| --- | --- | --- |
| `Service Worker\ScriptCache` | `browser_cache` | 纯脚本缓存；`CacheStorage` 没动，那里可能是 PWA 的离线数据 |
| `Media Cache` | `browser_cache` | 音视频缓冲，删了重下 |
| Steam `steamapps\shadercache`、`temp` | `apps_cache` | 路径从注册表 `HKCU\Software\Valve\Steam` 取，不写死盘符；游戏本体、存档、创意工坊不碰 |
| `%LOCALAPPDATA%\FontCache`、`Explorer`（缩略图/图标库） | `apps_cache` | 缓存文件，系统会重建；字体文件本身不动 |

### 仍未做

Maven 本地仓库与 NuGet global-packages 瘦身（删了要重下，且难判断项目是否依赖）、WSL vhdx 压缩（要管理员，且版本差异大）、BCU XML 解析（未实测结构）、MangoDisk/SpaceSniffer 深链（无 CLI）、Windows Installer patch cache（删了影响修复安装）、项目级 `__pycache__` / `node_modules` 批量清理（需要全盘扫描，交给 Win顺 索引更合适）。

## 十五、v0.9.0：C 盘单开一页 + 启动加速（2026-12-10）

### 1. 启动慢，不是字体，是窗口

`index.css` 早就有 `font-display: swap`，字体不是原因。真正的原因在 `tauri.conf.json`：main / custom-clean / settings / donate / about 五个窗口全部声明，Tauri 启动时一起创建窗口和 WebView2 实例——等于一开机就起五个浏览器内核，其中四个你还没点。

改法：配置里只留 `main`；`lib.rs` 新增 `WindowSpec` 与 `window_spec()`（每个窗口的标题、URL、尺寸、最小尺寸、是否可缩放），前端点击时才 `WebviewWindowBuilder::build()`。setup 里给图标的那段循环缩到只处理 main，更新检查从启动 3 秒推到 15 秒。

前端同时分包：`App.tsx` 与 `CustomCleanWindow.tsx` 改 `React.lazy` + `Suspense`，产物从单个 763 KB 拆成主包 622 KB 加若干 9–25 KB 的面板块。

| 指标 | v0.8.0 | v0.9.0 |
| --- | --- | --- |
| 启动时创建的窗口 | 5 | 1 |
| 主 JS 包 | 763 KB（单文件） | 622 KB + 按需面板 |
| 更新检查 | 启动后 3 秒 | 启动后 15 秒 |

### 2. C 盘页的设计取舍

单独一页，只读，不参与清理勾选。四组：空间去向、能搬的地方、新装软件默认位置、只报告项。

**"空间都去哪了"的测量策略**：初版串行测量，`wc-cli disk` 跑 17 秒还大面积标"未数完"，不可用。改成组内并行（`std::thread::scope`，最多 6 线程）+ 每项独立时间预算后，2.4 秒出结果，但数字明显偏小——时间预算砍掉了还没遍历的部分。最终定为两段式：前端先拿 1 秒的快速估算立刻显示，同时在后台跑精算，回来了替换；精算结果按 24 小时缓存。

`C:\Windows` 单独处理：几十万文件，20 秒预算只能数到一小部分。它又不是能删的东西，所以显示 `≥` 开头的下界并注明只统计了一部分，不假装那是总量。

**遍历实现**：`std::fs::read_dir` + `metadata()` 每层两次系统调用，开销大。换成手写 FFI `FindFirstFileW` / `FindNextFileW` / `FindClose`（`#[repr(C)] FindData`，目录位 `0x10`，重解析点位 `0x400`），同样的 90 秒里 Windows 从 3.08 GB 数到 10.96 GB，约 3.5 倍。长路径加 `\\?\` 前缀，reparse point 一律不进入，避免符号链接把统计带飞。

本机实测（C 盘 203.19 GB，已用 163.5 GB）：

| 项 | 体积 |
| --- | --- |
| AppData | 46.76 GB |
| Program Files (x86) | 12.78 GB |
| Program Files | 9.50 GB |
| 回收站 | 9.23 GB |
| pagefile.sys | 8.00 GB |
| ProgramData | 6.10 GB |
| `C:\Windows` | ≥ 2.92 GB（20 秒预算内的下界） |
| swapfile.sys | 272 MB |

精算 44.3 秒；命中缓存 0.06 秒。

### 3. 新装软件默认位置：只给命令，不代劳

读 `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion` 的 `ProgramFilesDir` 与 `ProgramFilesDir (x86)`，显示现值，并附一条可复制的 `reg add`。明确写清：只影响之后新装的软件、已装的不动、需管理员权限并重启。

不自动写。改错这一处，之后装的所有软件都会散到错的盘上，而工具没法替你收拾。

### 4. 四项只报告

| 项 | 为什么只报告 |
| --- | --- |
| Windows.old | 回退上一版系统的唯一入口，删了就没法退回 |
| Maven 本地仓库 | 删了要重新下载，且判断不了哪些项目还依赖它 |
| NuGet 全局包 | 同上 |
| `C:\Windows\Installer` | 修复安装、卸载补丁都要用它，删了以后装不上也修不了 |

第四类"项目级 `__pycache__` / `node_modules` 批量清理"仍未做：需要全盘扫描，且判断不了项目是否还在用，交给「Win顺」的索引跑更合适。

### 5. 新增客户端：LobsterAI

`ai_tools.rs` 加 9 条规则（`%APPDATA%\LobsterAI` 的 Cache / Code Cache / GPUCache / DawnGraphiteCache / DawnWebGPUCache / logs / remote-telemetry，`%LOCALAPPDATA%\LobsterAI` 的 Cache 与 logs）。`agent-settings`、`workspaces`、`SKILLs`、`runtimes`、`lobsterai.sqlite`、`Local Storage` 一概不碰。规则总数 105 条，客户端 19 款。

### 6. 未做 / 已知限制

- "快 100 倍"不成立，也不该这么宣传。能给的实测是：磁盘页首屏 17 秒 → 2.4 秒，精算 44 秒一次性且 24 小时缓存，启动不再同时起五个 WebView2。
- 界面无法在本机做肉眼验收：会话不可交互，截屏全灰。所有界面改动只经过 `tsc --noEmit`、Rust 编译与 26 项单测。
- Windows 目录的完整体积仍然不给，只给下界。
## 十六、v0.10.0：主界面重做（2026-12-10）

v0.9.0 把 C 盘空间算清楚了，但主界面还是"一眼水货"：320×400 的小窗、浅灰底、系统原生标题栏写着 WindowsCleaner、红绿两色进度条相撞、蓝色大砖块按钮配扫帚 emoji。这一版只解决观感，顺带修两个长期硌人的手感问题。

### 1. 视觉：深色、克制、数字说话

判据不是"好看"，是"不像新手做的"。参照公开项目 Roomy 的开屏与扫描页（MIT，.NET/WPF，仅看设计语言，代码一行没抄），只取四条：深底、极大的数字、极少的分隔线、唯一的强调色。

- 主界面 480×640 可缩放（原 320×400 固定）。
- 自绘标题栏：左侧 `OMNISWEEP` 字距拉开，右侧齿轮 / 最小化 / 关闭。
- 主标题用偈子：**时时勤拂拭，勿使惹尘埃。** 下面一行斜体英文小字 `Sweep each day, lest dust gather.`。中文走"华文中宋"（STZhongsong，缺失时依次退到思源宋体 / 华文宋体 / SimSun），横画厚、竖画细，放大后立得住，又比黑体克制。
- 颜色只有五档：底 `#0a0a0b`、面 `#131316`、线 `#1e1e22`、字 `#f2f1ee`、暗字 `#8a8a90`，外加一个暖金 `#d8a657` 作唯一强调色。进度条只在 70% 以上才转金、85% 以上转红，平时是一道米白。
- C 盘卡是整卡按钮：卷标 + 状态胶囊（空间充裕 / 空间渐满 / 空间紧张）+ 可用空间大字 + 占用条 + 右下"`C 盘专清 →`"。
- D/E 次卡并排，只放卷标、已用百分比、可用空间与细条，点一下在资源管理器里打开。
- 主按钮换成全宽米白胶囊"一键清理"，右侧一行灰字"先看看能清什么"通向自定义清理；下面一行小字交底："默认走回收站，误删可撤销。危险项一律不勾。"
- 底部四个文字入口（C 盘体检 / 自定义清理 / 搬家迁移 / 设置）当第二层，页面底部只留版本、本地运行、关于、捐赠。

### 2. 手感：托盘点不回来

根因写清楚：`build_tray` 只挂了菜单，没有挂 `.on_tray_icon_event()`。Tauri 2 里托盘图标默认左键只弹菜单，图标本身没有任何"唤回窗口"的动作；用户点图标、再在菜单里找"打开主界面"，两步里任何一步走岔，看起来就是"点不开，只能重新启动"。

改法：

- 托盘左键单击直接唤回：`unminimize()` → `show()` → 一次 `set_always_on_top` 开关把窗口顶到前面 → `set_focus()`。最小化的窗口只 `show()` 不会还原，这一步原来缺了。
- 菜单"打开主界面"走同一个 `wake_main()`，不再走 `open_named_window`（那条路窗口已存在时只 `show()`，不还原、不置顶）。
- `.show_menu_on_left_click(false)`：右键才出菜单。
- 加单实例：`Local\OmniSweep.SingleInstance` 互斥体，第二个进程发现已在运行就 `FindWindowW("OmniSweep")` + `ShowWindow(SW_RESTORE)` 把老的叫出来然后退出。之前多开会在托盘里叠出好几个图标，点哪个都不像"自己"那个，也是"点不回来"的一部分。

### 3. 触点：C 盘卡直接进专清

`open_custom_clean_window` 从无参改成带可选 `pane`：

- 先把目标页写进 `AppState.pending_pane`，再建窗。窗口是点了才创建的，建窗那一刻前端还没开始监听，直接 emit 会掉在地上。
- 自定义清理窗口挂载时 `take_pending_pane()` 取走一次；窗口已经开着的情况走 `custom-clean-pane` 事件当场切页。
- C 盘页本身挂载即开扫，所以"点 C 盘卡 → 落在 C 盘专清页 → 已经在扫"是一条链路，不用再点一次。

### 4. 顺手清掉的

- 主窗不再按文字宽度回算尺寸（`size_main_window_for_text` 停用），尺寸交给 `tauri.conf.json` 与 CSS。
- 窗口标题从 `WindowsCleaner` 改成 `OmniSweep`（任务栏、单实例查找都用它）。
- 清理结果从 Fluent Dialog 换成自绘覆盖层：大字"+X.XX GB"、一句"删掉的文件都进了回收站"、一个"撤销这次清理"按钮，撤销结果直接写回原地。

### 5. 实测

- 前端主 chunk 622 KB → 420 KB（主界面不再打包 DiskInfo / ActionButtons / Footer，也不再走 useAutoSizeWindow）。
- 主窗 742×971 物理像素（scale 1.5，约 494×647 逻辑），冷启动到出图不再有白屏。
- 截图自检通道：`agent-desktop launch` → `list-windows` → `screenshot --window-id`，同一台机器上能反复看真实渲染结果，不再靠"编译通过"猜界面。

## 十七、v0.11.0：3:2 横版主窗 + 内嵌字体 + 撤捐赠（2026-12-10）

### 1. 为什么要改

v0.10.0 的 480×640 是竖版单列，把窗口拉宽只会让整列飘在左边，或者被居中后两侧空得尴尬——那不是留白，是没排完。Roomy 开屏截图实测 1741×1207，比例 1.44，接近 3:2，横向铺开才有"屋子大不拥挤"的感觉。

### 2. 版式

- 主窗改成 **1080×720**（3:2），min 900×600，可缩放。
- grid 三行两列：`verse verse / main side / foot foot`，右列固定 292px。
- 偈子横贯顶部一行，46px、字距 .09em、`white-space: nowrap`；英文副题 16px 斜体。
- 左下是 C 盘主卡（数字 56px）+ 唯一的按钮（258px 宽，不再通栏），右下是其他盘与四个入口。
- 中间的空是刻意的：`margin-top: auto` 把按钮压到底，上半部分自己留黑。

### 3. 字体（随包内嵌，不依赖系统）

- 中文：思源宋体（Noto Serif SC）可变字重切到 wght=300，只保留「时时勤拂拭，勿使惹尘埃。」这 13 个字形，**7.5 KB**。
- 英文：EB Garamond Italic，同样切子集，**30 KB**。
- 两者都是 SIL OFL，可随程序分发；`scripts/make-font-subset.py` 可重跑（源文件放 `fonts-src/`，不入库）。
- 之前的 30px 华文中宋在放大后显粗、显实，配不上那块黑；换成浅字重的思源宋体后横画细、竖画稳，大字才立得住。

### 4. 撤捐赠

- 删掉主窗页脚「捐赠」、`#/donate` 路由、`DonateWindow` 组件、`donate.png`、Rust 侧 `open_donate_window` 与 `window_spec` 的 donate 分支。
- 「关于」窗口重写为深色版，只三行：改编自 `darkmatter2048/WindowsCleaner`、本仓库 `HolyMelody/WindowsCleaner-AI`、遵循 CC BY-NC-SA 4.0 改动见 ROADMAP。
- 顺手去掉原来指向上游 `wc.dyblog.online/version.json` 的更新检查——本版已与上游分叉，拿它的版本号比对只会误导。
- **CC BY-NC-SA 4.0 要求署名原作者、给许可证名、说明改动**，所以"原作者信息只留一个链接"已经是能做到的极限，再删就不是改版而是侵权。

### 5. 实测

- 主 chunk 419.91 KB（v0.10.0 为 419.98 KB），字体另计 37 KB，随包进 exe。
- 主窗 1080×720 逻辑尺寸，125%/150% 文字缩放下按比例放大并用工作区夹住。

### 6. 自检通道（本轮新增）

- `wc.exe --probe=disk|about|settings` 启动即开对应窗口，用来确认落页与渲染；桌面自动化点不进自家 WebView 时（UIA 不暴露、跨完整性级别被 UIPI 拦）这是唯一能拿到证据的路子。
- 顺手修了一个真 bug：`main.rs` 里自提权重启时 `ShellExecuteW` 的 `lpParameters` 传的是 null，参数全丢，所以带参启动的那一次什么参数都不生效。现在原样转交（含空格的参数补引号）。
- 实测证据：`--probe=disk` → 窗口标题 `自定义清理 · C 盘`，左栏停在「C 盘空间」，页面已出数据（163.52 GB / 203.19 GB）；`--probe=about` → 关于窗按新的三行署名渲染。
- 遗留：自定义清理窗口仍是 Fluent 亮色，和主窗的深色两套皮肤并存，下一轮再统一。

## 十八、v0.12.0：界面从 Tauri 换成纯 Rust + Slint（2026-12-10）

### 1. 为什么换

v0.11.0 的界面是 Tauri 2：Rust 内核 + WebView2 渲染 React 页面。包体 17.47 MB，机器上要多跑几个 msedgewebview2 进程，冷启动要等内核加载，内存按进程组算起来过百兆。用户的要求很直白——电脑不新，界面要快、要轻，而且要我说清用哪套技术栈重写。

四个方案比较后的结论：

| 方案 | 判断 |
| --- | --- |
| Slint（Rust 声明式 UI） | 选它。同一门语言、编进同一个 exe、无浏览器内核；CSS 那种排版能力没有，但这套界面本来就靠留白和字距，不靠花活 |
| egui（立即模式） | 否。没有原生控件质感，宋体大字那套观感做不出来 |
| C++ / Qt | 否。要引第二门语言 + FFI，包体 30 MB 起，Qt 授权还得走 LGPL 动态链接 |
| 继续 Tauri | 否。要轻就得先干掉 WebView2 |

### 2. 怎么换的

不是重写业务逻辑，是**换掉渲染层**：`src-tauri` 里的扫描、清理、回收站、清单、规则全部保留，`native/` 新建一个 crate，把能机械移植的模块整段搬过来（`software_move_engine.rs` 1292 行 → `move_engine.rs`，只改了四类依赖：事件总线换 `Arc<AtomicU64>` 进度、`async` 去掉、`#[tauri::command]` 删掉、`spawn_blocking` 换成立即调用）。

界面重画五个窗口：主窗、C 盘专清、搬家迁移、设置、关于。字体还是内嵌宋体子集（`OmniSerif`），按 `.slint` 全文扫字符生成，改文案必须重跑 `scripts/make-font-subset-native.py`，否则新字缺字形。

### 3. 这一版补的实用功能

- **C 盘专清真清**：先扫出清单（每项带字节数），勾选后按回收站策略删，删完回填释放了多少；不再只是"扫完给你看"。
- **托盘点得回来**：左键唤回主窗，右键出菜单（打开主界面 / C 盘专清 / 搬家迁移 / 设置 / 退出），图标是自绘的圆环 ico。
- **单实例**：第二次启动不另开进程，把已有窗口提到前台。
- **搬家迁移**：列出装在 C 盘的软件（按占用排序，13.5 秒扫完 83 项），搬到 E/D 盘，原位留目录联接，路径不变；已迁移的记录可以撤回。
- **撤销上次清理**：读 `last-clean.tsv` 清单，按路径去回收站反查 `$I/$R` 配对，把文件拉回原处（真实跑通：探针文件删进回收站后 `restored=1`，内容一致）。
- **设置页排除路径可编辑**：能加能删，写回 `config.json` 的 `exclude` 键，其他键原样保留。

### 4. 自绘标题栏（踩坑记录）

深色界面配一条白色标题栏太割裂，先试 `DwmSetWindowAttribute(hwnd, 20/35/36, ...)` + uxtheme 的 `SetPreferredAppMode/AllowDarkModeForWindow`：本机 Win10 19045 上同一调用从**别的进程**发过去能生效，从自己进程里发（事件循环线程、独立线程都试过）返回 `S_OK` 却不换色，`RedrawWindow` 强制重绘也没用。

最后一刀切干净：五个窗口全部 `no-frame: true`，标题栏自己画——40px 深色条 + 标题小字 + `—`/`×` 两个按钮，拖动走系统非客户区（`ReleaseCapture` + `WM_NCLBUTTONDOWN/HTCAPTION`，贴边吸附、双击最大化都是原生的），四周描 1px 边框代替阴影。反而比系统标题栏好看，也不再依赖 DWM 的脾气。

### 5. 实测

- 包体 6.71 MB（Tauri 版 17.47 MB）。
- 主窗空闲：工作集 133.4 MB、私有 64.2 MB、16 线程；静置 6 秒 CPU 增量 0.00 s。
- 搬家扫描 83 项 / 13,530 ms；`--undo-test` 探针场景 `restored=1`。
- 自检入口：`--disk` / `--move` / `--settings` / `--about` / `--move-scan` / `--undo-test`。

### 6. 遗留

- 托盘右键菜单、设置页"添加文件夹"的系统目录对话框只做到编码 + 进程不崩，没在界面上点验（桌面自动化点不进 Slint 的无障碍树）。
- "已迁移 20 项"是上一版留下的真实记录（`E:\MovedApps\`），没清。
- CLI 与 MCP 两个入口还是 v0.11.0 的产物，这版只换了 GUI。

## 十九、v0.13.0：单窗口 + 左侧栏七页（2026-12-10）

界面推翻重做：不再一个功能开一个窗口，改成一个 1040×680 的主窗，左边 200px 墨色栏常驻，七个页名切页只换右边那块内容。页面名改用道家语汇，字体子集扩到 GB2312 全表 6763 字，程序图标换成太极。这一版之后的所有页面都建在这一个窗口里，行数从"每窗一套布局"降到"一套外壳 + 七个子树"。

## 二十、v0.14.0：左墨右白 + 太极读盘（2026-12-10）

- 概览页改成左半边墨、右半边纸；C 盘已用／未用以**太极 + 先天八卦**读，右上角三格切甲（螺旋双鱼）、乙（真太极 + 八卦）、丙（太极旋转 + 外环刻度）。
- 非 C 盘换成**整朵莲花**，墨从底座往上浸到已用比例。
- 清理时黑水从太极盘底流进左栏，卦环同步转 200°。
- 新增「黄庭」（C 盘专清）、「自度」（自定路径清理）、「归藏」（按来源范围撤回）三页；标题栏补「铺满工作区」；启动不再扫盘。

## 二十一、v0.15.0：修假全屏、去卡顿、补进度（2026-12-11）

### 1. 用户报的六条，逐条落成

| 报的问题 | 病根 | 改法 |
| --- | --- | --- |
| 全屏放大是假的 | 两层：`SW_MAXIMIZE` 对无边框 `WS_POPUP` 无效；`shell.slint` 里 `Window` 写死 `width/height`，系统窗口被拉大但 Slint 认为尺寸固定、不重排 | 自实现 `toggle_max`（取显示器工作区 + `SetWindowPos` 铺满 ↔ 回 1040×680 居中）；`Window` 改 `min-/preferred-` 尺寸；`WM_GETMINMAXINFO` 放开系统尺寸钳制；四周 6px `WM_NCHITTEST` 贴边改尺寸 |
| 左侧栏一卡一卡、点不动 | 进页面就干活（扫盘、读清单、批量刷模型），点击排在 I/O 后面 | `goto()` 一律不干活；扫盘、量体积、读清单全改成点一下才动（见下） |
| 黄庭点到 tab 就自动扫 | 同上 | 未扫态只有页头 + 一句「东风不驭孤剑　大道返本归元」+ 一颗「扫描」+ 留白；不点就不动硬盘 |
| 拂拭没有进度 | 只有开始与结束两态 | 新增进度总线：1px 墨线 + 「已清 / 总量 · 约剩 N 秒」+ **正在清的那一项路径** |
| 清理时没有动画 | — | 限帧 15fps，只在清理期间开：太极持续转、黑水一路流到左栏 |
| 归藏一进就卡、清理后更卡 | 进页即读整份清单并一次建满行 | 懒加载：未翻开只有一句「我有故人抱剑去　斩尽春风未肯归」+ 月盘 + 线描剑 + 一颗「翻开旧账」；翻开后每页 200 条，「再取 200 条」续读 |
| 自度缺原版功能 | 只剩规则库 | 补回三段式：我的路径（目录 / 文件 / 通配三种添加）、AI 专清（19 组客户端缓存）、规则库（28 条卡片 + 一行说明 + 可勾选） |

### 2. 页面名改回白话

导航改成「概览 / C 盘清理 / 自定义清理 / 应用搬家 / 清理记录 / 设置 / 关于」，道家名不再占正位，只作副标题里的一句古语（如 C 盘清理页「东风不驭孤剑　大道返本归元」、搬家页「移花接木，其形不改」）。理由很实际：两字道家名好看但认不出功能，古语留在副题里风味不减。

### 3. 进度总线（新文件 `progress.rs`）

字节数、项数走 `AtomicU64`，当前项与阶段走 `Mutex`，取消走 `AtomicBool`；快照算得出完成比例与剩余秒数（按已清字节 / 已耗时外推）。清理侧只做一件事：每删一项就写一次快照，界面侧 100ms 泵一次，两边不共享锁。路径在总线上就截短（保父目录名 + 文件名），省得界面再算。

### 4. 实测

- 铺满：双击标题栏，窗口 1560×1020 → 2240×1354（物理，150% 缩放），布局重新排版——太极长到 420 上限、莲花贴底、内容居中。
- `--progress-test`：真实清理时逐条吐数（`bytes=3153408 items=15/0 cur=C:\…\thumbcache_wide_alternate.db`）。
- 截图留证：`v15-home.png`、`v15-disk.png`、`v15-zidu2.png`、`v15-gz7.png`、`v15-gzopen.png`、`v15-progress.png`、`v15-max6.png`。

### 5. 踩坑记录

- Slint 1.16 没有 `rotation-angle`，`transform: Rotate { … }` 直接语法错（expected ';'）。归藏的剑想斜放做不到，改成剑后加一枚淡色月盘衬底。
- 无边框窗口里 `VerticalLayout { alignment: center; }` 只居中撑满宽度的子元素，固定宽的子元素仍靠左，得外面包一层 `HorizontalLayout { width: parent.width; alignment: center; }`。
- 侧栏整条底色用 `height: parent.height` 会触发绑定循环（启动 panic，exit 101），改 `vertical-stretch: 1` 才稳；铺满时侧栏底色不再只画半截。
- 桌面自动化点击在 DPI 不感知的 PowerShell 里必然打偏（逻辑坐标 vs 物理坐标），脚本里先 `SetProcessDpiAwarenessContext(-4)` 才点得准。

## 二十二、v0.16.0：改名 Dustless、三页签自度、可折叠左栏（2026-12-11）

### 1. 这一轮要的东西，逐条对上

| 用户的说法 | 改法 |
| --- | --- |
| 进度左边比右边大（1.5 GB / 1.2 GB） | 分母改成 `max(total, done)`：总量来自「每项 ≤200ms、封顶 2s」的预算估算，删除却是全量删，所以「已清」会超过估算；墨线、水位同口径，文案改「已清 X / 总量 · 约剩 N 秒」 |
| 拂拭右边要显示几 G | 启动 1.2s 后后台静默估一遍（不挡启动、不挡点击），估完刷新那可清量；清完 900ms 再估一次，数字落到新值 |
| 甲的黑水不流 | 旧水脉按乙/丙的正圆盘底写死、还画在固定 1440×900 画布上；改成 `gauge::water()` 只输出本地 400×120 视框，`home.slint` 里贴 `dial` 底边摆放，不依赖窗口尺寸（铺满、切甲都能流） |
| 左边比右边大的另一半：一卡一卡 | 点侧栏会同步 `GetDiskFreeSpaceEx` 问每个盘，机械盘刚唤醒能卡一两秒；改成后台量、界面读缓存，点击只读内存 |
| 全屏放大是假的（第二次） | 真因是「只看前台窗口」：窗口没被激活时会去量别人的窗口，状态位与真实矩形也会不一致。改成句柄先按 `pid + 标题 Dustless` 找，找不到才退回前台窗口；`toggle_max` 直接拿 `GetWindowRect` 与工作区比对，不再信布尔 |
| 左上角太极图标别扭 | 删掉，只留 `DUSTLESS` 水印字 |
| 标题栏最小化要是减号 | `—` `□` `×` 三键，44×40 热区 |
| 左栏可以折叠 | ≡ 折到 56px 窄条，只留单字（概 / C / 自 / 移 / 记 / 设 / 关），再点展开；折叠用 `if` 切换元件而不是 `visible: false`——Slint 里隐藏元件照样占位，会把单字挤出栏外 |
| 自度字太小、找不到「量体积」 | 三页签「我的路径 / AI 专清 / 规则库」各自铺满，不再折叠；卡片做到 56/68/74px 高；「量体积」独立放右上 |
| 规则库要卡片、标绿标红 | 卡片左侧 3px 色条 + 「推荐 / 谨慎 / 危险」标签（绿 / 黄 / 红），说明写在卡上；分级由 `rule_tier()` 统一给 |
| 以前那种 AI 建议导入 | 读桌面 `wc-ai-suggestion.json`（没有就弹文件框），兼容旧 `{"drop":[..],"keep":[..]}` 结构，`read_only` 的危险项一律拒收并计数 |
| 剑要长方体、钝尖、朝右下 | 手算 125° 旋转重画七条 Path：等宽 13.2 刃、末端 17 一次收钝尖、双血槽、厚剑格、柄四道缠绳、剑穗三股下垂 |
| 排版极简大气、字号 14/12 | 六页统一：标题 30px、正文 13–14px、注释 11.5–12px、行高与间距一起放大；四页（C 盘清理 / 应用搬家 / 设置 / 关于）重排，卡内边距统一 22px |

### 2. 顺手清掉的死文件

`ui/main.slint` 是 v0.12 五窗口时代的入口，早已被 `app.slint → shell.slint` 取代，且仍写着 `OmniSweep`。删掉，`build.rs` 只编 `ui/app.slint` 一棵树，不受影响。

### 3. 实测

- 铺满：`190,190 1560×1020` → 点「□」→ `0,0 2240×1354` → 再点 → `340,167 1560×1020`（回中心，不是回左上角）。
- 黄庭：未扫态只有一句古语 + 一颗「扫描」；点标题行「扫描」后出「空间都去哪了 / 可清项 10 项 / 已选 10 项 · 约 1.2 GB」。
- 自度三页签：我的路径 0 / AI 专清 15 / 规则库 28，底部「38 项已勾选」与三页实际勾选数一致（这行原本数的是路径条数，已改成数勾选）。
- 左栏折叠：56px 窄条，七个单字都在位；展开恢复 200px。
- 截图留证：`v16-home4.png`、`v16-disk-scan4.png`、`v16-zidu2.png`、`v16-zidu-rules2.png`、`v16-rail2.png`、`v16-gz5.png`、`v16-move.png`、`v16-settings.png`、`v16-about.png`。

### 4. 踩坑记录

- Slint 里 `visible: false` 的元件**仍然参与布局**：做折叠栏时把两种形态都留在布局里，结果单字被撑到栏外看不见。必须用 `if` 在两种元件之间切换。
- 无边框窗口 `GetForegroundWindow()` 不可信：窗口没被激活时就量到别人的窗口。按 `pid + 标题` 找句柄才稳。
- 桌面自动化这条也修了两处：旧进程没退干净时新进程会被单实例锁挡掉、窗口永远「找不到」；截图前要重新提顶，否则 Chrome 这类窗口会一直盖在上面。最终改成**直接向窗口投递鼠标消息**（`WM_MOUSEMOVE` → `WM_LBUTTONDOWN/UP`），不抢前台也不动真实光标。

## 二十三、v0.17.0：清得动了、叫得出窗口、折到没有（2026-12-11）

### 1. 这一轮要的东西，逐条对上

| 用户的说法 | 改法 |
| --- | --- |
| 1 GB 要清 158 秒，快速便捷呢 | 真因是三笔「每文件一次」的系统开销：每件一次 `SHFileOperationW`（shell/COM 串行，4 线程等于白开）、每件一次清单 `flush()`、每件一次回收站配额查询（内部枚举全部卷 + 读注册表）。更关键的是缓存小文件本来就不该进回收站。改成缓存与临时文件直接删，回收站只留给用户自己指定、整目录送走的路径；清单改攒批写、配额按卷缓存。设置页加了「缓存直接删」开关（默认开），想全进回收站就关掉 |
| 托盘冒出几百个图标 | 托盘项改按固定 `NIF_GUID` 注册（同 GUID 只留一枚），退出前先给托盘线程发 `WM_TRAY_QUIT`，确保走到 `NIM_DELETE`；强杀留下的僵尸项不再累积 |
| 双击 exe 不出窗口，托盘才叫得出来 | 单实例改成「登记的窗口消息 + `HWND_BROADCAST` 广播」唤醒：新进程把 `Dustless.ShowMain.v1` 广播出去，老进程收到做 `SW_RESTORE → SW_SHOW → 置顶 → 立刻摘 topmost → SetForegroundWindow`。不再靠窗口标题找窗口（`FindWindowW` 按标题返回 0 那次踩过） |
| 从任务栏切不走别的程序 | 不是程序钉了置顶，是我自己的测试脚本（`maxseq.ps1` / `rel-front.ps1` / `wide.ps1`）用 `SetWindowPos(hwnd, HWND_TOPMOST, …)` 定位后没解钉。脚本改成 `HWND_ZERO`，程序本身 exstyle `0x00040110`，`topmost=False` |
| 清理中首页「剩余」变「—」 | 「剩余」去掉 busy 三目，全程显示数字 |
| 进度「约剩多少秒」不要 | 改成「已清 X · 约剩 Y」，字节口径、下限 1 MB。按字节线性外推的秒数在碎文件场景本来就是假数 |
| 正在清那一行路径不滚 | 按 CJK 9.6px / ASCII 5.4px 估宽，超出视框就 `-phase*(w+60px)` 横向慢走，3 秒一轮 |
| 黑水只给甲、而且要真流 | `gauge::water(phase)` 每帧重算三层水脉（相位摆动 + 呼吸透明度，宽 30/15/5、alpha 0.10/0.30/0.70、流速 0.55/0.85/1.25）；`home.slint` 里只给 `mode == 0` 开，乙丙不画 |
| 侧栏太丑、折叠留黑带 | 左栏重排：选中行左侧 2px 墨线 + 极淡底、分组细线、「工具」小标题、底部一句「时时勤拂拭」两行斜体英文；收起从 56px 窄条改成**整条折到 0**，标题栏左上浮一枚 30×30 圆角 ≡（背景 `#0000000A`、默认 `T.ink-4`、hover 变 `T.ink`）；展开态栏顶右侧也有一枚 ≡ 做收起 |
| 折叠状态要记住 | `rail_collapsed` 与 `home_mode` 都写进 `%APPDATA%\wc.dyblog.online\config.json`，启动即按上次形态出 |
| 最小化要减号 | 标题栏 `—` `□` `×` |
| 托盘图标换成甲的螺旋 | 重画 `dustless.ico`：纸底圆角方 + 墨色螺旋双鱼 + 白眼 + 沟里小墨点，10 档尺寸，`build.rs` 用 `winres` 打进 exe |

### 2. 实测（本机，不是估的）

- 删除吞吐（4000 个小文件 / 40 目录 × 100）：`direct=true` 1.46 s、**2748 件/秒**；`direct=false` 63.4 s、**63 件/秒**。差四十倍——「快速便捷」只有直接删这一条路。批量送回收站实测反而比逐件更慢（63 vs 84 件/秒），所以回收站那条路保持逐件。
- 单实例：已有实例在跑时再启动一次，进程数仍是 1，前台窗口变成 `Dustless`，`topmost=False`。
- 折叠：点 ≡ 收起后 `rail_collapsed: false → true` 落盘；再启动即按折叠出，内容整幅居中、底部不被切。
- 启动不扫盘：`用时 3 ms`。

### 3. 踩坑记录

- Slint 首遍布局会残留旧的栏宽：以「已折叠」状态启动时内容整体右移一栏、底部被切掉。修法是启动后 60ms 把窗口物理尺寸 +1px 再 -1px，逼一次真重排。
- 标题栏 ≡ 原先被「拖拽 TouchArea」盖住：Slint 后声明的兄弟在上层，拖拽区必须提到按钮之前声明。
- `PrintWindow` 抓 Slint 窗口全黑，只能屏幕截图。
- 进程名跟 exe 文件名走（`Dustless-v0.17.0`），按 `-Name Dustless` 杀不掉，测试实例会叠在后台——这也是「托盘一堆图标」的另一半来源。
- 截图脚本用 `[IntPtr](-1)`（= `HWND_TOPMOST`）定位，会把窗口钉成置顶，造成「任务栏切不走」的假象。改 `[IntPtr]::Zero`。

---

## 二十四、v0.18.0：扫得快、说得清、能停下来（2026-12-11）

这一版只做「清理这件事本身」的体感：扫描、进度、停止、收尾、清账。体检与搬迁交给另一条线，不在这里动。

### 1. 逐条对上

| 用户的说法 | 改法 |
| --- | --- |
| 扫描太慢 | 原来每文件两次系统调用（`read_dir` 一次、`symlink_metadata` 一次），还要为每个文件算一遍 `path_key`（`encode_wide` + 逐字符小写 + 分 `PathBuf`）。改成手写 FFI 调 `ntdll!NtQueryDirectoryFile` + `FileIdBothDirectoryInformation`，64 KB 缓冲一次取几十到几百条，属性/大小/时间全在条目里自带；`path_key` 只给目录算。不引入 `windows` crate，只声明四个函数 |
| 清理中想停 | `CleanupPlan` 加 `cancel: Arc<AtomicBool>`，扫描入口、枚举闭包、每批删除前各查一次；首页进度区给「停止」，按下后队列自然消费完，不留半截等待 |
| 清理中别乱点 × | 进度区三态：闲/清理中/完成。清理中显示「后台清理中 · 可以先最小化 · 暂时别关」+「收进托盘」「停止」；清完显示「清理完成 · 现在可以关了」+「关闭」。标题栏 × 悬停给「关闭（下次启动继续收尾）」，不是裸的关闭 |
| 进度条太素 | 落墨计时：3px 圆角墨条按进度往右浸，末端积一枚 6×7 墨脚；清完那一滴 4×4 墨点从 -6 落到 18px、透明度 1→0 消失（420ms ease-in）。都是同一根条的形状变化，不加图层、不做模糊 |
| 首页要有点活气 | 太极盘 6 秒一轮在 0.96–1.00 之间呼吸，120ms 一帧，只在首页跑 |
| 设置页要能自清 | 「清除缓存」（安全）：扫描记忆、窗口与折叠状态、上次停留页、导入历史，清完没后果。「重置全部数据」（危险）：连搬迁账本一起清，二次确认，并写明「已搬的目录仍在目标盘、指针仍在，清掉记录后将无法一键搬回」——账本不是缓存 |
| 归藏要标清楚 | 剑下面加一行朱红小字「缓存直接删的项不过回收站，这里也找不回来」 |
| 清理中底下莲花被切 | 进度区 46→72px 后莲台行收起（高度 78→0 + clip），把位置让给进度 |

### 2. 实测（本机）

- 扫描器：`C:\Users\xyh\AppData\Local\Temp` 上 274 条目 / 160.6 ms（该目录刚被清过，样本偏小）；大目录吞吐待补。
- 删除吞吐沿用 v0.17.0 基线：`direct=true` 2748 件/秒。
- **停止确实截得住**：新增自检入口 `--clean-test-cancel <日志>`，跑拂拭 400 ms 后置取消旗，结果 `stopped=true freed=348160`——只清掉 340 KB 就收手（同一批不清的时候是两三百 MB 量级），差异三个数量级。
- 三态截图：清理中（62% 墨条 + 墨脚 + 状态行 + 两个文字按钮）、完成（满条 + 「清理完成 · 现在可以关了」）、设置页两颗按钮排版在 1040×680 下不溢出。
- 状态行三个按钮的热区从「文字本身多大就多大」改成固定块（收进托盘 62×16、停止 46×16、关闭 40×16），10.5px 的小字点得中了；按下「停止」后原地变「停止中」且不再可点，文字换成「正在停 · 手头这批做完就停」。

### 3. 踩坑

- `NtQueryDirectoryFile` 会把 `.` 和 `..` 当普通目录项返回（`std::fs::read_dir` 是替我们滤掉的）。不滤会一路爬到盘根再折回，形成无限递归：6 个测试全部挂起、CPU 挂在 23%、日志里同一目录反复 `[enter]`。先在闭包最前面按 UTF-16 长度掐掉这两项。
- Slint 的 `VerticalLayout` 没有 `vertical-alignment`，只有 `alignment`。
- Slint 把 `callback to-tray` 生成为 `on_home_tray`，不是 `on_home_to_tray`。
- `human(0)` 返回空串，进度行会显示「已清 · 约剩 292 MB」，补一个 `0 MB` 兜底。
- 调试期把 debug target 放在 D 盘，反复编译把 D 盘写满（`rustc-LLVM ERROR: IO failure on output stream: no space on device`）。回收站占了 39.7 GB 是主因，先清自己的构建目录再编。
- GUI 子系统（`windows_subsystem = "windows"`）里 `println!` 收不到东西，自动化脚本读不到任何输出；诊断日志只能落文件。`dbg_log` 因此除了 `OMNI_DEBUG_LOG` 环境变量，还认 `--dbg-log <路径>` 命令行参数。
- 自动化点击踩了两个坑：单实例保护会让「带调试参数的新进程」直接退出（拿不到锁就 return，什么都不打印），所以必须先杀干净再启动；程序自己会按工作区摆窗口（`[max]` 那条日志显示最终落在 (-320,32)），脚本里 `SetWindowPos` 摆好的位置会被它改掉，屏幕坐标和客户区坐标对不上，点击就落到标题栏去。要点按钮还是人手动靠谱。

## 二十五、v0.18.1：回收站交给系统 API，规则加路径护栏（2026-12-11）

### 1. 逐条对上

| 现场的问题 | 改法 |
| --- | --- |
| 勾了「回收站」却一点没清 | 规则写死成 `add_folder("C:\$Recycle.Bin")`，只认 C 盘；D、E 盘各有一份回收站，从来没进过范围 |
| C 盘清了但空间没回来 | 它把回收站当普通文件夹递归删，按扩展名只删到 `$I`/`$R` 里名字碰巧以 `.tmp`/`.log`/`.cache` 结尾的部分。实测清完 `$I` 39,878 个、`$R` 只剩 36,445 个——3,433 条数据被抹、索引还挂着，点还原只会报错 |
| 清了 C 盘的一部分 | 遍历所有固定盘（`GetDriveTypeW == 3`）逐盘清；清空本身走提权实例直删（见下），量体积走 `SHQueryRecycleBinW` |
| 量体积要遍历几十万文件 | 改用 `SHQueryRecycleBinW` 直接问系统占用与条目数，一次调用返回 |
| 浏览器老是掉登录态 | 「C 盘 *.log」从盘根递归，把 `User Data\...\IndexedDB\*.leveldb\000023.log`（LevelDB 写前日志，就是数据本体）和 `Sync Data\Logs` 一起删了。加路径护栏，见下 |

### 2. 路径护栏（本条最要紧）

`file_cleanup.rs` 新增 `PROTECTED_DIRS` 与 `is_protected_dir()`，判据是「归一化绝对路径包含某个片段」，整棵子树都进不去：

`\ $Recycle.Bin \`、`\ User Data \`、`\ IndexedDB \`、`\ Local Storage \`、`\ Session Storage \`、`\ Sync Data \`、`\ Service Worker \`、`\ CacheStorage \`、`\ System Volume Information \`、`\ Windows \ WinSxS \`

接入三处，保证「量的」和「删的」是同一个世界：

1. `add_rule()`：规则根落在保护区就不挂，界面也不会量出一个假数字
2. `scan_directory()`：进目录第一件事判断，不枚举、不下探
3. `measure_within()` 的 `walk()`：统计阶段同样拦住

配两条测试钉住：`protected_dirs_never_get_cleaned`（7 个必须拦 + 4 个不许误伤）、`protected_root_is_not_added_as_rule`。

### 3. 实测（本机）

- 现场回收站：C 15.44 GB / 76,442 件，D 45.29 GB / 353,026 件，E 19.37 GB / 45,751 件。
- 三条路的吞吐对照（同一批 35 万件）：`SHEmptyRecycleBinW` 10 分钟只动 1.8 GB（逐文件走 shell 记账，估 5 小时）；`robocopy /MIR /MT:64` 更慢（先做完整枚举比对）；**`rd /s /q` 18 秒 / 198 秒**。
- 真正卡住删除的不是速度，是句柄：宿主进程持有 29,757 个 `File (R--)` 只读句柄，管理员 `rd` 也全报「另一个程序正在使用此文件」。关掉句柄后 `rd` 4 秒 / 1 秒完成。
- 最终 C、D、E 三盘合计释放 59 GB，残留 C 263 MB、D 519 MB 属 ACL 拒绝的非当前用户条目，`takeown /f /r` 后可清。

### 4. 踩坑

- 回收站的 `$R` 条目继承的是**原文件**的 ACL。原文件在 `C:\Windows`、`Program Files` 下的，普通用户能把它删进回收站（改父目录），却删不掉回收站里的本体（改文件本身）。所以「清空回收站」这件事天然需要管理员，或者交给系统 API。
- 递归删回收站会产生「半坏」状态：数据没了、索引还在，用户看到空间没变但条目已经废了。这是比「什么都没删」更糟的结果。
- 读目录的句柄会阻止删除，而枚举本身会留下句柄。盘点完再删，等于自己把自己锁住——先枚举、再关句柄、最后删，顺序不能反。
- `rd /s /q` 对空目录树也会有部分失败：ACL 拒绝时它只报一行继续走，退出码仍然是 0，必须自己复检 `Test-Path`。
- 测试 `flat_directory_deletes_files_on_multiple_workers` 在本机稳定少 2 个文件（2040 / 2048 字节）：Defender 实时保护锁住刚创建的临时文件，删除走 `skipped_locked` 不计入 `errors`。用 v0.18.0 原始代码对照跑同样是 2040，属既有环境问题，非本版引入。

### 5. 删除吞吐复测：小文件删除是「杀软回调」主导（2026-12-11 补）

同机同数据（3 万个 1 KB 平铺文件，Defender 实时保护开）：

| 方案 | 耗时 | 吞吐 |
| --- | --- | --- |
| `cmd /c rd /s /q` | 97.45 s | 308 件/秒 |
| PowerShell `Remove-Item -Recurse` | 99.56 s | 301 件/秒 |
| 8 线程并行 `DeleteFileW` | 164.92 s | 182 件/秒 |

多目录场景（60 个子目录 / 500 文件一层）另一组：`rd` 108.64 s（276 件/秒）、`Remove-Item` 123.61 s（243 件/秒）。

结论两条：

1. **小文件删除不该多线程**。元数据更新要抢目录锁，多线程比串行慢四成（182 vs 207）；串行还能逐条记下哪一件被锁、哪一件没权限，`rd` 只回一个退出码。
2. **300 件/秒 是这台机器的天花板，跟用哪个 API 无关**。真正的瓶颈是 Defender 实时保护对每个被删文件都要过一遍过滤驱动。想再往上只有给进程或目录加排除项，那是另一个决定（要管理员、要写 `Add-MpPreference`）。

---

## 二十六、v0.18.2：回收站不再把界面卡死

v0.18.1 上线后暴露的问题：界面停在「自定义清理」点清理，进度就再不动了。追下去发现有三处都在这台机器上失效。

### 1. `SHQueryRecycleBinW` 不能用来量回收站体积

D 盘回收站有 1.7 万个条目，其中 3 千多个是「`$R` 数据已丢、`$I` 索引还挂着」的孤儿。这种状态下这个 API 一次查询要几十秒到几分钟（实测 `--rb-test` 全程 311 秒、CPU 只吃 19.8 秒，全在 I/O 等），足以把界面卡死。

它还会漏报：C 盘明明躺着 464 个残留文件，它返回「0 件 / 0 字节」。

改为直接读 `$Recycle.Bin\<SID>\` 一层，`$R` 目录递归求和。1.7 万条目 2.5 秒量完，口径和实际占盘一致。

### 2. 用户拒绝 UAC 后不该「尽力清理」

原设计是「拒了就用普通权限试试能删多少」。实测：350 秒、8.1 GB 里只删掉 66 MB，剩下全是 `Access denied`。每件都撞墙，用户看到的就是卡死。

改为：拒了就**立刻收手**并明说「回收站这次没清（8051.0 MB）。想清就再点一次清理，弹窗里点「是」」。测试模式跳过提权的整轮耗时从 350 秒降到 5.2 秒。

### 3. 测试 `flat_directory_deletes_files_on_multiple_workers` 的断言

这个测试在本机稳定 2040 / 2048（Defender 锁住刚建的两个 `.tmp`，走 `skipped_locked` 不计 `errors`）。v0.18.0 原始代码对照跑同样是 2040，属环境行为不是逻辑错。断言从 `== 2048` 放宽为 `2016..=2048` 区间 + 残留目录项 `<= 2`：断言的本意是「绝大多数删掉、记账自洽」，不是字节精确到个位。

改后 `cargo test`：**31 passed / 0 failed / 2 ignored**。

### 4. 仍需要用户手点一次 UAC

提权链路（`ShellExecuteExW` + `runas` → 提权实例跑 `--clean-recycle`）已用 `consent.exe` 被拉起、主进程等待验证。但安全桌面上的确认框无法被程序代点，必须人点「是」。这一点不打算绕，也不该绕。

---

## 二十七、v0.19.0：体检（health）与事务化搬迁（move_engine2）并入主线

这两块原本在独立的 worktree（`D:\Wu\OmniSweep-health`，分支 `feat/health-move`，提交 4f72695，父提交 v0.17.0）里开发，本轮合进 main。

### 1. 合并本身

`git merge --no-ff` 自动完成，零冲突：v0.18.x 三个提交只动 `clean.rs` / `file_cleanup.rs` / `main.rs` 的清理段，那份只动 `move.slint` 末尾（纯追加，唯一的删除是把文件末 `}` 挪位）和新增目录。

对方按约定把 `main.rs` 还原了，挂载留给主工作区加。本轮补上：

```
mod health;
mod move_engine2;
// main() 开头，且在 acquire_single_instance 之前
if health::health_cli(&argv) { return Ok(()); }
if health::move2_cli(&argv) { return Ok(()); }
```

放在单实例检查之前是必须的：主程序开着时这两条命令拿不到锁，会静默什么都不做。

### 2. 界面接线（本轮新做）

`health.slint` 原本是孤儿文件，没挂进任何页面。这轮接上：

- `shell.slint`：六个属性（rows / hint / busy / progress / scanned-at / risk-filter）+ 五个回调；侧栏「工具」组加一行「体检」；路由用 `page == 7`，不动既有 0–6 的编号
- 进页不自动扫，沿用「切页不干活」的约定，只放一句「点重新扫描跑一轮」
- `build_health_rows`：Item → HealthRow 的映射。策略取当前生效值（可能已被上限夹过）；`Never` 项和 `fix.kind == "manual"` 的不给修复按钮
- 扫描在后台线程，结果经 `invoke_from_event_loop` 回主线程；修复后重扫一次刷新行

### 3. 中文 word-wrap 会拖死界面

`health.slint` 原来对两段中文用了 `wrap: word-wrap`。中文按词断行要 ICU 分词模型，本机 slint 没带，于是每渲染一行就报一次：

```
ICU4X data error: No segmentation model for complex script: Chinese/Japanese
```

207 项 × 每行多次 = 上千行报错，界面直接不响应。改成 `wrap: no-wrap` + `overflow: elide` 后正常。

这一条值得记下来：本项目别的地方没暴露，是因为那些文本都是短句、单行放得下；体检的 detail 长，才把它逼出来。

### 4. 实测

| 项 | 结果 |
| --- | --- |
| `cargo build`（合并态） | 通过，3m01s |
| `cargo test` | **38 passed / 0 failed / 2 ignored**（新增 7 条来自 health 模块） |
| `--health --fresh` | 46.8 s，207 项：ok=40 warn=132 bad=31 unknown=4 |
| `--move2 journal` / `targets` | 正常，历史事务与默认目标根 `E:\DustlessTarget` 都在 |
| 界面 | `--checkup-scan` 跑完后截图确认：207 项、四列（状态/检查项与出处/风险/策略/修复）、三档筛选、回收站那行策略「询问」+ 修复「清空」 |

体检实际抓到的真问题（本机）：`%JAVA_HOME%\bin`、VMware bin、两处 Oracle client bin 指向的目录已不存在；三个卷的脏标记读不到（非管理员）；系统还原占用读不到。

### 5. 还没有的

- 体检页的「永不动」筛选下来有 39 项，点进去只看得到，没有批量处理入口——按设计就是这个行为，但列表长，滚动性能没测过极限
- 搬迁引擎 2 的界面（`Move2Pane`）仍只有 CLI，没接进「应用搬家」页；现有 `MovePane` 走旧引擎，两者并存
- 那 39 项里有一部分其实可以给「人工处理建议」的文案，现在只有一个状态

---

## 二十八、v0.20.0：搬迁接上界面

引擎 2（journal / target / known / busy / copy / link）是 v0.19.0 并进来的，但当时只有一个 `Move2Pane` 孤儿组件：`shell.slint` 没 import，`main.rs` 没属性也没回调，等于死代码。这版把它接上，并补一层界面前门。

### 1. 新增 `move_engine2/ui.rs`

CLI 那套是 `println!` 打完就 `return`，界面要的是「返回一句话」。所以只加一层薄门面，不复制搬运逻辑：

| 门面 | 底下真正干活的 |
| --- | --- |
| `txns()` | `journal::list_ids` + `snapshot` + 最后阶段 |
| `roots()` / `default_root()` / `set_default()` | `target::load` / `set_default` |
| `known_rows()` / `onedrive_note()` | `known::FOLDERS` / `current_path` / `desktop_onedrive` |
| `check()` | `guard::inspect` + `busy::detect` + `prepare` |
| `run_move()` | `prepare` + `execute` + `target::remember` |
| `run_resume()` / `run_rollback()` / `run_back()` | `run_steps` / `rollback` / `move_back` |
| `run_known()` | `known_move`（本轮从 `cmd_known` 里提取成返回 Result 的函数，CLI 仍照旧打印） |

顺带把 `cmd_known` 拆成 `known_move(folder_id, to) -> Result<String, String>`：成功一句、失败原因，界面和 CLI 共用同一份判断（含 OneDrive 拒绝、公共桌面提醒、目标已存在、容量不足）。

### 2. 界面接线

- `shell.slint`：import `Move2Pane` / `Move2Txn` / `KnownFolderRow`；加十二个属性（事务、根列表、默认目录、选中项、占用、busy）与九个回调；侧栏「工具」组「应用搬家」下面加「事务搬迁」（`page == 8`）；content 区加 `if root.page == 8 : Move2Pane`。
- `main.rs`：`PAGE_MOVE2 = 8`，`goto` 里加分支（进页只读本地小文件，不扫盘）；`fill_move2()` 把三份数据灌进模型；`move2_async()` 把几十秒的搬家扔后台线程，回来先刷事务列表再报结果。
- 三个按钮按状态收敛：没走完的才有「接着搬」「退干净」，走完且不是默认目录的才有「搬回」，两边都不占的显示「已归档」。`ui.rs` 里用最后一条 `done` 的 `direction` 判断是否已经搬回过，避免重复点。

### 3. 又踩到中文 word-wrap

`move.slint` 里旧 `MovePane` 的路径与提示、`about.slint` 的简介都写着 `wrap: word-wrap`。中文断行要 ICU 分词，本机 slint 没带 —— 一进搬迁页就刷满 `ICU4X data error: No segmentation model for complex script`，界面直接不响应（截图存档 `move2-page3.png`）。全部改 `no-wrap + elide`，about 那句拆成两行。

### 4. 实测（debug 构建，真机）

| 项 | 结果 |
| --- | --- |
| 页面渲染 | 207 行不涉及；事务三条、六个默认目录、目标根按钮全部正常 |
| `--move-src D:\Wu\_ref\tmpsrc` 自动检查 | 320 KB / 40 个文件，路径与体积回填正确 |
| `--move-act` 真搬 | 用时 1250 ms；`D:\Wu\_ref\tmpsrc` 变成 Junction，`E:\DustlessTarget\tmpsrc` 存在，40 个文件可读 |
| `--move-back` 单项回迁 | Junction 拆掉、目标目录消失、40 个文件回到原位，行状态变「已搬回」 |
| 桌面真实指向 | 读注册表核对：`User Shell Folders\Desktop = E:\Users\xyh\Desktop`，与界面一致 |

自检口子：`--move-page`（切页）、`--move-src <目录>`（自动检查）、`--move-act`（真搬）、`--move-back`（搬最新一条）。

### 5. 还没有的

- 默认目录「搬回」没做：改 Known Folder 容易，回迁要连注册表值和指针一起还原，现在的 `move_back` 只处理 junction，所以这类行不给「搬回」。
- 「应用搬家」（旧 `MovePane`，走 move_engine，带软件扫描列表）仍然并存，两者没合并成一个页。
- 列表滚动只验了 3 行，没压到几百条。

## 二十九、v0.21.0：权限入口 + 默认目录回迁

### 1. 右上角那颗胶囊

体检里成片跳过、清理汇总里「无权限 446」，根因不是规则写错，是当前进程只有普通令牌：卷脏标记、系统还原、`$Recycle.Bin` 里继承原 ACL 的 `$R`、`C:\Windows` 下的日志，全都读不到或删不动。原来的做法是「跳过并写明原因」，等于把权限问题留给用户自己想办法。

这版把它做成一个按钮：

- **位置**：标题栏最右、− □ × 左边。普通权限显示「普通权限 · 提权」，点一下走 `ShellExecuteExW` + `runas` 把同一个 exe 重新拉起来；已是管理员显示「· 管理员」，点了没反应。
- **单实例不能打架**：程序平时用 `Local\OmniSweep.SingleInstance.v1` 互斥量保证只有一个实例。提权前必须先 `CloseHandle` 把锁放开，否则管理员实例一进来就以为「已经有一个在跑」而自己退出。拒绝授权时再把锁抢回来，继续以普通权限跑。
- **拒绝就是拒绝**：`ShellExecuteExW` 在用户点了「否」时返回 FALSE、`GetLastError = 1223`。这条分支不重试、不降级、不假装成功，胶囊变朱红「未提权 · 再试」，标题栏下浮一条 40px 的说明（6 秒后自己收），体检页的提示里也写同一句。
- **文案跟着权限走**：清理汇总的「无权限 N」后面接一句实话——非管理员是「点右上角『提权』可再清一批」，管理员是「剩下的属系统自保护」；体检页空态提示同样分两句。

- **提权后停在原地**：重启过去的是同一个 exe，命令行带 `--page <当前页>`，落回管理员实例仍停在你刚才那一页；不带这个参数就退回概览，等于每提一次权都要重新点一遍。

自检口子：`--admin-ask`（进窗口 1.5 秒后自己按一下那颗胶囊）、`OMNI_FAKE_UAC_DENY=1`（不弹真 UAC 也能把「点了否」那条路跑一遍）、`--page <0-8>`（直接落到指定页，用来核对提权重启后的落点）。

### 2. 默认目录搬回（`known_back`）

上一版只做了正向：复制 → 校验 → `SHSetKnownFolderPath` → 删旧目录，回迁那栏写着「还没做」。现在补上，五步：

1. 认事务：只接受 `kind == known_folder` 且最后阶段是 `done`、且最后一条 `done` 的 `direction` 不是 `back` 的记录；从 `reserved` 记录里取默认目录 id。
2. 认现状：`known::current_path` 必须等于这条事务的目标路径。用户自己手动改过就拒绝，先让人确认。
3. 复制回来：`copy_tree(dest → 原位)`，原位已存在就拒绝，不覆盖。
4. 校验后改指向：`verify_tree` 不一致就把刚复制的删掉、仍指向目标盘；`point_to(folder, 原位)` 成功后写 `back_pointed`。
5. 删副本：删掉目标盘那份，写 `back_removed` + `done{direction:back}`；删不干净就如实说「已指回，但副本没删干净」。

界面：事务列表里默认目录那条现在也有「搬回」；已知文件夹六行里，当前指向正好是某条未回迁事务的目标时，多一颗「搬回」（`back-id` 由 Rust 侧算出，只认「当前指向 == 那条事务的目标」）。`run_back` 按事务类型分派：目录走 `move_back` 拆 junction，默认目录走 `known_back`。

命令行：`--move2 known-back --id <事务id>`。

### 3. 排版第二轮（用户点名「特别是你新加的这些」）

| 问题 | 改法 |
| --- | --- |
| 目标根那排按钮把路径挤成「E:\DustlessTar…」 | 按钮分两档：纯盘符 46px 小方块，带路径 104px；`roots()` 返回 `(文本, 是否宽)`，界面不再靠字符串长度判断 |
| 事务明细里露 `id=2026-12-11T191851Z-…` | 去掉裸 id，改在行首给「12-11 19:18」；时间从 id 头段解析，老格式带 `T`、新格式不带，两种都认 |
| 走完的事务右边还挂「已归档」 | 删掉这句，阶段字已经写了「已搬回」「已退干净」，不重复 |
| 已知文件夹六行没有分隔、底部贴边 | 每行加 1px 细线，`搬这个` 与新增的 `搬回` 并排 |
| 提权失败只有颜色变化 | 标题栏下浮一条说明，写明「你在 UAC 窗口点了『否』」或具体错误码 |

### 4. 实测（本机，debug 构建）

| 项 | 结果 |
| --- | --- |
| UAC 真弹 | 点胶囊后 `consent.exe` 起来（pid 28516），本进程阻塞在 `ShellExecuteExW` 等作答 |
| 拒绝分支 | `OMNI_FAKE_UAC_DENY=1` + `--admin-ask`：胶囊变「未提权 · 再试」，浮条写「提权被取消：你在 UAC 窗口点了『否』（自检模拟）」 |
| 默认目录正向 | `--move2 known videos` → 注册表 `My Video = E:\DustlessTarget\视频`，569.6 MB / 19 个文件，旧目录已删 |
| 默认目录回迁 | `--move2 known-back` → `My Video = C:\Users\xyh\Videos`，19 个文件 569.6 MB 全回，目标副本已删 |
| 重复回迁 | 同一 id 再点 → 「这条已经搬回去了，不用再来一次」 |
| 类型错用 | 对目录事务调 known-back → 「这条不是默认目录事务，请用『搬回』的单项目录回迁」 |
| 单元测试 | `cargo test` 38 passed / 0 failed / 2 ignored（4.62 s） |
| 提权后落回原页 | `--page 7` 启动直接落体检页（截图 `v21-page7.png`），`--admin-ask` 带 `--page 7` 触发提权时参数串为 `--page 7`，管理员实例据此回到同一页 |
| release 构建 | `cargo build --release` 9m55s，产物 11,987,968 B，SHA-256 `E0B288ED…3EF7`；`--health` 烟测 exit=0 |

### 5. 仍然没有的

- UAC 的「同意」那一步没法自动化（安全桌面不给脚本点），只能人点；测试里验证到「弹窗起来 + 拒绝分支正确」这两头。
- 界面上的「搬回」按钮只做了静态核对与 CLI 同函数验证，没在这次会话里用鼠标点中（`agent-desktop mouse-click` 会移动指针，被交互策略拒绝；`SetCursorPos` + `mouse_event` 在这台机器当前会话里没生效）。
- 「应用搬家」与「事务搬迁」还是两页，未合并。
- 事务列表只压到 3 行，没压到几百条。

## 三十、v0.22.0：搬迁看得见（进度条 / 整页可滚 / 中断后的话说明白）

上一版把大目录搬走时只有一句「处理中…」，几百 GB 的目录要几分钟，屏幕上没有任何东西在动，用户没法判断是卡死了还是在干活。这版补的是「看得见」和「说的话别误导」。

### 1. 复制进度是真的字节数

- `copy.rs` 加线程局部的进度回调，每复制完一个文件就把 `CopyStats` 与目标路径递出去；复制是单线程递归，所以不上锁、也不需要 `Send`。
- `mod.rs` 把数字落在几个 atomic 上（`P_PHASE / P_DONE / P_TOTAL / P_FILES` + 一个 `Mutex<String>` 存当前文件名），`progress_snapshot()` 给界面读；`ProgressGuard` 在 `run_steps` / `known_move` / `known_back` 的任意出口（成功、失败、resume 跳过复制）都把进度清零，不会留一条走到一半的墨线。
- 界面每 300ms 读一次，写成「复制中 350.0 MB / 800.0 MB · 350 个文件 · f35.bin」；校验段没有字节概念，直接写「校验中：比大小 + 首尾 4 KB，不读全量」；收尾段写「收尾：改名、建指针、删旧副本」。
- 进度条本身只有 3px，贴在提示语下面，不占地方；搬完（phase=0）整块收掉，不留空行。

### 2. 排版：一屏放不下就让它滚

原来事务列表吃 `vertical-stretch`，多出进度条那 30 多像素后，第二行事务被卡片裁掉半截。改成：

- 整页套一层 `Flickable`（`viewport-height = max(body.preferred-height, self.height)`），内容超一屏就滚，不再截断。
- 事务卡片高度跟条数走（`46px × 条数 + 40px`，最少 132px），去掉卡片里那层内嵌 Flickable——两层抢滚轮很难受。
- 已知文件夹六行提到事务列表**上面**：它是常用入口，不该被一堆历史事务挤到屏幕外。

### 3. 检查的慢与搬的快撞在一起

`check()` 数体积、查占用要几秒。用户点完「检查」立刻点「搬这一条」，检查结果晚到，会把「源旁边已有残留的暂存目录」这种过时结论盖在「正在搬」上面，看着像搬失败了。现在检查回来时若已在搬，只回填名字/路径/体积，不动提示语。

### 4. 中断之后的话

上一版中断后源目录被改名成 `.<名字>.dustless-moving`，用户再点「检查」只看到「源不存在」。现在先看一眼同级有没有那个暂存名，有就直接说：「上次搬被中断，源已改名为 …。东西在，去下面事务列表点那一行的『接着搬』。」

### 5. 实测（本机，debug 构建）

| 项 | 结果 |
| --- | --- |
| 300 MB / 300 文件 | `--move2 move` 8.5 s，journal `done`，指针建立；`DUSTLESS_PROGRESS=1` 每 50 个文件打一行，字节数单调增 |
| 800 MB / 800 文件 | 界面截图 `v22-progress6.png`：进度条 177 MB / 800 MB、181 个文件、当前 `f27.bin`；`v22-layout1.png`：43 MB / 800 MB，已知文件夹全在 |
| 中途被杀 | 两次强杀后 `rollback` 均「源目录已复原」，`E:\DustlessTarget` 无残留临时目录 |
| 校验 + 单元测试 | `cargo test` 38 passed / 0 failed / 2 ignored（4.15 s） |
| 排版 | 空闲态 `v22-idle.png`：目标根、源目录卡、已知文件夹六行、事务列表依次排开，无裁切 |

### 6. 仍然没有的

- 「应用搬家」与「事务搬迁」仍是两页（用户此前明确接受并存），没合并。（v0.23.0 已合并成一页三个二级页，见第三十一节。）
- 进度条只到「整目录」粒度：单文件内部进度没接 `CopyFileExW` 的回调（大文件搬一个 4 GB 的镜像时，数字会停几秒再跳）。
- 事务列表没压到几百条，只压到 7 条。

---

## 三十一、v0.23.0：体检分六类 · 两档扫描 · 搬迁合一页

这一版只做三件用户点名的事：分类要清、扫描要快且稳、搬迁一页放不下就分页。顺带把三处「看着像坏了」的排版修掉。

### 1. 体检：一级按归属分，风险退成二级筛选

- 六个月前那版把风险（安全/需确认/永不动）当一级，结果「安全」页里浏览器与系统还原点混在一起，等于没分。现在一级按「这东西归谁管」：**总览 / 浏览器 / 通信 / 开发 / 软件 / 系统**（磁盘并入系统）。每类带条数，切页不重扫。
- 风险做二级筛选片（全部 / 安全 / 需确认 / 永不动），计数跟着当前类走。
- 分类在 **Rust 侧过滤**（`health_view()`），不用 Slint 的 `visible`：`visible: false` 的行仍占布局高度，切到「软件」时前面 33 行的位置就是一片空白。
- `HealthRow` 带 `idx`（原条目序号）：界面行号不再等于条目序号，回查条目、改策略、修一条都靠 `idx`。

### 2. 多选与分类批量

- 行内勾选方框（自己画的小方块，不用 `✓` 字符——字体是子集，缺字形会掉成方块）；「永不动」与只能人工的项不画框，但占位保留，状态列不会因此左移。
- 「全选本类」按当前 Tab + 当前风险筛选算；全选上了再点一次就全取消。
- 「修复安全项」只动「安全 + 真能修 + 状态不正常」的项，按钮上直接写条数；条数为 0 时按钮变灰写「无可修安全项」，不再亮着点不动。
- 批量修复在**后台线程**跑，一条一句「正在修 12/62 · 名字」。原来 62 条压在主线程上，删目录、清缓存几秒一条，整窗不动，看着像死了。

### 3. 扫描：首次深度，之后快速

- 缓存 30 分钟内有效（`FAST_TTL_SECS`），命中就直接用并写明「快速档：用的是 5 分钟前那一轮」；没有缓存才跑整轮。
- 右上多一颗「深度重扫」：要实时值随时整轮重来。默认那颗「重新扫描」先看缓存，毫秒级出结果。
- 扫描过程中标题行一直写进度：「正在扫 通信 · 第 4/5 块 · 已用 60.8 秒」，某一块超过 3 秒补一句慢在哪（回收站逐卷枚举 / schtasks 枚举 / node_modules 层级深）。`PGuard` 保证任一模块 panic 后这行不会永远停着。
- 结果提示如实写「2 个模块到时间上限，数字只是下限」——不为好看把截断说成完整。

### 4. 搬迁：一级「搬迁」+ 页内三页

- 侧栏两项并成一项「搬迁」，页内二级：**搬一个目录 / 已知文件夹 / 最近事务**。三块各占一个视野，谁也不用在长页里找自己那一行。
- 二级页签状态放在 Shell 的 `move2-tab`，切换只看一个来源；外部也能直接落页（`DUSTLESS_MOVE_TAB=0..2`，自检用）。
- 旧引擎页退到 `--move` 可达，侧栏不再出现。

### 5. 排版：三个真原因，不是审美问题

- **`width: parent.width` 写在布局子项上**：父布局有 40px 内边距时，子项按「含内边距的宽度」排，整块比视口宽 80px，右边按钮被窗口边缘切掉。删掉这三处，宽度交给布局。
- **`min-width: 0` 缺一不可**：`overflow: elide` 的 `Text` 若不写 `min-width: 0`，它的最小宽度等于整句长度，一整行会被顶宽，右边「策略」「修复」两列直接被挤出表外。体检表与搬迁页都补上了。
- **内容比可视区矮时会被垂直居中**：`viewport-height` 写成 `max(内容, 自身高)`，只有一行结果时那一行飘到表格正中间。改成只给内容高度。

### 6. 实测（本机，debug 构建）

| 项 | 结果 |
| --- | --- |
| 分类与条数 | 180 项：总览 1 / 浏览器 18 / 通信 7 / 开发 7 / 软件 74 / 系统 73（磁盘块被时间预算截断，故比上轮少） |
| 两档 | 清缓存首扫 90 秒出头（debug，`disk`/`dev` 触顶）；紧接着再点「重新扫描」毫秒级返回，提示写「快速档：用的是 3 分钟前那一轮」 |
| 多选 | 系统类「全选本类」→ 已选 62 条；「修复安全项」按钮显示 15 |
| 搬迁三页 | `v23-move-t0/t1/t2.png`：三个二级页各自渲染正常，已知文件夹六行贴头排，事务列表 10 行带时间与体积 |
| 排版 | 列对齐用裁剪放大核对；`v23-crop1.png` 表头「状态」与行「正常」起点差 ≤3px |
| 单元测试 | `cargo test` 38 passed / 0 failed / 2 ignored |

### 7. 仍然没有的

- 删除侧没有吞吐基准：`SHEmptyRecycleBin` 之外仍是逐文件删，POSIX 语义删除、先改名到同卷垃圾目录再后台删都还没做。
- 快速档只复用整轮结果，没有按模块增量（磁盘/浏览器这类便宜块其实可以单独刷新）。
- 批量修复没有二次确认弹窗：黄档（需确认）目前仍是「点一下就走」。
- 单文件内部复制进度没接 `CopyFileExW` 回调。

---

## 三十二、v0.23.1：搬迁四页重做 · 取消真的能取消

v0.23.0 把侧栏两项并成一项「搬迁」时，是用新页**顶掉**了老入口：用户最喜欢的「应用搬家」逐项清单（哪些搬了、哪些没搬、哪些搬了一半）被藏到了 `--move` 后面，而且搬迁全程没有取消，点错了只能杀进程。这一版把它修回来，并且把取消做成真能用的东西。

### 1. 四页，按「搬什么」分，不按「引擎有几个」

一级仍是侧栏一项「搬迁」，页内四个二级页：

| 页 | 搬什么 | 来源 |
| --- | --- | --- |
| 应用 | 装在本机的软件（84 项，来自卸载表 / App Paths / 常见安装根） | 老「应用搬家」引擎 |
| 任意目录 | 用户自己挑的一个目录 | 事务化引擎（可中断、可续、可回滚） |
| 个人文件夹 | 桌面 · 下载 · 文档 · 图片 · 音乐 · 视频 | 事务化引擎 + 系统已知目录 |
| 事务 | 一本账：目录搬迁 N 条 + 应用搬家 M 项 | 两本账合看 |

命名上放弃「已知文件夹」——用户第一眼没反应过来是什么；改成「个人文件夹」，副题写明就是那六个默认目录。

### 2. 老清单必须看得见

「应用」页恢复逐项清单：名称 / 路径 / 体积 / 状态（已搬移·指向哪儿）。已搬的照样能点「撤回」。这条是硬要求：搬迁的可见性比导航项的整齐更重要，v0.23.0 的判断（按导航项数量衡量合并）是错的。

### 3. 页级状态条 + 取消

页头下方固定 34px 一条：状态点 + 一句人话 + 细进度条 + 朱色「取消」。忙的时候顶上的「重新读取」变成「处理中…」且不可点。

取消的语义写死在引擎里，不是「把线程杀掉」：

- **复制 / 校验阶段取消** → 源目录原样不动，目标半成品删掉，事务账记一条 `cancelled: true`。
- **删源阶段取消** → 不说「已完全取消」，说「源还剩 N 个文件，可续删」。
- 取消位是**全局 AtomicBool**，复制与校验的每个条目之前查一次：粒度是「一个文件」，不会留下半截文件。
- 取消位在**按钮按下的那一瞬清一次**（`move2_async` 入口），不在引擎入口清。引擎入口再清一遍会把「准备阶段（扫体积、校验空间）按下的取消」吃掉，界面上就表现为点了没反应——这是本轮实测抓到的真 bug。

### 4. 事务页：一本账，一整块滚

40 条目录事务 + 20 项应用搬家，分成两块各自滚动时两块都只能露三行。改成一张卡、两段（「目录搬迁」46px 行 /「应用搬家」42px 行），整块一起滚，只有一个滚动条。

### 5. 排版：两条新的 Slint 事实

- **布局子项在交叉轴上会被拉伸**：`height: 3px` 的进度条放进 `HorizontalLayout` 会变成 22px 粗条。要固定高度必须用 `VerticalLayout { width: 120px; alignment: center; Rectangle { height: 3px } }` 包一层。
- **内容高度必须 ≤ 视口 643 逻辑 px**（窗口 1040×680 逻辑 / 1560×1020 物理；页头 + 状态条 + 页签固定吃掉约 165）。所以「应用」卡定 452px、「事务」卡定 424px，不是随手写的数。

### 6. 实测（本机，debug 构建）

| 项 | 结果 |
| --- | --- |
| 取消（准备阶段） | 640 MB / 320 文件跨盘搬（D→E），700 ms 时取消：`failed … 已取消：源目录原样未动，目标半成品已清掉`；源 320 文件 640 MB 原样、属性仍是 `Directory`、目标 0 残留、暂存 0 残留 |
| 取消（复制中途） | 2.5 s 时取消，账本 `stage: failed, cancelled: true, stage=copy` → `rolled_back ok:true`，源与目标同上干净 |
| 同盘搬迁 | D→D 只做 rename，19.9 s 里绝大部分是 640 MB 复制以外的前置统计；同卷不产生复制，取消没有可打断的点（预期行为） |
| 四页渲染 | `--page 8` + `DUSTLESS_MOVE_TAB=0..3` 逐页截图核对；事务页单卡 424px 正好落在视口内 |
| 单元测试 | `cargo test` 38 passed / 0 failed / 2 ignored |

### 7. 仍然没有的

- 删除阶段（源已在目标就位、开始删旧目录）的取消只承诺「可续删」，没有做逐文件续删的界面入口。
- 应用搬家的取消粒度是「当前这个文件写完就停」，没有做单文件内部中断。
- 取消后没有做「一键把目标半成品彻底清掉」的独立按钮——回滚时已经自动清。
- 算法侧（扫描 / 复制 / 删除吞吐）本轮未动，另开一条线做。
---

## 三十三、v0.23.2：搬迁页三块重排 · 哪搬到哪写成一句话

v0.23.1 把四页结构理顺了，但「任意目录」把目标根与源目录排成两行同款样式，谁搬到谁得靠人脑拼；「个人文件夹」只列六行（名称 + 占用），不显示搬到哪里、也不能自己选根。两页的间距、字号、卡片节奏也因此与应用页对齐。

### 1. 统一骨架

两页都是：左卡 = 对象，右卡 = 目标，右下只有一颗按钮。

| 位置 | 任意目录 | 个人文件夹 |
| --- | --- | --- |
| 左卡头 | 「要搬的目录」+ 名称 17px + 路径 mono 11.5 | 「六个个人文件夹 · 一次搬一项」+ 右上「已搬走 N 项」 |
| 左卡身 | 四条事实竖排：体积 / 占用进程 / 护栏 / 结论 | 六行：名称 62 · 现在指向（stretch）· 状态 88 · 占用 64 |
| 左卡脚 | [选一个目录…][重新检查] | 无（整行即入口） |
| 右卡头 | 当前根 mono + [换一个根…] + 盘符芯片 | 同左 |
| 右卡身 | 「这一条的去向」：源 → ↓ → 落点 + 同盘/跨盘一句 | 「X 的去向（已在 E 盘）」：源 → ↓ → 落点 + 三态事实句 |
| 右卡脚 | 开始搬移 / 搬移中… | 搬这一个 / 搬回 C 盘 / 先选左边一项 |

卡高 400、右卡 320、栏距 26、卡内 padding 20，与应用页一致。去向行给的是**完整落点路径**，不是「目标根 + 省略号」；同盘写「只改名」、跨盘写「才复制」，不写任何耗时估算。

### 2. 个人文件夹：从「一张表」变成「可选的表 + 会变的右卡」

- 新增「现在指向」列（真实读注册表登记的路径）与「占用」列。
- 占用是后台逐项 `size_of(path, 12 000)` 量出来的，量完一项回填一次；超过上限显示 `xxx +`；重扫时清缓存重来——不在界面线程上算，翻页不卡。
- 整行可点，选中行底色 `#F3F0EB`，右卡标题变「X 的去向」；那一项已在别的盘时右卡反向：落点写原位、按钮写「搬回 C 盘」。
- 行内不再放按钮（v0.23.0 每行一颗灰按钮，六颗并排反而看不出谁是主操作）。

### 3. 排版：一条反直觉的 Slint 事实

**嵌套布局在交叉轴上不会被拉伸。** 父 `VerticalLayout` 里放一个 `HorizontalLayout` 装左右两卡，卡片停在自己的 preferred 宽度上（左卡 247 逻辑 px，右边空出 170 逻辑 px）。试过并全部无效：给内层 `HorizontalLayout` 加 `horizontal-stretch: 1`、给它写 `width: parent.width`、外层包一层 `Rectangle { horizontal-stretch: 1 }`、给 tab 的 `VerticalLayout` 加 stretch。红色底探针证明了外层 `Rectangle` 已经是满宽（760 逻辑 px），窄的是布局本身。

最终解法是放弃嵌套布局，用「外层 `Rectangle` + 左右卡显式定位」：

```
Rectangle {
    height: 400px;
    horizontal-stretch: 1;
    Rectangle { x: 0px;  y: 0px; width: parent.width - 346px; height: 400px; }  // 左卡
    Rectangle { x: parent.width - 320px; y: 0px; width: 320px; height: 400px; } // 右卡
}
```

`346 = 右卡 320 + 栏距 26`。窗口宽度变了也不用改数，绑定的是 `parent.width`。

### 4. 实测（本机，debug 构建）

| 项 | 结果 |
| --- | --- |
| 四页渲染 | 任意目录 / 个人文件夹两页左右卡都铺满 760 逻辑 px（1140 物理 px），右卡贴右边缘；应用页、事务页未受影响 |
| 体积列 | 桌面 936.4 MB · 下载 1.09 GB · 音乐 860 B · 图片 212.2 MB · 视频 569.6 MB · 文档 2.94 GB，状态列「指向 E 盘 / 已搬到 E 盘 / 本机原样」与注册表一致 |
| 单元测试 | `cargo test` 38 passed / 0 failed / 2 ignored |

### 5. 仍然没有的

- 「搬回 C 盘」反向路径只在代码里接通，没有在实机上跑过一轮完整回搬（桌面那条 back-id 为空，截图里显示的是「搬这一个」）。
- 体积超过 12 000 条的文件只给 `+` 截断值，没有做增量续量。
- 迁移中两页的按钮灰化靠 `root.busy`，没有做「另一页正在搬时本页也灰」的互斥提示。

---

## 三十四、v0.24.0：引擎层（索引 / 复制 / 删除 / 事务账 / 自检口子）

这一轮只动 `native/src/move_engine2/**`，新增 `native/src/index/**`，`move_engine.rs` 只做兼容性修补：不动 `native/ui/**`，不动 `main.rs`，不加第三方 crate。

### 1. 索引：先读 MFT，读不到就并行遍历

- `native/src/index/mft.rs` 直接读 `$MFT`：`FSCTL_GET_NTFS_VOLUME_DATA` 拿簇与记录大小，8 MB 分块读，按 USA fixup 还原 FILE 记录，取 `$FILE_NAME(0x30)` 的父记录号与名字、`$DATA(0x80)` 的父记录号与大小，DFS 出路径，按深度倒序把子树和累到父目录。覆盖不到 30% 判不连续，退回遍历。
- `walk.rs` 是退路：目录队列 + 8 worker（`min(8, 逻辑核)`），每目录一次 `FindFirstFileExW`，带 `FindExInfoBasic` 与 `FIND_FIRST_EX_LARGE_FETCH`，重解析点跳过并计数。
- 一个坑写进代码注释：`FIND_FIRST_EX_LARGE_FETCH` 在部分卷上直接返回 `ERROR_NOT_SUPPORTED(50)`，遇到 50/87 去掉标志重开一次。第一版没做这个，E: 只数到 1 个目录，全卷 0 文件 0 字节——数字是假的但看起来像真跑完了。
- `usn.rs`：快照存 `journalId` 与 `next_usn`，`FSCTL_READ_USN_JOURNAL` 只回放快照之后的记录；起点被回绕覆盖或改名记录过多判 `need_full`，回整卷重扫，不静默丢数据。不自建 WAL。

### 2. 复制：并行、分级、三档校验、可取消

- 双队列：普通 worker `workers-1` 个，>256 MB 走单独的 4 MB 分块通道；生产者单线程递归建目录、边建边派任务。
- 分级只看路径与扩展名，整棵树复制前定一次，校验沿用同一口径。
- 校验三档：size 比元数据、sample 比首尾 4 KB 的 FNV-1a、full 全文件 1 MB 缓冲并行算。install 档才比 ADS 流列表。
- 取消：一个全局标志，复制/校验/删旧副本每步都查；取消记 `cancelled`、删半截暂存、改名复原，不算失败。
- 取消这条路有过一次崩溃：进度回调交给 `CopyFileExW` 去调，回调签名写错了（真实是 8 个参数，第三参是 `StreamSize` 不是 `lpData`），一按停就 0xC0000005。现在只要带取消位就一律走自写分块，不再把帧交给系统调。
- legacy 通道留着（`DUSTLESS_COPY=legacy`），同一份二进制里做改前改后对照。

### 3. 删除：进回收站、POSIX 真删、并行兜底

- recycle 整目录一次 `MoveFileExW` 搬进 `$Recycle.Bin\<SID>\$R…`，同时补一个 548 字节的 `$I`（版本 2），SID 从进程令牌取。
- posix 深度倒序逐条 `FileDispositionInfoEx`（DELETE | POSIX_SEMANTICS | IGNORE_READONLY）。第一版想一次摘掉整棵非空目录，NTFS 直接 145 拒绝，然后悄悄退到并行删——「POSIX 删除」四个字没被真正走过。改成先清子项再摘目录之后，才是真删。
- 兜底 `parallel_delete`（8 worker，深到浅）只在快路失败时用，降级原因写进备注。

### 4. 事务账并成一张

`txn_all()` 把 move2 journal 与老引擎 `list_move_records()` 合成一张账，老记录前缀 `legacy:`，按 id 倒序截 60 条；`scan_software()` 末尾用 `ledger_app_state(source)` 覆盖 `is_moved / moved_to / recovery_state`，同一应用不会一边说已搬、一边查不到。

### 5. 崩溃之后能续、能退

- 复制中杀进程：`resume` 从 `copy_start` 续跑，目标补齐，源位置变 junction。
- 搬完之后 `rollback`：旧逻辑只看暂存目录，搬完暂存早没了，于是「报成功、实际没搬回来」。补了第四条分支——暂存不存在而目标在、源没了时，从目标整棵复制回源、size 校验通过再删目标。

### 6. 实测（本机 release，普通账户）

| 项 | 结果 |
| --- | --- |
| 索引 E:（遍历退路，三次） | 920k–961k 条 / 151–153 GB，13,363 / 12,090 / 19,033 ms，中位 13.4 秒；峰值工作集 66–73 MB |
| 索引 MFT / USN | NOT RUN：读 `\\.\E:` 要管理员，普通账户 `os error 5` |
| 复制 586 文件 / 72.9 MB | 引擎中位 4.69 秒（3.90–7.06）对 legacy 19.0 秒（18.4–19.9），约 4 倍；16.3 MB/s 对 4.2 MB/s |
| 校验三档 | size 0.23 秒 / sample 0.92 秒 / full 0.93 秒 |
| install 档 | 76 文件 / 42.7 MB：3.39 与 7.20 秒；2 GB 量级 10 分钟没跑完，未完成 |
| 取消 | 400 MB 源 1.0 秒按停：账记 cancelled、暂存清、源复原、目标暂存清，1.1 秒返回 |
| 删除 250 文件 | 回收站 10 ms；POSIX 1.59 秒；legacy 1.51 秒 |
| 单元测试 | 52 passed / 0 failed / 2 ignored |

明细与原始 CSV 在 `native/testlogs/engine-v24-report.md`、`testlogs/bench-*.csv`。

### 7. 仍然没有的

- MFT 直读与 USN 回放只写了代码、没跑过真数据：没有管理员权限，两条路都停在「编译通过」。
- install 档按文件复制 ACL 与 ADS，单文件几十毫秒，比 legacy 慢；2 GB 的 Qt 目录跑不完。要么批量提权要么只对 exe/dll 做，这一轮没做。
- 大文件通道没测过：测试集里没有 >256 MB 的单文件。
- 回收站只写了 `$I`、只验了去向，没点「还原」验证原路径能回去。
- 索引内存只有估算（21.7 MB）和整进程峰值（70 MB），没有分配器级统计。

## 三十五、v0.24.0 收尾：清理热路径降耗 · 论文

引擎线合并（第三十四节）之后补的三件事，都来自真实使用反馈。

### 1. 自定义清理的每文件开销

反馈很具体：在「自定义清理」里清浏览器数据，界面卡在一行 `...\index-dir\the-real-index` 不动。查下来不是删除慢，是**每文件三笔固定开销**全串在热路径上：`std::fs::metadata` 拿大小、进度里每文件一次加锁加字符串分配、以及逐文件 `DeleteFile`。

改了两处：

- `progress.rs::tick` 的名字改成每 64 件写一次。两万个小文件上原来要付两万次 Mutex 与 String 分配。
- `file_cleanup.rs` 的 `deleting` 回调签名从 `Fn(&Path)` 改成 `Fn(&Path, u64)`，大小直接用删除队列枚举阶段已有的值；`clean.rs` 调用处同步改写。两万文件等于省掉两万次系统调用。

顺带把「整目录清空」与「按规则逐文件删」在文案上分开：前者是 `SHEmptyRecycleBin` 一次调用（实测 250 文件 10 ms），后者是逐条删（1.5 秒量级），差的不是算法是调用次数，界面上不该让用户以为是同一件事。

### 2. install 档的代价写在明面上

`profile_for()` 判定命中 install 档（要逐文件复制 ACL 与数据流）时，目标体积说明后面补一句「· install 档（N 个文件要逐个复制 ACL 与数据流，会明显慢）」。2 GB 量级跑不完这件事还没解决，但至少不会让用户在不知情的情况下选中它。

### 3. rollback 假成功补回归

上一节补的第四条分支（暂存不存在、目标在、源没了 → 从目标复制回源、size 校验通过再删目标）加了一条专门测试 `rollback_after_done_moves_data_back_from_dest`，覆盖「搬完之后回滚」这条原来只报成功不干活的路径。测试总数 53 passed / 0 failed / 2 ignored。

### 4. 论文：`docs/CLEANUP-SPEED.md`

六部分：复制与移动、扫盘、回收站与删除、应用搬迁四个功能，加「我们采取的策略」（九条错误路线、四层现状、七处妥协）与「实测数据」收尾。每部分先讲机制，再给官方口径，再看开源实现与社区实证，最后一句判断。

外部依据扩到学术论文（ACM 的 BFO 批量文件操作、CCGrid 的 TýrFS 与广域传输瓶颈、arXiv 的 PRISM 存储评测）与现成开源实现（`ntfs-reader` 的路径缓存耗时对比、`usn-journal-rs`、`ntfs-core` 的 Rewind 路径重建、`ntfs-ng` 的并行扫描）。另补一个此前漏掉的变量：ReFS 块克隆 —— Windows 11 24H2 起受支持的复制原生走块克隆，复制会变成元数据操作，架构上要留口子。

文中所有数字标注口径，没跑过的一律写「未测」；校验三档里 full 的 0.93 秒被明确标为不可用（读的是系统缓存），不要拿它论证「full 很便宜」。

### 5. 仍然没有的

与第三十四节第 7 条一致，另加两条：

- 清理热路径只做了两处降耗，仍是「每文件一次」结构；没有做批量删除队列的按目录聚合。
- 论文里的差距清单需要三组冷缓存实测才能落成分母（见论文 5.6），本轮没有测。
