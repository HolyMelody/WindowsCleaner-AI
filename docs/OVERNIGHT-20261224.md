# 通宵值守与接力说明（2026-12-24 深夜 → 12-25）

本文件是给"下一个接管的人/AI"看的：现在机器上在跑什么、跑到哪一步、明早从哪一格继续。
所有数字都带日志路径，没有实测的格子明确写 `NOT_RUN`。

## 0. 一句话状态

删除层修复已用真二进制实跑验证（E 盘 4,200 件残留 → 自报 0 文件/秒、失败 4001、拒记账、CSV 未增行）；
复制侧的"跳过 vs 漏搬"口径改动已落地但**未编译验证**；
盘面健康（C 33.2 / D 39.9 / E 35.8 GB 空余），通宵守护脚本每 10 分钟一轮在跑。

## 1. 正在跑的三个后台进程

| 进程 | 做什么 | 日志 | 结束标志 |
|---|---|---|---|
| `E:\zz-bench\night-build.cmd` | 串行三步：`cargo check -j1` → `cargo build --release -j1`（目标 D）→ `cargo test --no-run -j1` | `E:\zz-bench\night.log` | 末行 `done <time>`；每步单独一行 `xxx exit=N` |
| `scripts\disk-guard.ps1` | 每 10 分钟采样 C/D/E 空余，低于 12/15/12 GB 就按白名单清临时物 | `E:\zz-bench\disk-guard.log` / `.csv` | 60 轮后 `守护结束`（≈10 小时） |
| 本会话 | 写文档、提交、推远端 | `git log` | — |

为什么必须 `-j1`：`cargo build --release -j8` 在本机连续两次 `rustc-LLVM ERROR: out of memory`（16 GB 内存里音乐播放器 2.5 GB、豆包 3.4 GB、微信 0.8 GB 常驻，可用只剩 1 GB 左右）。
为什么 release 的目标目录必须放 D：`E:\zz-bench\dustless-target` 上 `proc-macro2` 的构建脚本删不掉自己的 `out/probe`（`目录不是空的。 (os error 145)`），整条 release 构建 `exit=101`。

## 2. 今晚改的代码（**待编译验证**）

`native/src/move_engine2/copy.rs`
1. `CopyOptions` 新增 `skip_sink: Option<Arc<Mutex<Vec<PathBuf>>>>`（默认 `None`，搬迁/known-folder 路径行为不变）。
2. `Counters.skip_paths` 接管这个收集口；`note_skip()` 除计数与 8 条原因样本外，把跳过的源路径压进清单（上限 200,000 条）。
3. 新增 `skip_set(opts)`：把清单装成 `HashSet<PathBuf>` 供校验用。
4. `VerifyReport` 新增 `skipped_ok: u64`；`verify_tree_opts` 与 `verify_size` 在"目标缺文件/缺目录"时先查清单：
   命中 → `skipped_ok += 1`（算跳过，不算不一致）；未命中 → 照旧记不一致。
5. `finish()` 在 `skipped_ok > 0` 时把"另有 N 件按跳过计"写进报告与错误串。

`native/src/move_engine2/bench.rs`
6. `--bench-copy` 建 `skip_sink` 并同时传给复制与校验；校验通过但有跳过时打印 `report.note`。
7. 退出码分层（决策 2）：`0` = 干净通过；`3` = 完成但有跳过/不一致可解释为跳过；`1` = 硬失败（含复制失败）。
   以前一律 0，脚本无法判断"这次到底完整不完整"。

判据（明早按这个验收，别按代码注释验收）：
- `--bench-copy` 在一个**能正常复制**的夹具上 → 退出码 `0`，`skipped_ok=0`，CSV 增行。
- 人为造 3 件读不动的源文件（先 `icacls` 去掉读权限）→ 退出码 `3`，输出里出现"跳过 3 条"且校验不再把它们算成 3 处不一致。
- 目标目录故意少一件、且源侧没被记跳过 → 退出码 `1`，错误串里是"目标缺文件"。

**跳过语义的夹具已经造好**（00:55，放在 D 盘，因为 E 盘删不动）：

```
D:\Download\zz-skipfix   20 件 × 2 KB，其中 f03.bin / f11.bin / f17.bin 已 deny 读
```

明早两条命令（用 release 二进制）：

```
D:\zz-bench-target\release\omnisweep-native.exe --bench-copy D:\Download\zz-skipfix D:\Download\zz-skipdst --verify size
echo %errorlevel%    期望 3；输出里应看到「跳过 3 条」与「其中 3 件复制时明确跳过，校验按跳过计」
D:\zz-bench-target\release\omnisweep-native.exe --bench-copy D:\Download\zz-copyfix  D:\Download\zz-copydst --verify size
echo %errorlevel%    期望 0（2,000 件全部搬到位，无跳过）
```

测完解锁再删，否则夹具删不掉：`icacls D:\Download\zz-skipfix\f03.bin /remove:d %USERNAME%`（三件各来一次）。

## 3. 明早要跑的两个门禁

### 门禁 3-A：复制性能协议（本机负载下必须按协议，不许单次报数）

今晚实测到同一夹具（2,000 件 / 63.5 MB，100 目录，1 KB 与 64 KB 各半）在负载波动下差 30 倍：

| 组 | 时间点 | 文件/秒 | 说明 |
|---|---|---|---|
| A 默认 | 23:05 前后 | 520 | 机器较空 |
| B `DUSTLESS_TIMES=batch` | 23:10 | 148 | 同批连跑 |
| C `DUSTLESS_TIMES=defer` | 23:12 | 18（109,746 ms） | 收尾串行设时间戳，最慢 |
| D `DUSTLESS_ATTRS=0` | 23:15 | 210 | |
| A 复测 | 23:30 | 231 / 167 | 期间另有构建与音乐播放器 |
| robocopy `/MT:16` | 23:28 | 409（4,885 ms） | 目标现场 0 件 → **该次被外部终止，作废** |

结论：**这组数不进结论**。协议已写进脚本 `scripts/verify-gate3.ps1`，明早一条命令跑完：

```
pwsh -NoProfile -File scripts\verify-gate3.ps1 -Exe D:\zz-bench-target\release\omnisweep-native.exe -Rounds 3
```

脚本内固定了这些闸门（不再靠人记）：
1. 环境闸门：可用内存 < 3 GB 或有 `cargo/rustc` 在跑 → 直接拒跑（退出码 2），不产出假数；
2. 每组连跑 3 次取中位数，报区间；组间冷却 20 s 让实时防护追上；
3. 每条都数现场：目标文件数 < 源文件数 → 该次标 WAR、整组不进中位数；
4. robocopy `/MT:16` 同一夹具同口径跑，同样数现场；
5. 作废原因写 `testlogs/bench-copy-void.txt`，有效组写 `testlogs/bench-copy.csv`。

### 门禁 3-B：E 盘行为的产品化

`file_cleanup::probe_volume_delete` 已存在（建 16 字节探针 → 删 → 复查），`DELETE_BLOCKED`/`volume_blocked_note`（"整盘跳过/先提权"）也已存在。
今晚新增的证据是：**同一个卷的删除失效会打断构建链**（proc-macro2 探针清理 + incremental 目录 GC），所以文档里要把"别把编译/打包目录放这个卷"写成运维约束，而不是只写成删除工具的边界。

## 4. 盘面与清理白名单

守护脚本只动这些东西，其他一律不碰：
- `%TEMP%` 里 1 小时前的残留（跳过 `zz-*`、`*-build*`、`disk-guard*`、`cleanall*`）
- `%LOCALAPPDATA%\Doubao\User Data` 下 `update` / `*Cache*` / `Code Cache` / `GPUCache` / `gecko_cache`
- `C:\tmp` 下 `cdp*` / `*-profile*` / `docs*`（`C:\tmp\251` 永不碰）
- `D:\Download\zz-*`（我们自己的夹具）
- `E:\zz-bench\zz-delprobe-*`（已知删不动，删不掉就记一笔）与 3 天前的 `*.log`

不许碰：`E:\My_New\Dustless`（仓库）、`D:\zz-cargo`、`D:\zz-bench-target`（构建缓存）、`D:\zz-cargo` 同级的其他目录、`C:\tmp\251`、`%LOCALAPPDATA%\kensaku-*`、`Windows\Installer`、`Package Cache`。

今晚清理账（毛删 vs 净增必须分两栏）：
- `%TEMP%` 30 分钟前残留：568 件 / 457.1 MB / 38,314 ms / 43 件删不动
- Doubao `update`：858.9 MB（前一轮），本轮 `update` 已清空、`hot_fix` 仍 133.6 MB
- 盘面时间线 C：16:47 `25.15` → 22:00 `22.42` → 23:05 `22.62` → 23:33 `32.72` GB（中途有外部进程释放了约 10 GB，不是我们删出来的，账上要分开记）

## 5. 明早的接力顺序

1. 看 `E:\zz-bench\night.log` 三个 `exit=`；任何一步 `exit=1` → 先读报错，别重跑全流程。
2. `check exit=0` 才继续：按第 2 节判据跑三条 `--bench-copy`（干净/有跳过/故意缺件）。
3. release exe 出来（`D:\zz-bench-target\release\omnisweep-native.exe`）再按 3-A 协议重测复制，替换掉今晚那组不可信的数。
4. 用 release exe 重跑一遍 E 盘删除验证（`--bench-delete E:\zz-bench\zz-delprobe-e --mode posix`），确认"自报 0 文件/秒 + 拒记账"在优化构建下同样成立。
5. 提交：代码（`[代码]` 前缀）+ 文档（`[文档]` 前缀），推 `origin`(GitHub) 与 `gitee` 两条远端（push 需 `-c http.proxy=http://127.0.0.1:7890`）。
6. 把 `docs/CLEAN-DISK-20261224.md` 第 15 节与本文件交叉引用一次，避免两处数字打架。

## 6.5 中途新增的两个硬发现（00:40 前后）

### 6.5.1 E 卷删不动已经打到仓库工作区，不只是测试夹具

三盘同口径探针（同一次循环里写入 1 字节再 `[IO.File]::Delete`，各自 300 ms 后复查）：

| 路径 | 写入 | 删除后仍在 |
|---|---|---|
| `E:\My_New\Dustless\_probe-del-e.txt` | True | **True** |
| `D:\Download\_probe-del-d.txt` | True | False |
| `C:\tmp\_probe-del-c.txt` | True | False |

后果：`docs\_sec15-tmp.md` 用 `Remove-Item` 与 `cmd del /f /q` 各删一次，两次都"成功返回"，文件都还在。
也就是说 **仓库放在 E: 上，任何"删文件"的动作都不可信**：临时文件删不掉、构建脚本清不掉自己的探针、下一轮 release 构建会在同一个 `os error 145` 上失败。

处理（不做未经确认的大动作）：
- 不移动仓库、不改用户选的目录，只把风险写成约束；
- 备份：`git bundle create D:\backups\Dustless-20261225.bundle --all`，43.3 MB，`git bundle verify` 通过（`The bundle records a complete history`，HEAD `461d55c`）。E 盘真出问题时，D 盘这份 bundle 可以直接 `git clone` 出带全历史的仓库；
- 建议（留给用户拍板）：把工作仓库迁到 D 或 C，或者在管理员权限下修好 E 卷的删除路径再回 E 上干活。

### 6.5.2 本机编译必须串行且目标目录不能放 E

- `-j8` → `rustc-LLVM ERROR: out of memory`（可用内存只剩约 1 GB：音乐播放器 2.5 GB、豆包 3.4 GB、微信 0.8 GB 常驻）；
- 目标目录放 E → `proc-macro2` 构建脚本 `Failed to clean up ...out\probe: 目录不是空的。 (os error 145)`，整条构建 `exit=101`；debug 首次构建 rustc 崩 `STATUS_STACK_BUFFER_OVERRUN (0xc0000409)`，崩溃前一行正是 incremental 目录 GC 的同一个 145；
- 于是今晚流水线固定成：`cargo check -j1`（E 缓存）→ `cargo build --release -j1`（D 目标）→ `cargo test --no-run -j1`。

## 6.6 反驳位（写这份文档时我最可能错的地方）

1. **"退出码 3 的语义"**：我把"有跳过"和"校验不一致但能解释为跳过"都归到 3。若你要求"校验不一致永远不许算 3"，那 `Err` 分支里的宽容判定应当删掉，直接 `1`。
2. **`skip_sink` 的边界**：我只在 `--bench-copy` 里接了收集口；GUI 那条复制路径（`move_engine2::copy_options`）没接，所以界面上"跳过 478 件"仍可能被算成 478 处不一致。今晚没改，是有意留给源码线，别当成已修好。
3. **性能数字**：今晚 A 组 520 文件/秒是在 `release-fast`（13:15 的旧二进制）上量的，那个二进制不含删除层修复。复制路径代码与 HEAD 一致，所以性能结论可用、但"含修复的版本性能是否相同"仍未测。
4. **E 卷**：我把"删除静默失效"的证据链扩到了构建链，但**没有**证明"所有 E 盘写入都不可靠"——只证明了删除与目录清理这一路。别外推。


## 7. 断点 04:20 —— v0.25.0 已打标签并推两端（这一段不用重做）

已完成（这一夜）
- 修 `copy.rs` 两处 E0507，`cargo check`/`cargo build --release` 全绿；release 二进制
  19,815,936 B，SHA-256 `33836ECA…DB9A`（03:17:14），含删除修复 + 复制跳过清单。
- 三条判据实跑：0 / 3 / 1（`%TEMP%\clean1.log`、`skip1.log`、`strict1.log`）。
- 门禁 3 协议跑通并落表：默认 728、attrs0 796、batch 353、robocopy 1149（见 CLEAN-DISK 第 16.3 节）。
- 单测重跑：138 passed / 0 failed / 1 ignored，3.93 s（`E:\zz-bench\test-run2.log`）。
- 版本 `0.24.9 → 0.25.0`，提交 `c44096c`，tag `v0.25.0`，origin 与 gitee 均已推送。
- 提交链：`6a2605d` → `461d55c` → `b52bf7e` → `40ec768`（修复+实测+脚本 BOM）→ `c44096c`（版本与门禁定稿）。

正在跑
- `0.25.0` release 重建（`D:\zz-bench-target`，日志 `E:\zz-bench\rel-0.25.0.log`）。产出后要把
  大小/SHA-256 补进 RELEASE-NOTES 与本文档，再提交一次。
- `scripts/disk-guard.ps1` 仍在守盘（每 10 分钟一轮，阈值 C12/D15/E12 GB，近三轮动作 none）。

下一步（按优先级，给接手的人）
1. **门禁 3 拉伸到 80%**：A 组 728 已过既定 60% 线，但离 robocopy 的 1149 差 36%。瓶颈在
   `stat_us`（每件两次元数据往返）。改法：`FindFirstFileEx(FindExInfoBasic)` 预扫源目录，
   工作线程只 open 一次卡 metadata；改完用同一脚本复测，写成 0.26 的对照表。
2. **GUI 复制路径接跳过清单**：现在只有 `--bench-copy` 接了 `skip_sink`，界面那条
   （`move_engine2::copy_options`）默认不宽容所以不产生跳过；一旦界面开宽容，必须同步接，
   否则"跳过 N 件"仍会被算成 N 处不一致。
3. **发布动作（未做，标 NOT RUN）**：GitHub/Gitee Release 附件上传需要 token，本夜未执行。
   要发就把 `D:\zz-bench-target\release\omnisweep-native.exe` 传上去，并把 tag `v0.25.0`
   关联到 release。
4. **E 盘删除静默失效**是新证据（探针三盘对照），影响仓库所在卷。是否迁库到 D 或提权修 E，
   仍留给人拍板；迁移前先 `git bundle` 兜底（`D:\backups\Dustless-20261225.bundle` 已有）。
5. 需 UAC：pagefile 15.15 GB 挪 E、DISM WinSxS、`E:\zz-bench\rc2` 8.62 GB 残留、
   `zz-delprobe-e` 4,200 件——这些普通权限删不动，别当失败重试。

## 8. 断点 06:30 —— 断点 04:20 之后的三版（0.25.1 / 0.25.2 / 0.25.3）

这一段是把「写路径」从零证据推到有闭环的过程，全程真跑、数字可回查。

### 8.1 第一轮：真清理整批失败（0.25.1 之前）

`--ai clean --items thumbnails` 在 0.25.0 release 上：exit 3、`errors 13`、`freed_bytes 0`。
CLI 不报原因，原因在 `%APPDATA%\wc.dyblog.online\logs\cleanup_20261225_043254.json`：
13 条 `ok:false`，`reason` 全是 `network paths have no guaranteed local recycle bin`。
根因是 `recycle.rs::path_is_network` 用「以两个反斜杠开头」判网络，而 verbatim 本地路径
`\\?\C:\…` 也以两个反斜杠开头 → 每条本地路径都被判网络 → 整批拒收。修后 0.25.1 真跑
4 件 / 3 件 / 2 件全部 exit 0。

### 8.2 第二轮：channel 是按配置猜的（0.25.2）

`fast_cache=true` 跑 direct 时盘面没升、回收站反而 +33.8 MB；对照实验证明
Explorer 目录里的 `DeleteFileW` 被外壳改道进 `$R`（`%TEMP%` 同一份文件则真释放）。
于是把 `channel` 改成证据制（`recycled_items` 计数推），契约里写明「`direct` 不等于物理释放、
`freed_bytes` 只认盘面差」。

### 8.3 第三轮：还原闭环首跑，0 项匹配（0.25.3）

「恢复清理」脚本从没跑过。实测清单 391 条、扫到 477 条 `$I`、可还原 **0** 项。三处缺陷叠加：

| # | 缺陷 | 修法 |
|---|---|---|
| 1 | 清单三列、脚本按两列切，`parts[1]` = `涤除\t\\?\c:\…` | 按 `\t` 全切取最后一列 |
| 2 | 清单写 `\\?\C:\…`、回收站写 `C:\Users\…` | `manifest.rs` 加 `friendly_path` 剥前缀 + 单测 |
| 3 | E 卷 `$Recycle.Bin\<SID>` ACL 拒绝枚举，脚本整份崩 | 逐盘 try/catch，跳过该盘继续 |

修后：`-DryRun` 报 9 项 / 13.0 MB → 真还原 9 项全部回原处、尺寸逐一正确；0.25.3 dev 再跑
3 件 → 清单落盘无前缀 → 再还原 3 件回原处。单测 **140 passed / 0 failed / 1 ignored，3.96 s**。

### 8.4 值守与盘面（06:30 采样）

C 28.0 GB / D 34.0 GB / E 33.7 GB 空闲（C 比凌晨 25.7 涨了 2.3 GB，非本线动作，未查明来源）。
守盘脚本 pid 21224 仍在跑，CSV `E:\zz-bench\disk-guard.csv` 每 10 分钟一行，至 06:07 全 `none`。
本夜测试往 C 盘回收站堆的夹具已全部从原目录清走（`thumbcache_zz*` 现存 0 件），
但回收站本体约 7.4 GB 清不动（非管理员清空实测无效）。

### 8.5 这一段没做的

1. GUI 复制路径仍未接 `skip_sink`（界面宽容模式"跳过 N 件"仍算 N 处不一致）。
2. 目录级还原、direct 通道还原、逐字节内容比对，全未验证。
3. GitHub/Gitee Release 附件上传仍 NOT RUN（缺 token）。
4. 备份 bundle `D:\backups\Dustless-20261225.bundle` 停在 `461d55c`，落后当前 HEAD 三版。