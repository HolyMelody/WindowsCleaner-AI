# Dustless 0.25.3 发版说明 · 2026-12-25 06:2x

一句话：**「清错了能还原」这条线，之前只有代码没有证据，本版第一次跑通闭环，并修掉三处让它根本对不上号的缺陷。**

## 为什么做这一版

`scripts/restore-clean.ps1`（界面里叫「恢复清理」）读清单 `%APPDATA%\wc.dyblog.online\last-clean.tsv`、
再在回收站 `$I` 记录里按原路径反查、把 `$R` 文件复制回原处。听起来闭环，实测一次都没成功：

现场（06:0x，dev 构建、真删 4 × 2 MB 缩略图夹具）：

```
清单条目：391，时间窗：最近 24 小时
扫描 477 条记录，可还原 0 项，共 0.0 MB（预览模式，未改动任何文件）
```

回收站里那 4 个 `$I` 都在、原路径也对，却「可还原 0 项」。三处独立缺陷叠在一起：

## 缺陷 1：清单是三列，脚本按两列切

0.2x 起清单格式改成三列「字节 \t 来源 \t 路径」（旧两列），但脚本还在 `-split "\t", 2`，
于是 `parts[1]` 拿到的是 `涤除\t\\?\c:\…`——来源标签被当成路径开头，和回收站里的
`C:\Users\…` 永远不相等。**整份清单 391 条一条也匹配不上。**

修：按 `\t` 全切，取最后一列。

```
DIFF: - $parts = $_ -split "`t", 2 ; $p = $parts[1]
      + $parts = $_ -split "`t"      ; $p = $parts[-1]
```

## 缺陷 2：清单写 verbatim 路径，回收站写人读路径

清理链路内部拿的是 `canonicalize` 出来的 `\\?\C:\Users\…`，`manifest.rs` 直接 `path.display()`
落盘；回收站 `$I` 里却是 `C:\Users\…`。就算缺陷 1 修好，带前缀的记录还是匹配不上
（实测：老记录 9 条里只有 3 条是「无前缀」的新写形态）。

修在产侧：`manifest.rs` 新增 `friendly_path`，落盘前剥 `\\?\`；`\\?\UNC\srv\share` 还原成 `\\srv\share`。
回归用例 `manifest::tests::verbatim_prefix_is_stripped_from_manifest_paths`（3 条断言）。
脚本侧另有一份归一化，兼容历史行。

## 缺陷 3：E 盘回收站读不了，整份脚本当场崩

```
Exception calling "EnumerateFiles" ... "Access to the path 'E:\$Recycle.Bin\S-1-5-21-…-1001' is denied."
```

本机 E 卷回收站 SID 目录 ACL 拒绝普通用户（与 E 卷「普通权限删除静默失效」同源）。
脚本原来直接 `for (… EnumerateFiles …)`，抛异常就整份脚本死掉，连 C/D 盘能还原的条目一起丢。

修：单盘枚举包 try/catch，失败只跳过该盘并打印一行 `[跳过]`。

## 修后闭环（同一台机、同一批夹具）

| 步 | 命令 | 结果 |
|---|---|---|
| 造件 | 4 × 2 MB → `…\Explorer\thumbcache_zzrs*.db` | 4 件 |
| 真清理 | `omnisweep-native.exe --ai clean --items thumbnails` | exit 0，`processable_bytes` 8388608，`recycled_items` 4，`channel` recycle，存活 0 |
| 预演还原 | `restore-clean.ps1 -DryRun` | 可还原 9 项 / 13.0 MB |
| 真还原 | `restore-clean.ps1` | 已还原 9 项 / 13.0 MB，0 跳过 |
| 回原处核对 | `Get-ChildItem … -Filter 'thumbcache_zz*.db'` | 9 件、尺寸 2097152/1048576 逐一正确 |

新版产侧（0.25.3 dev）再跑一遍：3 × 1 MB → exit 0 / `items_cleaned` 3 / `recycled_items` 3，
清单落盘已是 `1048576\t涤除\tc:\users\…\thumbcache_zzm1.db`（无 `\\?\`），再还原 → 3 件全部回原处。

## 门禁

| 项 | 结果 |
|---|---|
| 单测 | **140 passed / 0 failed / 1 ignored，3.96 s**（较 0.25.2 的 139 多出清单路径用例） |
| `--ai clean` 真跑 | exit 0，两批（9 件 / 3 件）全部 `channel` recycle、存活 0 |
| 还原闭环 | 12 件全部回原处、尺寸逐一核对；E 盘不可读只跳过、不再崩 |
| readiness | 见下方产物身份一节（随本版实测补记） |

## 诚实清单

1. 还原只覆盖**进了回收站**的文件。direct 通道（`fast_cache`）删掉的没有 `$R`，还原脚本无能为力——
   这一点界面没提示，属于未做项。
2. 还原判定仍靠 `$I` 文件属性时间做时间窗粗筛（本次实测发现 `$I` 的 mtime 与新删批次一致，
   可用；但跨盘、跨 shell 删除是否一致未测）。
3. 目录级还原（一次删整棵子树）未验证，只验证了单文件。
4. E 卷回收站现在只能跳过，不能读——根因是 ACL，不是代码；要修得动 E 卷权限或迁库。

## 反驳位

1. 所有数字都来自这台 Win10 22H2、单 SSD、8 核 16 GB，夹具只有 1 MB / 2 MB 两种。
2. 「已还原 9 项」里包含凌晨那批 1 MB 老夹具，不全是本批 2 MB——批次是混的。
3. 还原成功只核对了「文件存在 + 尺寸一致」，没有逐字节比对内容（夹具本身全零，比对意义有限）。

## 产物身份（release，本机 06:15:05 起构建，18m04s）

| 项 | 值 |
|---|---|
| 文件 | `D:\zz-bench-target\release\omnisweep-native.exe` |
| 字节 | 19,816,448 |
| sha256 | `0209440d7e36311551938bc1f03e98878863cbb9c3393dd8f83c1696a8e11629` |
| 构建完成 | 2026-12-25 06:33:06 |
| 账本 | 同目录 `omnisweep-native.build.json`（`source_commit 54d5791025f3f5b8b580e214af2aab2bffb36027`、`source_dirty false`） |
| readiness | `READY_FOR_MANUAL_GUI_REVIEW`、exit 0、17 项全 passed、0 warning |
| release 真跑 | `--ai list` exit 0；3 × 2 MB 缩略图 → exit 0 / `items_cleaned` 3 / `processable_bytes` 6291456 / `recycled_items` 3 / `channel` recycle / 存活 0；清单落盘无 `\\?\`；`restore-clean.ps1` 预演 3 项、真还原 3 项、尺寸 2097152 逐一正确 |

`production_recovery` 这份 readiness 报告里仍写 `NOT_OBSERVED` —— 它说的是「真实生产故障的
journal 恢复」，本版验证的是「清理→还原」闭环，两者不是同一件事，不改这个字段。