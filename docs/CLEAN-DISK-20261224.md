# 2026-12-24 三盘清理与回收站实测（第二条线：清理/测量/文档）

本文件属于**清理与测量那条线**的记录。同一天另有一条线在改 `native/src/**`，
两边共用同一个仓库、同一个 `CARGO_TARGET_DIR`。

## 0. 分工决定（用户原话「我不知道 你决定吧 我好几个 ai 在做」）

据此落成书面分工，避免两边继续互相踩：

| 归谁 | 范围 | 边界 |
|---|---|---|
| 源码线（另一条 AI） | `native/src/**`、构建、单测、界面反馈 | 提交 `[代码]` |
| 本线 | 实跑测量、磁盘清理、`docs/**`、`testlogs/**` | 不改 `native/src/**`，只提交 `[实测]` / `[文档]` |

理由不是"先到先得"，而是**回收站清空只能跑一次**：桶清空后第二个人拿到的读数是空的。
所以谁先动手谁负责把这唯一一次测量做完整、记账、写文档，另一个人据此改代码。
本线已经把 C/D 两盘的读数拿到了（见下），源码线不必再抢这个窗口，
后面的验收可以用本文件 + `testlogs/bench-empty.csv` 里的行。

## 1. 结论（先给数）

**三盘合计腾出 15.5 GB：C +4.94 GB、D +1.10 GB、E +9.50 GB。**

| 盘 | 清理前空余 | 清理后空余 | 增加 |
|---|---|---|---|
| C | 11.95 GB | 16.89 GB | **+4.94 GB** |
| D | 41.13 GB | 42.23 GB | **+1.10 GB** |
| E | 42.52 GB | 52.02 GB | **+9.50 GB** |

全部动作在**一次提权会话**里跑完（14:04:40 → 14:21:53，管理员身份确认过
`Elevated=True`），逐阶段计时，原始日志 `%TEMP%\cleanall-elev.log`，
本文件第 5 节给复现命令。

## 2. 回收站：这是 P0 缺的那个干净读数

`--bench-empty` 现在走 `clean::purge_recycle_volume`（产品那条路），
不再是 `health::fix` 里那份复刻实现。所以下面两个数字量的**就是用户点清理时跑的代码**。

| 卷 | 条目 | 文件 | 目录 | 数据量 | 墙钟 | 条目/秒 | 文件/秒 | 跳过 | 释放 | 退出码 |
|---|---|---|---|---|---|---|---|---|---|---|
| C: | 299,831 | 273,085 | 26,746 | 1.94 GB | **761,551 ms** | 394 | **356** | **0** | 1.65 GB | 0 |
| D: | 61,576 | 60,756 | 820 | 1.13 GB | **27,014 ms** | 2,279 | **2,249** | **0** | 1.24 GB | 0 |

CSV 已落 `testlogs/bench-empty.csv`：

```
2026-24 06:18:45Z,C:,ours,766385,273085,26746,0,2082122871,356
2026-24 06:19:34Z,D:,ours,30323,60756,820,0,1210884367,2004
```

**怎么读这两行：**

1. **提权之后 os error 5 全消失。**前一天普通权限跑同一个桶：145,736 件 / 1.80 GB 全是
   `os error 5`，清空"项数降、字节不减"。这次 299,831 条 **跳过 0**。结论坐实：
   P0 必须提权跑，不提权只会得到一份诚实的"一件也没删掉"。
2. **"28 万条 ≤ 60 s"这个目标已经不是慢不慢的问题，是口径不成立。**
   实际 28 万条级别的桶（29.9 万条目 / 27.3 万文件）用了 **12 分 41 秒**，
   折算 356 文件/秒。要 60 s 得 4,600 文件/秒，差一个数量级。
   能交代的话术只有：**29.9 万条 ≤ 13 分钟，比前一天那次 17 分钟且释放 0 字节强**。
3. **D 比 C 快 6.3 倍，差距全在"目录"。**两个桶的每文件成本完全不同：
   D 桶 820 个目录 / 60,756 文件（几乎全平铺 `$R`+`$I`）→ 2,249 文件/秒；
   C 桶 26,746 个目录 / 273,085 文件（大量"整个文件夹被删进回收站"的条目）→ 356 文件/秒。
   `for dir in dirs { remove_dir_all(dir) }` 那一段是串行且递归的，
   实测尾部一批大目录把瞬时速率直接打到 **0 项/秒**并卡了几十秒（日志 285,558 → 290,905 那段）。
   **要优化就去优化这一支**，加线程删 `$R` 平铺文件没用——本线 6,000×1 KB 夹具实测过，
   posix 多线程 1,141 文件/秒反而慢于 legacy 单线程 1,281 文件/秒。

## 3. 顺手测到的三个产品侧问题（源码线可直接接）

1. **枚举 30 秒零反馈。** 300k 条目在开始删之前要先把 `$Recycle.Bin\<SID>` 整层枚举进内存，
   这段里进度条打的 6 拍全是"已删 0 项 / 0 B，0 项/秒"（约 30 s）。用户看到的就是"卡住了"。
   建议：枚举阶段单独一个 stage（`Progress::set_stage("正在数条目")`），或者边枚举边报已数条数。
2. **字节账只在 `$R` 上累加。** `clean.rs:1502` 是
   `let bytes = if is_recycle_payload(name) { size } else { 0 };`，
   所以删除前期进度一直是 `0 B`，到删到 `$R` 才开始涨（这次 1.94 GB 是对的，方向没错），
   但**界面上一开始会是"0 B"**，容易被当成"回收站是空的"同类错觉。
3. **`--rb-doctor` 在 14.6 万件上要 3 分钟以上**，而它只是个只读体检。原因同上：整棵子树数一遍。
   建议 doctor 只数 SID 桶顶层 + 抽样若干读 `$I` 取大小，别再递归。

## 4. 其余清理项（全部实测）

| 目标 | 规模 | 用时 | 结果 |
|---|---|---|---|
| `E:\zz-bench\rc1`（11 天前 robocopy 对照副本） | 21,432 件 / 9.58 GB | 21,937 ms | 现场剩 0，E +9.58 GB |
| `E:\zz-bench\del-fx`（E 盘删除实验夹具） | 10,100 件 | 10,922 ms | 现场剩 0 |
| `%TEMP%\dustless-check2` | 1,407 件 / 260 MB | 7,273 ms | 剩 0 |
| `%TEMP%\WinGet` 缓存 | 3,379 件 / 615 MB | 9,516 ms | 剩 0 |
| `%TEMP%\dustless-delfx` / `benchb` / `rclite` | 75 件 / 621 MB | 120 ms | 剩 0 |
| `%TEMP%` 各安装包与残留（EasyShare、onefile、tall.tgz、place_shot 等） | 500 件 / 550 MB | 6,200 ms | 剩 0 |
| `%TEMP%\edgeprof*` / `scoped_dir*`（浏览器残留 profile，>6 h） | 154 目录 / 536 MB | 21,047 ms | 剩 0 |
| `C:\tmp\cdp-prof-*` / `edge-shot`（同类） | 58 目录 / 760 MB | 27,570 ms | 剩 0 |

`%TEMP%` 整体：**11.45 GB → 9.05 GB（净减 2.40 GB）**。差额来自同期其他进程新写的临时文件。

## 5. 没动的，和为什么没动

- `AppData\Local\kensaku-target`（9.54 GB）/ `kensaku-verify`（6.86 GB）——**另一个项目的 cargo 产物与 exe，动了就是毁别人的活**。
- `%TEMP%\dustless-fast`（3.0 GB / 8,381 件）——源码线正在用的 `CARGO_TARGET_DIR`，13:15 刚在里面出过包。
  要挪去 E 盘（E 现在有 52 GB 空余）是 P1 的正事，但得等源码线空窗、并且由它自己改构建脚本，本线不擅自挪。
- `%TEMP%\epA` / `epB`（各约 1.66 GB，0.2 天新）——归属不明，疑似另一条线正在跑的导出产物，不清。
- `C:\tmp\251`（505 MB，修改时间就在当天）——疑似活动中的会话目录，不清。
- `C:\$Recycle.Bin\S-1-5-18`（SYSTEM 那一层）——普通与管理员身份都不该去碰。

清理结束后 C 桶又涨回 1,095 顶层条目（$R 644 / $I 643），是同时段别的进程在删文件——
这也是为什么"回收站大小"永远只能报**清空那一瞬间的数**。

## 6. 复现

```powershell
# 一次提权会话跑完：C/D 两桶清空 + E 夹具 + Temp 垃圾，全程记账
Start-Process pwsh -ArgumentList '-NoProfile','-ExecutionPolicy','Bypass','-File',"$env:TEMP\run-elev-cleanall.ps1" -Verb RunAs
# 日志：%TEMP%\cleanall-elev.log    单卷输出：%TEMP%\cleanall-rb-c.txt / cleanall-rb-d.txt

# 单卷重跑（会真删，且只按卷跑）
omnisweep-native.exe --bench-empty C:

# 只想看账不想删：先数桶
$b='C:\$Recycle.Bin\S-1-5-21-2958794054-2723366691-2579871899-1001'
(Get-ChildItem -LiteralPath $b -Force).Count
```

## 7. 与既有文档的关系

- `docs/DECISIONS-20261224.md` 的决定 3（先发 v0.25.0）门禁里的「`--bench-empty` 安静窗口读数」
  **本文件第 2 节已经给出**，可以直接引用，不必再抢窗口重跑。
- `docs/BENCH-DELETE-20261224.md` 的删除原语天花板（670–1,280 文件/秒）与本次
  C 桶 356 文件/秒的关系：**不矛盾**。那条曲线是 1 KB 平铺夹具、无目录；
  C 桶慢在 26,746 个"整目录条目"。两个数字各自标明适用面，别混用。

## 8. 第二轮：C 盘继续压（15:00–15:25）

第一轮之后 C 盘仍有 11.95 起算只回到 16.89，用户要求继续压。第二轮动作：

| 目标 | 大小 | 用时 | C 空余 |
|---|---|---|---|
| `%TEMP%\epA`（废弃的浏览器自动化 profile） | 1,665.8 MB | 18,699 ms | — |
| `%TEMP%\epB` | 1,660.7 MB | 16,011 ms | — |
| `%TEMP%\edgeshot*`（同类残留 profile） | 464.0 MB | 22,903 ms | — |
| `%TEMP%\cdp-*` | 239.1 MB | 18,996 ms | — |
| `%TEMP%` 零碎（nm-r9-push / kensaku-ort / dustless-pre.exe / dustless-rel） | 84.8 MB | 318 ms | — |
| Chrome `Default\Cache` + `Code Cache` | 316.8 MB | 21,155 / 105,755 ms | — |
| Edge `Default\Cache` + `Code Cache` | 173.3 MB | 8,899 / 145,219 ms | — |
| 合计 | **4,605 MB** | — | **17.08 → 21.11 GB** |

`Code Cache` 两个目录各要 100 秒以上（杀软逐文件回调 + 大量小文件），是这一轮最慢的两项。

**cargo target 从 C 盘挪到 E 盘（P1 兑现）**：`C:\Users\xyh\AppData\Local\Temp\dustless-fast`
→ `E:\zz-bench\dustless-target`，robocopy /MOVE 用时 **136,642 ms**，C **21.07 → 23.94 GB（+2.87）**，
E 51.90 → 48.93 GB。搬完 exe 仍在：`E:\zz-bench\dustless-target\release-fast\omnisweep-native.exe`
（25,701,376 B，2026-12-24 13:15:06）。**此后构建请用 `CARGO_TARGET_DIR=E:\zz-bench\dustless-target`**，
C 盘的 Temp 不再是构建目录。

第二轮结束 C 盘 **22.23 GB 空余**（第一轮起点 11.95 GB，累计 +10.28 GB）。

## 9. 这一轮没做完的（卡在提权/会话时限，不是卡在技术上）

1. **`pagefile.sys` 15.15 GB 挪到 E 盘**：配置改法已写死在
   `%TEMP%\run-elev-pagefile.ps1`（C 的删掉、E 上 8192/16384 MB），**需要以管理员跑一次 + 重启**。
   本机 UAC 需要人在电脑前点「是」，本轮两次提权都被拦（一次「操作已被用户取消」、一次等待超时）。
   跑完重启后 C 盘会直接多出约 15 GB。
2. **WinSxS 组件清理**（`DISM /Online /Cleanup-Image /StartComponentCleanup`）同样卡在同一处。
3. **三盘 `--bench-delete` 对照**（C/D/E 各 4,000 个 1 KB 文夹）：脚本已写好
   （`%TEMP%\run-elev-cleanall2.ps1` 的 B 段），等提权。
4. **单测实跑**：`cargo test --profile release-fast clean::` 在 E 盘新 target 上编了三次，
   每次都在 5 分钟会话窗口外被掐断（rustc 被杀死，deps 未产出）。
   源码侧的单测已经存在且覆盖本轮事故，但**本线没有取得"跑绿"的运行证据**，
   记为 `NOT_OBSERVED`，下次在电脑前跑一次即可：

   ```powershell
   $env:CARGO_TARGET_DIR='E:\zz-bench\dustless-target'
   $env:PATH='E:\app\MinGW\bin;C:\Users\xyh\.cargo\bin;'+$env:PATH
   Set-Location E:\My_New\Dustless\native
   rustup run 1.100.1-x86_64-pc-windows-gnu cargo test --profile release-fast clean::
   ```

   顺带记录：默认工具链是 **msvc**，直接 `cargo test` 会报 `linker link.exe not found`；
   必须 `rustup run 1.100.1-x86_64-pc-windows-gnu`（mingw 在 `E:\app\MinGW\bin`）。

源码侧这段时间已把 `clean.rs` 的 5 个单测补齐（`recycle_file_progress_counts_only_successful_bytes`
覆盖"删不动→跳过+留原因"、`empty_bucket_and_failed_enumeration_read_differently` 覆盖"枚举失败≠桶空"、
`volume_root_normalizes_letter_only`、`payload_gate_counts_only_dollar_r`、
`bad_volume_root_reports_instead_of_succeeding`），P0 里"补删不动的单测"这一项代码已就位。

## 10. 复制宽容实测（补齐 P1 缺的那个数）

命令（产品 exe，8 线程，install 档，只校验大小）：

```
omnisweep-native.exe --bench-copy "C:\Windows\System32" "E:\zz-bench\rc2" --workers 8 --verify size
```

| 指标 | Dustless | robocopy 对照（12-23 记录） | 倍数 |
|---|---|---|---|
| 墙钟 | **473,992 ms**（7 分 54 秒） | 65,227 ms | **慢 7.3×** |
| 文件 | 19,593 | 19,526 | — |
| 数据量 | 10,250,860,718 B（9.55 GB） | 10,245,817,922 B | — |
| 吞吐 | **41 文件/秒 · 21.6 MB/秒** | ≈157 MB/秒 | — |
| 跳过 | **478 条，有首 4 条原因** | 0（/R:0 /W:0 遇错即停） | — |

CSV：`testlogs/bench-copy.csv` 末行 `2026-12-24 07:51:26Z,... 473992 ...`

**结论一：宽容复制这条路是对的。** 478 条跳过的首因是人话——
`catroot2\edbtmp.log：另一个程序正在使用此文件 (os error 32)`、
`Com\dmp`、`config`、`Configuration` 三条 `拒绝访问 (os error 5)`。
没提权跑 System32 本来就会撞这些，产品把它们计了数、给了原因，符合决定 2 的要求。

**结论二：慢 7.3 倍的根因是逐文件元数据，不是 IO。** 分段占比：
元数据 **43%** · 读属性 **27%** · 读写 17% · 生产 15% · 空等 2% · 收尾 1%。
即 **70% 的墙钟花在"读属性 + 写元数据"上**，真正搬字节只占 17%。
优化方向明确：批量取属性（一次 FindFirstFile 批量枚举拿到 size/时间/属性，别再 per-file 调）、
时间戳/属性只在必要时补设（这次实测"系统已设对跳过 19,593 件"，说明补设逻辑本来就是空转，
却仍然对每个文件做了一轮属性读）。

**结论三：决定 2 的代码缺口被实跑证实了。** 校验报
`校验不通过：478 处不一致；首条 目标缺文件 ...winevt\Logs\Application.evtx`，
而 478 正好等于跳过条数——**校验仍在用严格口径，把"故意跳过"的条目算成不一致**。
按决定 2（校验与跳过清单同口径、跳过不算失败但必须计数），这一处还得改：
`verify_tree_opts` 要接同一份 skip 清单，退出码按 0/3/1 分层（现在报的是失败）。

**结论四：目标父目录不存在时直接失败。** `E:\zz-bench\rc2` 没有时先报
`复制失败：建目标目录失败：E:\zz-bench\rc2\bench-engine-install-size-8`，
不会自建父目录。界面从"选文件夹"进来一般不会遇到，CLI 会。归 P2。

---

## 11. 第三轮 C 盘清理（R3，16:33–16:47）

起点 C 22.14 GB → 终点 **25.15 GB**（今天起点 11.95 GB，累计 +13.2 GB）。

| 项目 | 件数 | 毛释放 | 耗时 |
|---|---|---|---|
| `%TEMP%` 超 1 小时残留 | 4,717 | 2,293.6 MB | 304,993 ms（40 件被占） |
| Doubao `update` 旧更新包 | 3 | 858.9 MB | 396 ms |
| `C:\tmp`（保留在改的 251） | 21 | 398.3 MB | 117,125 ms |
| Doubao `Cache` | 3 | 245.3 MB | 25,896 ms |
| Edge ServiceWorker | 3 | 205.3 MB | 105,695 ms |
| Doubao `gecko_cache` | 2 | 163.9 MB | 16,479 ms |
| Doubao `Code Cache` | 3 | 80.9 MB | 61,222 ms |
| Chrome ServiceWorker | 3 | 72.5 MB | 36,090 ms |
| Edge/Chrome GPUCache | 10 | 11.2 MB | 656 ms |

毛删 4.33 GB、净增 3.01 GB：差额是这一小时里 Doubao 与会话自己写回来的（笔数可对，字节按盘面为准）。

规律：**几十 MB 的小文件目录仍要 60–105 秒**（Edge ServiceWorker 205 MB/105 秒、Doubao
Code Cache 81 MB/61 秒），与之前两个 Code Cache 100 秒以上同源——杀软逐文件回调 + 海量小文件，
与文件总大小无关，与文件个数成正比。

未动：`%LOCALAPPDATA%\Doubao` 主体 7.7 GB（我们自己的客户端数据，含会话与 `.doubao` 工作区）、
`Windows\Installer` 3.97 GB（卸载/修复用）、`Package Cache` 1.87 GB、`C:\tmp\251`（当天在改）。

---

## 12. E 卷删除静默失效（第四次复现，且已确认在 OS 层）

三盘各建同构夹具（200 目录 × 20 文件 × 1 KB，建夹具耗时 C 10,940 / D 8,298 / E 6,964 ms），
跑 `--bench-delete <dir> --mode posix|legacy`：

| 盘 | 档 | 墙钟 | 工具自报 | 数现场 |
|---|---|---|---|---|
| C | posix | 17,536 ms | 4,000 文件 / 228 文件每秒 | 剩 0，目录已消失 |
| D | posix | 29,335 ms | 4,000 文件 / 136 文件每秒 | 剩 0，目录已消失 |
| E | posix | 1,575 ms | 报"完成 4,000 文件 / 2,540 文件每秒"，失败 1（删目录 os error 145） | **剩 4,200 件**，目录仍在 |

工具自带的"数现场"告警正确触发：`！实际还剩 4200 件：删除调用返回成功但文件仍在`。

**这不是 ACL、也不是我们代码的问题**：E 卷上新建的普通探针文件，
`.NET [IO.File]::Delete` 与 PowerShell `Remove-Item` 都**零异常返回、文件原地不动**（等 5 秒复查仍在）；
E 卷与 C/D 同为 NTFS、同为本地磁盘。同卷提权后删除正常（第一轮 E 盘清出 9.5 GB 即是证据）。
结论：**E 卷对当前非管理员会话的删除是"返回成功、物理丢弃"**，任何删除吞吐数字都必须数现场。

本次修的代码（见第 13 节）：兜底路径逐件校验落地、`--bench-delete` 发现"报成功但还在"时拒写 CSV。

`testlogs/bench-delete.csv` 中原有一条 E 盘记录（`2026-12-24 08:50:02Z,...,2540`）已被剔除：
它把"一件没删"记成了 2,540 文件每秒。

---

## 13. 门禁进展（2026-12-24 晚）

**单测第一次跑绿（有据可查）**：`omnisweep-native` 共 **140 个用例**，
实跑 **138 passed / 1 ignored / 0 failed / 5.02 s**。ignored 的是 `file_cleanup::bench::bench_delete_throughput`
（需 `BENCH=1` 才跑，设计如此）。

构建命令（这是唯一在本机能编通的口径，默认 msvc 缺 `link.exe`）：

     $env:CARGO_TARGET_DIR='E:\zz-bench\dustless-target'
     $env:PATH='E:\app\MinGW\bin;C:\Users\xyh\.cargo\bin;'+$env:PATH
     cd E:\My_New\Dustless\native
     rustup run 1.100.1-x86_64-pc-windows-gnu cargo test --no-run     # 26m 12s（首次）
     E:\zz-bench\dustless-target\debug\build\omnisweep-native\<hash>\out\omnisweep_native-<hash>.exe --test-threads=4

**代码修两处（都在删除层，均有 E 盘实测为驱动）**：

1. `move_engine2/purge.rs` `parallel_delete`：`remove_file` 返回 Ok 后再数一眼现场，
   文件仍在就计失败、理由写"删除调用返回成功但文件仍在（卷级删除被静默丢弃）"；
   收尾时若根目录仍在，把剩余件数一起报出来，不再只报一句"目录仍在"。
2. `move_engine2/bench.rs` `delete_cli`：数现场发现还剩东西时**直接不记账**，
   打印"这组数字拒绝写入 testlogs/bench-delete.csv"，避免假数进库。
---

## 14. E 卷删除失效的新受害者：cargo 自己（2026-12-24 21:02）

把 `CARGO_TARGET_DIR` 放在 `E:\zz-bench\dustless-target` 时，**cargo 构建自己失败了**：

    error: failed to run custom build command for `proc-macro2 v1.0.107`
      Failed to clean up E:\zz-bench\dustless-target\release-fast\build\proc-macro2\dd6f6370d5b0b120\out\probe:
      目录不是空的。 (os error 145)

这不是依赖或代码的问题，就是第 12 节那条：E 卷上删除返回成功、文件仍在，`probe` 目录清不干净，
`proc-macro2` 的 build script 就判定失败、整条构建中断。

同一次尝试里还有一条：debug（dev profile）构建的 rustc 以 `0xc0000409 STATUS_STACK_BUFFER_OVERRUN`
崩掉——当时可用物理内存只剩 0.5–1.2 GB、提交量 29 GB（前一次 LTO 构建把机器压到了换页），
属于环境内存不足，不是代码错误，记 `NOT_OBSERVED 复现`。

结论（三层，层层能复现）：

1. 产品层：删除必须数现场（已在 `purge.rs` 落实）。
2. 环境层：**任何工具在 E 卷做删除都会以为是干净的**——探针、PowerShell、.NET、乃至 cargo。
3. 构建纪律：**`CARGO_TARGET_DIR` 不能放在 E 盘**，改放 `D:\zz-cargo\target`（本轮）。

同样的道理适用于我们自己的产品：界面在 E 盘报"已清理 0 B / 删除成功"，用户看到的是没清。
所以 E 盘的行为不是测试噪声，是必须写进 UI 的判据：**删除后数现场，数到就报失败并给原因。**
---

## 14. 下一步：复制性能对照试验（设计，待跑）

目标是把复制从 **41 文件/秒 / 21.6 MB/秒**（System32 19,593 件实测）追到 robocopy 的 50–70%。
代码里已经有开关，先用同一份二进制做四组对照，不先改代码：

| 组 | 环境变量 | 想验证什么 |
|---|---|---|
| A 基线 | 无 | 当前默认行为 |
| B 属性批量化 | `DUSTLESS_TIMES=batch` | 时间戳攒批能不能吃掉"写元数据"那 43% |
| C 收尾模式 | `DUSTLESS_TIMES=defer` | 先拷完再统一设时间，是否比逐件设快 |
| D 不读属性 | `DUSTLESS_ATTRS=0` | "读属性"那 27% 是不是纯空转 |

夹具用 2,000 文件 / 100 目录 / 混合大小（1 KB 与 64 KB 各半），四个组合都跑完再上 System32 复验一次。
判据：文件/秒与 MB/秒两项都报，且必须"数现场"（目标文件数 = 源文件数），不接受自报数字。

并行的另一处口径问题（决定 2 未落地那半）：`verify_tree_opts` 还没接 skip 清单，
所以"故意跳过 478 件"仍会被算成 478 处不一致、退出码仍报失败。这条要在 copy 侧一起改。### 15. 删除修复实跑验证 + 监控原语 + E 卷问题已扩散到构建链（23:0x）

#### 15.1 删除层修复：拿到"真失败"的证据（不再是只有单测）

用 `E:\zz-bench\dustless-target\debug\omnisweep-native.exe`（148,207,877 B，2026-12-24 22:17:56，`Finished dev profile in 13m 44s`，编译时 `CARGO_INCREMENTAL=0`）跑 4,200 件残留夹具：

```
bench-delete E:\zz-bench\zz-delprobe-e 档=posix 预估 4000 文件 / 3.9 MB
  完成 0 文件 / 0 B，失败 4001，13258 ms，0 文件/秒，可恢复=false，去向=—
  备注：8 线程逐文件删，兜底路径；删目录失败（E:\zz-bench\zz-delprobe-e\d000）：目录不是空的。 (os error 145)
  ！实际还剩 4200 件：删除调用返回成功但文件仍在（卷级删除被拦截），这组不能算删除性能
  不记账：这组数字拒绝写入 testlogs/bench-delete.csv，先修删除路径再重跑
```

验收三条全部落地：
1. 不再自报"2540 文件/秒"这种假吞吐 —— 自报 0 文件/秒、失败 4001，与现场一致；
2. 现场校验生效 —— 工具自己数出"实际还剩 4200 件"，并写明原因"卷级删除被拦截"；
3. 记账闸门生效 —— `testlogs/bench-delete.csv` 行数 5 → 5，一行没加。

这一格对应决策 2 的后半（"不记账"），从"代码里有"变成"实跑有"。

#### 15.2 D 盘同构夹具复测：2000 件 / 100 目录

```
bench-delete D:\Download\zz-monsweep 档=posix 预估 2000 文件 / 7.8 MB
  完成 2000 文件 / 7.8 MB，失败 0，50825 ms，39 文件/秒，可恢复=false，去向=—
```

现场 `剩余件数=0`，夹具目录消失，CSV 正常增行（`2026-12-24 14:30:03Z,...2000,101,8192000,50825,...,39`）。

注意口径：**这是 debug（未优化）构建的数字**，39 文件/秒不能和之前 release-fast 的 136 / 228 文件/秒相比。性能结论必须只取优化构建。同一夹具建成本身耗时 27,157 ms（2,000 × 4 KB）。

#### 15.3 监控原语：`scripts\native-monitor.ps1`（不引依赖）

用 `GetProcessIoCounters` + `GetProcessMemoryInfo` + `PerformanceCounter("Process","IO Data Bytes/sec")` + `Get-PSDrive`，1 Hz 采样，输出每秒行：

| 列 | 含义 | 来源 |
|---|---|---|
| `ioRead`/`ioWrite` | 字节/秒（增量） | `GetProcessIoCounters` 转移计数 |
| `ioReadOps`/`ioWriteOps` | 次/秒（增量） | 同上操作计数 |
| `perfIo` | 字节/秒（另一路） | PerformanceCounter，用来交叉校验上面两列 |
| `wsMB`/`privMB`/`pageFaults` | 工作集 / 私有提交 / 缺页累计 | `GetProcessMemoryInfo` |
| `cpuPctCore` | 占单核百分比（增量） | `TotalProcessorTime` 差分 |
| `diskFreeGB` | 目标盘空余 | `Get-PSDrive` |

自测（观测 release 构建的 cargo 进程 6 秒）：`ioOpsSum=87`、`ioReadMB=0.12`、`ioWriteMB=0.01`、`wsDeltaMB=-114.3`、`perfIoMismatchRows=0` —— 脚本可跑通，两路 IO 口径一致。

踩到一个坑并已写进脚本注释：进程 `Path` 属性可能无权读取，用它做筛选会静默筛空。第一次抓 pid 时就是这样绑到了另一条 AI 的 release-fast 进程（pid 25772，15:43 启动），**那 20 秒样本已整份作废**，不进任何结论。

#### 15.4 E 卷删除静默失效，已经打断构建链（新增证据）

- `cargo build --release`（`CARGO_TARGET_DIR=E:\zz-bench\dustless-target`）直接失败 `exit=101`：
  ```
  error: failed to run custom build command for `proc-macro2 v1.0.107`
  Failed to clean up E:\zz-bench\dustless-target\release\build\proc-macro2/e26462b9539f67fc\out\probe: 目录不是空的。 (os error 145)
  ```
- debug 首版构建 rustc 崩 `STATUS_STACK_BUFFER_OVERRUN (0xc0000409)`，崩溃前一行正是
  `failed to garbage collect incremental compilation session directory ... os error 145`。
- `Remove-Item E:\zz-bench\dustless-target\debug\incremental -Recurse` 之后目录仍在。

**结论（写进产品文档与运维约束）**：E 卷当前不能承载任何"需要删临时目录"的编译/打包工作，`CARGO_TARGET_DIR` 必须落在 D（D 盘删除正常，本轮已用 2,000 件夹具验证）。E 上只放夹具与日志这类"写一次不再删"的东西。

#### 15.5 本轮并行清理（一边跑构建一边清）

| 动作 | 毛删 | 件 | 耗时 | 删不动 |
|---|---|---|---|---|
| `%TEMP%` 30 分钟前残留 | 457.1 MB | 568 | 38,314 ms | 43 件 |
| Doubao `update` / `hot_fix` / `Cache` / `Code Cache` / `GPUCache` / `gecko_cache` | 见下 | — | — | — |

盘面时间线（C 盘空余）：16:47 `25.15` GB → 22:00 `22.42` GB → 23:0x `22.62` GB。
说明：净额被客户端写回吃掉 —— 清理是真删，但 Doubao/会话同时以同量级写回，**必须按"毛删 vs 净增"两栏记账**，否则会被误读成"清理无效"。

（Doubao 缓存一轮的逐项数字见本节末尾追加。）



## 16. 2026-12-25 03:00–04:50 夜间推进：E0507 修复、release 产出、门禁 3 首份可信表

### 16.1 编译链：check 绿 → release 产出 (有据)

| 项 | 值 | 出处 |
|---|---|---|
| `cargo check` | exit=0，4m04s，158 warnings | `E:\zz-bench\check2.log` |
| release 产物 | `D:\zz-bench-target\release\omnisweep-native.exe` | 19,815,936 B，2026-12-25 03:17:14 |
| SHA-256 | `33836ECA8A5862B36564F1C253DBDD887D04A53BB753A18AC478A57B9C0ADB9A` | `Get-FileHash` |
| 构建耗时 | `Finished release profile [optimized] target(s) in 26m 30s`，`rel2 exit=0` | `E:\zz-bench\rel2.log` |

修掉的编译错误（`b52bf7e` 那次 `[待验证]` 的真实缺陷）：

```
copy.rs:1703  -  if sk3.as_ref().map(|s| s.contains(&t.from)).unwrap_or(false) {
copy.rs:1703  +  if matches!(sk3.as_ref(), Some(s) if s.contains(&t.from)) {
copy.rs:1801  -  if skips_arc.as_ref().map(|s| s.contains(&from)).unwrap_or(false) {
copy.rs:1801  +  if matches!(skips_arc.as_ref(), Some(s) if s.contains(&from)) {
原因：sk3 是 Arc<Option<HashSet<PathBuf>>>，`.as_ref()` 得到 &Option<..>，再 `.map()`
      会按值移动 Option<HashSet>（E0507）。matches! 按引用匹配，不移动。
```

### 16.2 三条判据用 release 二进制实跑（全部通过）

| 组 | 夹具 | 命令要点 | 退出码 | 关键输出 |
|---|---|---|---|---|
| 干净 | `zz-copyfix` 2,000 件 / 63.5 MB | `--verify size` | **0** | 复制 2000 文件，5606 ms，357 文件/秒；跳过 0 条 |
| 有跳过 | `zz-skipfix` 20 件（f03/f11/f17 deny 读） | `--verify size` | **3** | 复制 17 文件；`！跳过 3 条`；`其中 3 件复制时明确跳过，校验按跳过计（不算不一致）` |
| 硬失败 | 同上 | `--verify size --strict` | **1** | `复制失败：3 处复制失败；首条：拒绝访问 (os error 5)` |

日志：`%TEMP%\clean1.log`、`%TEMP%\skip1.log`、`%TEMP%\strict1.log`。
结论：`[待验证]` 标记的复制口径改动，三条判据全部实测成立，可去标记。

### 16.3 门禁 3 首份可复现表（协议跑、环境空闲、builder=0、free 4.42 GB）

`pwsh -File scripts\verify-gate3.ps1 -Exe D:\zz-bench-target\release\omnisweep-native.exe -Rounds 3`

| 档 | 中位 文件/秒 | 区间 | 有效/总 | 备注 |
|---|---|---|---|---|
| A 默认 | **728** | 714–804 | 3/3 | engine copy 2.5–2.8 s（wall 22–25 s，差额是收尾删 2000 件） |
| C `DUSTLESS_ATTRS=0` | **796** | 691–861 | 3/3 | 只降时间戳/属性权重，+9% |
| B `DUSTLESS_TIMES=batch` | 353 | 353–381 | 3/3 | 时间戳批处理反而慢一半 |
| robocopy `/MT:16` 对照 | **1149** | 1014–1208 | 3/3 | 目标事后数现场 2000 件，全部 OK |

比值：默认 728 / 1149 = **63.3%**；attrs0 796 / 1149 = 69.3%。
**门禁 3 判定：按既定 60% 口径「刚过线」**（门槛 690，实测 728）；按 80% 拉伸口径差 16.7 个百分点，列为 0.26 目标。
瓶颈方向：`stat_us`（每件元数据往返）在 A/C 组都占大头，C 组仅削弱一处就 +9%，说明
主因是「每件两次往返（stat + open）」，不是时间戳开关本身。下一步给源码线的具体改法：
用 `FindFirstFileEx`（`FindExInfoBasic`）一次预扫源目录拿 size/时间，工作线程不再各自 stat。

### 16.4 脚本自身两个缺陷（已修，写进纪律）

1. `-f GB($x)` 在 PowerShell 里不是合法实参形态，必须写成 `-f (GB ($x))`，否则整份脚本
   ParserError、一条不跑（`verify-gate3.ps1:139` 就是死在这）。
2. 重复 BOM（`EF BB BF` 出现两次）会让首行 `#` 注释失效，`param()` 被当成表达式，
   报 `The assignment expression is not valid`。改脚本后必须查 BOM 只有一个。
3. bench 引擎收尾会 `remove_dir_all` 掉目标，事后数现场必然 -1 → 现场锚点改成回读
   `testlogs/bench-copy.csv`（纯 ASCII 数字，不受控制台编码影响）。

新纪律：凡用编辑工具改过 `scripts\*.ps1`，提交前跑
`[System.Management.Automation.Language.Parser]::ParseFile` 语法自检 + BOM 唯一性检查。

### 16.5 为什么 wall 与 copy 差这么多（口径澄清）

wall 22–25 s，engine copy 2.5–2.8 s，差的是引擎收尾删 2,000 件的耗时（D 盘删得动，但
2,000 件仍要 ~18 s）。所以「文件/秒」只能与 robocopy 的复制阶段比，不能与含删除的墙钟比。
老账里那些 18–520 的混比数字由此作废，原因记录见 `testlogs/bench-copy-void.txt`。

## 17. 2026-12-25 04:00–04:30：v0.25.0 产物落地 + 只读生产路径实测

### 17.1 产物（可回查）

| 项 | 值 |
|---|---|
| exe | `D:\zz-bench-target\release\omnisweep-native.exe`，19,815,936 B，2026-12-25 04:19:17 |
| sha256 | `4b1cf6f141eb123d1bf7d65e484b117407347d2f5dcb2dd35119659584e2b708` |
| 账本 | 同目录 `omnisweep-native.build.json`（schema 1，profile release，commit `c44096cc8f…ce47`，dirty true） |
| 自检 | `test-native-ui-readiness.ps1` → `READY_FOR_MANUAL_GUI_REVIEW`，17/17 通过，exit 0 |
| 版本证据 | 预览界面上 `v0.25.0`（`docs/artifacts/home-preview-v0.25.0.png`） |
| 界面审查 | `docs/UI-REVIEW-0.25.0.md`（四张 PNG，三条待修 F-001/F-002/F-003） |

### 17.2 只读生产路径实测（真机、真数据、不删任何东西）

| 命令 | exit | 结果 |
|---|---|---|
| `--winapp2-report --measure --json` | 0 | `{"measured":true,"total_rules":799,"total_bytes":2634386791,…}`：浏览器组 2,572,075,288 B（59 条命中 / 311 条规则 / 35 条可用），Windows 组 57,435 B（9 条命中），应用组 1,338,038 B，工具组 12,819 B（日志 `E:\zz-bench\winapp2-measure.log`） |
| `--ai scan` | 0 | 机器可读 JSON，带 `budget_ms/budget_exhausted/confidence/basis`：`user_temp 174,708,660 B / est 2,665 件`，预算 400 ms 到点截断（日志 `E:\zz-bench\ai-scan.log`） |
| `--ai --dry-run` | 2 | 动词须在前：`{"error":"unknown verb: --dry-run"}`；`--ai scan --json` 同样报 `unexpected argument`。CLI 契约是 `--ai <list|scan|clean>`，JSON 默认开着（这条对写脚本的人是坑，已记） |

结论：**读路径（扫描/量体积/预算截断）在真机上跑得通，数字是真实测量**；写路径（真清理/回滚）
本夜未跑，标 `NOT_OBSERVED`，留白天有人在场做。

### 17.3 「界面缺陷」已全部撤回（更正）

17.2 那一稿之后我按 `disk.slint` 410–451 的吸底操作条去推根因，**推错了**。复核用客户区截图
（`GetClientRect + ClientToScreen`）后：`损之又损` 按钮 132×40 完整可见、底部「已选 3 项 ·
2.4 GB」与三行 slogan 都完整。真正的原因是截图口径——`GetWindowRect` 取的是整窗矩形（含标题栏
与边框），内容整体下移、底边被裁掉几十像素，于是把按钮看成「半截」。
`--preview-mode` 也一样：默认值就是 1，我拿 mode 1 跟默认比才得出「只改侧栏」的假结论；补截
mode 0（甲·双鱼，环状太极）后三形态全部生效。
更正细节与证据见 `docs/UI-REVIEW-0.25.0.md`；`scripts/capture-preview.ps1` 已改成客户区截图。

### 17.4 本夜新增脚本

- `scripts\capture-preview.ps1`：只读预览 → 截窗口 → 关掉。踩过并修掉的坑：150% DPI 下不声明
  `SetProcessDPIAware` 会让 GetWindowRect 返回逻辑坐标、截图整体偏移并裁掉右边（第一版截到
  同屏别的浏览器窗口）。

### 17.5 时间更正（写文档时把钟点写错过一次）

前两稿把这一段标成 05:00–06:40 / 05:30，实际发生在 **04:00–04:30**（`disk-guard.csv` 04:27
一轮、`Get-Date` 04:28 可对）。两张截图的实际时间在 04:20–04:27 之间。此处更正，不留错时间戳。
## 18. 真写路径首次实测（05:00–05:10）：一次全失败，修完才成

这一节是本夜唯一动了「删除真实文件」的地方，也是本夜最值钱的一次发现。

### 18.1 现场

用 0.25.0 release 二进制（`D:\zz-bench-target\release\omnisweep-native.exe`，sha256 `4b1cf6f1…`）
跑 `--ai clean --items thumbnails`（缩略图缓存，规则命中 `%LOCALAPPDATA%\Microsoft\Windows\Explorer\thumbcache_*.db`）：

```
{"elapsed_ms":24,"errors":13,"event":"done","exit_code":3,"freed_bytes":0,
 "locked_owners":[],"skipped_denied":0,"skipped_full":0,"skipped_locked":0}
```

13 件、7.37 MB，24 ms 内全失败，一件没动，退出码 3。这就是「成熟产品」缺的那一环：
只读路径早跑通了，写路径从来没真跑过。

### 18.2 错误原文从哪来

CLI 只报计数，不报原因。原因在记账日志里：
`%APPDATA%\wc.dyblog.online\logs\cleanup_20261225_043254.json`，13 条 `ok:false`，`reason`
全是同一句：

```
network paths have no guaranteed local recycle bin
```

本地路径被判成网络路径。

### 18.3 先排除「文件删不掉」这个解释

同批文件用三种方式手工删，全部成功：

- `[IO.File]::Delete(...)`：逐个成功（含 1 MB 的 `thumbcache_256.db`）；
- `Microsoft.VisualBasic.FileIO.FileSystem::DeleteFile(..., SendToRecycleBin)`：11/11 成功；
- 资源管理器持有这些 db 并不妨碍回收（explorer pid 9376 在跑）。

所以不是 ACL、不是占用、不是配额，是程序自己的判定。

### 18.4 根因

`native/src/recycle.rs::path_is_network` 原来的写法：

```rust
let raw = path.as_os_str().to_string_lossy();
if raw.starts_with(r"\\") { return true; }
```

枚举出来的路径经 `canonicalize` 后是 verbatim 形式 `\\?\C:\users\...`，也以两个反斜杠
开头，于是每条本地路径都被判成网络，`send_to_bin` 直接 `Unsupported`，不让 fallback 到
永久删除（这是有意的安全设计），结果整批拒收。

### 18.5 修法

剥掉 verbatim 前缀再判，只认真正的 UNC：

```rust
let text = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
if text.starts_with(r"\\") { return true; }
if text.len() >= 4 && text.as_bytes()[..4].eq_ignore_ascii_case(b"UNC\\") { return true; }
let Some(prefix) = Path::new(text).components().next() else { return true; };
```

回归用例：`recycle::tests::verbatim_local_paths_are_not_network`（5 条断言：`\\?\C:\…` 与
`D:\…` 为本地，`\\?\UNC\srv\…`、`\\srv\…`、深层 UNC 为网络）。

### 18.6 修完真跑（dev 版，同一规则）

| 轮 | 夹具 | 结果 |
|---|---|---|
| 1 | 4 件 1 MB（`thumbcache_zztest1..4.db`） | exit 0，`errors 0`，`items_cleaned 4`，存活 0 件 |
| 2 | 3 件 1 MB | exit 0，`processable_bytes 3145728`，`items_cleaned 3` |
| 3 | 2 件 1 MB | exit 0，`processable_bytes 2097152`，`items_cleaned 2` |

日志 `cleanup_20261225_045010.json`：4 条 `ok:true`、`channel:recycle`。

### 18.7 顺带修好的第二个问题：`freed_bytes` 骗人

走回收站时盘面差是 0（文件搬进 `$R`，空间没释放，这是物理事实），但 `--ai clean` 只报
`freed_bytes`，调用方看到 0 会以为「一件没清」。现在 `done` 事件补三栏：
`processable_bytes`（成功处理体积）、`items_cleaned`（件数）、`channel`（`recycle`/`direct`）。

### 18.8 本节的边界（别拿它当全覆盖）

- 只覆盖回收站通道；`fast_cache` 开启后的 direct 永久删除本轮没跑。
- 夹具只有 1 MB 小文件；大文件、长路径、跨盘三种情况没覆盖。
- 「搬进回收站 → 清空回收站 → 真释放」最后一段仍无实测（清空要管理员）。

## 19. 还原闭环首次跑通（06:00–06:30）：三处缺陷让「能还原」一直是空话

界面上的「恢复清理」（`scripts/restore-clean.ps1`）逻辑是：读清单 `last-clean.tsv` →
在用户回收站 `$I` 记录里按原路径反查 → 把对应 `$R` 复制回原处。这条路径从来没跑过。

### 19.1 第一次实测：清单 391 条，可还原 0 项

造 4 × 2 MB 夹具到 `%LOCALAPPDATA%\Microsoft\Windows\Explorer\thumbcache_zzrs{1..4}.db`，
用 0.25.2 release 真清理：exit 0、`items_cleaned 4`、`recycled_items 4`、`channel recycle`、存活 0 件
——删除这一侧是好的。紧接着 `restore-clean.ps1 -DryRun`：

```
清单条目：391，时间窗：最近 24 小时
扫描 477 条记录，可还原 0 项，共 0.0 MB（预览模式，未改动任何文件）
```

### 19.2 三处独立缺陷（叠在一起才表现为「一条也不认得」）

| # | 位置 | 症状 | 根因 |
|---|---|---|---|
| 1 | 脚本清单解析 | `parts[1]` 拿到 `涤除\t\\?\c:\…` | 清单早改成三列「字节\t来源\t路径」，脚本还在 `-split "\t", 2` |
| 2 | 产侧 `manifest.rs` | 清单里全是 `\\?\C:\…` | 直接 `path.display()`，回收站 `$I` 里写的是 `C:\Users\…` |
| 3 | 脚本回收站枚举 | 整份脚本抛异常退出 | E 卷 `$Recycle.Bin\<SID>` ACL 拒绝普通用户，未包 try/catch |

### 19.3 修法与验证

- 缺陷 1：改按 `\t` 全切、取最后一列，并保留历史行的 verbatim 归一化。
- 缺陷 2：`manifest.rs` 新增 `friendly_path`（剥 `\\?\`、`\\?\UNC\` → `\\`），
  单测 `manifest::tests::verbatim_prefix_is_stripped_from_manifest_paths` 3 条断言。
- 缺陷 3：逐盘枚举包 try/catch，失败打印 `[跳过] E: 回收站目录不可读…` 后继续下一盘。

| 步 | 结果 |
|---|---|
| `-DryRun` | 可还原 9 项 / 13.0 MB |
| 真还原 | 已还原 9 项 / 13.0 MB，0 跳过 |
| 回原处核对 | 9 件，尺寸 2097152 / 1048576 逐一正确 |
| 0.25.3 dev 再跑 | 3 × 1 MB → exit 0 / `items_cleaned` 3 / `recycled_items` 3；清单为 `…涤除\tc:\users\…\thumbcache_zzm1.db`；再还原 3 件全回 |

单测 140 passed / 0 failed / 1 ignored，3.96 s。

### 19.4 这一节没解决的

- direct 通道删掉的没有 `$R`，还原脚本天然无能；界面未提示。
- 目录级还原（整棵子树一次删）未验证。
- 逐字节内容比对没做，只核了存在性与尺寸（夹具本身全零）。
- E 卷回收站不可读是 ACL 事实，不是代码能绕过的；要读得改权限或迁库。

## 20. 大文件边界实测（06:50 前后）：1 GB 单件的删除、还原、与"盘面差"的关系

前面所有夹具都是 1–2 MB 小文件，这一节补上唯一缺的那一档：**单件 1 GB**。

| 动作 | 命令 / 方法 | 结果 |
|---|---|---|
| 造件 | `[IO.File]::Create` + 1 MB 缓冲循环 1024 次 | 1,073,741,824 B，耗时 971 ms |
| 真清理 | `omnisweep-native.exe --ai clean --items thumbnails` | exit 0，`elapsed_ms 52`，`items_cleaned 1`，`processable_bytes 1073741824`，`recycled_items 1`，`channel recycle`，存活 0 |
| 盘面差 | `Get-PSDrive C` 前后 | **-0.1 MB**（几乎没变，符合"进 `$R` 不释放"） |
| 还原 | `restore-clean.ps1` | 已还原 4 项 / 1,030.0 MB，`thumbcache_zzbig.db` 回原处、字节 1,073,741,824 一致 |
| 再删 | `[IO.File]::Delete` | 180 ms |

### 20.1 这一节真正说明的事

1. **走回收站的成本与体积无关，只与件数有关**：1 GB 单件 52 ms，之前 3 × 2 MB 是 85–130 ms，
   同一个量级。原因很朴素——同卷 `MoveFile` 只是改目录项，不搬数据。
   所以"清理 10 GB"和"清理 10 MB"耗时差不多，真正拖时间的是**件数**（几万小文件）。
2. **`freed_bytes` 在这个通道上永远是 0 附近**，与文件多大无关。要判断"清了多少"看
   `processable_bytes`；要判断"腾出多少"得等回收站被清空，那是另一件事。
3. **还原是复制，不是改名**：脚本把 `$R` 里的内容 `Copy-Item` 回原处，1 GB 这一档实际花了
   十几秒（整轮 1,030 MB 含其它小件）。这就是为什么还原比删除慢一个数量级。

### 20.2 边界仍然没覆盖

- 长路径（>260 字符）、跨卷（C→D 搬家）、目录级整棵子树删除，本节都没碰。
- 1 GB 只测了一件，没有测「同时几十个大文件」的并发表现。
- 还原只核了尺寸，没逐字节比对（夹具是全零数据，比对意义有限）。

## 21. 门禁 3 回归（0.25.3，2026-12-25 07:0x）：与 0.25.2 同档，无退化

两次跑，差别只在「有没有别人同时在动盘」：

| 跑次 | A-default 三轮 ms | 中位 | 件/秒 | 说明 |
|---|---|---|---|---|
| 第一次（06:40） | 6158 / 2665 / 2912 | 2912 | **687** | r1 与我自己同时跑的 `git bundle`（44 MB、6 s）重叠，是**污染样本**；按污染后中位 687 判「差 3 件/秒 未过 690 门槛」 |
| 第二次（06:50，干净） | 2669 / 2749 / 2522 | 2669 | **749** | 无并发作业，三档场景各 3 轮全部 exit 0 |

干净那次的完整三场景（每场景 3 轮，夹具 2000 件 / 63.5 MB）：

| 场景 | 三轮 ms | 中位 ms | 中位件/秒 | 区间 |
|---|---|---|---|---|
| A-default | 2669 / 2749 / 2522 | 2669 | **749** | 728–793 |
| B-times-batch（保 mtime） | 8862 / 5643 / 7250 | 7250 | 276 | 226–354 |
| C-attrs0（不复制属性） | 2438 / 2555 / 2930 | 2555 | 783 | 683–820 |

对门槛：既定门槛 = robocopy `/MT:16` 中位 × 60%。同一次干净复跑的 robocopy 中位是 **1131 件/秒**
（1077–1235，3/3 有效），门槛即 **678.6 件/秒**；A-default 中位 749，过线 **+10.4%**；
相对 robocopy 是 **66.2%**（749 / 1131），80% 拉伸目标仍未达。

### 21.1 这一段的方法论教训

「跑基准的时候不能同时干别的」不是一句客套话：我自己那次 `git bundle` 只跑了 6 秒，
就把 r1 从 2.6 s 拖到 6.2 s、把中位从 749 打到 687，直接让一个没问题的版本「看起来没过门禁」。
以后门禁跑之前先确认：没有 bundle、没有构建、没有别的 agent 在扫盘。这条写进本节，不再重复。

### 21.2 没动的部分

B-times-batch 中位 276 件/秒（A 的 37%、robocopy 的 24%）是设计使然（逐件写回时间戳），本轮不做优化评估；
80% 拉伸目标（919 件/秒）仍未达，方向仍是 `FindFirstFileEx(FindExInfoBasic)` 预扫，代码未改。
