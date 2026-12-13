# MFT 扫盘实测原始记录（2026-12-13）

## 一、为什么要做这一轮

论文 7.1 的扫盘理论值 `T ≈ S_mft / W_mft + N × t_parse` 从来没有被验证过，
参数（W_mft=2 GB/s、t_parse=1 µs、S_mft=N×1 KB）全是假设。
产品里 `index/mft.rs` 这条路一直「有代码、没跑通」：普通账户拿不到卷句柄，
退化成遍历；拿到句柄之后又因为按连续区读而判定「MFT 不连续」，再退回遍历。

## 二、提权路径

- 当前会话令牌：Medium（`S-1-16-8192`），账户 xyh 在 Administrators 组，UAC 开启（ConsentPromptBehaviorAdmin=5）
- WMI `Win32_Process Create` 不提升令牌（子进程仍是 Medium，卷句柄报 os error 5）
- `schtasks /rl HIGHEST` 被拒（Access is denied）
- 可行路径：`Start-Process -Verb RunAs`（自提权批处理），需一次 UAC 确认
- 提权后确认：`S-1-16-12288`（High Mandatory Level）

## 三、拦截层终于点名（fltmc filters，提权后可读）

全卷过滤器（海拔从高到低）：

```
bindflt        1   409800
UCPD           7   385250.5
WdFilter       7   328010
storqosflt     2   244000
wcifs          0   189900
CldFlt         1   180451
FileCrypt      0   141100
luafv          1   135000
npsvctrig      1   46000
Wof            4   40700
FileInfo       7   40500
```

E 卷上的实例：

```
UCPD         385250.5   UCPD - Top Instance
WdFilter     328010     WdFilter Instance
storqosflt   244000     storqosflt
Wof          40700      Wof Instance
FileInfo     40500      FileInfo
```

其中 `UCPD`（User Choice Protection Driver）在 E 卷上海拔最高。`bindflt` 只有 1 个实例。

## 四、三次错误读法与一次正确读法

### 4.1 产品原读法（连续区读）——15% 覆盖率

```
bench-index 卷 E:
  索引 1140525 条（113217 目录 / 1027308 文件），141.02 GB，内存约 20.7 MB，23682 ms，模式=walk
  备注：MFT 解析覆盖太低（读到 1833472 条、认出 280131 条，15%），判定为不连续；已退回并行遍历；
  遍历 113221 目录 / 1027316 文件，141.02 GB，11062 ms
```

同一条备注在三次运行里完全一致（280131 / 279082 / 279101 条），说明不是偶发抖动。

### 4.2 按 runlist 读（C# 实现，独立验证）

```
usn=USN records=1139833 dirs=113114 files=1026719 ms=52015 perSec=21913
mft1=MFT runs=7 runBytes=1877475328 mftValid=1877475328 bpr=1024 bps=512 bpc=4096 | parsed=1833472 inUse=1139867 files=1026745 dirs=113122 bytes=143901485560 sigFail=258 fixupFail=0 noName=528 | readMs=1568.0 parseMs=3088.8 totalMs=4657.2 | heapMB=73.7 wsMB=214.5 | pathSample=20000 pathMs=53.2 pathUs=2.66
mft2=... readMs=1786.1 parseMs=5104.0 totalMs=6890.4 | heapMB=73.6 wsMB=292.2 | pathUs=0.20
mft3(chunk 4MB)=... readMs=2452.4 parseMs=4277.3 totalMs=6730.7 | heapMB=73.6 wsMB=202.3
```

## 五、三条独立路径的对账

| 路径 | 在用记录数 | 差异 |
|---|---|---|
| 遍历（FindFirstFileExW，同机同时） | 1,140,525 | 基准 |
| MFT + runlist（自己解析） | 1,139,867 | −0.06% |
| `FSCTL_ENUM_USN_DATA`（内核枚举） | 1,139,833 | −0.06% |

三条路径在 0.06% 以内吻合，MFT 解析结果可信，不是「认得多」。

## 六、由此得到的参数（替换论文里的假设值）

| 参数 | 论文假设 | 实测 | 来源 |
|---|---|---|---|
| S_mft | N × 1 KB ≈ 0.9 GB | **1,877,475,328 B = 1.75 GiB** | MftValidDataLength，7 段 runlist 之和 |
| W_mft | 2 GB/s | **1.12 GiB/s**（1.75 GiB ÷ 1.568 s） | 裸读，chunk 16 MB |
| t_parse | 约 1 µs | **1.68 µs/条**（3,089 ms ÷ 1,833,472） | 同一轮分段计时 |
| 端到端 | 1–2 s | **4.66 / 6.89 / 6.73 s** | 三次，含建索引 |

## 七、两个反直觉结果

1. **`FSCTL_ENUM_USN_DATA` 全量枚举要 52.0 s（21,913 条/秒）**，比自己解析 MFT 慢 8–11 倍。
   USN 只适合增量，不适合全量建索引。
2. **利用率只有 62%**：1,833,472 条记录里 1,139,867 条在用。已删除/未用的记录占了 38%，
   它们也要读、也要过 fixup，是纯开销。这解释了为什么 S_mft 比「N × 1 KB」大得多。

## 八、内存代价（同一件事要记账）

| 路径 | 索引结构内存 | 进程峰值工作集 |
|---|---|---|
| 遍历（论文 6.9） | 20.7 MB | 78.5 MB |
| MFT + runlist（C#，名字全留） | 73.7 MB | 202–292 MB |
| 产品 MFT 索引设计（只给目录留名字） | 未测 | 待测（Rust 版） |

C# 版把每个文件的名字都塞进字典，是最坏情况；产品 `mft.rs` 只给目录留名字，实际会低得多。
这一栏必须用 Rust 版重测，不能拿 C# 的数当产品承诺。

## 九、修复

见 `native/src/index/mft.rs` 新增的 `mft_runs()`：先读记录 0 拿 `$DATA` 的 runlist，
再按段读；拿不到 runlist 才退回旧的连续区读法。

## 十、第二～第四处修复（同日，逐层剥出）

修完 runlist 之后仍然不对，继续往下剥：

| # | 错误 | 证据 | 修法 |
|---|---|---|---|
| 2 | `$FILE_NAME` 偏移偏 4 字节 | 名字长度读成 0（实际读到的是重解析点标签 0x3C），`orphans` = 1,026,868（全部文件），目录名全空 | 0x40 名字长度 / 0x41 命名空间 / 0x42 起 |
| 3 | 引用号带序列号 | `frn = rec_no \| (seq << 48)`，根目录真实引用是 `5 \| (5 << 48)`，`contains_key(&5)` 永假，`reachable` = 1，字节 0 | `frn` 只取低 48 位 |
| 4 | 大小只取 `$DATA` | 见第十二节 | `$FILE_NAME` 0x30 兜底 + `$ATTRIBUTE_LIST` 扩展记录补扫 |

修完 2+3：113,205–113,263 目录 / 1,026,854–1,026,977 文件，条数与遍历差 0.03%，
但字节 127.44–127.45 GiB 对遍历 141.03–141.04 GiB，**差 −9.64%**。

## 十一、release 分段计时与「91 万次白解码」

修完 1–3、未修 4 时，release 端到端 14.41 s。加了 `MFTTIME` 分段计时后：

```
MFTTIME readMs=1812.6 parseMs=9353.1 loopMs=12791 parsed=1833472
MFTTIME pathMs=601 paths=113712
```

读取 1.81 s（1.75 GiB ÷ 1.81 s ≈ 0.97 GiB/s），解析 **9.35 s = 5.10 µs/条**，而 C# 探针只要 1.68 µs/条。
原因不是 Rust 慢，是**做无用功**：原实现对每个文件都解一次 UTF-16 名字，
而这个索引结构里文件只存 `parent + size`，名字直接丢掉——91 万次分配白做。

改成「只有目录才解名字」后：

```
MFTTIME readMs=1350.0 parseMs=1063.2 loopMs=3630 parsed=1833472
MFTTIME pathMs=453 paths=113755
  索引 1142336 条，134.05 GB，内存约 68.8 MB，5136 ms，模式=index
  遍历 113731 目录 / 1028662 文件，141.20 GB，13701 ms
```

解析 9,353 → **1,063 ms（8.8 倍）**，0.58 µs/条，比 C# 还快 2.9 倍。

## 十二、最后一个 5%：`$ATTRIBUTE_LIST`

### 12.1 先证明「遍历是对的」

用 .NET 独立枚举（与产品代码无关）复核 E 卷：

```
含重解析点:  files=1045899 bytes=154291310822 gib=143.69 zero=12214      ms=65540
排除重解析点: files=1028512 bytes=151451828844 gib=141.05 zero=12089     ms=71854
```

排除重解析点后的 141.05 GiB / 1,028,512 与自己的遍历（141.00–141.20 GiB / 1,028,725）吻合
→ 遍历可信，MFT 的 134.05 GB 少算。`Get-PSDrive E` 的 `Used` = 144.40 GiB，扣掉 1.75 GiB 的 `$MFT`
与目录索引、簇内 slack，也对得上 141 GiB 这个量级。

### 12.2 缺口在 `app` 与 `AppData`

```
MFTTOP 34224300330  app          (32.0 GiB)   .NET 35.98 GiB   −4.0
MFTTOP 22729206937  AppData      (21.2 GiB)   .NET 25.09 GiB   −3.9
MFTTOP  617430489   Program Files(0.58 GiB)   .NET  1.20 GiB   −0.6
其余顶层目录差 0
```

### 12.3 把「被判成 0 字节」的 12,143 个文件全打出来

`OMNI_MFT_NAMES=1` 时连文件也解名字，导出 `MFTZERO <full path>`，再逐个 `FileInfo.Length`：

```
待查 12143
实际非零 112 个，合计 8.29 GiB
 855,170,520  E:\appdata\doubao\user data\update\update_download\...-1th-package
 671,794,076  E:\program files\txgameassistant\aow_rootfs_100\rootfs.bin
 416,707,888  E:\app\node\node_global\node_modules\@openai\codex\...\bin\codex.exe
 340,790,160  E:\app\doubao\app\Doubao.dll
 326,875,440  E:\app\node\node_global\...\codex-acp\...\codex.exe
 249,036,800  E:\app\xwechat_files\...\message_1.db
 ...
```

顺便排除了一个假设：这 112 个里只有 9 个当前被进程占用（独占读失败），
所以「文件没关，记录没刷盘」解释不了另外 103 个。

### 12.4 读它们的记录，结构一目了然

```
=== E:\app\doubao\app\Doubao.dll
  sig=FILE used=424 flags=0x1 attrsOff=56
  attr@56  type=0x10 len=96  resident=0 vlen=72 voff=24
  attr@152 type=0x20 len=152 resident=0 vlen=128 voff=24
  attr@304 type=0x30 len=112 resident=0 vlen=86 voff=24 nlen=10 ns=0 fsize=0
  attr@416 type=0xFFFFFFFF
```

**基础记录里没有 `$DATA`**，只有 `$STANDARD_INFORMATION` + `$ATTRIBUTE_LIST` + `$FILE_NAME`，
且 `$FILE_NAME` 的大小字段是 0。真正的大小在属性列表指向的扩展记录里。

（顺带踩到：读原始卷时偏移要加 **MFT 起始 LCN × 簇大小**。`fsutil fsinfo ntfsinfo E:` 给出
`Mft 起始 Lcn = 0x0c0000`、簇 4096，即 3,221,225,472 B。不加这一段读出来全是别人的数据，签名不是 `FILE`。）

### 12.5 修法

扫到「大小 = 0 且带 `$ATTRIBUTE_LIST`」的文件 → 按属性列表里 `type=0x80 && baseFRN ≠ self` 的条目
随机读扩展记录 → 取它的 `$DATA` 真实大小（取最大值）→ 回填 `files[frn].size`。
只在建树之前跑一层，`pending=113`，几十次 seek。

```
MFTTIME alist pending=113 fixed=111 gained=8933971805 totalMs=7254
MFTDBG3 all_files_bytes=152860418766 root_subtree=152860418766
  索引 1141876 条，142.36 GB
  遍历 113592 目录 / 1028330 文件，141.23 GB
  对账：索引 142.36 GB vs 遍历 141.23 GB，差 0.80%
```

**−5.07% → +0.80%**，补回 8,933,971,805 B（8.32 GiB）。

## 十三、最终三次（release，提权，每次先索引再同卷并行遍历）

采样脚本 `D:\Wu\_build\benchrel.ps1`：`Start-Process -PassThru -NoNewWindow` 起进程，
每 20 ms 读一次 `PeakWorkingSet64`，退出后读 `TotalProcessorTime`。

| 次 | 索引条数 | 索引字节 | 索引耗时 | 遍历条数 | 遍历字节 | 遍历耗时 | 峰值 WS | CPU 时间 |
|---|---|---|---|---|---|---|---|---|
| 1 | 1,142,426 | 142.41 GB | 7,674 ms | 1,142,472 | 141.24 GB | 16,241 ms | 126.9 MB | 31,281 ms |
| 2 | 1,142,432 | 142.41 GB | 10,254 ms | 1,142,478 | 141.24 GB | 12,589 ms | 125.4 MB | 26,797 ms |
| 3 | 1,142,452 | 142.42 GB | 5,710 ms | 1,142,492 | 141.24 GB | 9,094 ms | 125.1 MB | 25,438 ms |
| 中位 | — | — | **7,674 ms** | — | — | **12,589 ms** | 125.4 MB | 26,797 ms |

- 条数对账：1,142,426 / 1,142,472 = **−0.004%**
- 字节对账：**+0.80%**（方向从「少 5%」翻成「多 0.8%」）
- 索引结构自报 68.8 MB，进程峰值 125–127 MB；同一批数据走遍历是 78.5 MB（6.9），增量约 47 MB
- **波动 1.8 倍（5.71–10.25 s）不能忽略**：测这三轮的半小时里 E 卷条目数一直在涨
  （1,142,426 → 1,142,452），有进程在持续写盘；所以对外只能报中位 + 区间，不能报最好一轮

## 十四、还没拆掉的部分

- 循环内 1.2 s：读取 + 解析 = 2.41 s，到循环结束是 3.63 s。候选是三张 `HashMap` 的增长扩容
  与 8 MB 分块间的 `SetFilePointerEx`（235 次），未逐项拆。
- 建路径表 113,742 条 `to_ascii_lowercase` 各分配一次，0.45–0.60 s。
- 补扫取「各扩展记录最大值」，个别文件与扩展记录可能有重叠段，字节方向因此翻正 +0.8%，
  没有再往下核到字节级。
- USN 增量（E2）未做。
- `MFTTIME` / `MFTTOP` / `MFTZERO` 三段诊断代码留在 `OMNI_MFT_DEBUG` / `OMNI_MFT_NAMES` 开关后面。

## 十五、那一截 1.2 s「无主时间」查清了：是 raw 卷句柄的首读

十二节留下的疑点：`readMs=1350 / parseMs=1063`，而 `loopMs=3630`，中间约 1.2 s 没有归属；
debug 版同样出现约 1.7 s 且不随优化等级放大 —— 判它「不是 CPU 开销」，但一直没指出是谁。

### 15.1 先排除两个嫌疑人

把 `SetFilePointerEx` 单独计时（`t_seek`）后：

| 项 | debug 三次 |
|---|---|
| seekMs（235 次定位累计） | 1.0 / 1.1 / 1.0 ms |
| betweenMs（每块处理完到下一块定位之间的缝） | **0.0 / 0.0 / 0.0 ms** |

235 次定位合计 1 ms，块与块之间没有缝 —— 定位不是，分块间隙也不是。
于是把计时前移到「循环开始之前」，加 `setupMs`（= `mft_runs()` 那一段）：

| 项 | debug run A | run B | run C |
|---|---|---|---|
| setupMs | 1633.4 | 1559.5 | 1995.2 |
| readMs | 1291.9 | 1269.8 | 1383.0 |
| parseMs | 4410.3 | 5494.3 | 7588.1 |
| seekMs | 1.0 | 1.0 | 1.0 |
| betweenMs | 0.0 | 0.0 | 0.0 |
| loopMs | 7200 | 8325 | 10968 |
| 分项和 | 7336 | 8325 | 10967 |

分项和与 `loopMs` 对上了（误差 ≤ 0.1%）。**1.2–2.0 s 全在 `setupMs` 里**，而 `setupMs` 只有一件事：
`mft_runs()` 打开 `$MFT` 自己的记录读 1 KB 拿 runlist。

### 15.2 那一次 1 KB 读为什么值 1.5 秒

在 `mft_runs()` 内部把定位和读分开计时：

| 项 | 三次 |
|---|---|
| runSeekMs | 0.0 / 0.0 / 0.0 |
| runReadMs | 1558.8 / 502.9 / 1994.5 |

定位 0 ms，1 KB 的 `ReadFile` 1.5 s。再用独立探针（`D:\Wu\_build\rawprobe.ps1`，
`.NET FileStream` 直接开 `\\.\E:`，与 OmniSweep 完全无关的代码路径）复核：

| pass | 开句柄 | 第 1 次读 1 KB | 同块第 2 次读 | 下一块读 |
|---|---|---|---|---|
| 1（冷） | 19.6 ms | **2,426.9 ms** | 0.2 ms | 10.8 ms |
| 2（热，同进程新句柄） | 0.1 ms | **374.5 ms** | 0.0 ms | 0.6 ms |

结论：**这是 raw 卷句柄上「第一次真正落盘的读」的固定开销，不是我们的代码**。
开句柄 0.1–19.6 ms、同块第二次读 0.2 ms、相邻块 0.6–10.8 ms，只有第一次是秒级。
冷 2.43 s / 热 0.37 s 的差别说明它跟「卷当时脏不脏、有多少没落盘的写」有关 ——
E 卷在测量期间一直有进程在写（十三节），所以它在我们这里稳定地贵。

这条要写进公式：它不是 `S/W` 的一部分，是常数项。

### 15.3 顺带做掉的一刀：就地解析

原先每条记录先 `rec.copy_from_slice(&chunk[off..off+1024])` 再解析，
183 万条 = 1.9 GB 的纯拷贝。改成 `parse_record(&mut chunk[rec_end-1024..rec_end])` 就地解析
（`apply_fixup` 本来就是就地改），`rec` 缓冲整个删掉。

### 15.4 公式补充后的预测（release 分项待补）

`T = t_raw0 + S_mft/W_mft + N×t_parse + T_tree + T_bypath`

- `t_raw0` = 0.37–2.43 s（本机、本卷实测区间）
- `S_mft/W_mft` = 1.75 GiB ÷ 1.38 GiB/s ≈ 1.27 s（1 次读 1.75 GB 的真实带宽，非峰值）
- `N×t_parse` = 183 万 × 0.58 µs ≈ 1.06 s
- `T_tree`（建 11.4 万条路径的 BFS）= 0.97–1.46 s
- `T_bypath`（写 11.4 万条路径表）= 0.70–1.13 s

合计 5.4–6.9 s，对 7.67 s 的中位仍需交代：剩下的是进程被抢占与卷上并发写
（同一套代码三轮 5.71–10.25 s，1.8 倍波动）。