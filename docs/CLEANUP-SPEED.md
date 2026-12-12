# 清理这件事

Windows 上四个功能的速度边界：复制与移动、扫盘、回收站清理、应用搬迁。

写给两类读者：一是要接手继续改这套引擎的人（或模型），二是想弄清"为什么有些操作天生快、有些怎么优化也快不了"的人。行文围绕功能展开，每个功能先抛问题，再分别看微软官方怎么说、论坛与问答里踩过什么坑、开源项目怎么实现，最后一章才写本项目的做法、实测、瓶颈与差距。

全文只有一个中心判断：**慢几乎从不来自"字节搬得不够猛"，而是来自"操作次数太多"**。一次目录项改名、一次文件创建、一次元数据事务，都是固定成本；文件数一多，固定成本乘上数量，就把带宽优势全部吃掉。所有真正的加速，都是把这个乘数降下来。

时间基准：2026 年 12 月。文中所有"实测"数字都注明来源与口径；凡是没跑过的，一律写"未测"，不用估算值冒充。

---

## 一、复制与移动：怎么才能快起来

### 问题 1：同一块盘内移动一个几 GB 的目录，为什么瞬间完成？

因为同卷移动根本不搬数据。它只改目录项（rename），把文件挂在另一个父目录下，磁盘上那些簇一个都没动。

这一点在微软官方问答里有直接表述：文件在同一驱动器内"移动"只是名字被移动，和删除进回收站是同一类操作（[Microsoft Q&A：$RECYCLE.BIN 的用途](https://learn.microsoft.com/en-us/answers/questions/2421463/what-purpose-does-the-hidden-folder-recycle-bin-ha?page=3)）。回收站本身也建立在这个事实之上：删除进回收站是**同卷移动**到 `$Recycle.Bin`，不是复制一份再删原件。

边界很清楚：**跨卷移动 = 复制 + 删除**。C 盘搬到 E 盘，没有捷径。任何号称"瞬间把程序从 C 搬到 E"的工具，要么在后台慢慢复制，要么只是建了一个链接（见第四章）。

推论一：搬迁类功能的天花板由复制决定，不由移动决定。
推论二：如果目标盘和源盘是同一块物理盘的不同分区，连"两个盘并行"的幻想都不成立。

### 问题 2：跨盘复制到底慢在哪一步？

慢在每个文件的固定开销，不在每字节的传输速度。

微软专讲 SMB 传输慢的文档把机制说得很直白：文件创建对文件系统是"昂贵的操作"，小文件复制会反复撞上这笔开销；单线程复制时，每个文件的数据量不足以让足够多的数据"在飞"，时间主要花在创建文件而不是传数据上（[Microsoft Learn：SMB 文件传输速度缓慢](https://learn.microsoft.com/zh-cn/troubleshoot/windows-server/networking/slow-smb-file-transfer)）。同一篇文档还点明：文件资源管理器执行的是**单线程、缓冲 I/O** 的复制，robocopy 才是为高性能复制优化的工具。

于是总时间可以粗暴拆成两项：

\[
T \approx N \times t_{\text{per-file}} + \frac{\text{Bytes}}{\text{Bandwidth}}
\]

小文件场景里 \(t_{\text{per-file}}\)（创建、写元数据、关闭、可能还有杀软扫描）压倒第二项；大文件场景反过来。这解释了两个常见困惑：

- 为什么 586 个文件、72.9 MB，比一个 72.9 MB 的单文件慢一个数量级；
- 为什么"换更快的 SSD"对小文件复制提升有限——盘不慢，是每次操作要走的路径长。

微软迁移文档里还有一句关键话：**对于小文件极多的命名空间，枚举速度对总复制时间的影响可能超过吞吐**（[Microsoft Learn：用 RoboCopy 迁移](https://learn.microsoft.com/fil-ph/azure/storagE/files/storage-files-migration-robocopy)）。也就是说，复制慢一半原因在"数文件"，这直接把第一章和第二章连起来了。

### 问题 3：多线程到底有没有用，开几个合适？

对小文件有用，对单条大文件基本没用，开太多会反噬。

官方口径（同上两份文档）：

- robocopy `/MT:n` 的 n 必须在 1–128 之间，**默认 8**（[robocopy 命令参考](https://learn.microsoft.com/en-ca/Windows-server/administration/windows-commands/robocopy)）；
- 线程多能把小文件复制速度拉起来，但对大文件不一定成比例；大文件开高线程反而更容易撞上吞吐或 IOPS 上限；
- 每个 CPU 核两个线程通常安全，但官方明确建议"实测找最优点"；
- 高并发会带来上下文切换，处理速度本身会变成瓶颈。

这最后一点是很多人忽略的：当瓶颈从"带宽"切换到"CPU/元数据处理"时，再加线程只会更慢。

开源项目的做法基本一致但各有取舍：FastCopy 把读、写拆成独立线程并配大缓冲；TeraCopy 用队列 + 校验；Arke 走异步 IO。它们的共同点不是"线程多"，而是**把固定开销从主路径上挪走**。

### 问题 4：一次搬多少字节才合适？

没有单一答案，但有一条清晰的分界线：小文件逐文件走，大文件才配分块通道。

Win32 层面有两个信号：

- `CopyFile2` 提供进度回调，回调返回 `COPYFILE2_PROGRESS_CANCEL` 时**已复制的片段会被删除**，返回 `STOP` 则保留片段并可续传（[CopyFile2](https://learn.microsoft.com/zh-cn/windows/win32/api/winbase/nf-winbase-copyfile2)、[PCOPYFILE2_PROGRESS_ROUTINE](https://learn.microsoft.com/zh-cn/windows/win32/api/winbase/nc-winbase-pcopyfile2_progress_routine)）。也就是说，系统级 API 本身就把"可取消"设计进了复制流程。
- robocopy 有 `/J` 无缓冲 I/O，官方注明"推荐用于大文件"（[robocopy 命令参考](https://learn.microsoft.com/en-ca/Windows-server/administration/windows-commands/robocopy)）。大文件和小文件走的是两条路，这在微软自己的工具里就是分开的。

工程上的经验阈值：几百 KB 到几 MB 的文件，逐文件调用最省事；单文件超过几百 MB，就该换成固定块大小（本项目的选择是 4 MB）的分块读写，理由有两个——可以随时中断，且不会一次性把内存吃掉。

### 问题 5：校验要不要做，做到什么程度？

要做，但默认不该做"全量读一遍"。

三档校验的代价结构完全不同：

| 档位 | 做法 | 成本 | 能发现什么 |
|---|---|---|---|
| size | 比文件大小（+ 可选时间） | 每文件一次元数据查询 | 漏拷、截断 |
| sample | 抽样读首尾若干块做哈希 | 与文件数成正比、与总字节几乎无关 | 大部分内容损坏 |
| full | 全文件读一遍做哈希 | 等于把数据再读一遍 | 几乎全部内容损坏 |

关键陷阱不在算法，而在**测量**：文件刚写完时还在系统缓存里，full 校验读的是内存不是磁盘。本项目实测出现过 `sample 0.92 s` 与 `full 0.93 s` 几乎相同的结果，这本身就是"full 没真的读盘"的证据，因此**不能拿这个数字去论证"full 很便宜、可以设成默认"**（原始记录见 `native/testlogs/bench-copy.csv`）。

结论：默认 sample；full 只留给"搬完立刻删源"这类不可回退的场景，并且要在冷缓存下测过一次才算数。

### 问题 6：怎么让复制"能停"？

两条路，选一条走到底，不要混。

一是系统 API 的取消：`CopyFile2` 的进度回调返回 `CANCEL`，半成品自动清掉，函数返回 `HRESULT_FROM_WIN32(ERROR_REQUEST_ABORTED)`。语义干净，代价是必须严格按文档对齐回调签名。

二是自己做分块循环：每块写完检查一次取消标志，取消时按事务账回滚（删半成品、复原源）。控制力最强，代价是所有细节（属性、时间戳、ADS、ACL）都要自己搬。

本项目踩过的坑值得记下来：用 `CopyFileEx` 的进度回调实现取消时，把第三个参数当成了 `lpData`，实际是 `StreamSize`，一按停就 `0xC0000005`。这类崩溃不会在正常复制时暴露，只在"取消"这条冷路径上暴露——**取消路径必须单独测**。另外，取消语义要能一句话说清：源完整、目标半成品清掉、事务账记 `cancelled`。说不清，就说明实现里还有分支没想明白。

---

## 二、扫盘：怎么才能快起来

### 问题 1：为什么"数一遍文件"比"读一遍数据"还慢？

因为数文件是 N 次系统调用往返，读数据是顺序流。

微软迁移文档已经明说：大命名空间下，枚举速度可能比吞吐更影响总时间，1 TiB 小文件远慢于 1 TiB 大文件（[Microsoft Learn](https://learn.microsoft.com/fil-ph/azure/storagE/files/storage-files-migration-robocopy)）。直觉上"读 100 GB 肯定比列 100 万个文件名费劲"，实际常常相反：100 GB 顺序读在 NVMe 上是几十秒，100 万次目录枚举可以是几分钟。

所以扫盘优化的第一原则不是"读得更快"，是**减少调用次数**。

### 问题 2：`FindFirstFile` / `FindNextFile` 有没有更快的用法？

有，三个开关，但都要能优雅降级。

- `FindFirstFileEx` 配合 `FindExInfoBasic`：不要短名（8.3），少一次名字生成；
- `FIND_FIRST_EX_LARGE_FETCH`：让系统一次返回更大一批目录项，减少往返；
- 多 worker 分别遍历不同子树。

坑在于兼容性：某些卷、某些网络位置不认这两个标志，会返回 `ERROR_NOT_SUPPORTED (50)` 或 `ERROR_INVALID_PARAMETER (87)`。此时**必须摘掉标志重开**，否则一次都枚举不到。本项目在 E 盘上就遇到过"只数到 1 个目录"的现象，根因正是标志不被接受而没有降级重试。

这条经验可以推广成一句规则：**任何"更快但更挑环境"的 API，都要有一条能跑通的慢路径**，并且要在真实盘上验证过降级确实发生了。

### 问题 3：直接读 MFT 为什么快，代价是什么？

因为 MFT 是"一卷所有文件的定长记录表"，顺序读一遍就等于拿到了全部文件名。

Everything 的官方 FAQ 把原理写得很清楚：直接读 NTFS 的主文件表，用 USN 变更日志维持更新；NTFS 索引需要 Everything 服务或以管理员身份运行；全新 Windows 10（约 12 万文件）约 1 秒建库，100 万文件约 1 分钟，100 万文件约 75 MB 内存、45 MB 磁盘（[voidtools 官方 FAQ](https://www.voidtools.com/zh-cn/faq/)）。官方论坛里引用的表述也是同一句：直接扫 MFT，因此只支持 NTFS（[voidtools 论坛](https://www.voidtools.com/forum/viewtopic.php?t=9407)）。

代价列清楚：

- **只支持 NTFS**，ReFS/FAT32/exFAT 全部退回遍历；
- **需要管理员**（或常驻服务）才能低层读卷；
- 要自己处理 USA fixup（每 512 字节一个更新序列校验）、属性链表、常驻/非常驻、稀疏与压缩；
- MFT 里只有父目录的引用号，**完整路径要自己拼**，还得处理硬链接（一个文件多个父目录）。

没有管理员权限时，只能走并行遍历。本项目实测：E 盘 92–96 万条、151–153 GB，三次 13.4 / 12.1 / 19.0 秒，中位 13.4 秒，峰值工作集 66–73 MB（`native/testlogs/bench-index.csv`）。这个数字和 Everything 官方"100 万约 1 分钟"不是一个口径——介质、缓存、是否含大小与时间都不同，**不能直接相减说"我们快 4 倍"**，只能说明"普通账户下的遍历退路也在十几秒量级"。

### 问题 4：USN 日志能省掉多少重复扫描？

省掉几乎全部重复扫描，但只对"增量"有效。

USN（Update Sequence Number）变更日志是 NTFS 的持久变更流水，官方描述为"比检查时间戳或注册文件通知更高效"（[fsutil usn](https://learn.microsoft.com/zh-cn/windows-server/administration/windows-commands/fsutil-usn)）。枚举接口有两个：`FSCTL_ENUM_USN_DATA` 拿全量记录，`FSCTL_READ_USN_JOURNAL` 按条件读变更（[遍历变更日志记录缓冲区](https://learn.microsoft.com/id-id/windows/win32/fileio/walking-a-buffer-of-change-journal-records)）。

工程要点：

- 首次仍需全量（MFT 或遍历），之后只回放 USN；
- 日志会被截断（`maxsize` + `allocationdelta`），一旦起点 USN 已不在日志里，必须**回退全量重建**，不能假装没断；
- 一条记录只带文件引用号与名字，父目录关系要自己维护映射；重命名、移动会产生多条记录，需要合并。

### 问题 5：并行遍历什么时候反而更慢？

单盘、目录浅、文件少的时候。

八个线程同时 `FindNextFile` 打在同一个目录上，会争同一把目录锁；机械盘上还会把顺序读打成随机寻道。判据很简单：**目录深、文件多、介质是 SSD/NVMe 时并行有收益；否则 4–8 个线程就到顶了**。官方对 robocopy 的建议也是"两个线程每核通常安全，但要实测"（[Microsoft Learn](https://learn.microsoft.com/zh-cn/troubleshoot/windows-server/networking/slow-smb-file-transfer)）。

### 问题 6：索引里该存什么、不该存什么？

存父引用、名字、大小、时间、属性；不存完整路径。

完整路径是 N 倍冗余：同一个 `C:\Users\...\AppData\Local\...` 前缀会在几十万条记录里重复。只在输出时按父链拼一次，内存能降一个量级。Everything 的 100 万文件 75 MB 内存就是这个量级（官方 FAQ），本项目 92 万条 66–73 MB 也在同一档。

---

## 三、回收站清理：怎么才能快起来

### 问题 1：删一个文件进回收站，系统到底做了什么？

一次同卷改名，加一次小文件写。

取证领域的资料把结构写得很细：`$Recycle.Bin\<SID>\` 下每个被删对象对应一对文件，`$R<随机>` 是原内容（改名而来），`$I<随机>` 是元数据记录（[Magnet Forensics：回收站取证](https://www.magnetforensics.com/blog/artifact-profile-recycle-bin/)）。`$I` 的 v2 布局：偏移 0x00 八字节版本、0x08 原文件大小、0x10 删除时间（FILETIME）、0x18 路径字符数、0x1C 起 UTF-16LE 路径；v1（Vista–8.1）路径字段固定 520 字节；单条 `$I` 大小 28–544 字节（[Recycle Bin $I/$R 结构](https://intel.mjolnirsecurity.com/artifact-recycle-bin)）。

这条结构直接决定了两件事：

- 逐文件删进回收站，成本 = 改名 + 写 `$I` + 关闭，比"真删"多一次小文件写，**天生更慢**；
- 自己实现"删除到回收站"必须写对 `$I` 格式，否则用户无法从回收站还原，等于静默销毁数据。

### 问题 2：清空回收站为什么能 10 毫秒？

因为它是一次 shell 批量调用，不是 N 次删除。

`SHEmptyRecycleBin` 的签名与语义很干净：`SHEmptyRecycleBin(hwnd, pszRootPath, dwFlags)`，`pszRootPath` 为 NULL 或空串时清空所有驱动器的回收站，`dwFlags` 支持 `SHERB_NOCONFIRMATION`、`SHERB_NOPROGRESSUI`、`SHERB_NOSOUND`（[SHEmptyRecycleBinW](https://learn.microsoft.com/zh-cn/windows/win32/api/shellapi/nf-shellapi-shemptyrecyclebina)）。

本项目实测 250 个文件：整目录清空 **10 ms**，POSIX 语义删除 1.59 s，旧通道逐文件删 1.51 s（`native/testlogs/bench-delete.csv`）。差距 150 倍，来源不是算法，是**调用次数**：一次 vs 250 次。

由此得出一条硬规则：**能整目录/整盘清的，绝不要逐文件循环删。** Arke 之所以给人"当之无愧"的印象，也是因为它的主路径走的正是这条批量口。

### 问题 3：按规则挑文件删，为什么慢在"选中"而不是"删除"？

因为规则清理必须先扫、再判、再删，三段都有每文件开销。

以"清理浏览器缓存"为例：要遍历若干目录，对每个候选项做规则匹配（扩展名、路径模式、时间），命中后删除，还要回写进度。真正的 `DeleteFile` 只占很小一部分，大头是三笔：

1. 遍历与匹配；
2. 每个文件一次 `stat` 拿大小（如果大小没从枚举结果带过来）；
3. 进度回写——每文件一次加锁 + 字符串分配，是最容易被忽略的一笔。

第 2、3 笔都是"可以完全不做的开销"。本项目做过两处降耗：进度里的文件名改为每 64 件刷新一次；删除回调直接接收枚举阶段已拿到的大小，不再对每个文件 `std::fs::metadata`。两万个小文件上，这等于省掉两万次系统调用与两万次锁竞争。

### 问题 4：POSIX 语义删除值不值？

值，但值在语义，不在速度。

官方定义：`FILE_DISPOSITION_POSIX_SEMANTICS`（0x00000002）配合 `FILE_DISPOSITION_DELETE` 使用，效果是**目录项在删除句柄关闭时立即从可见命名空间移除**，而文件数据流仍可被已打开的句柄访问（[FILE_DISPOSITION_INFORMATION_EX](https://learn.microsoft.com/zh-cn/windows-hardware/drivers/ddi/ntddk/ns-ntddk-_file_disposition_information_ex)、[MS-FSCC](https://learn.microsoft.com/ja-jp/openspecs/windows_protocols/ms-fscc/2e860264-018a-47b3-8555-565a13b35a45)）。同一结构里的 `FILE_DISPOSITION_IGNORE_READONLY_ATTRIBUTE`（0x10）允许删只读文件，不带就是 `STATUS_CANNOT_DELETE`。

Raymond Chen 那篇讲得更透：POSIX 删除只是把"移除目录项"这一步提前了，**空间回收是异步的**——最后一个句柄关闭后，系统把"回收空间、清理元数据"丢进后台工作队列，还要等一会儿（[The Old New Thing](https://devblogs.microsoft.com/oldnewthing/20261203-00/?p=112918%2F)）。

所以要修正一个常见说法：POSIX 删除换来的是"路径立刻消失、不进回收站、不受 `$I` 结构限制"，**不是"空间立刻归还"**。本项目实测 250 文件 1.59 s，与旧通道 1.51 s 同量级，正好印证"它的价值不在快"。

两个实现坑：

- 不能对非空目录一次性 POSIX 删，NTFS 会返回"目录非空"（145），必须**深度倒序逐条删**；
- 批量失败时不要静默退回慢通道——本项目曾因此让"POSIX 真删"从未真正执行过，日志却一直显示成功。

### 问题 5：删除能并行吗？坑在哪？

能，但顺序和粒度要对。

同一目录多线程删会争目录锁，收益有限；正确姿势是**先并行遍历收集清单，再按深度倒序、按目录分组并行删**。这样既避免"删父目录时子项还在"，也避免线程互相踩。

兜底逻辑要显式：POSIX 批量路径失败 → 记录原因 → 退回并行 `DeleteFile`。任何"静默降级"都会让上层以为走了快路径。

### 问题 6：用户说的"卡住"，通常是什么？

通常不是删除慢，是**没有可见进展**。

本项目收到的反馈很典型：自定义清理里屏幕只显示一行 `...\index-dir\the-real-index`（Chromium IndexedDB 的 leveldb 索引文件路径），停着不动。实际后台在逐文件删，但界面只给了一个路径，用户无法判断"在动"还是"死了"。同一台机器上，Arke 清回收站很快就完成——因为它走的是 `SHEmptyRecycleBin` 一次调用，量级本就不同，两者其实不是同一件事。

对策是三条：

- 进度给三个量：已处理件数、已处理字节、当前阶段（枚举/判定/删除/校验）；
- 路径只作辅助信息，不要让它成为唯一视觉信号；
- 能整目录清的（回收站、整目录缓存），直接走批量口，并在界面上说清"清空 X 盘回收站"而不是逐条列文件名。

---

## 四、应用搬迁：C 盘搬到 E 盘会遇到什么

### 问题 1：微软官方允许搬已经装好的 Win32 程序吗？

不提供支持路径。

官方给普通用户的路只有两条：

- 打包应用（Store/MSIX）：设置 → 应用 → 已安装的应用 → 更多 → 移动，可用；受组策略"禁止在非系统卷安装 Windows 应用"限制；
- 传统 Win32 程序（.exe/.msi 安装）：**没有移动选项**，只能卸载后重装并选新目录。

同一份整理还明确提到：把 `Program Files` 或 `WindowsApps` 复制到别的盘再用 junction 指回去，**不是微软文档中的方法**；微软关于重定位 `ProgramData` 的指引警告，放到系统卷之外后 Store 应用不受支持、更新可能不生效（[Techdows 整理](https://techdows.com/move-installed-apps-to-another-drive-settings-storage-in-windows-1011.html)）。改注册表 `ProgramFilesDir` 也不被支持（[Microsoft Q&A](https://learn.microsoft.com/en-us/answers/questions/2551659/how-to-make-programs-save-run-in-other-than-c-driv)），装到映射盘同样不被支持（[Microsoft Learn 归档](https://learn.microsoft.com/en-nz/archive/blogs/joy/installing-to-mapped-drive-is-not-supported)）。

一句话：**"搬完还能用"的所有方案都是社区方案**，做这类功能必须自己承担兼容性，并且要把风险写在界面上。

### 问题 2：搬完为什么常常打不开？

因为"装"这件事从来不只是文件在某个目录里。

一个程序装完，至少留下这些绝对引用：

- 注册表：`InstallLocation`、服务 `ImagePath`、`InprocServer32`、`App Paths`、卸载信息；
- 计划任务、开机自启项、快捷方式（`.lnk` 里存的是绝对路径）；
- 部分程序自己做路径校验或写死缓存目录。

所以搬目录只解决了"文件在哪"，没解决"系统以为它在哪"。可行的策略只有三种，且必须明确选一种：

1. **只搬数据型目录**（用户目录、缓存、下载、日志）——风险最低，也是本项目默认主张的边界；
2. **重装到新盘**——最干净，但需要安装包与用户配合；
3. **junction 兜底**——C 盘留一个重解析点，路径看起来还在 C，数据实际在 E。

### 问题 3：Junction 兜底的代价是什么？

能用，但坑很实在，社区里全是实证。

做法本身简单：管理员权限下 `mklink /J "C:\原路径" "E:\新路径"`，论坛上的标准教程就是这个（[Microsoft Q&A 讨论](https://answers.microsoft.com/en-us/windows/forum/all/can-i-install-programs-and-games-on-other/8912790f-ea8c-4c69-a35c-0ebbfa53bcd3)）。坑在于：

- **安装程序/更新程序会删掉 junction**，然后直接往 C 盘写，用户的目录就此分裂（[实例：XSplit 安装程序删除目录联接](https://what.thedailywtf.com/topic/16104/xsplit-installer-removes-directory-junctions/23)）；
- **跨卷 rename 不可用**，而 Windows 的更新、事务、回收站都大量依赖同卷 rename，于是出现"更新失败""删不掉文件"这类怪现象（同上讨论）；
- 盘符变化、目标盘离线，链接即断；
- 微软明确不支持重定位 `Users`、`ProgramData`，系统升级可能直接失败。

结论：junction 是**兜底**，不是**方案**。界面上应该写"程序仍认为自己在 C 盘，系统更新可能覆盖此设置"，而不是"已完美迁移"。

### 问题 4：ACL、ADS、硬链接、长路径这些看不见的东西怎么办？

先搞清哪些 API 会替你搬，哪些不会。

`CopyFile2` 的文档写明：保留扩展属性、OLE 结构化存储、NTFS 备用数据流、文件属性；但**不复制安全属性**，要复制 ACL 得另用 `SHFileOperation`（[CopyFile2](https://learn.microsoft.com/zh-cn/windows/win32/api/winbase/nf-winbase-copyfile2)）。这一句解释了"为什么搬程序目录比搬普通文件贵一个数量级"：

- 每个文件要额外复制 ACL（甚至所有者、审计项）；
- 每个文件要复制 ADS；
- 硬链接要按文件引用号识别，否则一个文件被复制成 N 份，体积翻倍；
- 超过 `MAX_PATH` 的路径要加 `\\?\` 前缀，否则中途失败。

本项目在这条路上撞了最硬的一堵墙：**install 档（逐文件复制 ACL 与 ADS）在 2 GB 量级跑了 10 分钟没结束，被手动终止，比旧通道还慢**。这是一条尚未解决的成本，也是为什么 install 档绝不能做默认——它现在只在界面上给出显式提示（"要逐个复制 ACL 与数据流，会明显慢"）。

### 问题 5：搬一半失败怎么办？

要有事务账，而且要把所有失败分支都写出来。

最小可用的事务账结构：每次操作前记一条 `{源, 目标, 阶段, 字节, 状态}`，落盘为追加日志；操作完成再记 `done`。恢复时按日志倒序回放，逐条判断：

| 现场 | 处理 |
|---|---|
| 暂存目录存在 | 改名复原 |
| 暂存不存在、目标在、源没了 | 从目标整棵复制回源，校验通过再删目标 |
| 源在、目标半成品在 | 删目标 |
| 源在、目标不在 | 无需处理 |

第三、四行最容易漏。本项目就漏过第二行：搬完之后调 rollback，日志写"已复原"，实际什么都没搬，因为旧逻辑只检查了"暂存目录是否存在"，而暂存早已被删。这类 bug 的特征是**报成功但没做事**，比报错更危险；补上分支后加了一条专门的回归测试（`rollback_after_done_moves_data_back_from_dest`）。

### 问题 6：怎么确认"真的搬完了"？

三重校验，外加一条"源必须真空"。

- 文件数一致；
- 总字节一致；
- 抽样内容一致（或全量，视风险）；
- 源目录遍历结果为空——不是"看起来空"。

反面教材就是上面那条：用"检查暂存目录是否存在"代替"检查数据是否回到源"，检查手段替代了检查目标，于是永远显示成功。

---

## 五、本项目的实现、瓶颈与差距

### 5.1 四条线各自落在哪

| 功能 | 主机制 | 关键选择 |
|---|---|---|
| 扫盘 | 管理员下直读 `$MFT`（8 MB 分块、USA fixup）；否则 `FindFirstFileEx` + `FindExInfoBasic` + `LARGE_FETCH` 8 worker 并行遍历；增量走 USN 快照与回放，日志断裂则全量兜底 | 任何加速 API 都必须有可用降级路径 |
| 复制 | 并行 worker（`cores.min(4).max(1)`）+ 逐文件通道；单文件 >256 MB 走 4 MB 分块；`Data` / `Install` 两档 profile；`Size`/`Sample`/`Full` 三档校验 | 默认 `Data` + `Sample`；`DUSTLESS_COPY=legacy` 保留旧通道做对照 |
| 删除 | 回收站：整目录 `MoveFileEx` 进 `$Recycle.Bin` + 补 `$I`；POSIX：深度倒序逐条 `FileDispositionInfoEx`（DELETE｜POSIX_SEMANTICS｜IGNORE_READONLY）；兜底 8 worker 并行删 | 批量口优先，逐文件是最后手段 |
| 搬迁 | 事务账 + 暂存改名 + 四分支回滚；取消时清半成品、复原源、账记 `cancelled` | 源完整优先于速度 |

### 5.2 数字与可信度

| 项目 | 数字 | 口径 | 可信度 |
|---|---|---|---|
| 索引 E: | 920k–961k 条 / 151–153 GB，13.4 s 中位，峰值 66–73 MB | release，普通账户，遍历退路，三次 | 可用；介质与缓存未记录 |
| 复制 586 文件 / 72.9 MB | 引擎 4.69 s vs 旧通道 19.0 s（16.3 vs 4.2 MB/s） | release，普通账户 | 可用；绝对值受源盘与文件尺寸分布影响，4 倍不可外推 |
| 校验三档 | size 0.23 s / sample 0.92 s / full 0.93 s | 刚写完，热缓存 | **full 数字不可用**，读的是内存 |
| 删除 250 文件 | 回收站 10 ms / POSIX 1.59 s / legacy 1.51 s | release，普通账户 | 可用；说明差别在调用次数 |
| install 档 | 76 文件 / 42.7 MB 用 3.39 / 7.20 s；2 GB 量级 10 分钟未完成 | release | 可用；**结论是这条路当前不可用** |
| 取消 | 400 MB 源，1.0 s 按停，1.1 s 返回 | release | 可用 |
| MFT 直读、USN 回放 | — | 需管理员 | **未测**（本轮全程普通账户） |
| 单文件 >256 MB 通道 | — | — | **未测** |
| 冷缓存下的 full 校验、2 万小文件复制、2 万文件删除 | — | — | **未测** |

### 5.3 瓶颈排序（按影响面）

1. **每文件固定成本**。复制、删除、遍历三条线都卡在这里；线程数只能摊薄，不能消除。
2. **管理员权限的有无**。有则 MFT/USN，无则遍历退路，两者差一个量级；这是与 Everything、WizTree 拉开差距的根本原因，不是代码写得好不好的问题。
3. **install 档的 ACL/ADS 复制**。当前实现方式在 GB 量级不可用，需要换实现（批量 `SHFileOperation`、或先复制数据再统一修 ACL）才谈得上优化。
4. **进度回写与日志**。已做两处降耗，但仍是"每文件一次"的结构，量大时还会浮上来。
5. **冷缓存**。所有"快"的数字在热缓存下都会好看一到两个数量级，任何对外承诺前必须在冷缓存复测。

### 5.4 现在做不到的

- 普通账户下直读 MFT / 回放 USN：需要管理员，或一个常驻提权服务；本项目两条都没做。
- install 档在 GB 量级可用：当前实现比旧通道还慢，属于已知失败。
- 跨卷"瞬间移动"：物理上不存在，只能复制 + 删除。
- 让 Win32 程序搬完像没搬过：注册表、服务、计划任务、快捷方式四处引用都要改写，风险高于收益，本项目不做。
- 单文件超大通道的稳定性：>256 MB 分块路径尚未实测。

### 5.5 距离"完美"还差多少

按功能分，差距性质不同：

- **扫盘**：代码侧已接近普通账户的上限，剩下的差距是权限。补一个可选提权服务（或引导用户以管理员运行）就能跨过一档，工作量中等，风险是常驻进程与 UAC 体验。
- **复制**：小文件路径已可用，缺的是冷缓存下的绝对值与"每文件成本"的分解测量；install 档需要换实现，是本项目最大的未解项。
- **删除**：批量口已经到位，逐文件路径的语义（回收站/POSIX/兜底）也清楚；差的是"用户感知层"——进度要能自证在动。
- **搬迁**：机制完整（事务账、取消、四分支回滚），差的是兼容性覆盖：服务、计划任务、注册表这几类引用目前不处理，因此只对"数据型目录"负责。

一句话概括：**引擎的架子已经搭完，差的是三块硬骨头——权限、install 档、引用改写。** 前两块是性能与可用性，第三块是产品边界。

### 5.6 接下来该测的三件事

1. 冷缓存下的 full 校验与 2 万小文件复制：拿到可信的绝对值，才能判断 sample 到底省了多少。
2. 2 万文件删除（回收站 / POSIX / 兜底三条路）：验证"批量口 vs 逐文件"的真实比例，而不是拿 250 个文件外推。
3. 管理员权限下的 MFT 直读与 USN 回放：确认与遍历退路的实际倍率，决定是否值得做一个提权服务。

这三项跑完，5.2 表里所有"未测"都能落成数字，第四章的"距离完美"也才有分母。

---

## 附：资料来源

微软官方
- [robocopy 命令参考（/MT 1–128，默认 8）](https://learn.microsoft.com/en-ca/Windows-server/administration/windows-commands/robocopy)
- [SMB 文件传输速度缓慢（单线程缓冲 I/O、小文件创建开销）](https://learn.microsoft.com/zh-cn/troubleshoot/windows-server/networking/slow-smb-file-transfer)
- [用 RoboCopy 迁移（枚举速度可成为瓶颈）](https://learn.microsoft.com/fil-ph/azure/storagE/files/storage-files-migration-robocopy)
- [fsutil usn（USN 比时间戳/通知更高效）](https://learn.microsoft.com/zh-cn/windows-server/administration/windows-commands/fsutil-usn)
- [遍历变更日志记录缓冲区（FSCTL_ENUM_USN_DATA / READ_USN_JOURNAL）](https://learn.microsoft.com/id-id/windows/win32/fileio/walking-a-buffer-of-change-journal-records)
- [CopyFile2](https://learn.microsoft.com/zh-cn/windows/win32/api/winbase/nf-winbase-copyfile2)
- [PCOPYFILE2_PROGRESS_ROUTINE（CANCEL / STOP 语义）](https://learn.microsoft.com/zh-cn/windows/win32/api/winbase/nc-winbase-pcopyfile2_progress_routine)
- [SHEmptyRecycleBinW](https://learn.microsoft.com/zh-cn/windows/win32/api/shellapi/nf-shellapi-shemptyrecyclebina)
- [FILE_DISPOSITION_INFORMATION_EX](https://learn.microsoft.com/zh-cn/windows-hardware/drivers/ddi/ntddk/ns-ntddk-_file_disposition_information_ex)
- [MS-FSCC：FileDispositionInformationEx](https://learn.microsoft.com/ja-jp/openspecs/windows_protocols/ms-fscc/2e860264-018a-47b3-8555-565a13b35a45)
- [MS 归档：安装到映射驱动器不受支持](https://learn.microsoft.com/en-nz/archive/blogs/joy/installing-to-mapped-drive-is-not-supported)

论坛与问答
- [Microsoft Q&A：$RECYCLE.BIN 的用途（同盘移动只改名）](https://learn.microsoft.com/en-us/answers/questions/2421463/what-purpose-does-the-hidden-folder-recycle-bin-ha?page=3)
- [Microsoft Q&A：能否把程序装到 C 盘之外（ProgramFilesDir 不受支持）](https://learn.microsoft.com/en-us/answers/questions/2551659/how-to-make-programs-save-run-in-other-than-c-driv)
- [Microsoft Answers：mklink /J 实践与风险](https://answers.microsoft.com/en-us/windows/forum/all/can-i-install-programs-and-games-on-other/8912790f-ea8c-4c69-a35c-0ebbfa53bcd3)
- [实例：安装程序删除目录联接，跨卷 rename 导致异常](https://what.thedailywtf.com/topic/16104/xsplit-installer-removes-directory-junctions/23)
- [The Old New Thing：Windows 的 posix-style delete 到底做了什么](https://devblogs.microsoft.com/oldnewthing/20261203-00/?p=112918%2F)
- [Python Issue 42606：POSIX 删除与 delete-on-close 的实际行为](https://bugs.python.org/issue42606)

开源项目与第三方
- [voidtools Everything 官方 FAQ（MFT 直读、索引耗时与内存）](https://www.voidtools.com/zh-cn/faq/)
- [voidtools 论坛：官方对 Everything 原理的表述](https://www.voidtools.com/forum/viewtopic.php?t=9407)
- [$Recycle.Bin 的 $I / $R 结构与字段偏移](https://intel.mjolnirsecurity.com/artifact-recycle-bin)
- [Magnet Forensics：回收站取证与版本差异](https://www.magnetforensics.com/blog/artifact-profile-recycle-bin/)
- [Everything 与 Windows Search 的架构对比（含 120 万文件内存实测）](https://filelocator.net/compare/everything-vs-windows-search/)
- [Windows 10/11 移动已安装应用的实际边界（Store 可移、Win32 需重装）](https://techdows.com/move-installed-apps-to-another-drive-settings-storage-in-windows-1011.html)

本项目内部记录
- `native/testlogs/bench-index.csv`、`bench-copy.csv`、`bench-delete.csv`
- `native/testlogs/engine-v24-report.md`
- `docs/ENGINE-NOTES.md`（引擎实现细节与常量）
- `ROADMAP.md`（版本与已知问题）