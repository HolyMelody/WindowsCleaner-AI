# Dustless 0.24.5（原生 Rust 线）

> 本说明只对应下面这一个产物。文中每个数字都来自本轮的构建产物或实际运行，未运行的项一律标注
> `[暂缓，未运行]` 或 `NOT_OBSERVED`。

本版只做一件事：**把「还原」还原成还原**。从回收站拿回来的文件，内容、大小、只读属性都要和删之前一样；
顺带查清了还原链路上那个一直"报成功却没做事"的 Shell 调用。

## 产物

| 项 | 值 |
|---|---|
| 文件 | `omnisweep-native.exe` |
| 版本 | `0.24.5`（`native/Cargo.toml:3`，包名 `omnisweep-native`） |
| 产物 SHA-256 | `744e422a0e4e8dfc69e642c3074c86d25171413579d02c35155ece3b5e9addd7` |
| 字节数 | `19,696,640` |
| 构建 profile | `release`（`[profile.release]`，未改） |
| 来源提交 | `88cf24891be85e704e71bae2b2dcd7e6977510b0`（分支 `codex/dustless-archive`） |
| 构建快照 | `.tools/rc-src-v0245`（`git archive` 自上述提交，`snapshot_utc = 2026-12-21T08:18:55.337Z`） |
| 源码脏标记 | `source_dirty = false` |
| 构建墙钟 | `1614` 秒（GNU 便携工具链 `1.100.1-x86_64-pc-windows-gnu`，`--offline`） |
| 就绪校验 | `READY_FOR_MANUAL_GUI_REVIEW`，退出码 0，17 项全过、`warnings: []`（`.tools/tmp/rc-readiness-88cf248.txt`） |

侧车：`omnisweep-native.build.json`（`profile=release`、`source_commit` 同上、`source_dirty=false`）。

## 本轮修复（相对 0.24.4）

### 1. 复制恢复补回只读属性（提交 `fdd09d0`）

现场症状：`$I` 还原回来的文件，size 与 sha256 与删前完全一致，但 `chmod 444` 的那个不再只读
（`readonly_attr_kept=false`）。把「丢」拆成三步分别观测，结论很干脆：

| 步骤 | 观测 | 结论 |
|---|---|---|
| 清理后看回收站里的 `$R` | `ro.txt`、`ro2.txt` 仍是 `ReadOnly, Archive` | **回收站没丢属性** |
| 还原后看目标目录 | 两个文件都变回可写（无只读位） | 丢在还原侧 |
| 还原后看 `$I` / `$R` | 两者都还在，`restore-copy-state` 新增 `.done` 标记 | 这次走的是**复制退路**，不是移动 |

根因：`copy_file_new` 用 `io::copy` + `create_new` 建新文件，新文件默认没有 `FILE_ATTRIBUTE_READONLY`，
而 `copy_dir_all` 逐件复制时没人把源属性带过来。

修法：复制成功后 `mirror_readonly($R, 目标)` **按相对路径**把只读位补回去——目标被 Shell 改名成
`(restored)` 也照样对齐，因为映射的是相对路径而不是文件名；best-effort，补不上不影响已经写好的副本。

### 2. 还原优先同卷 `rename`（提交 `88cf248`）

用 `DUSTLESS_COM_TRACE=1` 跑一次还原，Shell 通道留下的痕迹是这样的：

```
[com] move hr=0
[com] perform hr=0
[com] released
```

`hr=0` 是 S_OK，但 `$R` 仍在原地、目标目录没出现——**Shell 报成功，什么都没搬**。于是每次还原都白跑
一次 COM 调用，再落回复制通道。

改法是让 `fs::rename` 排在 Shell 之前：同卷一次目录项改名，毫秒级，时间戳与全部属性原样跟过去。

**实测结论要打折**：回收站目录受 ACL 保护，`$R` 搬出会被拒绝。用 PowerShell 直接试同卷搬出：

```
Move-Item -LiteralPath $R -Destination ... : Access to the path is denied.（53 ms 失败）
```

所以本版发布产物上，**实际生效的仍是复制通道**（38 文件 / 61,790,840 B 的还原约 3.5 s），`rename` 只多花
一次失败的 syscall（微秒级）就落到复制。这条通道对本版不是性能收益，只是把"能不能用 rename"这个问题
问清楚了：**不能**。下一版要么改用 Explorer 的 Restore 语义（`IContextMenu` 的撤销动词 / 回收站命名空间里的
`IFileOperation`），要么把复制通道本身提速，否则这行代码属于死路径，应当删掉（见「已知限制」第 1 条）。

## 测试与校验

| 项 | 结果 |
|---|---|
| `cargo test`（跳过两个吞吐基准） | **131 passed / 0 failed / 2 filtered out**（`.tools/tmp/k4-test2.log`） |
| 新增单测 | `undo::tests::fallback_restores_readonly_flag`（复制通道补只读位）、`undo::tests::rename_channel_keeps_readonly_and_never_reaches_shell`、`undo::tests::rename_channel_respects_occupied_names` |
| 受影响旧用例 | `fallback_preserves_payload_and_occupied_names`、`unidentified_shell_move_never_starts_fallback_copy` 改为 `restore_one_impl(..., try_rename = false)`，显式跳过首选通道，退路仍被覆盖 |
| `scripts/test-native-ui-readiness.ps1`（本版 exe） | `READY_FOR_MANUAL_GUI_REVIEW`，exit 0，17 passed / 0 failed，`warnings: []`（带 `-ExpectedSourceCommit` 钉住 `88cf248`） |
| `scripts/verify-ai-protocol.ps1`（本版 exe） | `passed=true`，7/7 用例全过；`exit4_needs_admin_verified=true`、`p5_live_progress_stream_verified=false` |
| 破坏性 B 轮（无占用整棵删除 → 回收站 → 还原） | `--zidu-clean` **65 ms**，`moved=1` / `bytes=61,790,840`；`--restore-i` **3,554 ms**，`ok=true`；还原后 **38/38** size 与 sha256 全一致，**`readonly_attr_kept=True`**（修前 `False`） |
| 破坏性 A 轮（树里 1 个文件被独占） | exit 0，**3,595 ms**，`moved=37` / `bytes=61,786,744` / `locked=1` / `locked_owners=["pwsh.exe"]`，`failed` 2 条；磁盘只剩那 1 个 4,096 B 文件 |
| 小树单点验证（3 文件 / 2 个只读） | 修前两个只读位全掉；修后 `ro.txt`、`ro2.txt` 仍 `ReadOnly, Archive`，`plain.txt` 保持可写 |

### 黑盒命令（本版 exe）

| 命令 | 退出码 | 墙钟 | stdout |
|---|---|---|---|
| `--ai list` | 0 | 2,625 ms | `version = "0.24.5"`，`items = 147` |
| `--ai scan --budget-ms 200` | 0 | 486 ms | `elapsed_ms = 200`、`total_bytes = 53,947,285`、`budget_exhausted = true` |
| `--ai clean --items recycle_bin` | 2 | 4,276 ms | `{"error":"refused: dangerous item requires interactive confirmation: recycle_bin",…}` |
| `--ai clean --items prefetch` | 4 | 4,152 ms | `{"code":4,"elevated":false,…,"reason":"elevation_required",…}`，零删除 |

四条 stderr 均为 0 B。`items`（147）与 `total_bytes`（53,947,285）随机器当前状态变化，本版未改
`--ai list` / `scan` 代码，数值差异不构成回归；两条 `--ai clean` 的墙钟比 0.24.4 高一个数量级（4.2 s vs 0.17 s），
本轮未做归因，只在同一台机器、同一时刻观察到。

## 退出码口径

与 0.24.2 起的口径一致，本版未改：

| 码 | 含义 | 触发条件 |
|---|---|---|
| 0 | 成功 | 没有跳过、没有错误（含「部分文件被占用、其余已删」的自定路径清理） |
| 2 | 参数错 / 拒绝 | `--items` 缺失、未知项、预算非法、含危险项（需要人工确认） |
| 3 | 部分失败 / 清理超时 | 有占用、被拒、回收站满、记录到错误；或 `--zidu-clean` 命中挂死看门狗 |
| 4 | 需要提权 | `--ai clean` 整批项都属系统级目录 + 未提权（动手前判定，零删除） |

## 已知限制 / 本轮未验证

1. **[暂缓，未运行]** `rename` 通道在回收站目录上不可用（`Access to the path is denied`），本版实际仍是复制通道；
   那段代码属死路径，下一版删除或改走 Explorer Restore 语义。
2. **[暂缓，未运行]** Shell 通道（`IFileOperation::MoveItem`）报 `hr=0` 却不搬：已用 trace 证实现象，未查明
   究竟是回收站命名空间虚拟化还是 flags 问题。
3. **[暂缓，未运行]** 看门狗的**端到端触发**仍未观测到（需真实的「无进展 + CPU 静止」场景），只验了不误杀。
4. **[已知]** CLI 在 stdout 被提前关闭时 panic（`failed printing to stdout: 管道正在被关闭 (os error 232)`），
   已记入任务表 K7，本版未修。
5. **[暂缓，未运行]** 回收站清空、真实用户文件恢复、真实系统目录清理：`NOT_OBSERVED`（本轮只用自建沙箱，
   测后 `custom-paths.json` 已还原为 `{"paths": []}`）。
6. 本版未重抓预览帧、未重测空闲 CPU / 工作集：改动只在 `undo.rs` 的还原通道，没有 `.slint` 改动。

## 版本线说明

本仓库有两条 tag 线：老 Tauri 线 `v6.6.4-ai.1 … v6.6.4-ai.13`，原生 Rust 线 `v0.14.0 …`（本版 `v0.24.5`）。
`v0.24.5` 属原生 Rust 线，与 `v6.6.4-ai.x` 不混用、不互相替代。

## 复核入口

- 实测报告：`docs/DESTRUCTIVE-20261221.md`（含 0.24.5 轮次）
- 构建记录：`.tools/tmp/build-release-v0245.record.txt`、`.tools/tmp/build-release-v0245.log`
- 侧车：`native/target/release-gnu/release/omnisweep-native.build.json`
- 就绪报告：`.tools/tmp/rc-readiness-88cf248.txt`
- 协议报告：`.tools/tmp/rc-protocol-88cf248.txt`
- 黑盒原始输出：`.tools/tmp/release-v0245/`
- 破坏性实测原始输出：`.tools/tmp/destructive-20261221/rc5-a-clean.txt`、`rc5-b-restore.txt`、`rc5-b-check.txt`
- COM trace：`.tools/tmp/destructive-20261221/com-trace.err`
- 还原时序探针：`.tools/tmp/k4/restore_timing.py`
- 上一版发布说明：`docs/RELEASE-NOTES-0.24.4.md`
