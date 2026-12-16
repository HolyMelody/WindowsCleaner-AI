# Dustless / OmniSweep 项目档案

> 持续更新；本文件是唯一归档 Markdown。日期按 Asia/Shanghai（北京时间，UTC+08:00）。来源级别：用户提供 / 对话原文 / 文件或收据直接核验 / 推断。未知项标为未核实。

## 已确认信息（2026-12-16 首次落盘）

- 项目：Dustless / OmniSweep，Windows 磁盘清理与文件搬迁工具；旧交接材料描述为 Rust + Slint。来源：线程 01a27047-dbc0-7673-9032-faf17e1918ce 的交接原文；当前源码尚未重新核验。
- 当前愿景排序（用户于 2026-12-16 明确更正）：1. 复制、粘贴、删除、删除回收站、扫盘速度同类第一，允许成为“缝合怪”；2. UI 优美；3. 数据搬运迁移；4. 可还原。愿景沿革：早期为“可还原优先”（删除默认进回收站）；后续明确改了优先级。来源：本次用户指令及线程 01a27047 原文。
- 性能证据：docs/CLEANUP-SPEED.md 是性能论文正本；NDJSON 是原始记录。ctx=bin 与 ctx=perm 是不同执行上下文口径，禁止合并计算或直接互换。相同删除 API 在不同上下文测出不同回收站增量，属于必须保留的实测缺陷。来源：旧对话交接原文；文件内容待本轮直接核验。
- 主仓快照（用户提供，待核验）：HEAD 0762a53cfef4413bf576e465262536d71d1aac58；dirty 文件 docs/REALTIME-RECOVERY-AUDIT.md。
- 隔离清单（用户提供，待核验本体）：D:/Wu/_delivery/Dustless-20261216-0919-lock-resolved-manifest.json，297 files，SHA-256 039c651ac921a891a489f8f2aa680fc1af885e6da37ef626bcafbb92771d72f9。
- Cargo.lock 哈希（用户提供，待核验对应路径和版本）：native/Cargo.lock 早期版 7a39ba39cf959b0fdba826f5a0435b4492c8a0e587aec6e2e7c33bc8cd6973d3；隔离锁更新版 c2c408942aca90abc6ef0496be0fff08ee2d5a5f0af1fba3d7485cf40f7359c2。
- 构建事件（用户提供，待核验原始收据/日志）：Cargo PID 15816 于 2026-12-16 09:12:27.743–09:13:06.852 +08 退出码 101；--locked 阻止锁文件变化。PID 17912 离线生成锁文件，退出码 0。约 09:23 后 Release 构建因 physical_memory_stop_signal 停止，产品 EXE 未产出。终态证据目录 D:/Wu/_delivery/supervised-20261216T012253335Z-3c5ed1edf9c6478fb87278164b6e036f。10:01 Cargo/rustc=0（字段待核验）。
- 旧 EXE SHA-256 67cd55ecd9357bb612887d009da72499a65fe84df0789b68c04ebf07c24681fc 属旧提交 fe7fe6ae，不代表新快照产物。来源：用户提供，待核验。
- 待归档证据范围：docs/CLEANUP-SPEED.md、NDJSON 原始数据、receipt、manifest、logs、Cargo metadata；Cargo.toml 与 Cargo.lock 各版哈希；target/release/build、deps、fingerprints、incremental 的可核实状态；Cargo/rustc 版本、profile/features/argv/stdout/stderr/exit；resource-stop 收据、证据路径及哈希。只写直接读到的内容，缺项标未核实。

## 对话来源目录

以下线程由用户指定。需逐线程读取，记录 turn ID、北京时间、来源级别。当前只读取了 01a27047 的开头和部分轮次。

- 01a27047-dbc0-7673-9032-faf17e1918ce：历史交接，用户提供交接日期为 2026-12-13/14；已见早期可还原优先、上下文分离规则及部分项目事实。精确 turn 归属和完整时间待补。
- 01a2737c-147f-7d03-9ea4-cd6992a641e7：待读取。
- 01a2746b-b00e-7360-81c9-d4e1e1f23ad8：待读取。
- 01a2796a-ee66-72d3-84eb-f79928030726：待读取。
- 01a27a1d-a212-7121-b054-e6025bff525f：待读取。
- 01a27c88-cfd8-7c10-8221-4c0a51ac1da1：必须保留的愿景线程；本次用户提供的最终排序优先于更早的愿景表述。

## 来源与执行约束

用户本次指令所列历史细节按“用户明确提供，待原始收据核实”记录，不伪称独立验证。消息时间转换为 Asia/Shanghai；工具无法可靠提供时标未核实。本轮不构建、测试、运行 GUI、清理业务数据、删除对话、push，不管理分支或工作区。只读核实，并且只写本文件。


## 对话覆盖与可追溯索引

本轮实际读取到以下来源。时间为北京时间 UTC+08:00，由工具 epoch 转换。代表性 turn 不意味着逐条复述了线程全部历史；对话内容按“对话原文”级证据处理，文件收据、清单和哈希仅在直接读取后列为直接核验。

| 来源 thread ID | 代表性 turn ID / 北京时间 | 已核实的相关内容 |
|---|---|---|
| 01a27047-dbc0-7673-9032-faf17e1918ce | 01a272e1-be74-7202-9d2a-8ff52a27b268；2026-12-14 12:48:46 起 | 早期交接明确“可还原优先”、ctx=bin/perm 不可并表及测量纪律。交接正文是对话原文，旧仓库状态不代表当前重新检查。 |
| 01a2737c-147f-7d03-9ea4-cd6992a641e7 | 01a27468-2cd0-7063-a550-d0e8c76e1c93；2026-12-14 19:55:14–19:57:11 | 用户指出规则库难懂、界面拥挤及卡顿；交接提示词汇总 UI、构建和架构欠账。01a27460-27d6-7002-96f4-3fcd085511aa 还记载全面重组和 Release 未闭环。 |
| 01a2746b-b00e-7360-81c9-d4e1e1f23ad8 | 01a27510-c806-7c41-8367-517b1778e249；2026-12-14 22:59:25–23:32:32 | 用户要求停止当前推进、将卡顿交给下个 AI；当轮明确卡顿未解决，按应用分组不等于流畅验收。测试数量和旧 exe 均只作为历史对话快照。 |
| 01a2796a-ee66-72d3-84eb-f79928030726 | 01a2796b-2b55-7cc2-bb1f-133ca3f323c5；2026-12-15 19:16:36–20:00:17 | 搬迁/恢复补丁报告为 4 项定向验证通过；Release 和界面验收当时未完成。不是本轮运行结果。 |
| 01a27a1d-a212-7121-b054-e6025bff525f | 01a27caf-17b1-7bc1-bd84-07093ae4e838；2026-12-16 10:29:39–10:44:47 | 总调度总结隔离构建停机、manifest、主仓 HEAD/dirty 与旧 exe 来源。manifest、收据和哈希已本轮直接核验；Git 状态没有本轮有效复核。 |
| 01a27c88-cfd8-7c10-8221-4c0a51ac1da1 | 01a27cbc-adbf-7512-a1d2-fd795a959b55；2026-12-16 10:44:29 起；另见 01a27cae-aa1b-7831-bcef-d612325d36d7 约 10:29 | 愿景沿革和总调度指令来源。线程记录最初可还原优先，后续按用户更正采用性能优先。当前委派消息给出 2026-12-16 11:07 +08 的截止/优先级更新；该消息的 turn ID 未在读取结果单独回显。此愿景线程必须保留。 |

## 本轮直接核验的交付与构建证据

| 项目 | 观察结果 | 证据等级和限制 |
|---|---|---|
| 隔离 manifest | D:\Wu\_delivery\Dustless-20261216-0919-lock-resolved-manifest.json；297 项；SHA-256 039c651ac921a891a489f8f2aa680fc1af885e6da37ef626bcafbb92771d72f9。 | 本轮直接读 JSON 并计算哈希，值与用户提供一致。清单不等于当前 Git 状态。 |
| 主仓 Cargo.lock | D:\Wu\OmniSweep\native\Cargo.lock，165,299 bytes；SHA-256 7a39ba39cf959b0fdba826f5a0435b4492c8a0e587aec6e2e7c33bc8cd6973d3。 | 本轮直接核验，匹配早期版哈希。 |
| 隔离 Cargo.lock | D:\Wu\_delivery\Dustless-20261216-0040\native\Cargo.lock，80,012 bytes；SHA-256 c2c408942aca90abc6ef0496be0fff08ee2d5a5f0af1fba3d7485cf40f7359c2。 | 本轮直接核验，匹配锁更新版。收据目录 Cargo.lock.snapshot 同为 80,012 bytes，但其独立哈希未记。 |
| 隔离 Cargo.toml | D:\Wu\_delivery\Dustless-20261216-0040\native\Cargo.toml，438 bytes；SHA-256 ab8df274851da2773d6dca2cf290ce10c05c61cd06ad6d61d5b31156f7dd4707。 | 直接核验。包 omnisweep-native 0.24.0，edition 2021；release profile: opt-level=3、LTO、strip、codegen-units=1、panic=abort。 |
| Cargo metadata | 只读命令 cargo metadata --no-deps --format-version 1 --offline --locked，退出码 0；package 0.24.0、bin target omnisweep-native、Slint 1.16.1。 | 本轮直接运行 metadata，未执行 build/test。metadata 默认 target_directory 是源目录 native/target，不代表 Release 实际 target。 |
| 当前工具版本 | cargo 1.100.1 (3acc79c0c 2026-11-05)；rustc 1.100.1 (20ddd0171 2026-11-25)。 | 本轮当前环境直接读取；监督器启动时版本是否完全相同未从收据确认。 |
| 09:22 Release 监督器 | D:\Wu\_delivery\Dustless-evidence\supervised-20261216T012253335Z-3c5ed1edf9c6478fb87278164b6e036f；北京时间 09:22:58.804–09:24:06.162。physical_memory_stop_signal；launcher exit 124；Cargo raw exit null；supervisor exit 1；wrapper manifest 不存在；wrapper stdout/stderr 均 0 bytes；owned process stopped=true；candidate_launched=false；gui_validated=false。 | supervisor-manifest.json SHA-256 76132bff745fada1c2083badd2a853a82c00eef3afea7bb0080623e4d853755f；resources.ndjson SHA-256 f13338b51f442916792105d811b1ecbd7cc55f1718be987730afa32f7d163238。physical free 从约 3.064 GiB 降至 1.933 GiB。launcher 的 124 不可误写成 Cargo raw exit。 |
| 09:51 Release 重试 | D:\Wu\_delivery\Dustless-evidence\supervised-20261216T015141386Z-a877fcb0b25a456091a4fc2ed2aaa647；北京时间 09:51:47.116–09:52:28.714；同样 physical_memory_stop_signal、launcher 124、Cargo raw null、supervisor exit 1、无 wrapper manifest、candidate/gui=false、owned process stopped=true。 | supervisor-manifest.json SHA-256 edb7a4fc99d16b0dfd602bbfcd0f8ef86cd726ad0f85859348939b95c59f6295；resources.ndjson SHA-256 6da4f889a5bebc86651147ac275330814d59b82e1661c6a07178f7ebc4dc93ab。physical free 约 2.979→1.925 GiB。 |
| 两次收据源状态 | 两个 manifest 均写 source_stable=true、lock_recovery_status=unchanged、lock_restored=true。 | 收据字段直接核验，不代表编译成功。 |
| Release target | E:\_build\tgt-rel-dustless-0040\release 存在 build、examples、incremental 和 Cargo lock/cache 标记；release/build 有 311 个直接条目；incremental 为空。omnisweep-native.exe 与 Dustless.exe 均未找到。 | 目录直接核验；deps/.fingerprint 独立状态未核实。没有产品 exe。 |
| 旧 EXE | SHA-256 67cd55ecd9357bb612887d009da72499a65fe84df0789b68c04ebf07c24681fc 对应旧提交 fe7fe6ae…，不是 0762a53… 快照构建凭证。 | 01a27a1d 历史候选核查报告含来源对照；本轮未重新读取 exe 本体。 |

## 性能论文与 NDJSON 原始证据

本轮只读读取 D:\Wu\OmniSweep\docs\CLEANUP-SPEED.md 与 native\testlogs。论文 178,027 bytes；本轮未算论文 SHA-256。testlogs 共有 20 个 NDJSON。bench-disk-1213-report.md 自述 2026-12-13、debug、工作树 HEAD 5d73180，并在 2026-12-14 更正执行上下文；这些历史值不自动代表 2026-12-16 Release 快照。

- bench-e1-1213.ndjson：7 行，ctx=perm。报告给出的五次 sys_ms 为 944.573/997.508/1011.373/1057.061/1110.931，中位 1011.373 ms、极差 16.4%，未达 15% 判据；每轮 bin_delta=0。测试缺少“填满后删除”环节，不能证明产品进桶路径。
- bench-a2-1213.ndjson：14 行，ctx=perm。报告记整目录 recycle 三轮中位 1906.93 ms、逐件 unlink 中位 4583.71 ms；批间极差大。它不是当前产品版本运行。
- bench-b4-1213.ndjson：6 行，ctx=perm；4 MB 分块中位 330.6 ms、64 KB 中位 1079.7 ms，3.27×。bench-c3-1213.ndjson：3 行，ctx=perm；约 39 MB E→C 同一物理 NVMe 跨卷，端到端中位 668.3 ms，不是跨物理盘。
- bench-g1-cur-1213.ndjson：3 行，ctx=perm；debug copy/clean4000/scan 峰值 9.63/10.33/15.39 MB；旧版对照未运行。
- bench-tax-1213-A/B/C/D.ndjson：84/56/12/10 行，ctx=bin。报告列读属性 0.260、开关句柄 0.600、写$I 1.815、跨目录改名 2.974 ms；共享句柄使原语耗时不能简单相加。参考删除中位 3.582 ms，不能把 5.389 ms 的分项和当实测总成本。A 有写回污染，C 的 r5 与编译冲突作废等限制见原报告。
- context-probe-2026-12-14-ctx-perm.ndjson：一行，40 件、53.5708 ms、1.33927 ms/件、bin_delta=0、ctx=perm。
- probe-ctx-bin-2026-12-14.ndjson：一行，40 件、157.1298 ms、3.928245 ms/件、bin_delta=+80、ctx=bin。报告还记当前 PowerShell/独立进程/CMD 启动 PowerShell 三次探针均 +80。它们是不同运行数据，不得跨日换算。
- product-recycle-2026-12-14-5d5057dbe2884589a66376df9a7d7543.ndjson：5 行，ctx=perm；首条 40 件 probe 的 bin_delta=0。只代表记录上下文，不证明文件已可还原。
- product-progress-2026-12-14.ndjson：238 行、884,454 bytes；本轮只盘点行数/大小，没有完整审阅事件语义。其他 product-recycle 文件行内出现 unknown/perm 标签，不能因文件名直接假设每行 ctx。

原始报告已撤回“本机 DeleteFileW 一律不进桶”“A2 判据分母不存在”“G3 桶斜率结构性 N/A”等泛化结论：它们只适用于特定 ctx=perm；其他上下文同 API 可测得 bin_delta=+80。ctx 是执行上下文标签，不是 API 属性。主论文 CLEANUP-SPEED.md 约 §6.4.1/系统因素仍有旧段落，把拦截解释为唯一机器差异、并称 t_s 已含$I成本；这和后续 ctx 修正证据尚未统一。不可把旧句当作已完成复核。

原始文件目录清单：bench-a2-1213.ndjson、bench-b3-1213.ndjson、bench-b4-1213.ndjson、bench-c3-1213.ndjson、bench-e1-1213.ndjson、bench-g1-cur-1213.ndjson、bench-g3-1213.ndjson、bench-tax-1213-A.ndjson、bench-tax-1213-B.ndjson、bench-tax-1213-C.ndjson、bench-tax-1213-D.ndjson、context-probe-2026-12-14-ctx-perm.ndjson、probe-ctx-bin-2026-12-14.ndjson、probe-ctx-bin-2026-12-14-cmd.ndjson、probe-ctx-bin-2026-12-14-process.ndjson、product-recycle-2026-12-14-5d5057dbe2884589a66376df9a7d7543.ndjson、product-recycle-2026-12-14-com01-ctx-perm.ndjson、product-recycle-2026-12-14-com02-ctx-perm.ndjson、product-recycle-2026-12-14-com03-ctx-perm.ndjson、product-progress-2026-12-14.ndjson。除上文点名者外，逐行语义和全部 NDJSON SHA-256 未完整核验。

## 尚未证实/未完成

- PID 15816（2026-12-16 09:12:27.743–09:13:06.852 +08、exit 101、--locked 阻止 lock 变化）及 PID 17912（离线生成 lock、exit 0）目前来自用户提供；已读取的两个 Release supervisor manifest 不含其逐命令 receipt，相关 Cargo stdout/stderr 和原始启动日志尚未读取。
- 用户提到 10:01 Cargo/rustc=0，目前没有找到对应 receipt，标未核实，不能解释为 Release 成功。
- 尚缺主仓 Cargo.toml 哈希、全部中间 Cargo.toml/Cargo.lock 版本哈希、两份 supervisor 目录所有文件哈希、收据内每次 argv/stdout/stderr/features/profile、build 子目录哈希、deps/.fingerprint 详细状态。已记录隔离清单、两份锁、隔离 Cargo.toml 和两组 supervisor manifest/resources 哈希。
- 主仓 HEAD 0762a53cfef4413bf576e465262536d71d1aac58 及 dirty docs/REALTIME-RECOVERY-AUDIT.md 是 01a27a1d 的线程报告；本轮 Git 命令没有取得可读结果，故未独立核实。其他 worktree dirty 项同样仅作为那份报告内容保存。
- 两次隔离 Release 均未产出产品 exe，GUI 未验收；旧 exe 不替代新快照。论文和 NDJSON 是历史测量记录，不代表新快照重跑。
- 本轮没有构建、测试、运行 GUI、清理业务数据、删除对话、push 或管理分支/工作区。唯一写入路径为 E:\My_New\Dustless\PROJECT-ARCHIVE.md。


## 追加的六条核心对话索引（2026-12-16 11:24 节点）

以下事实依据本次委派提供的原线程摘要整理，保留来源 ID；尚未由档案写入者逐条重新读取原线程，按“委派摘要/待原线程复核”级别记录。

| 来源 thread ID | 代表 turn ID | 核心事实 |
|---|---|---|
| 01a272f0-ecf2-7273-bf76-18b7ca9ba1c0 | 01a27378-eec6-7b83-840b-6b016b6fd15b | 全面工程重组与详细续接；独有安全事实：ctx=perm 烟测被回收安全回调拒绝且源夹具仍在，目录事务和真实恢复尚未验证；此前 tests/build 仅属历史结果。 |
| 01a27530-50a0-7202-b5a2-cfa093263d9b | 01a27a16-5aca-7533-adc1-b9ab2138296a | 协调交付报告：A4 d320c350…是静态 UI；A2 b47edd4…测试未运行；A3 abf2a3b…有未提交改动；Release/GUI 未验收。 |
| 01a27918-e76b-7972-9b73-0cd619f6a9dd | 01a27a09-36d5-70b2-a85e-cfd82908e008 | A4 提交 d320c350d0f0793b645e1c637963566ef9055c3b，只调整两份 Slint 文件的静态 UI 尺寸；未编译、未渲染验收。 |
| 01a27916-5d25-76c2-afc4-6757c511c124 | 01a27982-a051-7960-b9f8-347a6e1e05b5 | A1 分支 3380fcbc965fc074d37ea982f51a8aa9389dd14b 新增 UI-ready 检查脚本；13 个临时 fixture 通过、未启动 GUI；未跟踪 capture 脚本需保留。 |
| 01a27918-2c5a-7ed0-87c9-92d6eb5570ce | 01a27974-9f57-7411-a540-033cba007ea9 | A2 事务回滚安全：freeze 3bd83416a0b936587ed9c4726a9455a4c27ea1e7、后续 b47edd420541c7539e5efe6d7ef092185bdaa5f1；首轮 2 项测试过，编译 24m16s、测试 3.74s；最终补丁/组合未运行。对应工作树的准确 dirty 文件与哈希未在委派摘要中列出，待补。 |
| 01a27918-7d29-7be1-bb2d-89b6e86aa07c | 01a27918-ada5-7640-940d-c2cdbee31141 | A3 提交 abf2a3b 且有未提交 followup；隔离策略/Undo 的 15+10 项临时测试回执通过；完整 Tauri crate 因离线缺 tauri 索引未验证；manifest 记录错误风险待修。followup 的准确 dirty 文件/hash 未在摘要中提供，待补。 |

当前档案共索引 **12 个来源 thread ID**：原先 5 个历史线程、以上追加 6 个核心线程、以及必须保留的愿景线程 01a27c88-cfd8-7c10-8221-4c0a51ac1da1。除愿景线程外，11 个历史来源的核心摘要现均已落入本档案，可供主线程逐条评估删除；若需要完整保留 A2/A3 工作树 dirty 文件名与哈希，应先从对应工作树补入本档案。愿景线程不可删除。
