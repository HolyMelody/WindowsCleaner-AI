# 磁盘实测线 数据卡与结论（2026-12-13）

构建：debug（`D:\Wu\_build\tgt-wt\debug\omnisweep-native.exe`，源 = 提交 `5d73180` + 本线新增 `bench_disk.rs` / 改动 `bench_tax.rs`）。
为什么在工作树外编：主工作区当时有其它线未提交的半成品（`clean.rs` 的 RestartManager WIP 甚至编不过），本线不改那批文件，故在 `git worktree`（HEAD `5d73180`）里只放自己的 bench 文件构建，保证基线可复现。
机器：LENOVO 82NC / i5-11300H 4C8T / 15.8 GB / 单块 NVMe 三卷 / Win10 19045。全程常驻负载很高（CPU 55–100%，豆包 6 实例 + 百度网盘）。
E 卷回收站条目：350,140–350,150；E 卷可用 34.3–37.9 GB（随夹具/填盘浮动）。

## 2026-12-14 订正：删除执行上下文

本卡的 E1、A2 逐件 unlink、G3 直接删除样本属于 ctx=perm，结论仅适用于当时的执行上下文。A2 的 recycle 档和 send_to_bin 是显式进桶通道，不能据此将整个运行环境标成 ctx=bin。本卡的旧标题“本上下文未改道”、A2 的“分母不存在”和 G3 的“桶斜率结构性 N/A”均不得推广为整机结论。

2026-12-14 在当前 PowerShell、独立 PowerShell 进程及 CMD 启动的 PowerShell 中各运行一次 40 文件探针，三次均为 ctx=bin，每次 bin_delta=80。每次探针的完整 NDJSON 含时间、PID、用户和可用空间，见 probe-ctx-bin-2026-12-14*.ndjson。本轮没有复现 ctx=perm，旧报告中的 ctx=perm 数据仍是既有参照，不能与本轮 ctx=bin 探针合并或跨日换算。

旧行文中的“结构性 N/A”现撤回。桶规模斜率尚未在当前 ctx=bin 跑测环境完成，仍为 [未运行]。下一步应在有 ctx=bin 的已确认进程中按原报告 G3 命令测量，并保证日志首字段标注上下文。
## 12/13 ctx=perm 结果（只限该执行上下文）

`6.4.1` 记录的是「本机删除全部改道进回收站（binΔ +2/件、块不释放、TRIM 不触发）」。本次从本工具 shell 启动的子进程里**不复现**：
`bench-tax --channels unlink`（同一 `remove_file` 调用）300 件 `bin_delta=+0`、`free +1.29 MB`；E1 每轮 4000 件删除 `binΔ=0`、`freeΔ≈+17 MB`。即 `DeleteFileW` 在此上下文是真删除，块被释放。
E1、A2 逐件 unlink、G3 的 bin_delta=0 结论只适用于 ctx=perm。A2 recycle 与 send_to_bin 是显式进桶通道，不能用于判定进程上下文。
真实进桶只剩两条显式路径：`purge::recycle_tree`（整目录 rename，`binΔ=+2`）与 `recycle::send_to_bin`（外壳 API，31.9 ms/件那条）。本卡按「真删除 / 显式进桶」两条分别报。

## 数据卡（固定格式；本卡旧跑测进程属于 ctx=perm）

| 项号 | 复现命令 | 构建档 | 盘况(桶条目/可用GB/CPU) | 轮数 | 中位 | 极差 | [未运行] 清单 |
|---|---|---|---|---|---|---|---|
| E1 基线漂移 | `--bench-e1 --root E:\DustlessTarget\e1 --fill-gb 3 --settle 60 --n 4000 --reps 5 --out testlogs/bench-e1-1213.ndjson` | debug | 桶350,140 / 可用34.3GB / CPU 55–100% | 5 | 1011 ms（0.25 ms/件） | **16.4%**（判据≤15%，不达标，差1.4pt） | 真 TRIM 触发观测（ctx=perm 删除后的 TRIM 观测未运行，不外推到 ctx=bin） |
| A2 两万三档（整目录） | `--bench-a2 --n 20000 --reps 3 --root E:\DustlessTarget\a2 --out testlogs/bench-a2-1213.ndjson` | debug | 桶350,14x / 可用34–37GB / CPU 66–100% | 各3 | recycle 1907 ms；posix 6795 ms；legacy 7306 ms | 49.4% / 52.7% / 70.1% | 逐件真进桶 N×5.7ms（需 `send_to_bin`，见下） |
| A2 逐件通道 | 同上 | debug | 同上 | unlink 3 / posix 1 | unlink 4584 ms（0.23 ms/件）；posix 5492 ms（0.27 ms/件） | unlink 96.7%（含 8983ms 离群） | 逐件外壳进桶 3 轮（`send_to_bin`，31.9ms/件量级，未跑） |
| G3 父目录效应 | `--bench-g3 --m 1000 --reps 3 --occs 0,1000,4000,8000,16000 --root E:\DustlessTarget\g3 --out testlogs/bench-g3-1213.ndjson` | debug | 桶350,150 / 可用35GB / CPU 60–100% | 每档3 | occ0 0.215；occ4000 0.263 ms/件 | 见下（非单调） | 桶规模斜率（ctx=bin 下未运行，见订正） |
| B3 冷缓存 full 校验 | `--bench-b3 --mb 256 --reps 3 --root E:\DustlessTarget\b3 --out testlogs/bench-b3-1213.ndjson` | debug | 桶350,1xx / 可用35GB / CPU~100% | 2批×3 | hot 193–237 ms；NO_BUFFERING「冷」164–216 ms | cold/hot 0.87–1.07× | **真冷读**（需提权清 standby/重启，本机非管理员做不到） |
| B4 300MB 分块 | `--bench-b4 --mb 300 --reps 3 --root E:\DustlessTarget\b4 --out testlogs/bench-b4-1213.ndjson` | debug | 桶350,1xx / 可用35GB / CPU~100% | 3 | 分块4MB 331 ms；普通64K 1080 ms | 分块内 304–337 ms | 无 |
| C3 跨卷移动 | `--bench-c3 --n 400 --size-kb 100 --reps 3 --src E:\DustlessTarget\c3\src --dst <temp>\c3dst --out testlogs/bench-c3-1213.ndjson` | debug | 桶350,1xx / 可用C~26GB·E~35GB / CPU~100% | 3 | 668 ms（copy397+verify120+del146 中位近似） | 43.4% | 真跨物理盘（本机单盘，做不到） |
| G1 内存回归 | 见下「G1」 | debug | — | 各1 | copy 9.63 / clean4000 10.33 / scan 15.39 MB（新版峰值） | — | **旧版 `98054b8` 对比**（需另编，未建） |
| D1b 清空回收站 64k 项 | — | — | — | — | — | — | **不可逆，旧进程桶内删除曾被拒；不跑** |
| E0 确证改道执行者 | — | — | — | — | — | — | **需提权 `fltmc filters`（0x80070005）** |
| E3 Everything 对照 | — | — | — | — | — | — | **需管理员 + Everything CLI 缺失** |
| X2 扫盘对手补数 | — | — | — | — | — | — | **WizTree/Everything 无 CLI，人工掐表误差以秒计** |
| C1 资源管理器拖动 | — | — | — | — | — | — | **人工掐表，无法脚本化** |
| C2 关实时防护拆解 | — | — | — | — | — | — | **需管理员关 Defender；未关（见复原说明）** |

## 逐项结论（只写「与可达下界的差距 + 能否指名到具体调用」）

### E1 基线漂移
- 有序 5 次 `sys_ms`：944.573 / 997.508 / 1011.373 / 1057.061 / 1110.931（`bench-e1-1213.ndjson` 第 2–6 行），中位 **1011.373 ms**，极差 **(1110.931−944.573)/1011.373 = 16.4%**（第 7 行 summary `pass=false`）。判据 15%，**不达标**，差 1.4 个百分点。
- `ctx=perm` 下的退化前提：**本组未复现**。每轮 `binΔ=0`、`freeΔ≈+16.8–17.4 MB`（第 2–6 行），删除释放了数据块；这只描述该执行上下文，不能推及 `ctx=bin`。preheat 的 3 GB 在 `fill/` 里保持占用（不删），再等 60 s 稳到稳态后测，因此本组流程缺少「填满后删除」这一环；产品口径是否因进桶而不释放，须在 `ctx=bin` 下另测。
- 差距能否指名：16.4% 的抖动可指到**常驻负载**（CPU 55–100% 浮动、豆包/网盘周期抢盘）与**被测时长过短**（单轮约 1 s，噪声占比高）。不是代码路径问题。另：同日更早一批（填盘刚写完即测）5 次 928/1350/784/809/905 ms、极差 62.6%，第 2 轮 1350 ms 离群，说明批次间本身不稳。结论：**基线未收敛，任何后续数字都要带盘况标签。**

### A2 两万文件三档删除
- 整目录（`purge::delete_tree`）三轮：
  - recycle：1352.13 / 1906.93 / 2294.993 ms，中位 **1906.93 ms**，极差 **49.4%**，`binΔ=+2`、`recoverable=true`（第 1/6/10 行）。
  - posix：6794.798 / 9739.201 / 6156.651 ms，中位 **6794.80 ms**，极差 **52.7%**（第 2/7/11 行）。
  - legacy：10687.08 / 7305.604 / 5566.735 ms，中位 **7305.60 ms**，极差 **70.1%**（第 3/8/12 行）。
- 逐件：unlink（真删除）三轮 `sys` 8983.178 / 4548.671 / 4583.708 ms，中位 **4583.71 ms = 0.229 ms/件**，极差 96.7%（第 4/9/13 行，第 1 轮 8983 ms 为离群）；posix 一轮 5491.885 ms = 0.275 ms/件（第 5 行）。
- 判据「recycle 档 N×5.7 ms ±10%（=114000 ms）」：整目录 recycle 1906.9 ms → **−98.3%**；逐件 unlink 4583.7 ms → **−96.0%**。这组 `ctx=perm` 逐件删除不进桶（`binΔ=0`），不适用于验证 `ctx=bin` 下的恢复税判据，故本组不能据此判定该判据是否成立。能指名的替代：整目录 recycle 的 0.095 ms/件 = 一次目录 rename + 一次 `$I`（`binΔ=+2` 证明整树当一个对象搬），与 `6.4` 的 40–48 µs/件同量级；逐件真删 0.23 ms/件 = 每件一次 `DeleteFileW` 元数据操作，已贴近 `7.1` 的 t_f 假设带（0.1–0.5 ms）。
- 差距能否指名：整目录 posix/legacy 的 6.8–7.3 s ≈ 每件 0.31–0.37 ms，是 NTFS 逐条摘链/删目录项的墙钟，**逐件、串行、不可再并**；三轮极差 53–70% 指到背景负载，不是路径差异（同一夹具、同一代码）。

### G3 父目录效应
- 每档 3 轮中位（`bench-g3-1213.ndjson` 第 1–15 行）：occ 0 → **0.215**；1000 → 0.257；4000 → **0.263**；8000 → 0.220；16000 → 0.295 ms/件。
- **空目录 vs 已有 4000 条**：0.215 → 0.263 ms/件，差 **+0.048 ms/件（+22.3%）**。0 → 16000：+0.080（+37.2%）。
- 拐点：表面最大跳变在 8000→16000（×1.34），但 16000 档三轮 0.190–0.343（离散度与效应同量级），**拐点不可靠**。曲线非单调（8000 比 4000 还低），更像背景负载噪声而非规模机制。可写结论只有一句：**父目录条目从 0 增到 4000，逐件删除变慢约 0.05 ms/件（+22%），方向与 `6.4` 的「目录规模惩罚」一致，但幅度在本机噪声内，不能当稳定的台阶。**
- 桶规模斜率：探针 `binΔ=0`（第 16–17 行，`not_run=true`）属于 `ctx=perm`，仅说明该路径本轮未向桶写入。桶规模斜率未运行，不能据此判为结构性为 0 或 N/A。按 G3 设计需 ≥10 万条梯度，在 `ctx=bin` 环境按 `6.4.3` 的命令实测。

### B3 冷缓存 full 校验
- 256 MB 单文件，两批各 3 轮（`bench-b3-1213.ndjson` 第 1–6 行）：
  - 批一：hot 186/195/193 ms（~1.3 GB/s），NO_BUFFERING 164/206/216 ms，cold/hot 0.87×。
  - 批二：hot 237/137/237 ms，NO_BUFFERING 207/208/201 ms，cold/hot 1.07×。
- **结论**：`FILE_FLAG_NO_BUFFERING` 仍未制造真冷读——盘级（SSD SLC/DRAM）缓存把 256 MB 直接兜住，冷读 164–216 ms 与热读 137–237 ms 同量级。所以「冷缓存 full 校验成本」**没测到**：能写下的只有「盘缓存态下全读 256 MB ≈ 0.14–0.24 s」，这不是冷态下界。**真冷读需提权清 standby list（`NtSetSystemInformation`/admin）或断电重启后再测，本机非管理员做不到 → [未运行]。**
- 差距能否指名：已能指名的部分——确定性读带宽 ~1.3 GB/s（盘缓存态），由 `ReadFile` 单调用决定；剩下「冷态差多少」缺的是清缓存那一步（权限），不是产品代码。

### B4 300 MB 单文件分块
- 分块 4 MB：337.3 / 304.2 / 330.6 ms，中位 **330.6 ms**（889–986 MB/s）。
- 普通 64 KB：777.2 / 1089.9 / 1079.7 ms，中位 **1079.7 ms**（275–386 MB/s）。
- 分块比普通快 **3.27×（时间 −69.4%）**，两档都产出同大小文件（`同大小=true`）。差距可指名：普通路 `copy_file` 用 64 KB 缓冲，调用次数是 4 MB 路的 64 倍，多出来的是每块 `ReadFile/WriteFile` 的固定开销，不是磁盘带宽。

### C3 跨卷移动（复制 + 校验 + 删源）
- E:\ → C:\（同一 NVMe、不同卷），400 × 100 KB（≈39 MB），3 轮：copy 593.1/330.7/397.0 ms，verify(sample) 122.2/110.1/125.5 ms，删源 153.0/137.1/145.8 ms，端到端 868.2/577.9/668.3 ms，中位 **668.3 ms**，极差 **43.4%**。
- 差距能否指名：删源 137–153 ms ≈ 400 次 POSIX 摘链；copy 331–593 ms 是 39 MB 跨卷真搬（`B/W`，本机约 100–120 MB/s 有效）；verify(sample) ~120 ms 是每件头尾 4 KB 两次读。能指名的都指到具体调用；大幅极差来自背景负载。**跨物理盘做不到（本机单盘），不许拿跨卷冒充跨盘 —— C3 只完成到「跨卷同盘」。**

### G1 内存回归（部分）
- 新版（`5d73180`+本线，debug）三场景进程峰值：copy **9.63 MB** / clean4000 **10.33 MB** / scan(`--ai scan`) **15.39 MB**（`bench-g1-cur-1213.ndjson` 第 1–3 行，外部 `PeakWorkingSet64` 轮询 40 ms）。均远低于 64 MB 预算。
- **旧版 `98054b8` 对比 [未运行]**：需 `git worktree add D:\Wu\_wt\old 98054b8` 后在独立 target 编 debug，再对同样三场景跑同一 watcher。未建，原因见「做不到/风险」。因此「提速是否拿内存换」这一步**只拿到新版绝对值，没拿到两版差**。

## 做不到 / 风险（先写清，再决定不跑）

- **D1b 清空回收站 64,148 项**：不可逆；`6.4.1` 已证本会话进程删桶内条目被拒，需 WMI 外部进程；跑一次就把「桶条目/可还原」证据链清空。**不跑**。若将来跑：`bench-empty` + 先记三卷 `removed>0`，且**只跑一次**。
- **E0 确证改道执行者**：需提权 `fltmc filters`；当前非提权返回 `0x80070005`。该命令用于识别过滤器，本报告中的 `ctx=perm` 结果不代表其他执行上下文没有改道。**不跑（权限）**。
- **E3 Everything 对照**：需管理员、同盘同账户，且 Everything 无 CLI，只能人工掐表。**不跑（权限 + 工具）**。
- **X2 扫盘对手补数**：WizTree / Everything 均无 CLI，人工掐表误差以秒计，最终可能判「不写数字」。**不跑（工具）**。
- **C1 资源管理器同盘拖动**：人工掐表三次，无法脚本化；本线不做人工手测。**不跑（人工）**。
- **C2 关实时防护拆解**：`Get-MpComputerStatus` 显示 `RealTimeProtectionEnabled=True`；关闭需管理员 `Set-MpPreference -DisableRealtimeMonitoring $true`（非管理员会被拒）。**未关**。若在一台可控机器上做，复原命令是 `Set-MpPreference -DisableRealtimeMonitoring $false`，并用 `Get-MpComputerStatus | Select RealTimeProtectionEnabled` 复核恢复为 `True`；跑完必须复原并截图。
- **G1 旧版 `98054b8`**：需独立 worktree + 全量编译（debug 亦需重建依赖，约 8–16 min，且与常驻负载抢 CPU 会污染峰值）。且「扫盘」场景若是 MFT 直读需管理员（E0 卡的同一个 `0x80070005`）。**未建/未跑**。下一手可执行命令：
  ```
  git -C D:\Wu\OmniSweep worktree add D:\Wu\_wt\old 98054b8
  # 在 D:\Wu\_wt\old\native，CARGO_TARGET_DIR=D:\Wu\_build\tgt-old cargo build --offline
  # 用与 bench-g1-cur 相同的 PeakWorkingSet64 watcher 跑 copy / clean4000 / （scan 若可非提权）
  ```

## 复现与验证命令

- 重建本线 bench（只动 `bench_tax.rs` + 新增 `bench_disk.rs`，`main.rs` 未接线）：
  ```
  $env:PATH='C:\Users\xyh\.rustup\toolchains\1.100.1-x86_64-pc-windows-msvc\bin;'+$env:PATH
  cd D:\Wu\OmniSweep\native ; $env:CARGO_TARGET_DIR='D:\Wu\_build\tgt-dbg'; cargo.exe build --offline
  ```
- 六项数据逐一复现：见上表「复现命令」列；各命令输出追加写对应 `testlogs/bench-*-1213.ndjson`，一行一次，Ctrl-C 可断。
- 快速校验 NDJSON 合法：`Get-Content <file> | ForEach-Object { $_ | ConvertFrom-Json | Out-Null }`。

## 改动四件（对应纪律二）

- **改了什么**：`native/src/bench_tax.rs` 顶部加 `#[path="bench_disk.rs"] mod bench_disk;` 与 `cli()` 开头的 `bench_disk::dispatch(argv)` 转发（+7 行）；新增 `native/src/bench_disk.rs`（六项 bench，约 900 行，纯测量代码）。**未改 `main.rs`**（现有 `bench_tax::cli` 入口已足够转发）。
- **差异**：只新增测量入口与 NDJSON 落盘，不改任何产品逻辑、不改 `clean.rs`/`progress.rs`/`ui/**`/`docs/**`。
- **怎么验证**：上面重建命令 + 任一 `--bench-*` 子命令能出 NDJSON 与终端摘要即通过；`cargo build --offline` 退出码 0。
- **怎么回滚**：`git checkout -- native/src/bench_tax.rs` 并删除 `native/src/bench_disk.rs`，即回到 `5d73180` 的 bench 状态；testlogs 下的 `bench-*-1213.ndjson` / 本卡可一并 `git rm`。
