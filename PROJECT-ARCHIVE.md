# Dustless / OmniSweep 核心交接档案

日期：2026-12-16（北京时间）。范围仅 Dustless/OmniSweep。证据优先级：直接读取的收据、清单、哈希；owner复制核验与主线程真实工具回执；旧对话/用户交接/旧文档仅为历史陈述。未核验项明确标示。唯一归档文件。

## 目标与当前结论

最终愿景（愿景线程 01a27c88-cfd8-7c10-8221-4c0a51ac1da1 后续更正）：1 复制粘贴、删除、删除回收站、扫盘速度同类第一（“缝合怪”）；2 UI 优美；3 数据搬运迁移；4 可还原。早期“可还原优先、默认 Recycle Bin、反对默认永久删除”保留为沿革，优先级已明确调整。工程方向 Windows、Rust+Slint 单 EXE；旧边界反对为速度牺牲可见性、逐文件确认、批量搬迁、覆盖桌面原件、修改官方 EXE、改仓库名或换 WPF。

当前没有已证明可启动并经运行验收的快照 EXE。Release 构建分别 Cargo exit 101 与资源停机；旧 EXE 不是新快照凭证。性能、真实恢复、UI/GUI、完整产品验收均未完成。外部源删除为 0：自动审批以 blocked by policy 拒绝删除 E:/tmp-work/Dustless 和 D:/Wu/_delivery 17 项；不能说只留 E 盘。

## 代码、分支与整合

主线程报告主仓 D:/Wu/OmniSweep HEAD 0762a53cfef4413bf576e465262536d71d1aac58，dirty docs/REALTIME-RECOVERY-AUDIT.md；本 writer 未成功独立复核当前 Git 状态。E:/My_New/Dustless 为证据归档仓，archive branch codex/dustless-archive。此前归档提交 6b038b37394f248acc8afde8b43ee42e1a624920 基于 0762a53、当时仅含 17,580-byte PROJECT-ARCHIVE.md。主线程真实 push exit 0，origin 与 gitee tracking refs 当时指向该提交；旧 connection reset 已被成功结果取代。此档之后有更新，需主线程再提交/推送 archive branch；不可推 consolidated branch/receipt。

Consolidation receipt：E:/My_New/Dustless/recovery/archive-helpers/branch-consolidation-receipt.json，3,325 bytes，SHA256 5C7DB9771060DA21F1FC9BA7557C03ED4C82AFC1C3FD3C363A42DB2FDBFC4611；writer直接读取。记录时间 2026-12-16 12:39:36 +08，merge-tree 后 commit-tree/update-ref，非 build/test。先有主线+ui-polish历史提交 deb489f5db57df9e8caec5faca6f2453c63cd4c2，父为主线0762a53与ui-polish 3380fcbc965fc074d37ea982f51a8aa9389dd14b，tree与主线相同（重复实现已集成）。后续整合明细：

| source | consolidated结果 | 冲突选择/差异 |
|---|---|---|
| IO source b47edd420541c7539e5efe6d7ef092185bdaa5f1 | 9596bde1e419b198f86a1ec8ef93b4acb5f484fa，tree e37276f3735e1f1b609dc656ac2684772d85def7 | native/src/move_engine2/known_txn.rs 选 theirs，49行第三方pointer rollback测试 |
| audit source d320c350d0f0793b645e1c637963566ef9055c3b | 58d5afe97d1a28408882ef2b6fe92522454f6bff，tree 8735f596e7c06cd318fb412528086beabe66ca60 | docs/REALTIME-RECOVERY-AUDIT.md 选 ours；home/theme UI相对上步 +38/-11。纠正“UI已在主线”的旧说法：receipt显示此步确有差异 |
| scan-recycle source abf2a3b56402c86a64c71f0d2e7c3ad66f28a95f | HEAD 0d4b6bd5422e8b72e9b050ff17af4e7b293bfccb，tree不变 | advanced.rs、recycle.rs选ours；delta空 |

receipt列出的11个source refs（io-performance、realtime-audit、restructure、result-fix、scan-recycle、ui-finish、ui-polish、feat/engine-v24、feat/health-move、feat/ui-v24、main）ancestor均true。它只证祖先关系，不证所有分支实现或冲突语义完整合入。productBuildTestRun=false，dirtyPreservedIn=repository/manifest.json，checkout=codex/dustless-archive；receipt工作状态快照含 PROJECT-ARCHIVE D/?? 与 known_txn.rs、home.slint、theme.slint 的 MM。finalDelta为这3个产品文件 +87/-11。不能称当时工作区未变或当前clean；writer未操作Git状态。11个本地分支/tags已fetch为主线程报告。

## 可复用证据与路径索引

| 产物 | 路径、内容、校验 |
|---|---|
| 性能说明/任务文档 | 正本 D:/Wu/OmniSweep/docs/CLEANUP-SPEED.md（178,027 bytes），另有 docs/TASKS.md、HANDOFF.md；E:/My_New/Dustless/docs 为归档工作副本入口。文件SHA未提供或未计算。 |
| 原始 bench | D:/Wu/OmniSweep/native/testlogs；E盘工作副本 E:/My_New/Dustless/native/testlogs。原始NDJSON SHA未完整核验，未提供者 not recorded。 |
| 全Git bundle | E:/My_New/Dustless/repository/git/omnisweep.bundle，39,911,723 bytes，SHA C1D0BA1F0D936F5ABB4D7BA82A34C699FE7FA4D0DCDE0DD0612803D58BB6FDF0；manifest报告50 refs、8个额外worktree HEAD可达。 heads.tsv、show-ref.txt、worktree-list.txt同目录。 |
| dirty副本/patch | E:/My_New/Dustless/repository/manifest.json（13,643B，2026-12-16 11:46:26.687+08）、repository/dirty-files、repository/git、repository/sha256.tsv。10项dirty文件均逐项复制核对，source/copy SHA相同；表见下。 |
| build-evidence | E:/My_New/Dustless/build-evidence，65,888 files / 26,041,198,636 bytes，源/副本哈希全匹配、缺失/不匹配0。SHA256-manifest.csv 16,577,340B，SHA A0112D5EE9644DADFD744841EF991DC49EFFE3C91C38984E9F9D5B52FF20ADFA。含tgt-dbg/tgt-rel/tgt-wt/tgt-ui-round、build/test logs、UI截图；D盘源保留。 |
| ignored-source | E:/My_New/Dustless/repository/ignored-source，4,871 files / 3,576,504,600B，含release、fonts-src、targets、dist、schema、tmp patch、ignored证据；tree SHA 0E2B4B5C7F6DEB73C612ABF58CE4BA6A71238CDD4D7663651780C903BF64C864。copy-manifest.json 2,945,818B SHA 2923411426774640E7F19D29A21B89498D4B9EF2B79924B8CFDB5E2AC94C3958；preservation-summary.json 1,197B SHA B043E0B4628DC96757CDFFC1E076DA6797B8B51F27B7BF5C2B8D9F6B4AE61959。49 tracked项：24相同不复制、25不同/checkout缺失已保留。 |
| resource-stop target | E:/My_New/Dustless/repository/resource-stop-target，65 files / 13,505,244B / 2,143 dirs，源E:/_build/tgt-rel-dustless-0040，逐文件一致。tree SHA 3B1F59184BA88A66E0DDF79860968FB584A756184C74764DC2AF2AEE785B0CA8；copy-manifest 16,239B SHA C3AD74B88E0406DF4CAE0358D25EC55E7658446325908402956BEDD4412018B6。 |
| delivery与锁/launcher证据 | E:/My_New/Dustless/evidence/delivery：17根项、486文件、18,875,903B，delivery-sha256-manifest.json SHA 680F7F14022471EEDE96DD2CD98F7E954483F1D664C8C5916EAB047AAAC9A456。包含隔离source、Dustless-evidence、launcher replacement、lock lease/resolve、source snapshots。D:/Wu/_delivery源项未删。 |
| 锁解析快照manifest | D:/Wu/_delivery/Dustless-20261216-0919-lock-resolved-manifest.json；E盘副本在 evidence/delivery 同名文件。297 files，SHA 039c651ac921a891a489f8f2aa680fc1af885e6da37ef626bcafbb92771d72f9；不等于当前Git状态。 |
| 临时数据/助手脚本 | recovery/temp-work/Dustless 2 CSV/596B；recovery/temp-matches 11 files/11,435B。recovery/archive-helpers：两脚本共11,771B，helper-copy-manifest-20261216T040929491Z.json SHA 30cb5d43ba4ddedd441cd42fa4693b8f4f6a73c55adc1d2c40d7b5708878c0b4。 |

dirty清单完整源路径、worktree HEAD、patch与hash见 E:/My_New/Dustless/repository/manifest.json。摘要表：

| 工作树 | 路径 | SHA256 |
|---|---|---|
| 01_Wu_OmniSweep / 0762a53 | docs/REALTIME-RECOVERY-AUDIT.md | 40D40B8E83C757C391A697FC4341D39E692C01899E45D7EE49DB1FA067190EFA |
| 03_8f2d_OmniSweep | 由manifest.json逐项索引 | source/copy逐项相同 |
| 06_d588_OmniSweep | 由manifest.json逐项索引 | source/copy逐项相同 |
| 07_dustless-result-fix_OmniSweep | 由manifest.json逐项索引 | source/copy逐项相同 |
| 08_dustless-ui-finish_OmniSweep | 由manifest.json逐项索引 | source/copy逐项相同 |
| 09__wt_head | 由manifest.json逐项索引 | source/copy逐项相同 |

delivery目录另有 Dustless-20261216-0040/native Cargo.toml、Cargo.lock 和各次source snapshot，完整文件详见delivery manifest。build-evidence旧release入口 E:/My_New/Dustless/build-evidence/omnisweep-release-20261215/omnisweep-native.exe（19,456,000B）；旧hash 67cd55ecd9357bb612887d009da72499a65fe84df0789b68c04ebf07c24681fc 属提交fe7fe6ae，不代表当前快照。

## Cargo hash与关键构建收据

| 文件 | bytes | SHA256 |
|---|---:|---|
| 主仓与隔离版 native/Cargo.toml | 各438 | AB8DF274851DA2773D6DCA2CF290CE10C05C61CD06AD6D61D5B31156F7DD4707 |
| 主仓 native/Cargo.lock早期版 | 165,299 | 7A39BA39CF959B0FDBA8265F1A0435B4492C8A0E587AEC6E2E7C33BC8CD6973D |
| 隔离锁更新版 native/Cargo.lock | 80,012 | C2C408942ACA90ABC6EF0496BE0FFF08EE2D5A5F0AF1FBA3D7485CF40F7359C2 |

更正：锁哈希以上值由本轮只读Get-FileHash核验；早期转录有63位错误，以上为准确64位值。隔离Cargo.toml包名omnisweep-native 0.24.0/edition2021；release opt-level3、LTO、strip、codegen-units1、panic=abort。receipt使用Rust工具路径 toolchain 1.100.1 MSVC；精确cargo/rustc -V、全部features、每个中间锁版本hash和完整metadata未核实。旧交接称offline Cargo、145既有warnings、debug增量30秒–2分钟/release full约16分钟，仅为旧陈述/估时。

证据原根 D:/Wu/_delivery/Dustless-evidence；副本根 E:/My_New/Dustless/evidence/delivery/Dustless-evidence。必须保留该根路径中的Dustless-evidence层级。

| 时间/尝试 | 收据路径和结果 |
|---|---|
| 09:12:27.743–09:13:06.852，PID15816 | supervised-20261216T011139706Z-fe6ac09629b24435ba47d27a559083ca/supervisor-manifest.json直接读取：cargo build --release --offline --locked --jobs 1，manifest D:/Wu/_delivery/Dustless-20261216-0040/native/Cargo.toml，config D:/Wu/_build/dustless-local-sources.toml；Cargo raw101，wrapper/launcher1，supervisor1，child_failed，owned stopped。release stdout/stderr路径在wrapper-evidence/20261216T011223539Z-Release-d12ec3bac1664712b188b43719c51dbd/release.stdout.log与release.stderr.log；未逐字读流。主线程报告--locked阻止lock变化。 |
| PID17912 | 离线生成Cargo.lock，主线程报告exit0；精确argv/stdout/stderr/时间receipt未核验，不是产品build成功。 |
| 09:22:58–09:24:06 Release停机 | supervised-20261216T012253335Z-3c5ed1edf9c6478fb87278164b6e036f：physical_memory_stop_signal；launcher124、Cargo raw null、supervisor1、wrapper manifest缺失、wrapper stdout/stderr 0B、candidate_launched=false、gui_validated=false、owned stopped=true；physical free约3.064→1.933GiB。manifest SHA 76132bff745fada1c2083badd2a853a82c00eef3afea7bb0080623e4d853755f；resources.ndjson SHA f13338b51f442916792105d811b1ecbd7cc55f1718be987730afa32f7d163238。 |
| 09:51:47–09:52:28重试 | supervised-20261216T015141386Z-a877fcb0b25a456091a4fc2ed2aaa647：同physical memory stop；launcher124、Cargo raw null、supervisor1、无wrapper manifest、stdout/stderr 0B、candidate/gui=false、owned stopped=true；physical free约2.979→1.925GiB。manifest SHA edb7a4fc99d16b0dfd602bbfcd0f8ef86cd726ad0f85859348939b95c59f6295；resources.ndjson SHA 6da4f889a5bebc86651147ac275330814d59b82e1661c6a07178f7ebc4dc93ab。 |

两份资源停机receipt均source_stable=true、lock_recovery_status=unchanged、lock_restored=true；不代表build成功。launcher124不能误写为Cargo exit124。native build不含Tauri/React，thresholds_proven_safe=false。10:01 Cargo/rustc计数0为主线程时点报告。target E:/_build/tgt-rel-dustless-0040/release有build/examples、build直接条目311、incremental空；deps/.fingerprint详况未核实；未找到omnisweep-native.exe或Dustless.exe。旧交接声称12/14 01:00编译exit0但无本线程收据。

## 性能口径、历史结果和验证范围

论文正本D:/Wu/OmniSweep/docs/CLEANUP-SPEED.md；报告native/testlogs/bench-disk-1213-report.md自述12/13、debug、HEAD5d73180，12/14修正ctx。均属历史数据，不是12/16快照重测。每轮记录ctx/build profile/盘况；字段per_item_ms/bin_delta/sys_ms/ok，sys_ms/ok复算误差≤1%；未跑需复现命令，禁止造数或跨日比较。资源目标峰值≤64MB且≤1.5x、CPU≤30%、保留开关，当前未证明。

- 同remove_file/[IO.File]::Delete的Recycle改道依进程ctx：ctx=bin每件Recycle Bin +2，ctx=perm binΔ0；不得跨ctx合表换算。旧报告“本ctx没改道”被历史40件探针推翻：binΔ+80、4.891ms/件、free -1.8MB；非本writer重跑。
- E1 0.264ms/件、轮次944.6/997.5/1011.4/1057.1/1110.9ms、中位1011.4、range16.4%，实际perm，≤15%未过须重测。A2 unlink0.229ms、posix0.275ms也为perm，不是产品进桶路径；撤回G3桶斜率结构性N/A。
- X1 4000×1KB×5轮：属性0.260、handle open/close0.600、写$I(548B)1.815、cross-dir rename2.974、进桶删除3.582ms。组件合计5.389高于实测删除；句柄共享不可串行相加；$I约51%、rename约83%。自建桶5.729ms（贵26%、range1.37）；加durable $I及MOVEFILE_WRITE_THROUGH为7.120ms（贵57%、range1.18 vs1.95，换稳定）。
- B4 4MB chunks331ms/889MBps，64KB 1080ms/275–386MBps，3.27×。C3 E→C同NVMe跨卷39MB中位668ms，非跨盘。B3 cold/hot0.87–1.07，没拿到真冷读。G1新版debug峰值copy9.63MB、clean4000 10.33、scan15.39；旧98054b8未跑。
- A2整目录20k各3轮：recycle1907ms、posix6795、legacy7306；recycle binΔ+2（整目录一次入桶）。G3 occupancy0/1k/4k/8k/16k为0.215/0.257/0.263/0.220/0.295ms/件；0→4k +0.048ms(+22.3%)，非单调，不能称可靠拐点。
- 20个NDJSON位于D:/Wu/OmniSweep/native/testlogs：bench-a2/b3/b4/c3/e1/g1-cur/g3-1213；bench-tax-1213-A/B/C/D（A污染仅噪声、C r5与编译冲突作废）；context-probe-2026-12-14-ctx-perm；probe-ctx-bin-2026-12-14、-cmd、-process；product-recycle-2026-12-14-5d5057dbe2884589a66376df9a7d7543；product-recycle-2026-12-14-com01/02/03-ctx-perm；product-progress-2026-12-14。NDJSON哈希未完整核实，旧对话没提供者标not recorded。
- com03 ctx=perm烟测被回收安全回调拒绝（HRESULT 0x80004004、binΔ0、restore_verified=false），源夹具备份仍在；真实入桶/恢复/hash闭环未完成。progress定向单测exit0；全量cargo test因缺accesskit缓存中止；6000项progress烟测exit124、成功0，不能校准ETA。
- A1 3380fcb…UI-ready脚本13临时fixtures通过，未启动GUI；capture脚本应保留。A4 d320c350…仅两Slint静态尺寸调整，未编译/渲染。A2 freeze3bd83416a0b936587ed9c4726a9455a4c27ea1e7→b47edd4…首轮两测试通过（编译24m16s/测试3.74s），最终组合未跑。A3 abf2a3b…策略15+Undo10项临时测试通过，完整Tauri因离线缺tauri索引未验证；dirty followup和manifest错误风险待修。皆是局部历史验证。

## 未完成项

- 先选择准确快照、dirty版本与锁，再获得可启动当前EXE，完成Release/GUI与完整验收；无运行时UI/流畅结论。
- 性能重测：T1确认ctx并更正文档；T2同夹具2–3GB填充、settle60s、E1五轮range≤15%且每轮binΔ+2；T3同日同负载同N两ctx各5轮估恢复税；T4逐件send_to_bin、G1旧版、真冷读、G3≥100k桶斜率。
- 事务回滚、真实恢复、失败中止、源完整性/hash闭环；冲突版本及dirty followup语义未组合验证。11 refs ancestor不等于所有分支实现合并。
- P3五类tab、P5 NDJSON进度、P6滑动中位/区间/估算状态/阶段重置未齐；5k–10k长任务校准进度误差≤30%未做。UI美观/渲染/卡顿验收未完。
- 清空Recycle Bin（不可逆）、fltmc提权、关Defender、Everything/WizTree对照旧计划未授权/受阻未跑；外部源清理blocked。文件复制/对话删除不等于源清理完成。
- Cargo/rustc精确版本、全部features/argv/stdout/stderr、中间锁hash、metadata、deps/fingerprint状态仍有未知，勿猜。

## 已删除对话索引

确认23条delete_thread回执deleted:true（source=codex、hostId=local）：旧source 11 + helpers 11 + 新source 1。当前仅保留愿景thread与writer：01a27c88-cfd8-7c10-8221-4c0a51ac1da1、01a27cc7-1e8e-7462-85f8-17eab2957e2e。每个列出ID均deleted:true；其余对话删除回执由主线程逐条提供。删除对话不推断外部文件删除。

| source ID（deleted:true） | 代表turn/归档核心 |
|---|---|
| 01a27047-dbc0-7673-9032-faf17e1918ce | 早期工程交接、恢复与ctx规则 |
| 01a2737c-147f-7d03-9ea4-cd6992a641e7 | 规则库可读性、卡顿、工程重组与构建欠账 |
| 01a2746b-b00e-7360-81c9-d4e1e1f23ad8 | 停止推进；卡顿未解，分组不代表流畅验收 |
| 01a2796a-ee66-72d3-84eb-f79928030726 | 搬迁/恢复补丁历史验证；Release/UI未验收 |
| 01a27a1d-a212-7121-b054-e6025bff525f | HEAD/dirty、隔离交付、资源停机证据 |
| 01a272f0-ecf2-7273-bf76-18b7ca9ba1c0 | turn 01a27378-eec6-7b83-840b-6b016b6fd15b：ctx=perm回收烟测拒绝、源夹具在；目录事务/真实恢复待验证 |
| 01a27530-50a0-7202-b5a2-cfa093263d9b | turn 01a27a16-5aca-7533-adc1-b9ab2138296a：A4静态UI、A2未运行、A3 dirty、Release/GUI未验 |
| 01a27918-e76b-7972-9b73-0cd619f6a9dd | turn 01a27a09-36d5-70b2-a85e-cfd82908e008：A4 d320c350…两Slint，无编译渲染 |
| 01a27916-5d25-76c2-afc4-6757c511c124 | turn 01a27982-a051-7960-b9f8-347a6e1e05b5：A1 3380fcb…13 fixtures过、GUI未启、capture脚本保留 |
| 01a27918-2c5a-7ed0-87c9-92d6eb5570ce | turn 01a27974-9f57-7411-a540-033cba007ea9：A2首轮过、最终补丁组合未跑 |
| 01a27918-7d29-7be1-bb2d-89b6e86aa07c | turn 01a27918-ada5-7640-940d-c2cdbee31141：A3临时策略/Undo测试过，Tauri crate离线缺索引，manifest风险待修 |
| 01a27cc1-38ac-7dd1-bc8b-835bcc5cc469 | temp-work两CSV/596B核验；源删除被policy阻断 |
| 01a27cc1-2eec-7791-84ba-3dbecacd4b7c | delivery 486文件/18,875,903B及manifest |
| 01a27cc1-4b7e-7351-887c-861a76c2cb18 | build-evidence 65,888文件完整SHA核验 |
| 01a27cc1-4363-7451-87f4-fcaeee7d6a0c | repository ignored/resource-stop最终清单与hash |
| 01a27cc1-5464-7332-bcc0-f32dcabe3e6a | 辅助脚本及新增旧source完整5turn摘要 |
| 01a27cd7-6465-75d0-a929-af07f095f8b3 | 旧source安全失败、恢复/hash闭环未完成 |
| 01a27cd7-8664-7622-913a-aeaab532cbc5 | consolidation历史范围/冲突 |
| 01a27cd7-962d-7ad2-b6eb-29fc6f3e496e | A4旧source摘要覆盖；helper无独有final |
| 01a27cd7-7c8c-7332-ba3a-8a941588d90b | A1旧source摘要覆盖；helper无独有final |
| 01a27cd7-733b-7c43-a513-e735323dd964 | A2旧source摘要覆盖；helper无独有final |
| 01a27cd7-8e4b-72e2-8eb1-684859212287 | A3旧source摘要覆盖；helper无独有final |
| 01a27039-8b14-7bd1-9936-e090f0a009a9 | 2026-12-14 00:25:49–12:58:39，5turn，E:/tmp-work/Dustless；初始turn 01a27039-cd55-7ce2-8f02-1f05eb66153d，用户item 01a27039-ce59-7110-b267-df2821537998，Git raw exec-a3854f02-ce2d-4324-8b0b-7be6111c98cb，docs read exec-a8690e09-e025-4205-af73-aa7f65c27738。 |

新增旧source的其他turn：权限问答01a27044-24c7-76b3-895f-9aafaeb8859a，用户授权item01a27044-5375-7183-906c-3a972d73b746；CMD切会话turn01a27045-c68e-7332-ab3c-5d23afc01a0a；末条“告诉我吧”turn01a27047-5c86-73b3-a2fd-97b7de892f03。其历史Git输出：feat/ui-v24 HEAD404cf56、D:/Wu/_wt/head detached5d73180；9个modified为native/src/{clean,custom_paths,file_cleanup,main,progress,recycle,undo}.rs和native/ui/{shell,zidu}.slint，要求不得reset --hard。HANDOFF称clean与实测9个M冲突，属陈旧文档；旧短commit 76f8087/3cfc567/a037f1f/a204549/5d73180不是SHA256。旧Release v0.23.1未push陈述被后续真实push替代。

旧线程无build/test/probe/修改/提交。执行者遇D盘Git dubious ownership/SID mismatch后只读使用单次-c safe.directory；未获当时写入能力，T1未运行。Rust1.100.1 MSVC、offline Cargo、debug D:/Wu/_build/tgt-dbg、release tgt-rel、测量锁E:/DustlessTarget/.measuring及compile/measure互斥为交接约束；旧“12/14 01:00编译exit0”无receipt。LENOVO82NC/i5-11300H/15.8GB/Win10 19045、单NVMe三卷、当时时间点磁盘/CPU/bucket数量均属历史环境陈述，不是现状。CLEANUP-SPEED保持工程说明体裁。

## 紧急缓存清理实际结果（2026-12-16）

证据：writer直接读取 E:/My_New/Dustless/recovery/archive-helpers/cache-prune-batch1-receipt.json，2193 bytes，SHA256 B490F2A8953B1014A0D05896BD838F2B26E1CD61678E3BC50092DBA4B6188780。操作时间 2026-12-16T13:34:12.4268971+08:00（北京时间）。主线程先逐文件核对size+SHA256，再成功删除4个重复Rust产物，共389,789,915 bytes；保留每项同profile、同hash的对照副本。writer只追加档案，未执行清理。

| 已删除副本（绝对路径） | 保留对照（绝对路径） | bytes | 两副本SHA256 |
|---|---|---:|---|
| E:/My_New/Dustless/build-evidence/tgt-ui-round/release/build/windows/f08e6630d4b0efc7/out/libwindows-f08e6630d4b0efc7.rlib | E:/My_New/Dustless/build-evidence/tgt-rel/release/build/windows/f08e6630d4b0efc7/out/libwindows-f08e6630d4b0efc7.rlib | 104519536 | E41C6115006CE5CEDAF576CDCDEA26EDAAEDADCA9FDD6ADAD16E6AF58B00F156 |
| E:/My_New/Dustless/build-evidence/tgt-ui-round/release/build/windows/f08e6630d4b0efc7/out/libwindows-f08e6630d4b0efc7.rmeta | E:/My_New/Dustless/build-evidence/tgt-rel/release/build/windows/f08e6630d4b0efc7/out/libwindows-f08e6630d4b0efc7.rmeta | 100576905 | 826F995B18B428223B0E94DD1FBBAF768ECFE4C10BAD7D412F0D508770A79C02 |
| E:/My_New/Dustless/build-evidence/tgt-wt/debug/build/windows/f7b8253e51310c7e/out/libwindows-f7b8253e51310c7e.rlib | E:/My_New/Dustless/build-evidence/tgt-dbg/debug/build/windows/f7b8253e51310c7e/out/libwindows-f7b8253e51310c7e.rlib | 100386824 | 2C06B05F6A092BD8E6C67B98FCFC460148882EFA0F49014CF0BE0D44BB3E8E38 |
| E:/My_New/Dustless/build-evidence/tgt-wt/debug/build/windows/f7b8253e51310c7e/out/libwindows-f7b8253e51310c7e.rmeta | E:/My_New/Dustless/build-evidence/tgt-dbg/debug/build/windows/f7b8253e51310c7e/out/libwindows-f7b8253e51310c7e.rmeta | 84306650 | D3578D7682263FA79070193BBEF0623EC2D4F099A32411D4688F6016D5A1E74A |

receipt磁盘读数：E盘Free 13976797184 → 14366593024，增加 389795840 bytes；比被删文件总bytes多 5925 bytes，原样保留，不推断原因。D盘Free 13,971,177,472 bytes前后不变。

另据主线程真实审批回报，尝试删除 E:/My_New/Dustless/build-evidence/tgt-dbg/debug/incremental：仅有历史manifest统计；带现场路径/大小核验和Remove-Item的整条命令在CreateProcess阶段被策略拒绝，因此现场核验本身与删除均未执行，30,237 files / 10,270,060,363 bytes（可再生成的Rust incremental副本）；自动审批以 blocked by policy 拒绝，未执行且不重试。该拒绝不计入成功删除数。

主线程另报告一次命令因PowerShell正则表达式错误产生大量异常输出并结束，没有文件修改；未据该错误输出宣称任何清理成功。

以上清理仅涉及E盘归档内的4个重复缓存副本，不改变前文外部源删除为0的边界。build-evidence原65,888文件/26,041,198,636 bytes及其SHA清单属于清理前快照；当前副本已发生上述受receipt记录的4项删除，不能将旧清单称为当前全部文件仍在。Cargo.lock、参数、logs、失败receipt、EXE/PDB不在这4个成功删除项中，均保留。

## 三批缓存清理最终回执（2026-12-16，北京时间）

writer只读核验三份receipt并计算其文件SHA256；删除是主线程执行结果，writer未重跑删除或全量缓存hash。每项remove/keep/bytes/SHA256保存在receipt中，避免重复展开204项长表。

| receipt绝对路径 | bytes / SHA256 | 操作时间+08 | 成功删除 |
|---|---|---|---|
| E:/My_New/Dustless/recovery/archive-helpers/cache-prune-batch1-receipt.json | 2193 / B490F2A8953B1014A0D05896BD838F2B26E1CD61678E3BC50092DBA4B6188780 | 2026-12-16T13:34:12.4268971+08:00 | 4 files / 389789915B |
| E:/My_New/Dustless/recovery/archive-helpers/cache-prune-batch2-receipt.json | 85232 / 84610BD20CAB0C970EB7DC90AE2CBEAA01AFB1E99C98B053AA286CBA1C614DB6 | 2026-12-16T13:39:24.3637285+08:00 | 200 files / 1457343745B |
| E:/My_New/Dustless/recovery/archive-helpers/cache-prune-source-D-receipt.json | 82427 / 9E4A668F8C073A57B8508A21F099E0650A48EA71C82669A009A91FD61E1AEB44 | 2026-12-16T13:41:44.2787145+08:00 | 204 files / 1847133660B |

batch1：4个exact SHA匹配的Rust重复产物，明细已在前节。batch2：按SHA manifest与当前hash筛选并二次核对后，在E:/My_New/Dustless/build-evidence/tgt-ui-round/release及tgt-wt/debug中删除200文件/1,457,343,745B，保留tgt-rel/release及tgt-dbg/debug对应副本；receipt verifiedCurrentSha256=true。source-D：对累计204个E盘删除项对应的D:/Wu/_build源文件，重新按manifest及E盘保留副本hash核验后，删除204文件/1,847,133,660B；receipt verifiedCurrentSha256=true。

| 批次 | D盘Free前→后 / 增减bytes | E盘Free前→后 / 增减bytes |
|---|---|---|
| cache-prune-batch1-receipt.json | 13971177472 → 13971177472 / +0 | 13976797184 → 14366593024 / +389795840 |
| cache-prune-batch2-receipt.json | 13971165184 → 13971144704 / -20480 | 14596550656 → 16055296000 / +1458745344 |
| cache-prune-source-D-receipt.json | 13971140608 → 15818702848 / +1847562240 | 16055132160 → 16055132160 / +0 |

重要数值更正：主线程委派文字将batch2的D盘before写为13,971,177,472、降32,768B；直接读取的实际batch2 receipt却是before=13,971,165,184、after=13,971,144,704，差额为-20,480B。本档以receipt原值为准，同时保留此差异说明；不猜测原因、不把D盘下降归功于E盘清理。

累计成功删除 **408 files / 3,694,267,320 bytes**（E盘204项 + D盘对应204项）。按各段receipt的after-before求和：E盘+1848541184B，D盘+1847541760B，两盘合计+3696082944B；这不是最早/最晚跨间隔快照之差。磁盘Free增量与文件逻辑bytes不同，原样记录，不推断原因。

最新直接Get-PSDrive观测：2026-12-16T13:44:04.0655778+08:00，D盘Free=15,818,686,464B、Used=79,311,269,888B；E盘Free=16,306,933,760B、Used=180,655,480,832B。独立时点快照，不将批次之间或之后的全部变化归因于本次清理。

保留Cargo.lock、Cargo.toml/构建参数、EXE/PDB、日志、失败receipt、源代码及论文；保留每个删除项的E盘hash对照副本和三份清理receipt。E:/My_New/Dustless/build-evidence/tgt-dbg/debug/incremental（30,237files/10,270,060,363B）的删除仍为自动审批blocked by policy，未执行、未重试、不计入408项。

前文“外部源删除为0”属于清理前状态，已被本节D:/Wu/_build成功删除204个重复缓存的回执替代；E:/tmp-work/Dustless和D:/Wu/_delivery的17项仍是此前被拒绝的源清理，不据本次receipt声称其已删除。build-evidence原65,888文件与SHA清单是prune前快照，当前已受上述E盘204项删除影响，不能称旧清单每一副本仍存在。项目对话删除数仍为23，保留愿景和writer两条。

### 最终执行边界更正（主线程真实工具回执补充）

incremental的30,237 files / 10,270,060,363B仅来自已保存的历史manifest统计，不是现场验证结果。包含现场验证和Remove-Item的整条命令在CreateProcess阶段被策略拒绝（blocked by policy），未启动、未验证、未删除、不重试。此前任何“现场匹配/核对吻合”的描述均被本更正替代。

batch1、batch2、source-D三批命令均真实执行exit0；主线程报告删除后Test-Path均不存在。只有这408项 / 3,694,267,320B计为成功删除，incremental不计入。三份receipt及SHA、磁盘读数与batch2 D盘差异以本档前节直接核验记录为准。

主线程本轮实际使用PowerShell 7、Git和Codex工具；ARke入口尚未提供，未使用ARke，无需发现或安装。本writer只修改本Markdown，不提交或推送。

## 对话清理回执（2026-12-16，北京时间）

唯一Markdown写入线程已完成清理回执归档并提交后删除：thread `01a27cc7-1e8e-7462-85f8-17eab2957e2e`，Codex `delete_thread` 返回 `deleted:true`。本次检索未发现其他仍存在的 Dustless 历史来源；已保留愿景线程 `01a27c88-cfd8-7c10-8221-4c0a51ac1da1` 与当前执行线程。