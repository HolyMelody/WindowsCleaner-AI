# Dustless 功能覆盖审计

审计日期：2026-12-15。范围是当前正式桌面链 `native/`（Rust + Slint）与保留的旧链 `src/` + `src-tauri/`。依据源码、UI 接线和仓库验收记录；“代码已接”只表示存在实现路径，不等于功能、安全或性能已验收。

## 旧版功能迁移

| 功能 | 旧版 React/Tauri | 当前 Dustless 原生链 | 结论 |
|---|---|---|---|
| 常规与系统缓存清理 | `clean.rs`、`GeneralCleanPanel` | `clean.rs`、`DiskPane`、首页拂拭 | 已接；实际覆盖与速度仍要按规则和基准验收 |
| Winapp2 应用规则 | `winapp2.rs` | `winapp2.rs`、`rule_library.rs`，有条目卡、分类与风险层级 | 已接；只支持条件子集，不支持的规则会禁用 |
| 自定义文件、目录、通配路径 | 自定义清理页 | `custom_paths.rs`、`ZiduPane` | 已接；与应用范围重叠时单独标注计量 |
| AI 客户端缓存 | `ai_tools.rs`、通用清理页 | `ai_tools.rs`、规则库 AI 类别、统一清理计划 | 已接；是内置目录白名单，不代表覆盖所有 AI 软件 |
| 本地 AI 模型 | `ai_models.rs` | `ai_models.rs`，系统清理选项 | 有整体选项；逐模型识别/选择界面未接 |
| 微信 / QQ 缓存 | `tencent.rs` | `tencent.rs`、系统清理选项 | 已接；需逐项审视聊天图片和文件的风险说明 |
| 回收站清空 | `recycle.rs`、通用清理页 | `clean.rs`、`RecycleBin` 选项 | 有代码；清空不可恢复，当前未做真实桶验收，旧记录有失败/权限限制，不能宣称可靠或最快 |
| 清理记录与撤销 | `undo.rs` | `undo.rs`、`GuizangPane` | 有界面和还原实现路径；实际还原成功率未验收 |
| 计划 / 定时清理 | `auto_clean.rs`、`ScheduledCleanPanel` | 无对应原生模块或 UI 接线 | **未迁移** |
| Defender、更新服务、分页文件高级设置 | `advanced.rs`、`AdvancedPanel` | 无一一对应的原生设置模块 | **未迁移** |
| 用户文件夹搬迁及回滚 | `advanced.rs` | `move_engine2` 有已知文件夹迁移/回退入口 | 部分替代；与旧能力不同，安全验收未完成 |
| 软件搬迁 | `software_move.rs` / `software_move_engine.rs` | `move_engine.rs` 与 `move_engine2/`，有 UI 入口 | 两条实现均有入口；搬迁安全未验收 |
| 大文件扫描与选择清理 | `analysis.rs`、`DiskPanel` | 没有正式 UI 接线；`native/src/index/` 未接入主应用 | **未迁移** |
| 卸载残留扫描与清理 | `analysis.rs` | `app_inventory.rs` 只读呈现部分失效安装记录线索 | 仅部分迁移；AppData 残留扫描与可恢复清理缺失 |
| 磁盘变化 / 快照 / 目录下钻 | `analysis.rs`、`tools.rs` | 首页有空间概况；索引模块未接入 | **缺少完整空间分析** |
| 右键菜单、旧驱动、系统搜索索引维护 | 旧版有对应模块或功能 | 原生链无完整操作接线 | **未迁移** |
| AI 协作 | `ai_bridge.rs`、`wc-mcp`、`wc-cli` | `--ai list/scan/clean` CLI 与导入建议 | 部分迁移；与旧版诊断快照导出/MCP 不等价 |
| 多语言 | React/i18n 有中英日俄资源 | 原生 Slint 页面主要为中文 | **未迁移** |

旧版源代码仍在仓库，但正式构建脚本编译的是 `native/`；“旧代码还在”不表示该功能存在于当前 Dustless 程序中。

## 当前清理覆盖边界

原生链包括 Windows 临时目录、日志、更新下载缓存、浏览器与常见桌面应用缓存、着色器/缩略图/Defender 指定缓存、Winapp2 文件规则、AI 工具缓存、微信/QQ 缓存、开发工具缓存、微软商店缓存、部分系统残留、自定义路径和回收站选项。它按已知路径和规则工作，不能代表全盘所有应用都已覆盖。

回收站、本地模型、微信/QQ 缓存不是默认批量清理项；系统还原点与休眠文件提示使用系统工具管理；未知用途、账号、历史和设置不应仅凭路径名推断为垃圾。Winapp2 仅接受当前实现支持的条件子集。

## 文件操作性能参照边界

[Arke](https://github.com/Koimsurai/Arke) 与 [RustyFiles](https://github.com/gelenmedya/rustyfiles) 是 Rust 文件管理器，不是系统清理器；只把它们作为复制/移动/回收站文件操作、后台扫描、取消与界面响应的工程参照。它们 README 或 release 中的速度数字来自各自机器、数据集、缓存状态与实现口径，不能和 Dustless 本机实测横向比较，也不能证明 Dustless 已达到同等速度。性能结论必须由 Dustless 与对照程序在本机、相同磁盘、相同文件夹样本及相同操作/校验口径下复测。

## LightC 对照


核对日期：2026-12-15。LightC 的 [main 中文更新日志](https://github.com/Chunyu33/light-c/blob/main/CHANGELOG-zh.md) 已列至 v2.19.5；英文 [main changelog](https://github.com/Chunyu33/light-c/blob/main/CHANGELOG.md) 目前列至 v2.19.4。[GitHub Releases](https://github.com/Chunyu33/light-c/releases) 上最新正式发行版是 v2.19.5，发布日期为 2026-12-14，与中文日志当前条目一致。主分支日志和正式发布页是不同证据，更新审计时要分别核对，避免把尚未发布的 main 变更说成稳定版功能。

近期发行说明中与 Dustless 相关的改进包括：大文件结果可排除并按大小/时间排序，社交文件列表支持筛选排序，AI 清理增加 Qoder CN 和 Loomy 识别；深度扫描、AI 长回答和低配设备动画性能优化；管理员重启及更新失败有恢复说明；清理界面和侧栏重排；AI 模型碎片/自定义目录统计修正；目录清空前重新校验保护路径，并提示降级扫描范围；快照损坏时不阻塞后续扫描。上述功能点主要见 v2.19.5、v2.19.4、v2.19.3 和 v2.19.2 的官方 [中文更新日志](https://github.com/Chunyu33/light-c/blob/main/CHANGELOG-zh.md) 与 [正式发行记录](https://github.com/Chunyu33/light-c/releases)。

Dustless 应优先对齐这些可验证的产品行为：大文件与社交文件结果可搜索/排序/排除，AI 和应用缓存逐项检查并解释风险；扫描显示正在处理的范围、取消状态和降级原因；每项失败不阻塞其他项目，释放量按实际结果报告；保护路径在执行前再次复核。LightC 还覆盖磁盘变化/目录分析、定时清理、系统维护、卸载残留、右键菜单和旧驱动等能力；Dustless 对应缺口仍按上面的迁移矩阵记录，需逐项设计风险提示、备份/恢复和验收。

文件操作性能可另参考 [Arke](https://github.com/Koimsurai/Arke) 与 [RustyFiles](https://github.com/gelenmedya/rustyfiles)：它们是 Rust 文件管理器，不是清理器。核对时 Arke 最新正式版为 v0.13.0（2026-12-14），发行说明提到网络复制提速、复制可暂停；RustyFiles 最新稳定版为 v1.2.2（2026-12-13），另有 v1.3.0-beta.1（2026-12-15）。其 [Arke 发布说明](https://github.com/Koimsurai/Arke/releases)、[RustyFiles 发布说明](https://github.com/gelenmedya/rustyfiles/releases) 及 README 中的性能数字来自对方的机器、样本、盘况和测量口径，不能与 Dustless 本机横比或当作 Dustless 的成绩；它们只作为后台 IO、取消/暂停、进度反馈和 UI 不阻塞的设计参照。

本项目只参考功能行为，不移植 LightC 源码。LightC 仓库说明其使用 Source Available License v1.0；如要复用代码，需先单独审核许可与分发限制。

## 收敛顺序

1. 先把已有能力的原生入口分组并直达：常规清理、自定义路径、应用规则、AI 应用、回收站、记录/恢复。
2. 为回收站清空、撤销还原、搬迁建隔离夹具验收，再确认默认行为。
3. 补高频缺口：大文件安全清理、目录/空间分析、定时清理、AI 模型逐项管理。
4. 再评估高级系统维护、驱动、右键菜单与多语言；每项都要有明确回滚路径。
5. 所有“最快”结论都要基于当前版本、相同夹具、相同盘况和对照记录；论文历史数字不代表当前源码。
