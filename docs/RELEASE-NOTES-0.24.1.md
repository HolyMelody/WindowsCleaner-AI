# Dustless 0.24.1（原生 Rust 线）

> 本说明只对应下面这一个产物。文中每个数字都来自本轮的构建产物或实际运行，未运行的项一律标注
> `[暂缓，未运行]` 或 `NOT_OBSERVED`。

## 产物

| 项 | 值 |
|---|---|
| 文件 | `omnisweep-native.exe` |
| 版本 | `0.24.1`（`native/Cargo.toml:3`，包名 `omnisweep-native`） |
| 产物 SHA-256 | `1cfc76808948f4de6cd0f48f950688c09fb61dd9c89e0e409e66869e12bc18ce` |
| 字节数 | `19,669,504` |
| 构建 profile | `release`（`[profile.release]`，未改） |
| 来源提交 | `b5f98af27bb0535d976b57412f6dca1de994c392`（分支 `codex/dustless-archive`） |
| 构建快照 | `.tools/rc-src-v0241`（`git archive` 自上述提交，`snapshot_utc = 2026-12-17T13:40:23.999Z`） |
| 源码脏标记 | `source_dirty = false` |
| 构建墙钟 | `2896` 秒（GNU 便携工具链 `1.100.1-x86_64-pc-windows-gnu`，`--offline`） |
| 就绪校验 | `READY_FOR_MANUAL_GUI_REVIEW`，退出码 0，17 项全过（`.tools/tmp/rc-readiness-b5f98af.txt`） |

侧车：`omnisweep-native.build.json`（`profile=release`、`source_commit` 同上、`source_dirty=false`）。

## 本轮修复（相对 0.24.0）

0.24.0 发布说明「已知限制 8」里只报告未改的三处，本版全部修掉（细节与证据见 `docs/AUDIT-FIXES-20261217.md`）：

### 1. `--ai clean` 拒绝危险项（exit 2）

`recycle_bin` / `restore_points` / `hibernation` / `system_leftovers` 任一项出现在 `--items` 里（混合列表也算，
`--dry-run` 也不放行）→ 不执行、不试删，单行：

```json
{"error":"refused: dangerous item requires interactive confirmation: recycle_bin","event":"error"}
```

退出码 2。界面里的危险项仍由人工确认流程负责，不受影响。

### 2. 整批系统级项 + 未提权：动手前先判 exit 4

旧逻辑是「先真去删，删到 0 字节才说需要提权」：非提权下 `prefetch` 会删掉 4,096 B 后 exit 0、
`defender` 会删掉 77,824 B 后 exit 0，系统目录被动过、调用方却收不到提权信号。
现在整批 `needs_admin()` 且未提权时在调 `clean::run` 之前直接输出唯一一条
`{"event":"error","code":4,"reason":"elevation_required",…}` 并退出 4，一个目录都不碰。
混合批（含用户级项，如 `user_temp,prefetch`）行为不变（0 / 3）。

### 3. Mutex 毒化连锁

8 个文件 114 处 `.lock().unwrap()` 改为 `.lock().unwrap_or_else(|e| e.into_inner())`
（全仓剩余 0 处）；`rule_library.rs` 的 `on_zidu_cancel` 先克隆 `Arc` 释放锁再调用 `p.cancel()`。
涉及 `rule_library.rs`（含 60 s expiry 定时器里的 `MEASURED_AT` / `OWNER_INDEX`）、`main.rs`、
`health/scan/mod.rs`、`file_cleanup.rs`、`move_engine2/known_txn.rs`、`product_check.rs`、`progress.rs`、`recycle_sink.rs`。

### 4. `--ai scan --budget-ms` 成为总墙钟预算

- 整条 scan 共享一个截止时刻；预算用尽的项直接跳过并标 `truncated:true`；`Winapp2` 规则挂载也受截止时刻约束。
- 输出新增：逐项 `truncated`；顶层 `elapsed_ms`、`budget_exhausted`、`truncated`。

| 命令 | 0.24.0（已发布 exe） | 0.24.1 |
|---|---|---|
| `--ai scan --budget-ms 200` | 墙钟 8,167 ms（审计时 26,319 ms），`total_bytes=1,358,269,577`，无截断标记 | 墙钟 2,017 ms、`elapsed_ms=200`、`total_bytes=18,857,585`、`budget_exhausted=true`、20/20 项 `truncated` |
| `--ai scan`（默认 400 ms） | — | 墙钟 2,101 ms、`elapsed_ms=400`、`total_bytes=157,270,708`、20/20 项 `truncated` |
| `--ai scan --budget-ms 3000` | — | 墙钟 4,126 ms、`elapsed_ms=3000`、`total_bytes=861,764,003`、20/20 项 `truncated` |

（墙钟含进程启动约 1.2 s 固定成本；`elapsed_ms` 只计 scan 本体。）

## 测试与校验

| 项 | 结果 |
|---|---|
| `cargo test --offline -- --test-threads=1 --skip bench_delete_throughput --skip bench_scan_temp` | **124 passed；0 failed；2 filtered out**（在 `772dac4` 工作树执行；其后到本版只有版本号提交） |
| `scripts/verify-ai-protocol.ps1`（本版 exe） | `passed=true`，7/7 用例全过（`list`、`unknown_item`、`invalid_budget`、`misspelled_dryrun`、`progress_dry_run`、`clean_needs_admin`→exit 4、`dangerous_refused`→exit 2），`exit4_needs_admin_verified=true`、`p5_live_progress_stream_verified=false`（`.tools/tmp/ai-protocol-b5f98af.json`） |
| `scripts/test-native-ui-readiness.ps1`（本版 exe） | `READY_FOR_MANUAL_GUI_REVIEW`，exit 0，17/17 通过 |

协议脚本顺带更新：`clean_needs_admin` 的主体由 `hibernation` 改为 `prefetch`（前者现在是 exit 2 拒绝，到不了 exit 4），
并新增 `dangerous_refused`（`--ai clean --items recycle_bin` → exit 2）。

## 退出码口径（与二进制实际行为一致）

| 码 | 含义 | 触发条件 |
|---|---|---|
| 0 | 成功 | 没有跳过、没有错误 |
| 2 | 参数错 / 拒绝 | `--items` 缺失、未知项、预算非法、**含危险项（需要人工确认）** |
| 3 | 部分失败 | 有占用、被拒、回收站满或记录到错误 |
| 4 | 需要提权 | `--ai clean` 整批项都属系统级目录 + 未提权（**动手前判定**，零删除） |

## 已知限制 / 本轮未验证

1. **[暂缓，未运行]** 真实删除、回收站清空、恢复、回滚：`NOT_OBSERVED`。
2. 吞吐类性能基准（`bench_delete_throughput` / `bench_scan_temp`）按要求跳过。
3. **[暂缓，未运行]** `--ai` 真实进度流（长任务）：只验证 `--dry-run` 预览形状。
4. 规则页搜索/折叠交互仍 `NO_EVIDENCE`；0.24.0 的 GUI 验收沿用 `docs/GUI-ACCEPTANCE-20261217-B.md`，本版未重测 GUI（本轮未改 UI 代码）。
5. 最小尺寸靠 200 ms 轮询夹回，不是 `WM_GETMINMAXINFO` 级别硬约束。
6. Mutex 毒化后继续工作：只做了代码替换 + 编译/单测，没有构造真实 panic 注入来触发毒化。
7. `--ai scan` 的墙钟仍含进程启动约 1.2 s，`--budget-ms` 只约束 scan 本体。
8. 0.24.0 的空闲 CPU（2.33% 单核）/ 工作集（44.55 MB）数字来自 `docs/PERF-AUDIT-20261217.md`，本版未重测资源占用。

## 版本线说明

本仓库有两条 tag 线：老 Tauri 线 `v6.6.4-ai.1 … v6.6.4-ai.13`，原生 Rust 线 `v0.14.0 …`（本版 `v0.24.1`）。
`v0.24.1` 属原生 Rust 线，与 `v6.6.4-ai.x` 不混用、不互相替代。

## 复核入口

- 构建记录：`.tools/tmp/build-release-v0241.record.txt`、`.tools/tmp/build-release-v0241.log`
- 侧车：`native/target/release-gnu/release/omnisweep-native.build.json`
- 协议报告：`.tools/tmp/ai-protocol-b5f98af.json`
- 黑盒原始输出（本版 exe）：`.tools/tmp/release-v0241/`（`list`、`scan200/400/3000`、`clean_recycle`、`clean_prefetch` 的 stdout/stderr）
- 修复记录：`docs/AUDIT-FIXES-20261217.md`
- 0.24.0 的发布说明（性能/GUI/抓帧）：`docs/RELEASE-NOTES-0.24.0.md`