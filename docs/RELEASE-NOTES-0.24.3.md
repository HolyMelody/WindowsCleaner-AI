# Dustless 0.24.3（原生 Rust 线）

> 本说明只对应下面这一个产物。文中每个数字都来自本轮的构建产物或实际运行，未运行的项一律标注
> `[暂缓，未运行]` 或 `NOT_OBSERVED`。

这是本线第一个带「破坏性链路实测」的补丁版：一个目录里只要有一个文件被别的程序占用，
旧版整棵回收会直接拒绝访问、零删除；本版改为逐文件退路，能删的全部真进回收站，被占用的点名到进程。

## 产物

| 项 | 值 |
|---|---|
| 文件 | `omnisweep-native.exe` |
| 版本 | `0.24.3`（`native/Cargo.toml:3`，包名 `omnisweep-native`） |
| 产物 SHA-256 | `033709fffd5067f5f750421eb8b678fd1a77a9e5f20e6d5f7f99ad7672ba8728` |
| 字节数 | `19,691,520` |
| 构建 profile | `release`（`[profile.release]`，未改） |
| 来源提交 | `9cc4feee4621daf9995feddbe4d6256f515b95ab`（分支 `codex/dustless-archive`） |
| 构建快照 | `.tools/rc-src-v0243`（`git archive` 自上述提交，`snapshot_utc = 2026-12-21T04:07:22.939Z`） |
| 源码脏标记 | `source_dirty = false` |
| 构建墙钟 | `1175` 秒（GNU 便携工具链 `1.100.1-x86_64-pc-windows-gnu`，`--offline`；同机另有编译任务抢核，故略快于 0.24.2 的 1270 s 属正常波动） |
| 就绪校验 | `READY_FOR_MANUAL_GUI_REVIEW`，退出码 0，17 项全过（`.tools/tmp/rc-readiness-9cc4fee.txt`） |

侧车：`omnisweep-native.build.json`（`profile=release`、`source_commit` 同上、`source_dirty=false`、`recorded_utc = 2026-12-21T04:29:43.0840023Z`）。

## 本轮修复（相对 0.24.2）

只改「自定路径（自度）」的目录清理分支，不改引擎其它路径、不改 `--ai` 协议、不改退出码。

### D-1：整棵回收遇到占用文件时零删除，且不点名是哪个文件（提交 `17d79e3`）

旧行为（0.24.2 实测）：一棵 38 文件 / 58.93 MiB 的目录树里只有 1 个文件被独占，`--zidu-clean`
直接 `moved=0 bytes=0`，`failed` 只有一条目录级 `回收站拒绝：…拒绝访问。 (os error 5)`，整棵树一个字节没删。

新行为：整棵同卷改名失败后，`native/src/custom_paths.rs` 的 `salvage_tree()` 退一步逐文件送回收站——

- 能删的照删，`moved` / `bytes` 按文件累加，清理清单（`last-clean.tsv`）照写；
- 被占用的记 `locked`，并按文件具名进 `failed`（`os error 32`），`locked_owners` 给出进程名；
- 逐文件失败条目上限 20 条，避免一棵脏树把 `failed` 撑爆；
- 最后自底向上 `remove_dir` 收掉空目录骨架，仍有占用文件的目录保留，残留可见；
- 至少一个成功时补一条整棵失败原因，说明「为什么还整棵失败」。

配套两个判据：`win32_code()` 沿 `source()` 链挖最内层 Win32 码，`is_share_violation()` 做 32/33 结构化判定，
并补一次 `(os error 32/33)` 文本判定——因为 `recycle.rs` 用 `io::Error::other(format!())` 把 raw 码只剩在文本里。
文件内 4 处 `crate::recycle::is_locked(&error)` 统一改为 `is_share_violation(&error)`。

### 破坏性链路实测（v0.24.3 正式产物口径）

完整方法与原始输出见 `docs/DESTRUCTIVE-20261221.md`。摘要：

| 场景 | 结果 |
|---|---|
| 树里有 1 个文件被独占（A 轮） | 退出码 0，**2,405 ms**，`moved=37` / `bytes=61,786,744` / `locked=1` / `locked_owners=["pwsh.exe"]`；`failed` 两条（具名 `os error 32` + 整棵说明）；磁盘只剩那 1 个被占用文件与父目录 |
| 无占用，整棵删除 → 回收站 → 还原（B 轮） | `moved=1` / `bytes=61,790,840`，1,671 ms；`--restore-i` 2,597 ms，`ok=true`；还原后 38/38 文件 size 与 sha256 全一致（`ALL_MATCH=true`） |
| 只读属性 | `readonly_attr_kept=false`——`chmod 444` 的文件还原后不再是只读，内容不受影响（已知限制，见待办 3） |

修前 `moved=0`，修后 `moved=37`：同一个占用场景，可释放空间从 0 变成 58.93 MiB 减去 4 KB。

### 新增单测

`custom_paths::tests::share_violation_survives_one_wrapper_layer`：raw 32/33 判真、raw 5 判假、
被 `format!` 包过一层后 `raw_os_error()==None` 仍判真。全量 `cargo test`：**125 passed / 0 failed / 2 filtered out**。

## 测试与校验

| 项 | 结果 |
|---|---|
| `scripts/test-native-ui-readiness.ps1`（本版 exe） | `READY_FOR_MANUAL_GUI_REVIEW`，exit 0，17 passed / 0 failed（`.tools/tmp/rc-readiness-9cc4fee.txt`） |
| `scripts/verify-ai-protocol.ps1`（本版 exe） | `passed=true`，7/7 用例全过；`exit4_needs_admin_verified=true`、`p5_live_progress_stream_verified=false`（`.tools/tmp/rc-protocol-9cc4fee.txt`） |
| `cargo test` | 125 passed / 0 failed / 2 filtered out |
| 破坏性链路 | 见上表，A/B 两轮均退出码 0 |
| 预览帧逐像素对比 | 本版未重抓（相对 0.24.2 的 `home.slint` 与动效改动未变，本版只动 `custom_paths.rs` 与版本号；沿用 `docs/UI-AUDIT-20261217-AFTER.md` 与 9/9 零差异结论） |
| 空闲 CPU / 工作集 | 未重测（本版无 UI 改动，沿用 0.24.0 的 2.33% 单核 / 44.55 MB） |

### 黑盒命令（本版 exe）

| 命令 | 退出码 | 墙钟 | stdout |
|---|---|---|---|
| `--ai list` | 0 | 2,650 ms | `version = "0.24.3"`，`items = 146` |
| `--ai scan --budget-ms 200` | 0 | 1,252 ms | `elapsed_ms = 201`、`total_bytes = 51,970,250`、`budget_exhausted = true`、`truncated = true` |
| `--ai clean --items recycle_bin` | 2 | 273 ms | `{"error":"refused: dangerous item requires interactive confirmation: recycle_bin","event":"error"}` |
| `--ai clean --items prefetch` | 4 | 257 ms | `{"code":4,"elevated":false,"error":"整批项都是系统级目录、当前未提权，没有清理任何内容",…,"reason":"elevation_required",…}`，零删除 |

四条 stderr 均为 0 B。`items`（0.24.2 时 146）与 `total_bytes`（0.24.2 时 18,857,585 → 本轮 51,970,250）
随机器当前状态变化；本版未改 `--ai list` / `scan` 代码，数值差异不构成回归。
原始输出：`.tools/tmp/release-v0243/{list,scan200,clean_recycle,clean_prefetch}.{out,err}`。

## 退出码口径（未变）

| 码 | 含义 | 触发条件 |
|---|---|---|
| 0 | 成功 | 没有跳过、没有错误 |
| 2 | 参数错 / 拒绝 | `--items` 缺失、未知项、预算非法、含危险项（需要人工确认） |
| 3 | 部分失败 | 有占用、被拒、回收站满或记录到错误 |
| 4 | 需要提权 | `--ai clean` 整批项都属系统级目录 + 未提权（动手前判定，零删除） |

注：`--zidu-clean` 在有占用文件时返回 0（部分成功），被占用项在 `locked` / `failed` 里可见。

## 已知限制 / 本轮未验证

1. **D-2（未修）** 清理调用偶发无限期挂起（实测中出现过一次 6 分钟无进展、无 CPU），当前无超时看门狗。
2. **Temp 等内置目录仍走整棵回收**：`file_cleanup.rs` / `clean.rs` 的目录分支没有接入逐文件退路，同样的占用场景仍是零删除。
3. 还原后不恢复只读属性（`$R` 侧属性丢失，内容不受影响）。
4. **D-3（新发现，未修）** 自检入口 `--zidu-add` 不去重（GUI 的 `add_custom_path()` 已去重），重复添加会让 `--zidu-clean` 多出一条 `读取失败 os error 2` 假失败。GUI 用户走不到。
5. **[暂缓，未运行]** 回收站清空、真实用户文件恢复、真实系统目录清理：`NOT_OBSERVED`（本轮只用自建沙箱）。
6. **[暂缓，未运行]** `--ai` 真实进度流（长任务）只验证了 `--dry-run` 形状；吞吐类基准（`bench_delete_throughput` / `bench_scan_temp`）跳过。
7. **[暂缓，未运行]** 本版未重抓预览帧、未重测空闲 CPU / 工作集（原因见「测试与校验」表）。

## 版本线说明

本仓库有两条 tag 线：老 Tauri 线 `v6.6.4-ai.1 … v6.6.4-ai.13`，原生 Rust 线 `v0.14.0 …`（本版 `v0.24.3`）。
`v0.24.3` 属原生 Rust 线，与 `v6.6.4-ai.x` 不混用、不互相替代。

## 复核入口

- 实测报告：`docs/DESTRUCTIVE-20261221.md`
- 构建记录：`.tools/tmp/build-release-v0243.record.txt`、`.tools/tmp/build-release-v0243.log`
- 侧车：`native/target/release-gnu/release/omnisweep-native.build.json`
- 就绪报告：`.tools/tmp/rc-readiness-9cc4fee.txt`
- 协议报告：`.tools/tmp/rc-protocol-9cc4fee.txt`
- 黑盒原始输出（本版 exe）：`.tools/tmp/release-v0243/`
- 破坏性实测原始输出：`.tools/tmp/destructive-20261221/rc-a-*.txt`、`rc-b-*.txt`
- 上一版发布说明：`docs/RELEASE-NOTES-0.24.2.md`
