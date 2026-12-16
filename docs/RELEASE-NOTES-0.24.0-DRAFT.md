# Dustless 0.24.0 — 发布说明草稿（DRAFT）

> **状态：DRAFT，不可直接发布。** 本稿为候选基线 `dbe9d5e751a4ae3c2bce772ebda94c3f21659176` 的静态整理；未完成真实任务验收、性能基准与人工 GUI 复核前，不得据此打 tag 或发 release。文中不含虚构发布日期，未实测数字一律标注限制。
>
> 版本号来源：`native/Cargo.toml:3` `version = "0.24.0"`（包名 `omnisweep-native`，`native/Cargo.toml:2`）。

## 候选产物（只读记录）

| 项 | 值 | 证据 |
|---|---|---|
| 来源提交 | `dbe9d5e751a4ae3c2bce772ebda94c3f21659176` | `native/target/release-gnu/release/omnisweep-native.build.json:11`；`.tools/tmp/rc-readiness-dbe9d5e.json:9` |
| 分支 | `codex/dustless-archive` | build.json `source_branch: 12` |
| 产物 SHA-256 | `12d6023a36df17d575f7ed6dded0accdf25e63a176717403338dbd601193b185` | build.json `artifact_sha256: 7`；readiness JSON `actual_sha256: 7` |
| 产物字节数 | `19,662,336` | build.json `artifact_bytes: 8`；readiness JSON `actual_bytes: 8` |
| 构建 profile | `release` | build.json `profile: 5` |
| 源码脏标记 | `source_dirty: false` | build.json `:13` |
| 就绪结论 | `READY_FOR_MANUAL_GUI_REVIEW`，退出码 `0`，17 项检查全部通过 | `.tools/tmp/rc-readiness-dbe9d5e.json:2–3`，`checks` 数组 17 条（`:11–96`） |

> 就绪脚本只校验产物字节、侧车元数据与来源声明；`source_commit` 是构建前声明，并不密码学证明这些源码字节产出了该可执行文件（readiness JSON 与 `scripts/test-native-ui-readiness.ps1:1–3` 同口径）。

## 本分支近期可核实交付

以下条目均由 `git show --stat --oneline <sha>` 与对应源码/日志核对；提交主题沿用仓库记录。

### 界面与预览

- **磁盘预览可清项列表整行对齐**（`dbe9d5e`）：视口高度按 49 px 行距取整，消除末行半截裁切；滚动条跟随视口高度。改动仅限 `native/ui/disk.slint`（`git show --stat dbe9d5e`：+5 / −3）。代码位置：`native/ui/disk.slint:261–272`（`flick := Flickable`，`height: max(49px, Math.floor(parent.height / 49px) * 49px)`，`viewport-height` 与滚动条 `:347–349`）。
- **只读预览截图**：`.tools/tmp/rc-preview/disk-default.png`、`disk-960.png`（记录于 `.tools/tmp/rc-preview/results.json:1–18`）。默认窗口可清项列表 7 行完整可见、无半截行；960×620 首屏可见 3 行、无半截行，其余需滚动查看。

### 恢复与半成品清理

- **还原失败清理半成品**（`787096f`）：`restore_file` 回滚本次新建文件，`restore_tree` 保守清理空目录。改动仅限 `native/src/health/fix.rs`（`git show --stat 787096f`：+134 / −8）。
  - 测试记录：`.tools/tmp/fix-test.log:1092–1098`，`health::fix::restore_tests` 4 个用例 `ok`，`test result: ok. 4 passed; 0 failed; … 120 filtered out`。
  - 限制：该结果为既有日志记录；本轮未复跑 `cargo test`。
- **回滚不覆盖还原**（`a21b225`）：文件用 `create_new` 语义避免覆盖已存在目标，目录合并补缺；改动 `native/src/health/fix.rs` 与 `.gitignore`（`git show --stat a21b225`）。
- **原生恢复事务留存**（`dca7fe0`）：保留已知目录在清理失败时的恢复路径，涉及 `move_engine2/known_txn.rs`、`journal.rs`、`mod.rs`（`git show --stat dca7fe0`）。

### 工具与脚本

- **只读就绪脚本**（`cd9156d`）：新增 `scripts/test-native-ui-readiness.ps1`，做产物路径/大小/哈希/侧车与来源提交校验，不启动 GUI（`git show --stat cd9156d`，+96）。
- **隔离 Tauri 安全校验脚本**（`ac07bd6`）：`scripts/test-tauri-safety-isolated.ps1` 来源与隔离校验加固（`git show --stat ac07bd6`）。

### 既有能力基线（更早提交）

- `3cfc567`：P4 清理留证据链（JSON 日志 / 轮转 / 三通道记账）+ P5 `--ai list|scan|clean` 机器接口（`docs/HANDOFF.md:71`、`:204–209`）。
- `a037f1f`：P3 五类拆成可勾卡片；修复 measure 对 Winapp2 恒为 0 的旧 bug（`git show --stat a037f1f`；`docs/TASKS.md:32`）。
- `76f8087`：P0/P1/P2——Winapp2 CC-BY-SA 署名、规则库按 LangSecRef/Section 分五类并出 `--winapp2-report`，三处解析 bug 修复（`docs/TASKS.md:32`；`docs/HANDOFF.md` 同条目）。

## 已知限制 / 未验证项

1. **真实操作未跑**：本候选未执行真实删除、回收站清空、恢复或回滚；预览夹具不证明生产失败恢复行为。相关项在验收清单中保持 `NOT_OBSERVED`。
2. **性能未测**：未跑性能基准，未测量 frame-time、hitch 率或帧率；内存/CPU 占用无本轮实测数据。
3. **小窗首屏行数**：960×620 首屏可清项仅 3 行可见，需滚动；默认尺寸下列表 7 行完整。该布局来自只读预览截图，未在真实交互窗口复核。
4. **构建配置**：release 产物仍走 `[profile.release]`（`native/Cargo.toml:24–29`：`opt-level = 3`、`lto = true`、`strip = true`、`codegen-units = 1`、`panic = "abort"`）；本轮未调整 release 编译参数。
5. **P3/P5/P6 验收状态**：规则库分类页交互、`--ai` 真实进度流、ETA 长任务校准与偏差判据均未在本轮完成；详见 `docs/P3-P5-P6-STATIC-CHECK.md`。
6. **退出码 4（需提权）**：协议注释声明该码，但当前代码路径未产出 4；发布前需确认提权退出语义。

## 未包含

- 未记录发布日期、发布渠道与分发体积结论；这些待人工验收后补充。
- 未引用任何本轮未运行的基准、测速或恢复数字。
- 未改动 `docs/TASKS.md`、`docs/REALTIME-RECOVERY-AUDIT.md`（由其他流程维护）。

## 复核入口

- 基线：`git -C E:/My_New/Dustless rev-parse HEAD`；`git log --oneline -20`
- 产物记录：`native/target/release-gnu/release/omnisweep-native.build.json`
- 就绪报告：`.tools/tmp/rc-readiness-dbe9d5e.json`
- 静态核对：`docs/P3-P5-P6-STATIC-CHECK.md`
- 验收清单：`docs/NATIVE-UI-RELEASE-ACCEPTANCE.md`
