# Dustless 0.24.4（原生 Rust 线）

> 本说明只对应下面这一个产物。文中每个数字都来自本轮的构建产物或实际运行，未运行的项一律标注
> `[暂缓，未运行]` 或 `NOT_OBSERVED`。

本版把「清理中途卡死」和「占用判定失准」两件事一起收掉：清理超过 3 分钟没有任何进展且进程 CPU 也停住时，
CLI 会自己退出来并把原因写清楚；同一路径重复加两次也不会再让扫描翻倍、清理多出假失败。

## 产物

| 项 | 值 |
|---|---|
| 文件 | `omnisweep-native.exe` |
| 版本 | `0.24.4`（`native/Cargo.toml:3`，包名 `omnisweep-native`） |
| 产物 SHA-256 | `772ffe53602589d29bfbe3b92b19cd21b0af090cf6b330038c29fe0be36b53c4` |
| 字节数 | `19,695,616` |
| 构建 profile | `release`（`[profile.release]`，未改） |
| 来源提交 | `006c709720f3c5e721129450742fbfbc56ad3ca1`（分支 `codex/dustless-archive`） |
| 构建快照 | `.tools/rc-src-v0244`（`git archive` 自上述提交，`snapshot_utc = 2026-12-21T05:59:19.169Z`） |
| 源码脏标记 | `source_dirty = false` |
| 构建墙钟 | `1051` 秒（GNU 便携工具链 `1.100.1-x86_64-pc-windows-gnu`，`--offline`） |
| 就绪校验 | `READY_FOR_MANUAL_GUI_REVIEW`，退出码 0，18 项全过、`warnings: []`（`.tools/tmp/rc-readiness-006c709.txt`） |

侧车：`omnisweep-native.build.json`（`profile=release`、`source_commit` 同上、`source_dirty=false`）。

## 本轮修复（相对 0.24.3）

### 1. 清理挂死看门狗（提交 `1d11aac`）

现场记录：`--zidu-clean` 出现过一次 **6 分钟无进展、无输出、CPU 时间不再增长**，只能人工结束进程。

`native/src/progress.rs` 新增：

- `Progress::beat()`：每次 `tick` / `finish_item` / 阶段切换都记一次「有进展」的毫秒时戳；
- `Progress::stalled_for()`：距最后一次进展过了多久；
- `Progress::spawn_stall_watch(limit, on_stall)`：后台线程，判据是 **连续 `limit` 没有 beat，且进程 CPU 时间（`GetProcessTimes`）在 1.5 s 复检窗口内增长不足 100 ms**——慢盘上的长单步（大目录整棵搬运）会让 CPU 时间继续涨，不会被误杀。

`--zidu-clean` 接的是 180 s 阈值（环境变量 `DUSTLESS_STALL_SECS` 可覆盖，排障时不必等满三分钟），
命中后向 stderr 打一行原因并 **退出码 3**；已完成条目早已写进 `last-clean.tsv`，回收站里也已落盘。

`--zidu-clean` 现在无条件给 `clean_with` 传进度总线（不再只在 `--progress` 时传），否则 tick 不发生、看门狗会把正常清理当挂死。

### 2. 占用判定收敛到一处（提交 `1d11aac`）

0.24.3 在 `custom_paths.rs` 里补的 `is_share_violation` 是**局部补丁**，而 `file_cleanup.rs` 的逐件删除仍用只看 `raw_os_error()` 的旧判定。真实数据流是：

```
purge::recycle_tree -> Result<_, String>            （错误只剩字符串）
  -> .map_err(io::Error::other)                     （raw_os_error() 变 None）
  -> recycle::send_to_bin 返回 io::Error            （外层无码，码在文本里）
```

所以判定必须「先沿 `source()` 链挖 Win32 码，再补 `(os error 32/33)` 文本兜底」。现已把这段逻辑收进
`recycle::{win32_code, is_locked}`，`custom_paths` 与 `file_cleanup` 共用同一处实现，删掉重复函数。

### 3. 自定路径去重（提交 `006c709`）

新增 `custom_paths::push_unique(list, cp)`：同一路径（大小写不敏感）已在表里就不再追加。
GUI 的 `add_custom_path()` 与自检入口 `--zidu-add` 共用它；`--zidu-add` 重复时打印 `zidu-add dup … total=N`。

本轮实测前，配置里已经积了 **3 条同一路径**（历次自检留下的），`--zidu-clean` 报 `locked=3`、`failed` 6 条重复；
修后同一操作是 `locked=1`、`failed` 2 条。

## 测试与校验

| 项 | 结果 |
|---|---|
| `cargo test`（跳过两个吞吐基准） | **128 passed / 0 failed / 2 filtered out**，4 s 内跑完（`.tools/tmp/d4-test.log`） |
| 新增单测 | `progress::tests::stall_watch_reports_when_nothing_beats`（真实起线程、1 s 内触发）、`progress::tests::beat_resets_the_stall_clock`、`recycle::tests::locked_detection_survives_the_string_wrapper`、`custom_paths::tests::push_unique_rejects_the_same_path_twice` |
| `scripts/test-native-ui-readiness.ps1`（本版 exe） | `READY_FOR_MANUAL_GUI_REVIEW`，exit 0，18 passed / 0 failed，`warnings: []`（带 `-ExpectedSourceCommit` 钉住 `006c709`） |
| `scripts/verify-ai-protocol.ps1`（本版 exe） | `passed=true`，7/7 用例全过；`exit4_needs_admin_verified=true`、`p5_live_progress_stream_verified=false` |
| 破坏性链路 A 轮（树里 1 个文件被独占） | 退出码 0，**2,609 ms**，`moved=37` / `bytes=61,786,744` / `locked=1` / `locked_owners=["pwsh.exe"]`，`failed` 2 条；磁盘只剩那 1 个文件 |
| 破坏性链路 B 轮（无占用，删除→回收站→还原） | `moved=1` / `bytes=61,790,840`，**908 ms**；`--restore-i` **2,110 ms**，`ok=true`；还原后 **38/38** 文件 size 与 sha256 全一致 |
| 去重实测 | 同一路径第二次 `--zidu-add` 输出 `zidu-add dup … total=1`；`--zidu-scan` 保持 `items=1 bytes=61,790,840` |
| 看门狗误杀检查 | A 轮把阈值设成 10 s（`DUSTLESS_STALL_SECS=10`）跑 2.6 s 的正常清理，未触发、未退出码 3 |

### 黑盒命令（本版 exe）

| 命令 | 退出码 | 墙钟 | stdout |
|---|---|---|---|
| `--ai list` | 0 | 1,640 ms | `version = "0.24.4"`，`items = 146` |
| `--ai scan --budget-ms 200` | 0 | 360 ms | `elapsed_ms = 200`、`total_bytes = 117,614,815`、`budget_exhausted = true` |
| `--ai clean --items recycle_bin` | 2 | 174 ms | `{"error":"refused: dangerous item requires interactive confirmation: recycle_bin",…}` |
| `--ai clean --items prefetch` | 4 | 170 ms | `{"code":4,"elevated":false,…,"reason":"elevation_required",…}`，零删除 |

四条 stderr 均为 0 B。`items`（146，与 0.24.2/0.24.3 一致）与 `total_bytes`（117,614,815；上一轮为 51,970,250）
随机器当前状态变化，本版未改 `--ai list` / `scan` 代码，数值差异不构成回归。
原始输出：`.tools/tmp/release-v0244/{list,scan200,clean_recycle,clean_prefetch}.{out,err}`。

## 退出码口径

与 0.24.2 起的口径一致，本版新增一条 CLI 场景：

| 码 | 含义 | 触发条件 |
|---|---|---|
| 0 | 成功 | 没有跳过、没有错误（含「部分文件被占用、其余已删」的自定路径清理） |
| 2 | 参数错 / 拒绝 | `--items` 缺失、未知项、预算非法、含危险项（需要人工确认） |
| 3 | 部分失败 / 清理超时 | 有占用、被拒、回收站满、记录到错误；或 `--zidu-clean` 命中挂死看门狗 |
| 4 | 需要提权 | `--ai clean` 整批项都属系统级目录 + 未提权（动手前判定，零删除） |

## 已知限制 / 本轮未验证

1. **[暂缓，未运行]** 看门狗的**端到端触发**：需要一个真实的「无进展 + CPU 静止」场景才能验，本轮只验了它不误杀（单测覆盖了触发逻辑本身）。
2. 命中看门狗时是 `std::process::exit(3)` 强退：理论上回收站可能留下未配对的 `$I`/`$R`。现有实现无法中断卡住的系统调用，这是「不让用户无限等」的代价。
3. **[暂缓，未运行]** 还原后仍不恢复只读属性（`readonly_attr_kept=false`），内容与 sha256 不受影响。
4. **[暂缓，未运行]** 回收站清空、真实用户文件恢复、真实系统目录清理：`NOT_OBSERVED`（本轮只用自建沙箱，测后 `custom-paths.json` 已还原为 `{"paths": []}`）。
5. **[暂缓，未运行]** `--ai` 真实进度流（长任务）只验证 `--dry-run` 形状；吞吐类基准（`bench_delete_throughput` / `bench_scan_temp`）跳过。
6. 本版未重抓预览帧、未重测空闲 CPU / 工作集：改动只在 `progress.rs` / `recycle.rs` 判定 / `custom_paths.rs` 去重 / `main.rs` 的 CLI 分支，没有 `.slint` 改动。

## 版本线说明

本仓库有两条 tag 线：老 Tauri 线 `v6.6.4-ai.1 … v6.6.4-ai.13`，原生 Rust 线 `v0.14.0 …`（本版 `v0.24.4`）。
`v0.24.4` 属原生 Rust 线，与 `v6.6.4-ai.x` 不混用、不互相替代。

## 复核入口

- 实测报告：`docs/DESTRUCTIVE-20261221.md`（含 0.24.4 轮次）
- 构建记录：`.tools/tmp/build-release-v0244.record.txt`、`.tools/tmp/build-release-v0244.log`
- 侧车：`native/target/release-gnu/release/omnisweep-native.build.json`
- 就绪报告：`.tools/tmp/rc-readiness-006c709.txt`
- 协议报告：`.tools/tmp/rc-protocol-006c709.txt`
- 黑盒原始输出：`.tools/tmp/release-v0244/`
- 破坏性实测原始输出：`.tools/tmp/destructive-20261221/rc4-a-clean.txt`、`rc4-b-clean.txt`、`rc4-b-restore.txt`
- 上一版发布说明：`docs/RELEASE-NOTES-0.24.3.md`
