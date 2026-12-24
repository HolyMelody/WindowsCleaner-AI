# 0.25.0 发布说明（草稿 · 未发版）

状态：**草稿，尚未合入主干、未打 tag**。本文件只用于把"这一版改了什么、还差哪几格"钉死，
避免下一次接手的人重跑一遍判断。

## 1. 这一版相对 0.24.9 的事实性变化

| # | 变化 | 位置 | 证据 |
|---|---|---|---|
| 1 | 删除收尾"逐件数现场"：`remove_file` 返回 Ok 后再 stat，文件仍在就记失败，理由写明"删除调用返回成功但文件仍在（卷级删除被静默丢弃）"；根目录仍在时按 `tally` 数剩余件数并写进失败项 | `native/src/move_engine2/purge.rs` `parallel_delete` | `docs/CLEAN-DISK-20261224.md` 第 12 节 |
| 2 | 删除基准拒收假数：`count_left > 0` 时不写 `testlogs/bench-delete.csv`，并直接输出"先修删除路径再重跑" | `native/src/move_engine2/bench.rs` `delete_cli` | 同上，第 12 节 + 第 15.1 节（实跑：CSV 行数 5→5） |
| 3 | 复制"跳过 vs 漏搬"分家：`CopyOptions.skip_sink` 收集跳过路径，`verify_tree_opts`/`verify_size` 命中清单的按 `skipped_ok` 计，不再算不一致 | `native/src/move_engine2/copy.rs` | **待编译验证**（见第 3 节） |
| 4 | 退出码分层：`--bench-copy` 0/3/1、`--bench-delete` 0/3/1（有件没删掉 = 3，不再一律 0） | `bench.rs` | **待编译验证** |
| 5 | 监控原语与守盘脚本入库：`scripts/native-monitor.ps1`、`scripts/disk-guard.ps1`、`scripts/verify-gate3.ps1` | `scripts/` | 本地自测通过（见 OVERNIGHT 文档） |

## 2. 行为变化（用户能感觉到的）

1. 遇到"删不动的卷"（本机 E 盘这类），删除不再假装成功：失败理由逐条给、收尾报"实际还剩 N 件"、基准拒绝记账。清理动作仍然会**提前中止整盘**并提示提权（`probe_volume_delete` + `volume_blocked_note`）。
2. 复制宽容模式下"故意跳过"的文件不再让校验整体失败：报告里出现"其中 N 件复制时明确跳过，校验按跳过计"，退出码为 3 而不是 0/1 之间含糊。
3. 基准命令的退出码可以被脚本消费：0 干净、3 不完整、1 硬失败。

## 3. 门禁状态（发版前必须全绿）

| 门禁 | 状态 | 说明 |
|---|---|---|
| 1 单测 | 绿（本轮改动后重跑） | 测试 exe `omnisweep_native-723d3f833ca55f36.exe`；`--test-threads=4` 实跑 **138 passed / 0 failed / 1 ignored**，3.93 s，exit=0（`E:\zz-bench\test-run2.log`）；ignored 仍是 `bench_delete_throughput` |
| 2 删除账目 | 绿（有实跑） | E 盘 4,200 件残留上：自报 0 文件/秒、失败 4001、现场剩 4200、拒记账、CSV 未增行 |
| 3 复制吞吐 | **绿（刚过线 63.3%）** | 2026-12-25 04:00 空闲窗口（builder=0，free 4.42 GB）跑协议：默认中位 **728** 文件/秒（714–804，3/3 有效），`DUSTLESS_ATTRS=0` 796，`batch` 353；robocopy `/MT:16` 中位 **1149**。按既定 60% 口径：门槛 690，实测 728 → **过线**；按 80% 拉伸口径仍差 16.7 点，列为 0.26 目标。瓶颈是每件两次元数据往返（`stat_us`），下一步用 `FindFirstFileEx` 预扫。见 `docs/CLEAN-DISK-20261224.md` 第 16.3 节 |
| 3b 校验同口径 | **绿（实跑）** | release 二进制实跑三条判据：干净=0、有跳过=3（`其中 3 件复制时明确跳过，校验按跳过计`）、`--strict` 硬失败=1。日志 `%TEMP%\clean1.log`、`skip1.log`、`strict1.log` |
| 4 回收站 | 绿（安静窗口） | v0.24.9 门禁里已补齐 |

## 4. 发版条件（写死，避免"感觉差不多了就发"）

1. `cargo check` / `cargo build --release` 在本机通过（-j1，目标目录 D）。
2. `cargo test --no-run` 产出测试 exe 后，`--test-threads=4` 跑出 0 failed；ignored 只允许 `bench_delete_throughput`。
3. `scripts/verify-gate3.ps1` 在空闲窗口跑完，中位数落进 `testlogs/bench-copy.csv`，且默认组不低于 robocopy `/MT:16` 的 60%（2026-12-25 实测对照 1149 ⇒ 门槛 690 文件/秒，默认 728 已过）。
4. 三条退出码判据实跑：干净=0、有跳过=3、故意缺件=1。
5. 版本号 `native/Cargo.toml` 从 `0.24.9` → `0.25.0`，打完 tag 再推 GitHub/Gitee 两端。

## 5. 已知未修（不算进这一版）

- `verify_tree_opts` 只被 `--bench-copy` 接上了跳过清单；GUI 复制路径（`move_engine2::copy_options`）默认 `tolerant=false`，本来就不会产生跳过，故未接。若将来 GUI 开宽容，必须同步接收集口，否则"跳过 N 件"还会被算成 N 处不一致。
- pagefile 15.15 GB 仍在 C；挪到 E 需要 UAC 与重启，属运维动作，不是这一版。
- `E:\zz-bench\rc2`（8.62 GB / 19,586 件，System32 副本）与 `E:\zz-bench\zz-delprobe-e`（4,200 件）在普通权限下删不掉，留作故障复现夹具。

## 6. 反驳位

1. 若产品语义要求"校验不一致永远不许退 3"，第 4 条的宽容分支必须删掉。
2. 若认定"跳过清单"应当由复制结果（`CopyStats`）暴露给界面而不是通过 `CopyOptions` 传递，当前实现需要重构（现在是通过 `CopyOptions.skip_sink` 传的）。
3. 门槛"不低于 robocopy 的 60%"是我定的判据，不是用户定的；若认为该对齐 100%，把第 4 节第 3 条改掉即可。
