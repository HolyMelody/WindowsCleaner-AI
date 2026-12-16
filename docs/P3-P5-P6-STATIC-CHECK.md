# P3 / P5 / P6 静态核对（0.24.0 候选）

> 核对方式：仅做静态阅读与检索（`git log/show`、`grep`、`Read`、既有日志），**未运行** `cargo build/test/bench`、未启动 GUI、未跑任何真实扫描/清理/恢复。本文所有「代码已存在 / 部分存在 / 未见实现」判定均为静态结论，**静态核对，未运行验证**，不能替代真实任务验收。
>
> 候选基线：`dbe9d5e751a4ae3c2bce772ebda94c3f21659176`（分支 `codex/dustless-archive`）。版本号取自 `native/Cargo.toml:3`：`version = "0.24.0"`。
>
> 检索范围：`native/src/*.rs`、`native/ui/*.slint`、`native/Cargo.toml`、`scripts/`。

## 总览判定

| 项 | 主题 | 静态判定 | 一句话结论 |
|---|---|---|---|
| P3 | 规则库分类页（大类 tab、应用卡、三态勾选、五类切换、筛选与勾选联动） | **部分存在** | 顶层 tab、分类筛选、应用/规则卡片、组级选择态与筛选联动已在代码中；行内无真正 indeterminate 三态，界面交互未实测。 |
| P5 | CLI `--ai list/scan/clean`、`--dry-run`、`predicted_ms`、退出码、NDJSON 进度流 | **部分存在** | 三动词入口、参数校验、dry-run、scan 预测字段、0/2/3 退出码与 `--progress` 进度流已在位；退出码 4 未产出，list/scan 为单发 JSON，真实进度流未运行验证。 |
| P6 | 进度与剩余时间（滑动中位 / 区间 / 「正在估算」 / 阶段重置 / 指数滑动平均） | **部分存在** | 滑动中位、分位区间、估算态、阶段重置算法在位；EMA（指数滑动平均）未见实现；长任务校准与偏差验收未做。 |

---

## P3 规则库分类页

### 要素与位置

| 要素 | 静态判定 | 证据（文件:行号 / 组件） |
|---|---|---|
| 大类顶层 tab | 代码已存在 | `native/ui/zidu.slint:126–132`：Action 行含「推荐清理 / 全部应用 / 残留线索 / 已选清单 / AI 应用 / 自定义路径」，`root.tab` 与 `rule-cat`、`pick-cat`、`pick-view` 绑定。 |
| 分类筛选（五类 + AI） | 代码已存在 | `native/ui/zidu.slint:137`：`ComboBox` 模型 `["全部类型", "Windows", "浏览器", "应用", "工具", "其他", "AI 应用"]`，`current-index: root.rule-cat`，`pick-cat(self.current-index)` 回写后端。 |
| 应用分组卡（左列） | 代码已存在 | `native/ui/zidu.slint:147–154`：`AppChoice` 组件经 `ListView` 渲染 `root.applications`，`picked => root.pick-app(app.id)`。 |
| 规则卡（右列） | 代码已存在 | `native/ui/zidu.slint:167–174`：`RuleCard` 渲染 `root.rules`，`toggle(id)` / `details(id)` 回写；`RuleCard` 定义见 `zidu.slint:55–58`（行内 `CheckBox` 绑定 `root.item.checked`）。 |
| 五类后端映射 | 代码已存在 | `native/src/rule_library.rs:161`（`category: info.group as i32 + 1`）、`:184`（AI 缓存/日志类 `category: 6`）；后端五类为 Winapp2 Windows / 浏览器 / 应用 / 工具 / 其他，选择键映射测试见 `native/src/main.rs:1751–1774`。 |
| 筛选与勾选联动 | 代码已存在 | `native/src/rule_library.rs:490–505` `filter_items`：按 `category`、已选 `selected`、搜索词 `query` 过滤；`:530–540` `bulk_toggle` 组内批量翻转；搜索框 `zidu.slint:136`（`search-rules`）、筛选内全选 `zidu.slint:144`（`select-visible-rules`）。 |
| 分类切换保留全局选择 | 代码已存在 | `native/src/main.rs:1732–1748`（`changing_category_keeps_global_selection_state`）、`:1777–1795`（`category_changes_keep_real_global_selection_state`）；聚合项与分类项互斥测试 `:1798–1811`。 |

### 三态勾选（组级 vs 行内）

- **组级选择态**：代码已存在。`native/src/rule_library.rs:724–730` 计算 `rule_selection_state`：全选 = `2`，部分 = `1`，未选 = `0`，空集合 = `-1`；推荐列表态见 `:686`（`recommendation_selection_state`）。该态驱动顶部「全选建议 / 取消筛选内建议」按钮文案。
- **行内三态（indeterminate）**：**未见实现为三态**。行内复选框为布尔 `checked`：`zidu.slint:58`（`RuleCard`）、`zidu.slint:205`（自定义路径 `CheckBox`）；未发现半选态渲染或三态取值。复选框半选（部分子项选中）在当前 UI 不单独表达。

### 缺失点 / 待验收

1. 界面验收未跑：分类切换、搜索联动、卡片勾选、组级全选在真实窗口中的交互表现本轮**未实测**。
2. 行内无 indeterminate 三态；若需求要求复选框显示半选，需补渲染态与取值。
3. 前端 `ComboBox` 七项模型与后端类别编号（1–5、6）的逐一对表本轮未静态逐条核对。
4. 证据背景：五类卡片提交于 `a037f1f`（`git show --stat a037f1f`：`docs/CLEANUP-SPEED.md`、`docs/TASKS.md`、`native/src/clean.rs`、`native/src/main.rs`、`native/src/winapp2.rs`）；`docs/TASKS.md:25` 将 P3 标为进行中（五类卡已提交，tab 集成与界面验收未过）。

---

## P5 CLI 为 AI 服务

### 要素与位置

| 要素 | 静态判定 | 证据（文件:行号） |
|---|---|---|
| `--ai` 入口与三动词 | 代码已存在 | `native/src/main.rs:2031–2198`：`--ai` 分发；`match verb` 覆盖 `list` / `scan` / `clean`。动词白名单校验 `:1606`。 |
| 参数合法性校验 | 代码已存在 | `native/src/main.rs:1598–1630` `validate_ai_arguments`：拒绝混合命令、未知动词、重复/缺值参数；`--dry-run`/`--progress` 仅 `clean` 接受（`:1615`）。 |
| `--dry-run` | 代码已存在（clean 专用） | `native/src/main.rs:2121–2142`：dry-run 只做 `measure_within` 预算并回 `{"event":"dry-run","items":…}`，不执行清理。scan/list 拒绝 `--dry-run`，测试 `:1671`。 |
| `predicted_ms` | 代码已存在 | `native/src/main.rs:2086`：scan 事件项 `predicted_ms = (est_files * 3.1).round()`；`confidence: "low"`（`:2087`）、依据 `basis`（`:2088`，3.1 ms/件，4000 件实测中位）。 |
| 退出码 | 部分存在 | 约定注释 `native/src/main.rs:2029`：`0 成功 / 2 参数错 / 3 部分失败 / 4 需要提权`。参数错 `exit(2)`：`:1648–1654`；`ai_clean_exit_code` 返回 `0/3`：`:1632–1640`；done 事件携带 `exit_code`：`:2175–2191`。 |
| NDJSON 进度流（`--progress`） | 部分存在 | `native/src/main.rs:2143–2170`：`--progress` 起 250 ms 周期线程，`emit_json_line` 逐行输出 `ai_progress_json`；事件字段 `progress_json`：`:342–359`；逐行写盘/刷盘 `:336–340`；`ai_progress_json` 标注 `total_is_lower_bound`：`:1642–1646`。 |
| 协议验证脚本 | 代码已存在 | `scripts/verify-ai-protocol.ps1:92–98`：`list`（退出 0）、`unknown_item` / `invalid_budget` / `misspelled_dryrun`（退出 2）、`progress_dry_run`（退出 0）案例。 |

### 缺口

1. **退出码 4（需提权）未产出**：仅在 `:2029` 注释中声明；`ai_clean_exit_code`（`:1632–1640`）只返回 `0/3`，本轮未发现任何路径 `process::exit(4)` 或写入 `exit_code = 4`。
2. **list / scan 为单发 JSON 对象**：`list` 输出单对象 `:2058–2066`，`scan` 输出单事件 `:2091–2099`；不是 NDJSON 多行流。NDJSON 进度流只在 `clean --progress` 路径。
3. **真实进度流未运行验证**：`scripts/verify-ai-protocol.ps1:110` 注明「progress dry-run 只预览行为；未跑真实 clean 任务或 live P5 进度流」。本轮同样未复跑。
4. `predicted_ms` 的 3.1 ms/件系数来自既有实测中位（见 `:2088` 依据文本），本轮未重新标定；低置信标记已在协议中给出。

---

## P6 进度与剩余时间

### 要素与位置

| 要素 | 静态判定 | 证据（文件:行号） |
|---|---|---|
| 滑动中位（单位成本） | 代码已存在 | `native/src/progress.rs:326–346`：相邻采样点分段算速度，`median_sorted` 取中位（`:368–378`）；采样窗口 12 s（`WINDOW_SECS` `:23`，`:204–211`）。 |
| 区间（25/75 分位） | 代码已存在 | `native/src/progress.rs:359–364`：`q1 = percentile 0.25`、`q3 = percentile 0.75`；`low = rem/q3`、`high = rem/q1`，`eta_low/eta_high` 成对回传。 |
| 「正在估算」 | 代码已存在 | `estimating` 字段 `:80`；样本不足 / 跨度过短 / 速率突变时 `eta` 返回 `estimating = true`：`:293–294`、`:302–304`、`:305–310`、`:320`、`:342–343`；UI 文案 `eta_text`：`native/src/main.rs:362–376`；progress 事件 `estimating`：`main.rs:355`。 |
| 阶段重置 | 代码已存在 | `native/src/progress.rs:118–124` `set_stage` 调 `reset_rate`；`:127–141` 清空采样窗口与中位缓存、`stage_seq` 自增；`:188–194` 采样时按阶段序号对齐；测试 `stage_reset_drops_old_samples`：`:520–530`。 |
| 速率突变保护（hold） | 代码已存在 | `native/src/progress.rs:347–358`：中位相邻两次变化超过 2 倍（`>2.0` 或 `<0.5`）进入 `HOLD_AFTER_JUMP` 保持期，期间回估算态；`hold_until` `:39`、`:139`、`:305–310`。 |
| 指数滑动平均（EMA） | **未见实现** | 全仓检索 `ema` / `exponential` / 指数平滑：未见 EMA 速率估计。吞吐 `throughput_at` 为 2 s 简单时间窗均值（`progress.rs:257–272`）；`gauge.rs:244` 的 `alpha` 为呼吸幅度系数，不是 EMA。 |

### 缺口 / 待验收

1. **长任务校准未做**：`docs/HANDOFF.md:266–274`（§4 P6）记录需求为滑动中位 + 区间 + 「正在估算」+ 阶段重置，验收判据为 30% 处预测与真实剩余偏差 ≤ 30%；本轮未用 5,000–10,000 件真实长任务校准。
2. **既有进度日志不能作 ETA 校准样本**：`native/testlogs/product-progress-2026-12-14.ndjson` 为 debug 夹具，`docs/HANDOFF.md:116`、`:365` 记录 6,000 项全部失败（首个错误 `SHFileOperationW` 系统错误 124），成功数为 0；仅作背景，不支撑偏差结论。
3. EMA 未实现：若需求清单包含指数滑动平均，当前代码以滑动中位 + 分位区间 + 短窗吞吐替代，需在验收时确认口径。

---

## 命令与复核入口

- 版本与基线：`git -C E:/My_New/Dustless rev-parse HEAD`；`grep -n version native/Cargo.toml`
- P5 入口：`grep -n -- '--ai\|dry-run\|predicted_ms\|exit_code\|emit_json_line' native/src/main.rs`
- P6 实现：`grep -n -- 'median\|percentile\|estimating\|reset_rate\|stage_seq\|throughput_at' native/src/progress.rs`
- P3 实现：`grep -n -- 'rule-cat\|pick-cat\|AppChoice\|RuleCard\|selection_state\|filter_items' native/ui/zidu.slint native/src/rule_library.rs native/src/main.rs`
- 既有只读证据：`.tools/tmp/rc-readiness-dbe9d5e.json`、`.tools/tmp/rc-preview/results.json`、`.tools/tmp/fix-test.log`、`native/testlogs/product-progress-2026-12-14.ndjson`

## 未做 / 无法静态验证清单

- 未编译、未跑单测/基准；未验证 P3 卡片切换、勾选联动在真实窗口的表现。
- 未跑真实 `--ai clean` 与 live 进度流；退出码 4 的产生路径未确认。
- 未做长任务 ETA 偏差校准；30% 处 ≤30% 判据无实测数据。
- 未核对 release 产物在真实机器上的 frame-time、hitch 率、帧率与内存占用。
- 本文件不构成发布结论；发布门禁以 `docs/NATIVE-UI-RELEASE-ACCEPTANCE.md` 的人工 GUI 验收与安全/性能证据为准。
