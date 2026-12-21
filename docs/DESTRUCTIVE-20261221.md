# 破坏性链路实测 2026-12-21

> 目的：把 0.24.x 发布说明里长期挂在「`[暂缓，未运行]` 真实删除、回收站清空、恢复、回滚」的那条链路补上实测。
> 全程只用自建沙箱目录树，不碰任何系统目录与用户真实文件；每个数字都来自本轮实际运行。

## 方法

沙箱：`.tools/tmp/destructive-20261221/`

| 组成 | 内容 |
|---|---|
| `tree/` | 38 个文件、12 个子目录、61,790,840 B（58.93 MiB） |
| 结构覆盖 | 20 个 4 KB–2 MB 普通文件；1 个 40 MB 大文件；6 层深嵌套（每层 2 文件）；0 B 空文件；空目录；`chmod 444` 只读文件；中文与空格文件名；含 emoji 的文件名；1 个供占用测试的文件 |
| `setup.py` | 建树并写 `before.tsv`（每文件 size + sha256） |
| `check.py` | 还原后逐文件比对 size / sha256 / 只读属性 |
| `hold.ps1` | 以 `FileShare::None` 独占打开 `edge/locked_by_holder.txt`，模拟「删除时被占用」 |

被测入口：先 v0.24.2 正式 exe（sha256 `ef00828c…778022c`，定位缺陷），修后用 `release-fast` 验证版与 v0.24.3 正式产物（sha256 `033709ff…2ba8728`）各复测一轮。清理链路走「自定路径」：

```
EXE --zidu-add <tree>     # 写入 %APPDATA%\wc.dyblog.online\custom-paths.json（测前已备份）
EXE --zidu-scan           # items=1 bytes=61790840 skipped=[]
EXE --zidu-clean          # 真实删除，目录走回收站
EXE --restore-i <$I 路径>  # 从回收站还原
```

## 结果 1：无占用文件时的删除 → 还原闭环（通过）

| 步骤 | 观测 |
|---|---|
| `--zidu-scan` | `paths=1 items=1 bytes=61790840 skipped=[]`，与 `before.tsv` 合计完全一致 |
| `--zidu-clean` | 墙钟 1 s，`moved=1 bytes=61790840 locked=0 failed=[]`，退出码 0；`tree/` 整个消失 |
| 回收站 | 产生 `$IDustless_4260_18f326868fe06fd0_0_0`，解析出的原路径为 sandbox `tree`，size 61,790,840 |
| `--restore-i` | `{"bytes":61790840,"event":"restore","ok":true,"path":"…\destructive-20261221\tree"}`，退出码 0 |
| 还原后校验 | `before_files=38 after_files=38`，`missing=[] extra=[] size_mismatch=[] sha_mismatch=[]`，`ALL_MATCH=true` |

结论：**删除 → 回收站 → 按 `$I` 记录还原**这条路，内容级完全可逆，38/38 文件字节一致。

一个瑕疵：`chmod 444` 的只读属性在还原后丢失（`readonly_attr_kept=false`），内容不受影响。

## 结果 2：树里有一个被占用文件（暴露缺陷）

### 2a. 第一次（进程挂死）

- `--zidu-clean` 启动后 **6 分钟以上无任何进展**：`tree/` 仍是 38 个文件一个没少，进程 CPU 时间不再增长（0.3125 s → 0.3125 s），10 个线程全部处于 `Wait`（主线程 `WaitReason=UserRequest`）。
- 宿主 `timeout` 未设，命令被移到后台；期间回收站 `$I` 计数从 8584 涨到 8597（与本次删除无关的第三方写入）。
- 处置：`Stop-Process -Id 6616 -Force`。
- 附注：同时存在一个无参数启动的 GUI 实例（PID 13828，11:05 启动），与本次 CLI 并发。

### 2b. 第二次（快速失败）

- 重建同一棵树、重新独占上锁，`timeout 90` 下 **3 s 返回，退出码 0**：

```
zidu-clean moved=0 bytes=0 locked=0 locked_owners=[] failed=[("…\destructive-20261221\tree",
"回收站拒绝：回收失败；源或可恢复状态已保留：拒绝访问。 (os error 5)")]
```

- `tree/` 仍是 38 个文件一个没少。

### 两次差异未定位

2a 的挂死与 2b 的快速失败，环境差异只有「并发 GUI 实例的自动清理是否正在写回收站」这一项无法排除；本轮没有复现到同一挂死状态，不写成「必现」，按偶发记录。

## 缺陷

**D-1（已修）整棵回收遇到占用文件时零删除，且不点名是哪个文件**

目录（`kind=dir`、无通配符）走「整棵同卷事务改名」：只要树里有一个文件被别的进程打开，整棵改名就以 `ERROR_ACCESS_DENIED` 失败，`moved=0`、`bytes=0`，`failed` 里只有一条目录级拒绝。用户视角是「点了清理什么都没删，还说拒绝访问」，既拿不到释放空间，也不知道该关掉哪个程序。

**D-2（未修）清理调用偶发无限期挂起**

见 2a：主线程阻塞在同步等待，无 CPU 消耗、无输出、无超时。当前没有任何看门狗，只能靠人工结束进程。

## D-1 的修法

`native/src/custom_paths.rs` 新增 `salvage_tree()`：整棵改名失败后，退一步逐文件送回收站——

- 能删的照删，`moved` / `bytes` 按文件累加，清单照写（`manifest::record_sized`）；
- 被占用的记 `locked` 并点名到 `failed`（`file_cleanup::record_locked`）；
- 逐文件失败条目上限 20 条，避免一棵脏树把 `failed` 撑爆；
- 最后自底向上 `remove_dir` 收掉空目录骨架；仍有占用文件的目录会 `ERROR_DIR_NOT_EMPTY` 失败，原样保留，用户能看见残留是哪个文件；
- 至少一个文件成功时，额外留一条整棵原因说明，避免只看到「已部分清理」而不知道原委。

影响范围：只改「自度（自定路径）」的目录清理分支。`file_cleanup.rs` 里 Temp 等目录仍走整棵 `recycle_tree`，同样的占用场景仍是零删除，见「待办」。

## D-1 修后的实测（release-fast 验证版）

同一棵树（38 文件 / 61,790,840 B）、同一个文件被独占：

| 项 | 修前（0.24.2） | 修后（验证版） |
|---|---|---|
| 退出码 / 墙钟 | 0，3 s | 0，6 s |
| `moved` | 0 | **37** |
| `bytes` | 0 | **61,786,744**（= 61,790,840 − 4,096，正好少那一个被占用文件） |
| `locked` / `locked_owners` | 0 / `[]` | **1 / `["pwsh.exe"]`** |
| `failed` | 1 条目录级「拒绝访问」 | 2 条：被占用文件 +4,096 B 具名（`os error 32`），整棵失败原因留作说明 |
| 磁盘残留 | 38 个文件 | **1 个文件**（`edge/locked_by_holder.txt`）与它的父目录 |

`locked` 计数能对上，靠的是新增的 `is_share_violation()`：`recycle.rs` 走 `io::Error::other(...)` 时外层的 `raw_os_error()` 已经丢了，只判外层会把「被占用」误判成普通失败，所以先沿 `source()` 链挖内层码，再补一次 `(os error 32/33)` 文本判定。

单元测试新增 `custom_paths::tests::share_violation_survives_one_wrapper_layer`：raw 32/33 判真、raw 5 判假、被 `format!` 包过一层后 `raw_os_error()==None` 仍判真。全量 `cargo test`：**125 passed；0 failed；2 filtered out**。

## 正式产物（0.24.3）复测

被测产物：`native/target/release-gnu/release/omnisweep-native.exe`，`[profile.release]` 构建，
SHA-256 `033709fffd5067f5f750421eb8b678fd1a77a9e5f20e6d5f7f99ad7672ba8728`，19,691,520 B，来源提交 `9cc4fee`。
（上面的 6 s 数据来自 `release-fast` 验证版，不是发布口径，故另跑本轮。）

### A 轮：树里仍有一个被占用文件

同一棵 38 文件 / 61,790,840 B 的树，`edge/locked_by_holder.txt` 被另一个 pwsh 以 `FileShare::None` 独占。

| 项 | 值 |
|---|---|
| `--zidu-add` / `--zidu-scan` | `total=1`；`paths=1 items=1 bytes=61790840 skipped=[]` |
| `--zidu-clean` 退出码 / 墙钟 | 0 / **2,405 ms** |
| `moved` / `bytes` | **37** / **61,786,744**（= 61,790,840 − 4,096） |
| `locked` / `locked_owners` | **1** / `["pwsh.exe"]` |
| `failed` | 2 条：`…\tree\edge\locked_by_holder.txt`「另一个程序正在使用此文件… (os error 32)」+ 整棵失败说明 |
| 磁盘残留 | 仅 `tree/edge/locked_by_holder.txt`（4,096 B）与父目录 `edge` |

与 `release-fast` 验证版同结论（37 个可删项全部真实进回收站、具名点名占用者），墙钟由 6 s 降到 2.4 s。
`last-clean.tsv` 追加 37 行（来源列 `自度`，路径逐条可查），回收站 `$I` 相应新增 37 条。

### B 轮：无占用时的整棵删除 → 还原闭环

重建同一棵树后不加占用，先 `--zidu-add`，再 `--zidu-clean`：

| 步骤 | 观测 |
|---|---|
| `--zidu-clean` | 退出码 0，墙钟 **1,671 ms**，`moved=1 bytes=61790840 locked=0`，`tree/` 整个消失 |
| 回收站 | 新增一条 `$IDustless_342c_18f32aa70fca59d0_0_0`（`$R` 同名换前缀） |
| `--restore-i` | 退出码 0，墙钟 **2,597 ms**，`{"bytes":61790840,"event":"restore","ok":true,"path":"…\destructive-20261221\tree"}` |
| 还原后校验 | `before_files=38 after_files=38`，`missing=[] extra=[] size_mismatch=[] sha_mismatch=[]`，`ALL_MATCH=true` |
| 只读属性 | `readonly_attr_kept=false`（`chmod 444` 的那个文件还原后不再只读，内容不差） |

结论：正式产物上，**删除 → 回收站 → 按 `$I` 还原**依旧 38/38 字节一致；占用场景从零删除变成 37/38 可删。

### D-3（新发现，未修，不影响 GUI 用户）重复添加同一路径会让清理多出一条假失败

自检入口 `--zidu-add` 直接 `list.push(cp)`，不查重；GUI 的 `add_custom_path()`（`main.rs:787`）有
`list.iter().any(|p| p.path.eq_ignore_ascii_case(&cp.path))` 去重，会提示「这条路径已经在列表里了」。
本轮 B 轮里正是因为 A 轮已加过同一路径、B 轮又加一次，`--zidu-scan` 出现 `items=2` 且两条同路径同字节数，
`--zidu-clean` 在第一条整棵成功后对第二条报 `读取失败：系统找不到指定的文件。 (os error 2)`——
`moved=1` 是对的，但用户会看到一条红字失败，误以为没删干净。

影响面：只要不经 GUI 手写配置或用自检入口，GUI 用户走不到。修法（0.24.4）：把 `--zidu-add` 分支改成复用
`add_custom_path()` 的去重判定，或直接在 `custom_paths::` 提供一个 `add_unique()` 给两处共用。

### 0.24.4 轮次：去重 + 看门狗一起复测

被测产物：`006c709` 构建的正式 exe，SHA-256 `772ffe53602589d29bfbe3b92b19cd21b0af090cf6b330038c29fe0be36b53c4`，19,695,616 B。

| 场景 | 结果 |
|---|---|
| A：树里 1 个文件被独占 | 退出码 0，2,609 ms，`moved=37` / `bytes=61,786,744` / `locked=1` / `locked_owners=["pwsh.exe"]`；`failed` 2 条；磁盘只剩那 1 个 4 KB 文件 |
| 同一路径连加两次 | 第二次输出 `zidu-add dup … total=1`；`--zidu-scan` 仍是 `paths=1 items=1 bytes=61790840`（修前会翻成 `paths=3 items=3 bytes=185372520`，并让 `locked` 记 3 次、`failed` 6 条重复） |
| A 轮挂死看门狗 | 阈值压到 10 s（`DUSTLESS_STALL_SECS=10`），2.6 s 的正常清理**未触发**、未出现 `exit 3` |
| B：无占用整棵删除 → 回收站 → 还原 | `moved=1` / `bytes=61,790,840`，908 ms；`--restore-i` 2,110 ms，`ok=true`；还原后 38/38 文件 size 与 sha256 全一致（`ALL_MATCH=true`），只读属性仍丢失 |

结论：D-3 已消（去重生效，重复项不再制造假失败），D-2 的看门狗只在真挂死时动手（本轮只验了不误杀）。

### 0.24.5 轮次：只读属性为什么丢，以及丢在哪一步

先把「丢」拆成三步分别观测（沙箱 `.tools/tmp/k4/`：3 个文件，其中 2 个 `ReadOnly`）：

| 步骤 | 观测 | 结论 |
|---|---|---|
| 清理后看回收站里的 `$R` | `ro.txt`、`ro2.txt` 仍是 `ReadOnly, Archive` | **回收站没丢属性**，问题不在保存侧 |
| 还原后看目标目录 | 两个文件都变回 `-rw`（无只读位） | 丢在还原侧 |
| 还原后看 `$I` / `$R` 是否还在 | 两者都还在；`restore-copy-state` 里新增一条 `.done` 标记 | 这次还原走的是**复制退路**，不是 Shell 移动 |

所以根因是复制通道：`copy_file_new` 用 `io::copy` + `create_new` 建新文件，新文件默认无 `FILE_ATTRIBUTE_READONLY`，
而 `copy_dir_all` 逐件复制时没人把源文件的属性带过来——Shell 移动本身会保留属性，但只要落到复制退路就一定掉。

修法（`native/src/undo.rs`）：复制成功后 `mirror_readonly($R, 目标)` 按**相对路径**把只读位补回去
（目标被 Shell 改名成 `(restored)` 也照样对齐，因为不按文件名映射），best-effort：补不上不影响已写好的副本。

修后实测（同一脚本、同一棵树）：

| 场景 | 修前 | 修后 |
|---|---|---|
| 3 文件小树（2 个只读）还原后属性 | 两个都掉成可写 | `ro.txt` / `ro2.txt` 仍 `ReadOnly, Archive`，`plain.txt` 仍可写 |
| 38 文件 / 61,790,840 B 整棵还原 | `readonly_attr_kept=false` | `readonly_attr_kept=True`，`ALL_MATCH=true`，`missing=[] extra=[] size_mismatch=[] sha_mismatch=[]` |

#### 正式产物（`88cf248`）复测

被测产物：SHA-256 `744e422a0e4e8dfc69e642c3074c86d25171413579d02c35155ece3b5e9addd7`，19,696,640 B。

| 项 | 值 |
|---|---|
| B 轮 `--zidu-clean` | 退出码 0，**65 ms**，`moved=1` / `bytes=61,790,840` |
| B 轮 `--restore-i` | 退出码 0，**3,554 ms**，`ok=true` |
| 还原后校验 | 38/38 size+sha256 全一致，**`readonly_attr_kept=True`**（修前 `False`） |
| A 轮（1 个文件被独占） | 退出码 0，**3,595 ms**，`moved=37` / `bytes=61,786,744` / `locked=1` / `locked_owners=["pwsh.exe"]`，`failed` 2 条，残留 1 个 4,096 B 文件 |

#### Shell 通道与 rename 通道：两条都指望不上

用 `DUSTLESS_COM_TRACE=1` 跑一次还原，Shell 通道的痕迹是 `move hr=0`、`perform hr=0`，但 `$R` 仍在原地、
目标目录没出现——报成功却没搬。于是本版让 `fs::rename` 排在它前面，实测同样不行：

```
Move-Item -LiteralPath $R -Destination ... : Access to the path is denied.（53 ms 失败）
```

回收站目录受 ACL 保护，`$R` 搬不出来。所以**实际仍走复制通道**，还原 38 文件约 3.5 s；`rename` 只多花一次
失败的 syscall 就落到复制，对本版不是性能收益，只把一个"能不能"的问题答清楚：不能。

## 待办

1. `file_cleanup.rs` / `clean.rs` 的目录清理同样接入逐文件退路（同 D-1 的失效模式）。—— 已核实**不需要**：`file_cleanup.rs:1005` 的 `whole_dir` 失败本来就 `batch.push(Job::Files)` 退回逐件，逐件路径也已判 `is_locked`。
2. 给清理调用加超时看门狗：超过 N 秒无进展时中断并汇报，不让界面或 CLI 无限期挂起（D-2）。—— 0.24.4 已做（`progress::spawn_stall_watch`），端到端触发见下面的 K5 轮次（已验「该杀时杀」）。
3. 还原后恢复只读属性（目前 `$R` 侧属性在还原时丢失）。—— 0.24.5 已做（复制通道补 `mirror_readonly`）。
4. 复现 2a 的挂死条件：把「GUI 实例并发清理 + CLI 清理」做成固定场景再测三轮。—— 已做，六轮未复现，见下面的 K5 轮次。
5. `--zidu-add` 与 GUI 共用去重逻辑（D-3）。—— 0.24.4 已做（`custom_paths::push_unique`）。
6. 查清 Shell 移动（`IFileOperation::MoveItem` 从 `$R` 搬出）为什么总是失败、落入复制退路：若能走移动通道，还原会更快且天然保住全部属性。

## 0.24.6 轮次：还原提速（两条死通道都跳过）

先量了硬件下限：同一棵树（38 文件 / 61,790,840 B / 12 目录）用 `shutil.copytree` 同卷复制，
**180 ms**（约 335 KB/ms）。也就是说 0.24.5 还原花的 3,554 ms 里，真正搬数据的部分不到 0.2 s，
其余两秒多全耗在两条注定失败的通道上：每件先 `fs::rename`（53 ms 后被 ACL 拒绝），再
`IFileOperation`（hr=0 但不搬，白跑一次 COM）。

改法：`restore_one` 生产路径直接进复制通道（`restore_one_impl` 保留注入口，单测仍覆盖 rename / Shell 退路）；
复制缓冲从 `io::copy` 的 8 KB 换成按文件大小取 64 KB–1 MB（Windows 上 `io::copy` 没有
`sendfile`/`copy_file_range` 特化，61 MB 要七千多次 read/write）。

本机实测（dev profile，未优化，只看相对变化）：

| 轮次 | 内容 | 墙钟 | 结果 |
|---|---|---|---|
| A | `--zidu-clean` 清整棵树 | 2,309 ms | `moved=1 bytes=61,790,840 locked=0 failed=[]` |
| B | `--restore-i` 还原 | **1,039 ms** | `ok=true`、38/38 size+sha256 一致、`readonly_attr_kept=True`、`ALL_MATCH=true` |

对照 0.24.5（release）的 3,554 ms，同环境下少了约 2.5 s；1,039 ms 仍高于 180 ms 的硬件下限，
差别来自逐件 `open`（安全软件扫描）与逐件属性镜像，留作后续观察项，不再本版处理。

## K5 轮次：2a 的挂死还复现得了吗（0.24.6 之后）

把 2a 的场景固定下来：重建 38 文件树 → 用 `hold.ps1` 独占 `edge/locked_by_holder.txt` →
`DUSTLESS_STALL_SECS=10` 跑 `--zidu-clean`（外层 120 s 超时兜底）。判据：exit 0 正常、
exit 3 看门狗判定挂死、exit 124 外层杀掉。

| 层 | 轮次 | 出口 | 墙钟 | 结果 |
|---|---|---|---|---|
| 纯 CLI | 1 / 2 / 3 | 0 / 0 / 0 | 3,886 / 2,955 / 3,078 ms | 每轮 `moved=37 bytes=61,786,744 locked=1 locked_owners=["pwsh.exe"]`，树里只剩被占用那 1 个文件 |
| 并起一个无参数 GUI | 1 / 2 / 3 | 0 / 0 / 0 | 2,347 / 2,798 / 2,733 ms | 同上 |

**六轮都没有复现挂死**，也没有一次被看门狗判为 stalled。两个必须写清的事实：

- 并起 GUI 的那三轮里，新实例**根本没跑起来**：`tray::acquire_single_instance()` 检测到已有实例后
  静默 `exit 0`（`gui_alive_during_clean=false`）。所以那三轮的「GUI 并发」是我以为有、实际没有。
- 但 2a 现场的 GUI 实例**至今仍在运行**（PID 13828，11:05:07 启动，`ps` 可见），
  它在这六轮里全程存在——也就是说「CLI 清理 + 一个活着的 GUI 实例」这个条件，六轮都真的成立。

对 2a 的机制判断也变了：2a 卡住时 `tree/` 一件没少、CPU 不涨，说明停在**整棵 rename** 那一步的同步等待里；
D-1 之后整棵失败会立刻退到 `salvage_tree()` 逐件送，实测每轮 3 s 左右返回（含 2 条 `failed` 说明），
不再有那个 6 分钟停住的状态。**结论：2a 的挂死在本机已不可复现，风险降级为「不可复现但看门狗兜底」。**

### 看门狗的「该杀时杀」（端到端）

之前只验过「不误杀」，没验过「该杀时杀」。为此加了一个只在设环境变量时生效的测试钩子
`DUSTLESS_TEST_STALL_MS`（`main.rs` 的 `--zidu-clean` 分支，进 `clean_with` 前 `sleep` 指定毫秒，
期间不产生 tick、不吃 CPU，正是挂死的形态）：

| 用例 | 环境 | 出口 | 墙钟 | stderr |
|---|---|---|---|---|
| 人为挂死 | `DUSTLESS_STALL_SECS=10` + `DUSTLESS_TEST_STALL_MS=20000` | **3** | 11,664 ms | `zidu-clean stall: 连续 11 秒没有任何进展，进程 CPU 时间也不再增长；清理卡在系统调用里（多半是回收站的模态等待）。已完成的条目已写入清单，退出码 3。` |
| 正常清理 | 只设 `DUSTLESS_STALL_SECS=10` | 0 | 922 ms | 空 |

阈值 10 s，实际 11.6 s 时退出（含一次 1.5 s 的 CPU 复核），符合设计；正常清理 922 ms 未被打断。
也就是说，**真出现 2a 那种无限期挂起时，进程不会等人来 `Stop-Process`，最多多等阈值的四分之一。**

## 证据路径

- 沙箱与脚本：`.tools/tmp/destructive-20261221/`（`setup.py`、`check.py`、`hold.ps1`、`before.tsv`、`before-run1.tsv`）
- 验证版输出：`zidu-scan.txt`、`zidu-clean.txt`、`repro-clean.out/.err`、`repro2.out/.err`、`restore.out`
- 正式产物输出（A 轮）：`rc-a-add.txt`、`rc-a-scan.txt`、`rc-a-clean.txt`
- 正式产物输出（B 轮）：`rc-b-clean.txt`、`rc-b-restore.txt`
- 备份：`custom-paths.json.bak`、`last-clean.tsv.bak`（测前，可回滚配置与清单）；测后 `custom-paths.json` 已还原为 `{"paths": []}`
- K5 轮次：`k5-run.py` / `k5-gui-run.py`（场景脚本）、`k5-rounds.txt`（六轮记录）、`k5-r{1,2,3}.out/.err`、`k5g-r{1,2,3}.out/.err`、`k5-watch-stall.out/.err`、`k5-watch-normal.out/.err`