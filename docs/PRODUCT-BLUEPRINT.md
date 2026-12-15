# Dustless 重组关键词

旧版功能与 LightC 覆盖面核对记录见 [FEATURE-AUDIT.md](FEATURE-AUDIT.md)。

- 正式入口：`native/` Rust + Slint；`src-tauri/` 是独立旧链，含原生未接入能力，冻结并保留。
- 暂留旧/新搬迁引擎：入口和历史账本均在用。
- 目标导航：概览 / 清理 / 空间分析 / 系统维护 / 搬迁 / 撤销记录 / 设置。
- 清理：具体 Winapp2 条目、稳定 ID、状态可辨（未扫/扫描中/零命中/部分/失败）、总计可追溯、选择默认安全。
- 服务：扫描—计划去重—执行—取消—日志—撤销；UI/CLI/AI 共用。
- 先完成基本 UI 和常用能力；性能优先共用索引、一次遍历、批次更新。
- LightC 仅参考行为；遵守 Winapp2 CC-BY-SA 与上游 CC-BY-NC-SA；新依赖先审许可证。
- 其余论文整理交后续 AI；性能正文和原始数据见 `CLEANUP-SPEED.md`。
- 五类实测：复制/移动、扫盘、清空回收站、删除恢复、搬迁安全，均 `[暂缓，未运行]`。

2026-12-14 接线核查：正式构建用 scripts/native-dev.ps1；build-local.ps1 默认原生，-LegacyTauri 才构建旧链。产物仍名 omnisweep-native.exe，产品名 Dustless。

| 能力 | 正式原生链状态 |
|---|---|
| 普通/系统清理 | DiskPane → clean → CleanupPlan；有选择、后台执行、结果；首页有停止 |
| 自定义路径 / 应用规则 / AI 缓存 | ZiduPane → wire_zidu / rule_library → CleanupPlan；应用规则、内置应用缓存和 AI 共享按路径去重计量，发现量与勾选分开；自定义路径另计、可能重叠；确认清单、执行和取消已接 |
| 社交缓存 / AI 模型 | CleanOption → tencent / ai_models；整体选项可用，模型逐项选择缺失 |
| 清理撤销 | GuizangPane → undo::audit / restore_scope；分页展示已接，可还原性未实测 |
| 健康 / 注册表 | HealthPane → health::ui_scan / fix::apply；修复前备份、失败回滚；成功后备份恢复 UI 缺失 |
| 卸载残留 | 应用清理可展示至少两个明确安装目标失效的注册记录线索，只读、禁选；未确认卸载，AppData 目录残留与恢复未接 |
| 搬迁 | Move2Pane → 旧应用引擎及 move_engine2；执行/取消/回滚有入口，安全性未实测 |
| 索引 / 空间分析 | native/src/index 未接正式 main；当前仅概况前五项；逐级浏览、大文件逐项选择、快照比较缺失 |
| CLI / AI | main --ai list/scan/clean → clean；health/move2 CLI 有入口；旧链 wc-cli / wc-mcp 保留 |

后续顺序：空间分析与大文件选择 → 残留候选及恢复 → 健康修复备份恢复。右键菜单、旧驱动、Shell 图标、搜索索引维护、多语言/外观无完整原生接线，留待后续核验。
规则缓存：发现清单每次启动后台加载一次；筛选只读内存。重测和执行清理使旧计量失效；快照五分钟后标记过期。上游排除条件未支持的规则停用，保留定义。
体积过期或任务进行中不提供批选建议，原有稳定 ID 勾选保留；推荐量仅包含已核实低风险范围。使用时间未知，不按文件修改时间推断应用闲置。
