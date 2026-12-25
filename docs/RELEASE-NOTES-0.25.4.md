# 0.25.4 — 搬迁不再把「跳过」当「漏搬」

版本号：`0.25.4`（`native/Cargo.toml`）
上游版本：`0.25.3`
日期：2026-12-25

## 1. 为什么升这一版

0.25.3 之前，搬迁（移动/已知目录搬迁/回移）遇到**读不到、没权限、被占用、符号链接、认不出的类型**时，
复制阶段只把数量加到计数器里，路径不落任何地方；紧接着校验阶段拿「源有、目标没有」逐条比对，
这些条目就变成「真没搬到」→ 整次搬迁报 `verify_mismatch` → 回滚。

结果就是用户看到的界面在骗人：宽容模式下它说"跳过 N 件"，实际结算却是"失败"。

`CopyOptions.skip_sink` 这个机制本来就在（`copy.rs` 里 `skip_set` 收路径，`verify` 里 `skipped_ok` 单独计数），
**但搬迁流程的三处调用点都没接**：`copy_options(profile)` 里 `skip_sink` 恒为 `None`。

## 2. 改了什么

| 位置 | 改动 |
|---|---|
| `native/src/move_engine2/mod.rs` | 新增 `pub(crate) type SkipSink = Arc<Mutex<Vec<PathBuf>>>` 与 `copy_options_shared(profile, &skips)`；`move`、`known_move`、`move_back` 三处都建一份 sink，**复制与校验共用同一份清单** |
| 同上 | journal 补字段：`copy_done` 增 `skipped` / `skip_sample`（最多取前若干条），`verify_done` 增 `skipped_ok` |
| 同上 | `known_move` 的校验从 `verify_tree` 换成 `verify_tree_opts(&current, &dest_staging, &opts)`，与其它两处口径一致 |
| `native/src/move_engine2/copy.rs` | 新增回归用例 `verify_separates_explicit_skips_from_missing_copies` |
| `native/src/move_engine2/purge.rs` | 新增回归用例 `recycle_tree_handles_nested_and_overlong_paths` |

### DIFF 摘要

```text
- let opts = copy_options(profile);          // skip_sink == None
+ let skips: SkipSink = Default::default();
+ let opts = copy_options_shared(profile, &skips);
  copy(...&opts)?;
- verify_tree(&src, &dst)?;
+ verify_tree_opts(&src, &dst, &opts)?;       // 同一份 skips，跳过项单独计数
```

## 3. 两条新用例钉住的语义

**A. 跳过 ≠ 漏搬**（`copy.rs`）
同一个缺文件的现场：目标里只有 `kept.bin`，源里还有 `denied.bin`。

| 场景 | 期望 |
|---|---|
| 不给 skip 清单 | `verify_tree_opts` 必须 `Err` —— 缺件就是缺件 |
| 给清单（含 `denied.bin`） | 必须 `Ok`，且 `skipped_ok == 1` |

**B. 目录级整树回收 + 超长路径**（`purge.rs`）
现场：12 层嵌套目录，完整路径 **276 字符**（> 260），内含 3 个 1 KB 文件。
断言：`recycle_tree` 成功、源目录消失、`files >= 3`、`dirs >= 12`、`mode == "recycle"`。

口径备注：目录计数从子项开始走，**根本身不计**（12 层 → `dirs = 12`）。
这条是这一版唯一一处「先写错、再被自己的测试打回」的地方，如实记录：

| 轮次 | 结果 | 原因 |
|---|---|---|
| 1 | FAIL `夹具路径必须超过 260 字符，实际 243` | 我按 8 层估长度，估错了；夹具不合格 |
| 2 | FAIL `报告目录数偏少：12` | 断言写成 `>= 13`，把根目录算进去了；是断言错，不是代码错 |
| 3 | PASS | 改 12 层、断言 `>= 12` 并注明口径 |

## 4. 门禁

| 项 | 值 |
|---|---|
| `cargo check` | exit 0 |
| 单测 | **142 passed / 0 failed / 1 ignored，4.03 s**（`--test-threads=4`） |
| 测试 exe | `E:\zz-bench\dustless-target\debug\build\omnisweep-native\f49bf7b99d05bced\out\omnisweep_native-f49bf7b99d05bced.exe` |
| 日志 | `E:\zz-bench\t-tree3.log`、`E:\zz-bench\t-tree3-run.log` |

## 5. 诚实清单（这一版没解决的）

1. **GUI 端到端搬迁没跑过**。上面证明的是引擎语义；界面里点「搬迁」遇到无权限文件到底是什么提示，仍是 `NOT_OBSERVED`。
   现成夹具 `D:\Download\zz-skipfix`（20 件、3 件 deny 读）可用，但驱动方式（`--move-act`）会真搬，尚未验证它会不会动到不该动的东西，所以没敢跑。
2. **direct 通道删的仍然还原不了**。`restore-clean.ps1` 靠回收站 `$I/$R`，直删没有 `$I`，界面也没提示"这条不可还原"。
3. **目录级还原未验**（整树回收后按 `$I` 还原一棵树，没跑过）。
4. **逐字节内容比对未验**（现在校验按尺寸，`Verify::Size`）。
5. **跨卷搬迁 + 删除**未验。

## 6. 产物身份

见 `native/../D:\zz-bench-target\release\omnisweep-native.build.json`（构建时自动写账本）。

## 7. 反驳位（留给接手的人推翻）

- 反对「跳过清单接进校验就够了」：清单只解决**记账口径**，不解决**用户能否预先知道会跳过什么**。
  真正的成熟做法是搬迁前预扫一遍、把「预计跳过」列出来让用户确认，现在是搬完才告诉他跳了 N 件。
- 反对「142 条单测说明引擎稳」：这 142 条里没有一条跑过真实的 GUI 交互路径，也没有一条跨卷。
- 反对「`skipped_ok` 计数就代表对得上」：现在只比数量，不比路径集合；清单里有一条、目标里有一条，但可能不是同一条。
