# Dustless 0.24.2（原生 Rust 线）

> 本说明只对应下面这一个产物。文中每个数字都来自本轮的构建产物或实际运行，未运行的项一律标注
> `[暂缓，未运行]` 或 `NOT_OBSERVED`。

## 产物

| 项 | 值 |
|---|---|
| 文件 | `omnisweep-native.exe` |
| 版本 | `0.24.2`（`native/Cargo.toml:3`，包名 `omnisweep-native`） |
| 产物 SHA-256 | `ef00828c017b98a72b70562e8289c34b59bf812cfc9c983b187781039778022c` |
| 字节数 | `19,674,624` |
| 构建 profile | `release`（`[profile.release]`，未改） |
| 来源提交 | `2dc319def7018408bdb54e862a809cf19b4af7cb`（分支 `codex/dustless-archive`） |
| 构建快照 | `.tools/rc-src-v0242`（`git archive` 自上述提交，`snapshot_utc = 2026-12-21T02:10:13.230Z`） |
| 源码脏标记 | `source_dirty = false` |
| 构建墙钟 | `1270` 秒（GNU 便携工具链 `1.100.1-x86_64-pc-windows-gnu`，`--offline`） |
| 就绪校验 | `READY_FOR_MANUAL_GUI_REVIEW`，退出码 0，17 项全过（`.tools/tmp/rc-readiness-2dc319d.txt`） |

侧车：`omnisweep-native.build.json`（`profile=release`、`source_commit` 同上、`source_dirty=false`、`recorded_utc = 2026-12-21T02:34:03.6278058Z`）。

## 本轮修复（相对 0.24.1）

本版是 UI 审计收口的补丁版，不改清理引擎、不改 `--ai` 协议、不改退出码。

### 1. 概览页当前清理项路径字对比度（N1，提交 `16b23ae`）

`native/ui/home.slint` 进度行里当前项路径文字原本用 `T.ink-4`，纸底对比度 2.81:1（低于 4.5:1）。
改为 `T.ink-3`，对比度 4.87:1；与同一行的剩余字段层级一致。

### 2. 动效可退（AC1，提交 `86760a5`）

`native/ui/*.slint` 共 12 处 `animate` 的时长（以及唯一一处 `delay`）改为由 `reduce-motion` 开关控制：
`duration: root.reduce-motion ? 0ms : 原值; delay: root.reduce-motion ? 0ms : 原值;`。

| 文件 | 位置 | 动效 | 原时长 |
|---|---|---|---|
| `shell.slint` | :58 | 遮罩 `opacity` | 140 ms |
| `shell.slint` | :91 | 导航项文字 `color` | 140 ms |
| `shell.slint` | :116 | 按钮 `background` | 120 ms |
| `shell.slint` | :449、:642 | 窗口按钮 / 侧栏 `width` | 160 ms（`ease-out`） |
| `shell.slint` | :481 | 列表项 `background` | 120 ms |
| `disk.slint` | :170、:435 | 行 / 按钮 `background` | 120 ms |
| `guizang.slint` | :225 | 行 `background` | 120 ms |
| `move.slint` | :265 | 行 `background` | 120 ms |
| `home.slint` | :363、:364 | 进度条 `y`（420 ms）、`opacity`（260 ms + 260 ms delay） | 420 / 260 / 260 ms |

- `NavRow`、`WinBtn`、`DiskPane`、`GuizangPane`、`MovePane` 新增 `in property <bool> reduce-motion: false;`，
  `shell.slint` 把宿主的值透传到 8 个 `NavRow`、3 个 `WinBtn` 及 `DiskPane` / `MovePane` / `GuizangPane` 实例；
  `HomePane` 直接用自身的 `root.reduce-motion`。
- **默认值仍为 `false`，行为与 0.24.1 不变**；开关为 `true` 时所有过渡退化为瞬时（0 ms）。

### 3. 未按审计建议改动的项

- **G1**（`guizang.slint` 圆点 `y:` 换 `vertical-alignment: center`）：Slint 编译报
  `Unknown property vertical-alignment in Rectangle`，保持原样。
- UI 审计其余建议项 H1 / K1 / SH1 / ST2 / Z5 / M1 / A1 本版未改。

## 测试与校验

| 项 | 结果 |
|---|---|
| `scripts/test-native-ui-readiness.ps1`（本版 exe） | `READY_FOR_MANUAL_GUI_REVIEW`，exit 0，17 passed / 0 failed（`.tools/tmp/rc-readiness-2dc319d.txt`） |
| `scripts/verify-ai-protocol.ps1`（本版 exe） | `passed=true`，7/7 用例全过（`list`→0、`unknown_item`→2、`invalid_budget`→2、`misspelled_dryrun`→2、`progress_dry_run`→0、`clean_needs_admin`→4、`dangerous_refused`→2）；`exit4_needs_admin_verified=true`、`p5_live_progress_stream_verified=false`（`.tools/tmp/ai-protocol-2dc319d.json`） |
| 预览帧逐像素对比（本版 exe vs 0.24.1，9 对） | **9/9 对像素差异为 0**（见下） |
| `cargo test` | 本版未重跑（相对 0.24.1 仅 5 个 `.slint` 文件与 `home.slint` 一行颜色、版本号变更，无 `.rs` 改动） |

### 预览帧对比

用本版 exe 按 0.24.1 相同参数重抓 9 张只读预览帧
（`--disk-preview` 960×620 / 1200×800 / 1600×1000，`--disk-preview --preview-busy` 960×620 / 1200×800，
`--rules-preview` 960×620 / 1200×800 / 1600×1000 / 960×1000），9 张全部 exit 0、stderr 0 B，
与 0.24.1 的 `after-*.bmp` 同尺寸、逐像素差异 0。
说明 AC1 在默认（动效开）下不改变静帧渲染；N1 只影响概览页进度行，不在上述预览页内。

原始文件：`.tools/tmp/ui-audit-20261217/after-*.bmp`（0.24.1）、`v242-*.bmp`（本版）。

### 黑盒命令（本版 exe）

| 命令 | 退出码 | 墙钟 | stdout |
|---|---|---|---|
| `--ai list` | 0 | 2,051 ms | `version = "0.24.2"`，`items = 146` |
| `--ai scan --budget-ms 200` | 0 | 848 ms | `elapsed_ms = 200`、`total_bytes = 123,624,648`、`budget_exhausted = true`、`truncated = true`、20/20 项 `truncated` |
| `--ai clean --items recycle_bin` | 2 | 4,778 ms | `{"error":"refused: dangerous item requires interactive confirmation: recycle_bin","event":"error"}` |
| `--ai clean --items prefetch` | 4 | 860 ms | `{"event":"error","code":4,"reason":"elevation_required",…}`，零删除 |

上述四条 stderr 均为 0 B。`items` 数（0.24.1 时为 140）与 `total_bytes`（0.24.1 时为 18,857,585）
随机器当前状态变化，本版没有改动 `--ai list` / `scan` 的代码，两个版本数值差异不构成回归。
原始输出：`.tools/tmp/release-v0242/{list,scan200,clean_recycle,clean_prefetch}.{out,err}`。

## 退出码口径（未变）

| 码 | 含义 | 触发条件 |
|---|---|---|
| 0 | 成功 | 没有跳过、没有错误 |
| 2 | 参数错 / 拒绝 | `--items` 缺失、未知项、预算非法、含危险项（需要人工确认） |
| 3 | 部分失败 | 有占用、被拒、回收站满或记录到错误 |
| 4 | 需要提权 | `--ai clean` 整批项都属系统级目录 + 未提权（动手前判定，零删除） |

## 已知限制 / 本轮未验证

1. **[暂缓，未运行]** 真实删除、回收站清空、恢复、回滚：`NOT_OBSERVED`。
2. **[暂缓，未运行]** `reduce-motion = true` 分支未实机取帧（预览捕获只读系统 `SPI_GETCLIENTAREAANIMATION`，未注入该值）；
   该分支仅做了 Slint 编译校验（`.tools/tmp/slint-check-0242/app.rs`，零 Slint 告警）。
3. **[暂缓，未运行]** 概览页（`home`）不在预览捕获页内，N1 的改后帧未单独抓取，仅有代码与对比度数值。
4. UI 审计里的 ST1（真实窗口滚动帧）仍未取；G1 未改（原因见上）；其余建议项未改。
5. UI 审计的 S1/S2/Z1–Z4/C1/C2/T1 等通过结论沿用 `docs/UI-AUDIT-20261217-AFTER.md`（基于 0.24.1 exe，本版与之静帧一致）。
6. 吞吐类性能基准（`bench_delete_throughput` / `bench_scan_temp`）跳过；`--ai` 真实进度流（长任务）只验证 `--dry-run` 预览形状。
7. 空闲 CPU / 工作集未重测（沿用 0.24.0 的 2.33% 单核 / 44.55 MB，见 `docs/PERF-AUDIT-20261217.md`）。

## 版本线说明

本仓库有两条 tag 线：老 Tauri 线 `v6.6.4-ai.1 … v6.6.4-ai.13`，原生 Rust 线 `v0.14.0 …`（本版 `v0.24.2`）。
`v0.24.2` 属原生 Rust 线，与 `v6.6.4-ai.x` 不混用、不互相替代。

## 复核入口

- 构建记录：`.tools/tmp/build-release-v0242.record.txt`、`.tools/tmp/build-release-v0242.log`
- 侧车：`native/target/release-gnu/release/omnisweep-native.build.json`
- 就绪报告：`.tools/tmp/rc-readiness-2dc319d.txt`
- 协议报告：`.tools/tmp/ai-protocol-2dc319d.json`
- 黑盒原始输出（本版 exe）：`.tools/tmp/release-v0242/`
- 预览帧（0.24.1 / 0.24.2）：`.tools/tmp/ui-audit-20261217/after-*.bmp`、`v242-*.bmp`
- UI 审计：`docs/UI-AUDIT-20261217.md`、`docs/UI-AUDIT-20261217-AFTER.md`
- 上一版发布说明：`docs/RELEASE-NOTES-0.24.1.md`