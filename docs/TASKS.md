# 任务总表（唯一入口）

> **Dustless 产品架构与功能优先级**见 [PRODUCT-BLUEPRINT.md](PRODUCT-BLUEPRINT.md)。本表原为性能测量 backlog；历史数据不代表当前工作区已验收。
>
> **重组阶段实测禁区**：复制/剪切/移动速度、扫盘速度、回收站清理速度、删除可还原性、搬迁安全五类测试均为 `[暂缓，未运行]`。不得运行其基准、长任务校准或删除/还原/搬迁烟测，直至产品基本功能和架构完成且用户明确同意进入实测阶段。旧记录只作历史风险背景。

更新：2026-12-16（本轮仅据 git 记录与既有本地日志核对，未复跑构建/测试）。判据与推导以 `CLEANUP-SPEED.md` 7.1 / 7.7 / 7.8 为准，本表只记「做什么、多久、怎么算做完」。

**为什么有这个文件**：会话上下文会被压缩或污染，这张表是恢复现场的唯一依据。任何时候不确定「还有什么没做」，只读这一个文件。

规则：
- 工时是估算，不是承诺；标 `?` 的是没估过。
- 判据必须是可复现的数或可截图的界面状态，不写「更快 / 更好」。
- 一行只做一件事；做完打 `[x]` 并在后面补一行实测结果。

---

## A. 产品功能（本轮主线：规则聚合 → 卡 → 日志 → CLI）

| 状态 | ID | 任务 | 工时估 | 依赖 | 做完的判据 |
|---|---|---|---|---|---|
| [x] | P0 | `THIRD-PARTY.md` + 关于页署名 | 0.5 h | — | 仓库有文件；关于页写明 Winapp2.ini 为 CC-BY-SA-4.0 |
| [x] | P1 | `winapp2.rs` 保留 `LangSecRef` / `Section`，规则打 tag，结果按类聚合 | 5–7 h | P0 | CLI 输出五档条数与体积，合计等于现行总数 3,714 / 11,057 |
| [x] | P2 | 规则风险分级：安全 / 慎用 / 需判断 | 2–3 h | P1 | 三类各报条数；高危类默认不勾选 |
| [~] | P3 | 规则库分类页：大类 tab + 应用卡 + 三态勾选 | 6–10 h | P1 P2 | 五类卡已提交（`a037f1f`），tab 正在集成与统一构建，尚未通过界面验收；须核验五类切换、卡片筛选与勾选状态 |
| [x] | P4 | 清理日志 JSON（逐条：路径 / 大小 / 通道 / 可还原 / 耗时 / 结果） | 3–5 h | — | 日志能逐条对上真实文件；轮转保留最近 20 份；删除段无可见变慢 |
| [~] | P5 | CLI 为 AI 服务：`--ai list/scan/clean`、`--dry-run`、`predicted_ms`、固定退出码及 NDJSON 进度 | 6–10 h | P1 | JSON 单发与退出码已有记录；NDJSON 进度流正在集成，待统一构建及真实任务验收 |
| [~] | P6 | 进度与剩余时间落地（滑动中位 + 区间 + 「正在估算」+ 阶段重置） | 4–6 h | P4 P5 | 正在集成与统一构建，尚未验收通过；须用 5,000–10,000 件真实长任务校准，30% 处预测偏差 ≤30%。校准入口见 HANDOFF §4 |

**原估算 27–42 h 不含本次 P3/P6 收尾与实测校准。** 已提交项以状态列和下方记录为准。

**已完成进度（2026-12-13）**：P0 / P1 / P2 提交 `76f8087`；P4 / P5（无进度流）提交 `3cfc567`；P3 的卡提交 `a037f1f`（同时修掉 `append_rules_for` 漏接 winapp2、导致「Winapp2 规则」体积恒为 0 的旧 bug）。论文新增 §7.5.2 记录日志粒度与 `--ai` 接口，含实测 3.6 s / 2.14 GB 与五类交叉验证表。实测线 X1 恢复税定价提交 `5d73180`，论文新增 §6.4.3，并同步 §6.0、§7.1 符号表与 §7.8 五维表。

产品线剩余为 P3 tab、P5 NDJSON 与 P6 的集成验收及长任务校准。2026-12-16 核对：`native/src/recycle.rs` 已纳入版本控制且与 HEAD 一致，不再是未提交项；工作树当前唯一改动为 `native/src/health/fix.rs`（并行代理修改、未提交，本轮未复跑其测试，不作完成证据）。本地 `.tools/gnu-build.log`（test profile，`Finished` 9m32s）与 `.tools/gnu-build-bin.log`（dev profile，`Finished` 5m44s）为今日编译日志，两份日志均无 `test result` 行；统一构建与测试本轮未复跑，不记通过结论。

## B. 论文实测欠账（编号沿用 7.8，勿改）

| 状态 | ID | 任务 | 工时估 | 卡在哪 |
|---|---|---|---|---|
| [x] | X1 | 恢复税定价：同批夹具只换删除通道（`DeleteFileW` / 自建 `$I`+rename / 临时子树） | 3–4 h | **已完成（6.4.3，提交 `5d73180`）**：交替口径 4000 件 5 轮中位，`$I` 1.815 ms（占删除 51%）/ 跨目录改名 2.974 ms（占 83%）/ 句柄开关 0.600 ms；三项和 5.389 对实测 3.582，高 50%（共用句柄，不是串行相加）。隔离列另给 rename 2.497 / `$I` 2.695 / 删除 4.534，只作核对。自建桶 5.729 比系统桶 4.534 贵 26%；落盘档 7.120 贵 57%（比不落盘自建档贵 24%），但极差 1.18 对 1.95。ctx=perm 旧参照线已存在；同夹具、同日、同负载带 5 轮配对列为 T3，尚未完成，桶规模斜率 `[未运行]`（C 组前四点 3.876 / 4.687 / 3.900 / 5.651 非单调；下一条命令见 6.4.3 末条），归 G3 |
| [~] | A2 | 2 万文件三档删除（recycle / posix / legacy）及逐件 send_to_bin | 4–6 h | 整目录 recycle/posix/legacy 与逐件 unlink/posix 已有旧记录，详见 `native/testlogs/bench-disk-1213-report.md`；逐件 send_to_bin 三轮未运行。该通道上限为 600 件，复现命令：`& 'D:\Wu\_build\tgt-dbg\debug\omnisweep-native.exe' --bench-tax --root E:\DustlessTarget\a2-send-to-bin --cells flat600:600:1 --channels shfileop --reps 3 --settle-s 5 --out native\testlogs\bench-a2-send-to-bin-<date>-ctx-bin.ndjson`。先确认 ctx=bin，逐条核 bin_delta；显式进桶通道不能用于判定进程上下文 |
| [ ] | A5 | 逐件档换 API（对比 `SHFileOperationW` 与 `DeleteFileW` 的可还原行为） | ? | 尚未运行于未拦截上下文。只有在可安全验证恢复行为的独立测试机/上下文才可测；产品删除默认保持可还原 |
| [ ] | A6 | 深树整搬（每层叶子各搬一次）成本曲线 | ? | 尚未运行。前置条件是先验证深树搬迁不会漏项、覆盖或误删；再用同一夹具比较逐层与整树搬迁 |
| [~] | B2 | 默认线程数定案（4 / 8 / 16） | 2 h | 42.7 MB 夹具已有方向数据，16 线程未优于 4 线程；2 万小文件对照及可感知卡顿指标未完成。依赖 A2 夹具；先定义前台响应测量，再同负载比较 |
| [ ] | B3 | 冷缓存 full 校验 | 2 h | 现有 `FILE_FLAG_NO_BUFFERING` 数据不是盘级冷读。真冷读未运行；需管理员清 standby list 或重启后，执行 `--bench-b3 --mb 256 --reps 3 --root E:\DustlessTarget\b3 --out native\testlogs\bench-b3-<date>-ctx-<label>.ndjson`，记录 ctx 与盘况 |
| [x] | B4 | >256 MB 单文件分块通道 | 2–3 h | 已完成：300 MB 夹具，4 MB 分块中位 331 ms（889 MB/s），64 KB 普通通道 1080 ms（275–386 MB/s）；见 `native/testlogs/bench-disk-1213-report.md` B4 与 `docs/CLEANUP-SPEED.md` §6.0 |
| [ ] | C1 | 移动维外部对照：资源管理器同盘拖动 | 1 h | 尚未运行。条件为同一夹具人工拖动三次并记录中位；只用于毫秒与秒级的量级比较 |
| [ ] | C2 | 3.6 ms 高于理论 3.6–36 倍的拆解 | 1–2 h | 尚未运行。需管理员权限暂时关闭实时防护后按原 bench-probe 夹具复测，完成后执行 `Set-MpPreference -DisableRealtimeMonitoring $false` 并确认防护恢复 |
| [x] | C3 | 跨卷移动（复制 + 校验 + 删源） | 2 h | 已完成到跨卷同一物理盘：39 MB E→C 端到端中位 668 ms；单物理盘无法代表跨物理盘。记录见 `native/testlogs/bench-disk-1213-report.md` C3 |
| [ ] | D1b | 清空回收站 64,148 项各跑一次 | 1 h | 尚未运行。操作不可逆且只应跑一次；运行前记录三卷桶条目数、可用空间和可还原抽样，需有独立进程能成功删除并记录 `removed>0` |
| [ ] | D2 | 回收站还原：`IFileOperation` COM | 3–5 h | 尚未成功。需实现单条 `restore-test`，验收 `$R` 消失且原路径恢复；既有 InvokeVerb/DoIt/Move 失败记录见论文 |
| [~] | E2 | USN 增量扫描（二次 ≤ 首次 10%） | 6–8 h | 已有实现，尚待同一卷全量与增量的真实验收，记录耗时与条数差 |
| [ ] | E3 | Everything 对照（管理员，同盘同账户） | 1 h | 尚未运行。需管理员同账户启动 Everything，人工记录全量索引时间与内存峰值，并记录盘况 |
| [ ] | F2 | 口径清理：engine `size` vs legacy `sample` | 1 h | 尚未运行。用同一校验档重跑论文所列 2.8 倍样本，分别记录 `size` 与 `sample` 语义后重算 |
| [~] | G1 | 内存回归：`worktree` 检出 `98054b8` 前，三场景测峰值 | 3–4 h | 新版 debug 三场景峰值已有：copy 9.63 MB、clean4000 10.33 MB、scan 15.39 MB。旧版对照未运行；需独立 worktree 构建旧版并复测同三场景。命令和限制见 `native/testlogs/bench-disk-1213-report.md` G1 |
| [~] | G2 | 跳过项可见：列出被谁占用（`RestartManager`） | 2–3 h | 已有 Restart Manager 实现，待真实占用文件验收清理结果中的路径与进程名 |
| [~] | G3 | 删除的父目录效应及桶规模斜率 | 2 h | 父目录效应已有结果：空目录至 4000 项增加 0.048 ms/件（+22.3%），曲线非单调，拐点不可靠。桶规模斜率尚未运行；需在 ctx=bin 下按 CLEANUP-SPEED.md §6.4.3 末尾命令创建至少 +10 万桶条目梯度，NDJSON 首字段标 ctx=bin |
| [ ] | X2 | 扫盘对手补数（WizTree / Everything 均无 CLI） | 1 h 或放弃 | 尚未运行。需在同盘同账户人工启动 GUI 并计时；若误差大于可比差距，记录“不写数字” |

## C. 环境与方法

| 状态 | ID | 任务 | 工时估 | 说明 |
|---|---|---|---|---|
| [ ] | E0 | 确证「删除被改道进回收站」的执行者 | 1–2 h | 尚未确证。管理员 PowerShell 运行 `fltmc filters`；当前普通权限返回 0x80070005。当前会话仅确认 ctx=bin，尚未识别过滤器 |
| [x] | E1-MFT | 管理员 MFT 直读全量扫描 | — | 已完成：中位 5.53 s，条数 −0.004%、字节 +0.87%；细节见 CLEANUP-SPEED.md §6.1.1。此 ID 专指全量扫描，不代表 USN 增量 |
| [ ] | E1-B | 基线漂移治理：写满 N GB → 删除 → 等 TRIM 60 s | 2–3 h | 旧 ctx=perm 5 轮极差 16.4%，不达标；当前三次探针只确认 ctx=bin。分别按 ctx=bin/perm 记录并各跑同夹具连续 5 次，目标极差 ≤15%。产品口径删除会进桶，是否释放空间及 TRIM 触发需实测。debug 命令：`& 'D:\Wu\_build\tgt-dbg\debug\omnisweep-native.exe' --bench-e1 --root E:\DustlessTarget\e1 --fill-gb 3 --settle 60 --n 4000 --reps 5 --out native\testlogs\bench-e1-<date>-ctx-<bin-or-perm>.ndjson`；每轮记录实际 ctx 与盘况 |
| [ ] | T3 | 恢复税环比：同夹具、同日、同负载带测 ctx=bin 与 ctx=perm 各 5 轮 | 1–2 h | 尚未运行。已确认相应上下文后执行 `omnisweep-native.exe --bench-tax --root E:\DustlessTarget\tax --cells flat4000:4000:1 --channels unlink --reps 5 --settle-s 5 --out native\testlogs\bench-t3-<date>-ctx-bin.ndjson`；在 ctx=perm 中以对应文件名重复。产品进桶与永久删除分开记录、不跨日相除；记录 bin_delta、sys_ms、ok |

## D. 发布

| 状态 | ID | 任务 | 说明 |
|---|---|---|---|
| [~] | R1 | push `origin` / `gitee` | 2026-12-16 核对：Gitee 远端 `codex/dustless-archive` 已在 `a21b225`（证据：`git ls-remote --heads gitee`）；`origin`（GitHub）本轮连接被重置，远端位置未能核验；`486f1cb` 为 HEAD 祖先。其余集成提交是否同步未核验 |
| [ ] | R2 | 发 release | 与 R1 同批；需 `HTTPS_PROXY=http://127.0.0.1:7890` |

---

## 已完成（留档，别重做）

| ID | 结论 |
|---|---|
| A1 | 单目录 4000 件 79 ms，分段 scan 48.9 / 整搬 12.7 / 逐件 0 |
| A3 | 逐件档 23.4 → 12.4 s（3.1 ms/件，−40%） |
| A4 | 临时子树档 3000 件 3.15 s；开关默认关 + 20 s 提示；实机截图已核 |
| B1 | 复制中位 114 ms（1.5 ms/件），比 Copy-Item 336 ms 快 2.9 倍 |
| E1-MFT | MFT 扫盘中位 5.53 s，条数 −0.004%、字节 +0.87%，分项合计误差 1% |
| 7.5.1 | LightC 机制对标已入论文（提交 `17c0aed`） |
| X1 | 恢复税定价（提交 `5d73180`）：交替口径 `$I` 1.815 / 改名 2.974 / 句柄 0.600 ms，实测 unlink 3.582；三项和 5.389 高于实测，共用句柄不串行。自建桶 5.729、落盘档 7.120，均贵于系统桶 4.534。ctx=perm 旧参照线已存在；T3 配对尚未完成；G3 桶规模梯度仍未运行 |

## 建议顺序

先完成当前统一构建 → P3/P5/P6 集成验收与 G2/E2 真实验收 → E1-B 与 T3 配对实测 → A2 send_to_bin、B3、G1 旧版、G3 桶规模等未完成项 → 其余已列任务 → release 构建与发布。

理由：当前代码半成品先完成构建与产品验收；需要配对的删除实测必须同日同负载；发布在内容、原始记录和 release 构建验收后进行。
