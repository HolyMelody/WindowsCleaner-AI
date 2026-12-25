# Dustless 0.25.8 · 还原保真

一句话：0.25.7 让「清理了能还原」不再是空壳，这一版再补两件事——
**回来的是同样的内容，也是同样的时间**；**回不来的东西，清单里写死「不可还原」**。

## 1. 这一版修了什么

| # | 问题（0.25.7 及以前） | 0.25.8 的做法 | 证据 |
|---|---|---|---|
| 1 | 目录载荷还原时，目录是新建的，mtime/ctime 全是「现在」；只读位补了、时间没补 | `undo::stamp_dir_times`：收集源→目标目录对，**子先父后**逆序回填三个时间戳（父目录会被「往里建东西」带脏，所以要最后写） | 单测 `directory_payload_restores_whole_tree` 先睡 2.5 s 再复制，断言目录 mtime 与源逐 100 ns 相等 |
| 2 | `filetime_of` 只做「秒 × 10^7」，秒以下全丢：副本与原件最多差 1 秒。0.25.7 首次断言就是这样红的（实测差 0.93 s） | 新增 `filetime_exact`（秒 + `subsec_nanos/100`，即 100 ns 刻度），`set_times` 改为走它——**搬迁与还原共用一条**，`times_differ` 比出来的「不一致」才是真不一致 | 单测由红转绿：`147 passed; 0 failed` |
| 3 | 直删通道（缓存/系统目录，不进回收站）也写进清单，形态和可回收条目一样；撤回时只能静默跳过，看着像「本来能还、只是没找到」 | 清单第四列 `不可还原`（`manifest::record_batch_kind(items, irrecoverable)`），三列/两列老行仍兼容 | 单测 `four_column_manifest_marks_irrecoverable`：四列行解析出 `irrecoverable=true` 且路径不被吃掉 |
| 4 | `--undo-test` 只报 restored/bytes/skipped/scanned，直删条目混在 skipped 里 | 新增 `irrecoverable=` 计数；`restore_scope` 的撤回目标集**剔除**直删条目；`audit()` 对直删条目一律判「不可复生」 | 见下 §2 的读数 |

## 2. 验证

**单测**（`E:\zz-bench\test-0258d.log`）：
`test result: ok. 147 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 12.95s`，`EXIT=0`。
（0.25.7 是 146 passed + 1 failed，唯一红的就是上面第 2 条的时间戳断言。）

**release 实测**（exe `D:\zz-bench-target\release\omnisweep-native.exe`，19,843,072 B，`Dustless 0.25.8 · native`）：

夹具 `D:\zz-bench\zz-0258`：4 × 1 MB + `nested\g.bin` 512 KB，所有文件与目录的时间戳压到 `2020-01-02 03:04:05.678`，
基线存 `E:\zz-bench\night-0258-baseline.tsv`（逐条 sha256 + mtime）。

1. 清理：`--cleanlog-test D:\zz-bench\zz-0258` → `日志 … cleanup_20261226_012047.json freed=4718592 errors=0 items=5`，
   5 条都走 `channel=recycle`（逐件进回收站）。
2. 还原：`--undo-test` → `empty=false restored=5 bytes=4718592 skipped=0 scanned=118 irrecoverable=27`。
   （`irrecoverable=27` 是清单里历史直删条目的计数，新字段第一次在真数据上生效。）
3. 逐条比对（`Compare-Object` 基线 vs `E:\zz-bench\night-0258-after.tsv`）：
   **4 个文件 + 子文件 `g.bin` 的 sha256 与 mtime 全等**（`2020-01-02T03:04:05.6780000+08:00`）；
   唯一差异是子目录 `\nested` 的 mtime = 还原时刻（`2026-12-26T01:22:22`）——见下面边界第 1 条。

## 3. 已知边界（不装样子）

1. **逐件通道还原后，新建的父目录 mtime 是还原时刻**。目录时间戳只在「目录载荷」通道
   （整目录搬运 / 临时子树）回填，因为那条通道记下了目录本身；逐件通道的清单里只有文件，
   父目录是还原时按路径补建的，**它的原时间没有任何地方记着**，所以只能写「现在」。
   实测证据：`nested` 目录 `2020-01-02` 基线与 `2026-12-26T01:22:22` 的差异（见 §2）。
   要真修，得让清单记目录行（路径 + mtime），这是 0.25.9 的 P0。
2. 还原是**复制**式：回收站里的 `$R` 原件仍在，我们只保证落到原位置的是同样的字节、只读位、时间戳；**ACL/属主**没有刻意搬回来。
3. 直删条目「不可还原」是**设计**，不是缺陷：缓存类清理本来就不过回收站。想要可还原就关掉「跳过回收站」开关。
4. 秒以下精度只在 NTFS 上成立（100 ns 刻度）；FAT/exFAT 是 2 s 粒度，跨卷会看到「差 2 s」，那是文件系统粒度。
5. `--undo-test` 在单实例检查之后：有 GUI 实例活着时会被吞成 `already running`，
   自动化请先清场，或用 `OMNI_NO_SINGLE=1` 绕过（本轮实测就踩了这一下）。

## 4. 反驳位（这一版可以被这样打）

- 「你说时间保真，敢不敢把创建时间、访问时间也逐 100 ns 打出来？」
  → 目前断言只覆盖 mtime（文件 + 目录两级）。atime 天然会被「读」改掉，ctime 依赖回收站里的 ctime；要更硬的证据得再造一轮夹具，逐项打 FILETIME。
- 「直删条目就算标了不可还原，用户还是可能没看见。」
  → 界面侧本来就有红字「缓存直接删的项不过回收站，这里也找不回来」，但**清单→界面**这条链路这一版没有逐像素复核。
- 「`filetime_exact` 改了搬迁的共用函数，会不会影响搬迁的性能或校验？」
  → 只改了换算，没改调用次数；但搬迁侧的 `times_differ` 语义因此变严（以前秒级截断后永远「不一致」，现在真一致就跳过重设），搬迁耗时需在下一轮 release 上复测。
- 「0.25.7 的还原闭环是复制式的，`$R` 原件不删，等于同一份数据占两处空间。」
  → 事实如此（保留系统退路）。要「搬回并腾出回收站」得等 `--undo-move` 通道的实验结论。
