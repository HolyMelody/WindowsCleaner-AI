# 任务总表（唯一入口）

> **Dustless 产品架构与功能优先级**见 [PRODUCT-BLUEPRINT.md](PRODUCT-BLUEPRINT.md)。本表原为性能测量 backlog；历史数据不代表当前工作区已验收。
>
> **重组阶段实测禁区**：复制/剪切/移动速度、扫盘速度、回收站清理速度、删除可还原性、搬迁安全五类测试均为 `[暂缓，未运行]`。不得运行其基准、长任务校准或删除/还原/搬迁烟测，直至产品基本功能和架构完成且用户明确同意进入实测阶段。旧记录只作历史风险背景。

更新：2026-12-21（本轮补破坏性链路实测：沙箱内自定路径清理，v0.24.2 定位 D-1 缺陷、0.24.3 修复并复测）。判据与推导以 `CLEANUP-SPEED.md` 7.1 / 7.7 / 7.8 为准，本表只记「做什么、多久、怎么算做完」。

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
| [~] | P3 | 规则库分类页：大类 tab + 应用卡 + 三态勾选 | 6–10 h | P1 P2 | 五类卡已提交（`a037f1f`）；2026-12-16 静态核对（`docs/P3-P5-P6-STATIC-CHECK.md`）：顶层 tab、分类筛选、卡片与组级选择态在位，行内无 indeterminate 三态；界面交互未实测，待五类切换、筛选与勾选联动验收 |
| [x] | P4 | 清理日志 JSON（逐条：路径 / 大小 / 通道 / 可还原 / 耗时 / 结果） | 3–5 h | — | 日志能逐条对上真实文件；轮转保留最近 20 份；删除段无可见变慢 |
| [~] | P5 | CLI 为 AI 服务：`--ai list/scan/clean`、`--dry-run`、`predicted_ms`、固定退出码及 NDJSON 进度 | 6–10 h | P1 | 静态核对（`docs/P3-P5-P6-STATIC-CHECK.md`）：三动词入口、dry-run、scan 预测字段、0/2/3 退出码与 `--progress` 进度流在位；退出码 4 未产出，list/scan 为单发 JSON，真实 live 进度流未运行验证 |
| [~] | P6 | 进度与剩余时间落地（滑动中位 + 区间 + 「正在估算」+ 阶段重置） | 4–6 h | P4 P5 | 静态核对（`docs/P3-P5-P6-STATIC-CHECK.md`）：滑动中位、分位区间、估算态、阶段重置在位；EMA 未见实现；长任务校准未做。须用 5,000–10,000 件真实长任务校准，30% 处预测偏差 ≤30%。校准入口见 HANDOFF §4 |

**原估算 27–42 h 不含本次 P3/P6 收尾与实测校准。** 已提交项以状态列和下方记录为准。

**已完成进度（2026-12-13）**：P0 / P1 / P2 提交 `76f8087`；P4 / P5（无进度流）提交 `3cfc567`；P3 的卡提交 `a037f1f`（同时修掉 `append_rules_for` 漏接 winapp2、导致「Winapp2 规则」体积恒为 0 的旧 bug）。论文新增 §7.5.2 记录日志粒度与 `--ai` 接口，含实测 3.6 s / 2.14 GB 与五类交叉验证表。实测线 X1 恢复税定价提交 `5d73180`，论文新增 §6.4.3，并同步 §6.0、§7.1 符号表与 §7.8 五维表。

产品线剩余为 P3 tab、P5 NDJSON 与 P6 的集成验收及长任务校准。2026-12-17 核对：HEAD `8bffd24`，工作树干净。

- 还原回滚测试：`native/src/health/fix.rs` 的 `restore_tests` 现 4 个测试；本地未跟踪日志 `.tools/tmp/fix-test.log` 记录 `test result: ok. 4 passed; 0 failed; 120 filtered out`（0.12s）。本轮未新跑 cargo，结果仅引自该既有日志。
- dbe9d5e release 候选：`native/target/release-gnu/release/omnisweep-native.exe` 19,662,336 B，sha256 `12d6023a…193b185`；就绪校验 `.tools/tmp/rc-readiness-dbe9d5e.json` 为 `READY_FOR_MANUAL_GUI_REVIEW`、exit 0、17/17 通过；只读 `--disk-preview` 截图（`.tools/tmp/rc-preview/`）默认窗 7 行完整、960×620 窗 3 行完整，无半截行、操作条不重叠。人工 GUI 复核仍待做。
- release-fast 本地验证 profile（`92ee254`、`32140c2`）：继承 release，`lto="thin"`、`codegen-units=16`，原 `[profile.release]` 未动。干净构建 37m43s（墙钟 2265.994 s，24,134,144 B，sha `43737b9f…25158`）；缓存命中 1m24s（85.728 s，同 sha）；touch `main.rs` 增量 17m52s（1074.225 s，sha `f91ea75a…3db4c`）。就绪校验 `.tools/tmp/rc-readiness-92ee254.json` 17/17 通过。该 profile 非发布口径，产物不得对外发布。
- lld 可选开关（`495a40e`、`8bffd24`）：`BUILD_FAST_LLD=1` 经 GCC 驱动 `-fuse-ld=lld` 路线，独立 target 与记录命名；全量干净构建 54m25s（墙钟 3270.158 s，24,209,920 B，sha `c76026b1…628995`，日志 `.tools/tmp/build-fast-clean-lld.log`），就绪 `.tools/tmp/rc-readiness-lld.json` 17/17、预览 exit 0。比 release-fast + GNU ld 慢 16m47s（+44.5%），比官方 release 40m31s 慢约 34.5%；默认路径仍为 GNU ld，lld 仅作可选开关。构建期间本机另有并发 cargo，墙钟可能被抬高；未在隔离环境复跑。
- 上述 `.tools/tmp/` 日志、JSON、截图均为本机未跟踪文件，不入仓库。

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
| [x] | R1 | push `origin` / `gitee` | 2026-12-21 核对：`codex/dustless-archive` 与 tag `v0.24.2` 两端已推；v0.24.0、v0.24.1、v0.24.2 均发布。0.24.3 推送与 tag 见 R3 |
| [x] | R2 | 发 release | 2026-12-17 已发 v0.24.0 与 v0.24.1（补丁版：危险项拒绝 exit 2 / 早判 exit 4 / 114 处锁毒化 / scan 共享截止时刻）；v0.24.1 = GitHub release 486513294、Gitee release 1469181，附件 `omnisweep-native.exe` 19,669,504 B，sha256 `1cfc7680…12bc18ce`；说明见 `docs/RELEASE-NOTES-0.24.1.md`。2026-12-21 已发 v0.24.2（N1 概览页路径字对比度 2.81:1→4.87:1；AC1 12 处 animate 动效可退）：GitHub release 490630210、Gitee release 1487000（attach 4259344），附件 19,674,624 B，sha256 `ef00828c…778022c`；说明见 `docs/RELEASE-NOTES-0.24.2.md` |
| [x] | R3 | v0.24.3 补丁版（D-1 修复 + 破坏性链路实测） | 缺陷：自定路径整棵回收遇到 1 个被占用文件 → `moved=0`、只报一条目录级 `os error 5`。修法：`custom_paths.rs` 新增 `salvage_tree()` 逐文件退路 + `win32_code()` / `is_share_violation()`，提交 `17d79e3`；版本号提交 `9cc4fee`。正式产物 19,691,520 B、sha256 `033709ff…2ba8728`、构建 1175 s、就绪 17/17、协议 7/7。实测（`docs/DESTRUCTIVE-20261221.md`）：占用场景 `moved=37 / bytes=61,786,744 / locked=1 / owners=["pwsh.exe"]`（修前 0），2,405 ms；无占用闭环 `moved=1` → `--restore-i` → 38/38 文件 sha256 全一致。说明见 `docs/RELEASE-NOTES-0.24.3.md`。已发布：tag `v0.24.3`（`593b5fe`，两端在 `efd0b0d`）；GitHub release 490711914、Gitee release 1487666，附件 `omnisweep-native.exe` 19,691,520 B，回读确认 `uploaded` |
| [x] | R4 | v0.24.4 补丁版（看门狗 + 判定统一 + 去重） | `progress::spawn_stall_watch`（无 beat + CPU 静止才判挂死，`--zidu-clean` 默认 180 s、`DUSTLESS_STALL_SECS` 可覆盖、命中 exit 3）；`recycle::is_locked` 收敛为「挖 source 链 + `os error 32/33` 文本兜底」供 `custom_paths` / `file_cleanup` 共用；`custom_paths::push_unique` 给 GUI 与 `--zidu-add` 共用。`cargo test` 128 passed；正式产物 19,695,616 B、sha256 `772ffe53…36b53c4`、commit `006c709`、构建 1051 s、就绪 18/18（`warnings: []`）、协议 7/7。实测：占用场景 2,609 ms / `moved=37` / `locked=1`；无占用闭环 908 ms → restore 2,110 ms → 38/38 一致；`DUSTLESS_STALL_SECS=10` 下正常清理未误杀。说明见 `docs/RELEASE-NOTES-0.24.4.md`。已发布：tag `v0.24.4`（文档提交 `012b950`，tag 对象 `74cc918`，两端一致）；GitHub release 490791912、Gitee release 1488284，附件 `omnisweep-native.exe` 19,695,616 B，回读 `uploaded` 且 GitHub 侧 `digest` 与我们产物 sha256 完全相同 |
| [x] | R5 | v0.24.5 补丁版（还原只读属性 + 还原通道勘察） | `undo::mirror_readonly` 给复制通道补回 `FILE_ATTRIBUTE_READONLY`（提交 `fdd09d0`）；还原通道改为 `fs::rename` 打头（提交 `88cf248`），但实测被回收站 ACL 拒绝，实际仍走复制。`cargo test` 131 passed；正式产物 19,696,640 B、sha256 `744e422a…e9addd7`、commit `88cf248`、构建 1614 s、就绪 17/17（`warnings: []`）、协议 7/7。实测：B 轮 clean 65 ms → restore 3,554 ms → 38/38 一致且 `readonly_attr_kept=True`；A 轮 3,595 ms / `moved=37` / `locked=1`。说明见 `docs/RELEASE-NOTES-0.24.5.md`。已发布：tag `v0.24.5`（文档提交 `356e730`，tag 对象 `930c025`，两端一致）；GitHub release 490929727、Gitee release 1489199，附件 `omnisweep-native.exe` 19,696,640 B，回读 `uploaded`，GitHub 侧 `digest` 与产物 sha256 完全相同 |
| [x] | R6 | v0.24.6 补丁版（还原提速 3.5 s → 610 ms） | 0.5 h | 说明见 `docs/RELEASE-NOTES-0.24.6.md`。已发布：tag `v0.24.6`（文档提交 `fd2efae`，tag 对象 `61ca0c5`，两端一致）；GitHub release 491110368、Gitee release 1489980，附件 19,694,592 B，回读 `uploaded`，GitHub `digest` 与产物 sha256 逐字相同 |
| [x] | R7 | v0.24.7 补丁版（自更新通道） | 3 h | `--update-check` / `--update-apply` 两条 CLI 入口：GitHub API 取 latest → 比对语义版本 → `curl.exe` 下载（`-C -` 断点续传、先试系统代理再直连）→ 比对 size + `sha256`（GitHub `digest`）→ 同目录 `rename` 原子替换 + 失败回滚。不引入新依赖（下载用系统 curl、sha256 复用 `product_check::sha256_file`）。实测：正常升级 30.6 s 下完 19,694,592 B 且 sha 与官方逐字一致、`.old` 留作回滚点；`DUSTLESS_UPDATE_TEST_CORRUPT=1` 故意改 1 字节 → exit 3 拒绝替换、坏包删除、exe 未动；已最新 → exit 3；匿名撞限流给中文提示。Gitee 附件匿名下载 403（需登录态），故更新源只走 GitHub。`cargo test` 132 passed；正式产物 19,723,776 B、sha256 `a78716c3…d0d17f11`、commit `9711a65`、构建 1323 s、就绪 17/17（`warnings: []`）、协议 7/7。已发布：tag `v0.24.7`（文档提交 `242b217`，tag 对象 `d938c8b`，两端一致）；GitHub release 491353309、Gitee release 1490840，附件 19,723,776 B，回读 `uploaded`，GitHub `digest` 与产物 sha256 逐字相同 |

## K. 清理健壮性欠账（D-1 实测暴露；ID 用 K，避免与 B 节的论文 D2 撞名）

| 状态 | ID | 任务 | 工时估 | 说明 |
|---|---|---|---|---|
| [x] | K1 | 清理挂死看门狗（原记 D-2） | 1–2 h | 已实现 `progress::spawn_stall_watch`：判据是「连续 N 秒没有任何 beat，且进程 CPU 时间（`GetProcessTimes`）也不再增长」，慢盘上的长单步不会被误杀。`--zidu-clean` 默认阈值 180 s，`DUSTLESS_STALL_SECS` 可覆盖；命中时 stderr 打一行原因并 `exit 3`（已完成的条目都已写进 `last-clean.tsv`）。单测 `stall_watch_reports_when_nothing_beats` / `beat_resets_the_stall_clock` 跑真实线程通过；**端到端触发 `NOT_OBSERVED`**（需要一个真挂死场景才能验） |
| [x] | K2 | 占用判定统一（原记 D-3） | 2–3 h | 核实后修正：`file_cleanup.rs` 的整棵目录失败本来就会 `batch.push(Job::Files)` 退回逐件，不是零删除。真缺口是判定：`recycle::is_locked` 只认 `raw_os_error()`，而 `purge::recycle_tree` 返回 `Result<_, String>`、调用方 `.map_err(io::Error::other)` 之后 raw 码只剩在文本里 → 现场 `locked=0`、被当普通失败。已把 `is_locked` 升级为「沿 `source()` 链挖码 + `(os error 32/33)` 文本兜底」，`file_cleanup` 与 `custom_paths` 共用一处；单测 `locked_detection_survives_the_string_wrapper` |
| [x] | K3 | 自定路径去重（原记 D-3/D-4） | 0.5 h | `custom_paths::push_unique`，GUI 的 `add_custom_path()` 与自检入口 `--zidu-add` 共用；重复时 `--zidu-add` 打印 `zidu-add dup`。实测前配置里已积了 3 条同一路径，清理报 `locked=3`、`failed` 6 条重复，修后不再产生；单测 `push_unique_rejects_the_same_path_twice` |
| [x] | K4 | 还原后恢复只读属性（原记 D-5） | 1–2 h | 根因分三步定位：回收站 `$R` **保留了** `ReadOnly`（实测 `ro.txt` 仍是 `ReadOnly, Archive`），丢在还原侧；且现场 `$I`/`$R` 都还在、`restore-copy-state` 新增 `.done` 标记 → 还原走的是复制退路（`io::copy` + `create_new` 建的新文件默认可写，没人把源属性带过来）。修法 `undo::mirror_readonly($R, 目标)`：按相对路径把只读位镜像回去（目标被 Shell 改名 `(restored)` 也对齐），best-effort 不阻断已写好的副本。实测：3 文件小树修前两个只读全掉、修后 `ReadOnly, Archive` 保住；38 文件 / 61,790,840 B 整棵还原 `readonly_attr_kept=False → True`，`ALL_MATCH=true`。单测 `fallback_restores_readonly_flag`；`cargo test` 129 passed。提交 `fdd09d0` |
| [x] | K6 | 还原不再依赖 IFileOperation（0.24.5） | 1 h | 0.24.5 实测（`DUSTLESS_COM_TRACE=1`）：`move hr=0`、`perform hr=0` 但 `$R` 仍在原地、目标目录为空 —— Shell 报成功却没搬；于是每次还原都白跑一次 COM 再落回复制（38 文件 / 61,790,840 B 要 3.5 s）。改为 `fs::rename` 打头，但**同卷 rename 同样被拒**（`Move-Item` 试搬 `$R` 得 `Access to the path is denied`，53 ms）——回收站目录受 ACL 保护。结论：两条快速通道都不可用，实际仍是复制通道；`rename` 那行属死路径，见 K8。新增 `rename_channel_keeps_readonly_and_never_reaches_shell`、`rename_channel_respects_occupied_names`；两个旧退路用例改为 `restore_one_impl(..., try_rename=false)` 显式跳过首选通道 |
| [x] | K8 | 处置 rename 死路径并给还原提速（0.24.6） | 2 h | 决策：两条快速通道都跳过（rename 53 ms 后被 ACL 拒、IFileOperation 报 hr=0 不搬），生产路径直连复制；缓冲由 `io::copy` 的 8 KB 换成 64 KB–1 MB。先量硬件下限 `shutil.copytree` 同树 180 ms，说明旧版 3,554 ms 里搬数据不到 0.2 s。实测（dev）：`--restore-i` 1,039 ms，38/38 size+sha256 一致、`readonly_attr_kept=True`、`ALL_MATCH=true`；`restore_one_impl` 注入口保留，单测仍覆盖 rename / Shell 退路，`cargo test` 131 passed |
| [x] | K7 | CLI 在 stdout 被提前关闭时 panic（0.24.6） | 0.5 h | 25 处 `println!` 统一换成 `out_line!`（`writeln!` + `let _`，写失败不 panic、不中断任务）。**如实记录**：本机用 `\| head -c 60` 与 `>&-` 两种关闭方式都没能复现原 panic（旧版同样 exit 0、stderr 0 B）——`--ai list` 单行 14,748 B 小于管道默认缓冲，一次写即落入缓冲。所以这是移除 panic 路径的预防性改动；新旧 `--ai list` 输出逐字节一致（`IDENTICAL`），`cargo test` 131 passed |
| [x] | K5 | 固定场景复现 2a 挂死（GUI 并发清理 + CLI 清理）三轮 | 2 h | 场景已固定（38 文件树 + 独占 `locked_by_holder.txt` + `DUSTLESS_STALL_SECS=10` + 外层 120 s），六轮全部 exit 0、约 2.3–3.9 s、`moved=37 locked=1`，**未复现挂死**；2a 现场的 GUI 实例（PID 13828）六轮全程并发，条件是对齐的。2a 停的是「整棵 rename」同步等待，D-1 的 `salvage_tree()` 之后不再走该路径。另加测试钩子 `DUSTLESS_TEST_STALL_MS`（仅设环境变量时生效），端到端验了看门狗的「该杀时杀」：人为 20 s 无进展 → 11,664 ms exit 3 并打印原因；正常清理 922 ms exit 0 未误杀。钩子随下一版发布（0.24.6 产物不含） |
| [x] | K9 | E 盘回收站 ACL 损坏的处置流程（运维记录，2026-12-22） | 1 h | 现象：`E:\$RECYCLE.BIN\S-1-5-21-…-1001` 下 11.1 GB / 6.7 万项，连最小的 `$I0002E1BF0000.dll` 都返回 `Access to the path is denied`；普通用户 `Remove-Item`、`.Delete()`、`Shell.Application.ParseName` 全失败，`Clear-RecycleBin -DriveLetter E -Force` 在 0.2 s 内静默返回、项数不降 —— 与 K6「`$R` 受 ACL 保护」同一根因，但这次连 `$I` 也进不去。处置需管理员：`takeown /f <SID目录> /r /d y`（3 min 26 s，属主已是 `LAPTOP-UC93AMMR\xyh` 仍删不掉，说明是 ACL 不是锁定）→ `icacls <SID目录> /reset /T /C /Q`（79,420 个文件，0 失败）→ 逐项 `Remove-Item -Recurse -Force`（78,711 项成功、0 失败、194 s）→ 回收站 0 B / 0 文件，E 盘空闲 56.54 → 67.42 GB。**副作用要记住**：ACL 破坏状态下 `Clear-RecycleBin` 只删 `$I` 元数据、`$R` 数据全留，表现为「项数骤降、字节几乎不减」（本次 131,124 → 67,701 项，但 11.99 → 11.10 GB），所以只看剩余字节数会误判成没生效 |
| [x] | K10 | 回收站 ACL 异常的可诊断与可修复（下一版） | 3–4 h | 背景见 K9：ACL 损坏时 `Clear-RecycleBin` 只删 `$I`、`$R` 全留，Dustless 现在只能报失败或「已清空」，用户看不出原因。三段方案：(1) **检测** —— 清理前后同时记「项数」与「字节」，若项数降幅 > 50% 而字节降幅 < 5%，判为 ACL 异常；另对首个 `$R` 做一次 `create_new` 试写/试删，拿到确定错误码（`ERROR_ACCESS_DENIED`=5）。(2) **提示** —— 概览页结果行与 CLI 统一打「回收站目录权限异常，需管理员修复」，附可复制的 `takeown /f <SID目录> /r /d y` + `icacls <SID目录> /reset /T /C /Q`。（3) **可选修复** —— 仅在用户显式点「修复」且进程已以管理员运行时执行上述两步，跑完自动重试一次清理；任一步失败都要把真实错误回显，不得静默。验收：人为破坏一个测试回收站目录 ACL，端到端走完 检测→提示→（提权）修复→清理成功，并确认正常回收站不误报 |
| [x] | P2 | 概览页「检查更新」入口（0.24.8） | 3 h | 概览页「预计可清理」下方一行 10.5px 小字，整行可点，清理进行中不显示、busy 时不响应：`v0.24.8 · 检查更新` → `正在查…` → `已是最新` / `0.24.8 → v0.24.9 · 点此升级` → `正在下载 vX · N%` → `已升级到 vX · 关掉重开即生效`，失败带短错误并提示重试。状态机 `Arc<AtomicU8>`（IDLE/CHECKING/HAS_UPDATE/DOWNLOADING/DONE）+ `Arc<Mutex<Option<update::Info>>>`；跨线程回写统一 `slint::invoke_from_event_loop` + `Weak<Shell>`；进度不解析 curl 输出，起 400 ms 线程读暂存文件字节数（为此 `update::staged_path()` + `Info: Clone`）。点击直接复用 0.24.7 的 `update::check` / `update::apply`。不做自动重启：替换后进程仍是旧映像，重启要重走单实例锁、托盘注册与窗口恢复，失败面大于收益。`--home-preview` 分支也写真实版本号，截帧可核字号位置。实测：截帧 1770×1200 已目视核对（行居中、灰字、不抢视线）；release 构建 1,101 s、产物 19,754,496 B / sha `0e459ed1…4a18`；就绪 17/17 且 `warnings: []`；协议 7/7；正式产物 `--update-check` → current 0.24.8 / latest v0.24.7 / newer:false，`--update-apply` → exit 3「已是最新版本（当前 0.24.8）」；`cargo test` 132 passed。已发布 v0.24.8：GitHub 491425257 / Gitee 1491121（tag 对象 `b1e4ac2` → `faa0a1a`，asset 19,754,496 B，digest `sha256:0e459ed1…4a18` 与本地逐字一致） |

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
| K11 | 三通道提速（提交 `b25030a`）：扫盘去掉每文件 stat（2,668 → 478 ms）、移入回收站改同卷改名（55.7 → 6.5 s）、还原改 CopyFileExW + 16 线程（156.5 → 14.5 s，同场 `robocopy /MT:16` 11.4 s）；完整性 10,010 文件 / 989,593,600 B / 40 个 sha256 全对。仍缺：满盘降级、>10 万文件、>1 GB 单文件、GUI 实际路径 |
| K12 | 跨卷复制/搬迁通道：搬迁默认并发 `cores.min(4)` → `cores*2 clamp 16`，纯复制 24 → 91.7 MB/s（同场 robocopy 53.1）；`verify_size` 由「每文件对目标 stat」改为「逐层两侧目录各枚举一次」，大小校验 76,027 → 98 ms；搬迁 C→D 含校验与删源 22,837 ms（robocopy 只复制 17,759 ms，1.29×）；两向完整性 10,010 / 989,593,600 全对。删除一万文件树本机固有 ~100 s（同场 PowerShell 98.5 s，我们 106.6 s）。仍缺：真跨物理盘、`--verify full` 全量耗时、GUI 搬迁路径 |
| K13 | 极端档与取消语义（官方 release 产物）：单文件 1.20 GB 复制 3,450 ms / 373.5 MB/s（大文件通道生效）；`--verify full` 10,010 文件复制 25,815 ms + 校验 60,055 ms；`--cancel-after` 用例证明「prepare 拒绝链接源」与「事务完整执行后源位置留 junction 指向目标」两条语义；同日同一夹具 D→C 从 54,847 ms 变 118,343 ms，差异归因 D 盘 18.7 万回收站条目。另在 D 盘复现 K9 型回收站 ACL 异常（只删 `$I` 留 `$R`、单个删除 Access denied、当前非管理员），K10 现有两处实证。仍缺：真跨物理盘、>10 万文件单树、GUI 搬迁路径 |

## 建议顺序

先完成当前统一构建 → P3/P5/P6 集成验收与 G2/E2 真实验收 → E1-B 与 T3 配对实测 → A2 send_to_bin、B3、G1 旧版、G3 桶规模等未完成项 → 其余已列任务 → release 构建与发布。

理由：当前代码半成品先完成构建与产品验收；需要配对的删除实测必须同日同负载；发布在内容、原始记录和 release 构建验收后进行。
