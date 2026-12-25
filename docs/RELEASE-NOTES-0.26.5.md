# 0.26.5 — 关掉清单要付什么代价，界面上必须说

日期：2026-12-26

## 怎么发现的

验证设置页开关「真生效」时顺手测的。`manifest=false`（清单关）跑一次 `--cleanlog-test`：

```
> omnisweep-native.exe --cleanlog-test D:\zz-bench\fx-dbg     # config: {"recycle":true,"manifest":false}
日志 …\logs\cleanup_20261226_074529.json freed=244 errors=0 items=1
fixture 现状：目录不存在（D:\zz-bench\fx-dbg 已被整个删掉）
last-clean.tsv：不存在
```

也就是说：关掉清单之后，清理走的是整树通道，**目录整个没了、清单也不写**。
回收站里可能还有副本，但工具不再记路径，`--undo-test` 找不到它 —— 实际效果就是**不可还原**。
而设置页当时只回一句「清理清单开关已保存（重启生效）」，一个字没提这个代价。

## 改法（两处，都在 `native/src/main.rs`）

1. 开关回话改成人话：
   - 开：「清理清单：开（重启生效）。清掉的文件会记路径，可在清理记录里还原」
   - 关：「清理清单：关（重启生效）。关掉之后清理不再记路径，清掉的东西找不回来——只留一个「不可还原」的空账」
2. `summary()` 末尾补一条：清单关着且有释放字节时，结论行追加「清单已关，本批不可还原」。
   走的是 `crate::config::manifest_enabled()`，跟清理时判断的是同一个开关，不存在两边不同步。

## 顺带验证到的（同一批实测，已经能当证据）

| 开关 | 实测设置 | 结果 | 结论 |
|---|---|---|---|
| `recycle` | `false` | 3 件永久删除（目录里 0 文件），清单三行尾列全写 `不可还原` | 开关真生效，且账目诚实 |
| `recycle` | `true` | 走回收站，`--undo-test restored=4`（0.26.2/0.26.3/0.26.4 三轮 MATCH=exact） | 开关真生效 |
| `manifest` | `false` | 不写 `last-clean.tsv`，整树通道删除 | 真生效，但代价原先没告知 → 本版补告知 |
| `fast_cache` | `true` | 与 `manifest=false` 同族通道，目录整删 | 真生效 |

取证：`D:\zz-bench\dbg.out`、`D:\zz-bench\iso-recycle-off\`、`D:\zz-bench\iso-dbg\`。

## 没做的

- **没有把 `manifest=false` 变成阻断**：关清单是用户明确的选择，产品只负责把代价说清，不替他改主意。
- 界面上的两句新文案**没有像素证据**（`omni_device_use` 仍超时）；能核的是代码路径与 CLI 读数。

## 反驳位

- 「整树通道」在 `manifest=false` 时是否**必然**发生，我只测到「这一种夹具、这一种配置」。带子目录的树、跨卷、被占用的文件都没测。
- 说「回收站里可能还有副本」是有保留的：`fast_cache=true` 时缓存走的是永久删除通道，那种情况下回收站里没有副本，说「可能」已经偏乐观。
