# 清理这件事

**Windows 上四个功能的性能边界：复制与移动、扫盘、回收站与删除、应用搬迁。**

> 全文一个判断：慢几乎从不来自「字节搬得不够猛」，而来自「操作次数太多」。一次目录项改名、一次文件创建、一次元数据事务，都是固定成本；文件数一多，固定成本乘上数量，就把带宽优势全部吃掉。真正的加速，都是把这个乘数降下来。

写给两类读者：要继续改这套引擎的人或模型，以及想弄清「为什么有些操作天生快、有些怎么优化也快不了」的人。

## 怎么读

| 部分 | 回答什么 | 性质 |
|---|---|---|
| 一 · 复制与移动 | 同盘移动为什么免费，跨盘复制慢在哪一层 | 机制 + 官方 + 学术 |
| 二 · 扫盘 | 数文件名为什么比读数据还慢，MFT 快在哪、代价是什么 | 机制 + 官方 + 开源 |
| 三 · 回收站与删除 | 一次删除做了什么，批量口与逐文件的差距从哪来 | 机制 + 官方 + 取证资料 |
| 四 · 应用搬迁 | 搬完为什么打不开，官方支持到哪一步为止 | 官方立场 + 社区实证 |
| 五 · 我们采取的策略 | 试错过什么、现在怎么做、哪些地方妥协了 | 本项目 |
| 六 · 实测数据 | 所有能给的数字、口径、以及没测的 | 本项目 |

每个问题按同一顺序展开：先讲机制，再给官方口径，再看开源实现或社区实证，最后一句判断。引用集中在文末，正文只标来源名。

时间基准 2026 年 12 月。凡是「实测」都注明口径；没跑过的一律写「未测」，不用估算值冒充。

---

## 一 · 复制与移动

*这一部分回答：同盘移动为什么瞬间完成，跨盘复制的时间到底花在哪，多线程、块大小、校验各自值多少。*

### 1.1 同一块盘内移动几 GB 的目录，为什么瞬间完成

因为同卷移动根本不搬数据，只改目录项。文件挂在另一个父目录下，磁盘上的簇一个都没动。

微软官方问答里有一句直白的话：文件在同一驱动器内「移动」只是名字被移动，和删除进回收站是同一类操作。回收站本身就建立在这个事实上——删除进回收站是**同卷移动**到 `$Recycle.Bin`，不是复制一份再删原件。

**边界：跨卷移动 = 复制 + 删除。** C 盘搬到 E 盘，没有捷径。任何号称「瞬间把程序从 C 搬到 E」的工具，要么在后台慢慢复制，要么只建了一个链接（见第四部分）。

### 1.2 跨盘复制慢在哪一步

慢在每个文件的固定开销，不在每字节的传输速度。

微软专讲 SMB 传输慢的文档把机制说透了：文件创建对文件系统是「昂贵的操作」，小文件复制会反复撞上这笔开销；单线程复制时，每个文件的数据量不足以让足够多的数据「在飞」，时间主要花在创建文件而不是传数据上。同一篇还点明：文件资源管理器是**单线程、缓冲 I/O**，robocopy 才是为高性能复制优化的工具。

学术侧有更硬的测量。Argonne 国家实验室的广域传输研究把总时间拟合成

\[
T = N \times t_0 + \frac{B}{R}
\]

实测每文件开销 \(t_0 = 66.5\ \text{ms}\)，其中存储读 34 ms、网络 25.3 ms、存储写 10.1 ms，线性拟合的相关系数 0.995。同期 ACM 的批量文件操作研究（BFO）给出的结论一致但更狠：在总量相同、文件尺寸不同的文件集上，4 KB 文件集的随机读在机械盘上比 4 MB 文件集慢 57.8 倍，SSD 上仍慢约 2.6 倍；顺序读分别是 5 倍与 1.2 倍。根因是元数据 I/O 与数据 I/O 交错，把本该连续的大 I/O 打碎。

> **判断**：小文件场景的优化对象是 \(N \times t_0\)，不是 \(B/R\)。这也解释了为什么换更快的盘对小文件提升有限——盘不慢，是每次操作要走的路径长。

### 1.3 多线程有用吗，开几个

对小文件有用，对单条大文件基本没用，开太多会反噬。

官方口径有三条：robocopy 的 `/MT:n` 必须在 1–128 之间，**默认 8**；线程多能把小文件拉起来，但大文件不一定成比例，高线程更容易撞上吞吐或 IOPS 上限；每核两个线程通常安全，但要实测找最优点。robocopy 的迁移文档还补了一句：线程过多会带来上下文切换，处理速度本身会变成瓶颈。

开源项目的做法一致但各有取舍：FastCopy 把读、写拆成独立线程并配大缓冲；TeraCopy 用队列加校验；Arke 走异步 IO。共同点不是「线程多」，而是**把固定开销从主路径上挪走**。

### 1.4 一次搬多少字节

没有单一答案，但分界线很清晰：小文件逐文件走，大文件才配分块通道。

- `CopyFile2` 自带进度回调，返回 `COPYFILE2_PROGRESS_CANCEL` 时已复制的片段会被删除，返回 `STOP` 则保留片段并可续传。
- robocopy 有 `/J` 无缓冲 I/O，官方注明「推荐用于大文件」。

两条都在说同一件事：大文件和小文件在系统工具里本来就是两条路。工程上的经验阈值是几百 KB 到几 MB 逐文件走，单文件超过几百 MB 换固定块（本项目的选择是 4 MB），理由有两个——能随时中断，且不会一次性把内存吃掉。

### 1.5 校验做到什么程度

能做，但默认不该「全量读一遍」。

| 档位 | 做法 | 成本 | 能发现什么 |
|---|---|---|---|
| size | 比大小（+ 时间） | 每文件一次元数据查询 | 漏拷、截断 |
| sample | 抽样读首尾若干块做哈希 | 与文件数成正比，与总字节几乎无关 | 大部分内容损坏 |
| full | 全文件读一遍做哈希 | 等于把数据再读一遍 | 几乎全部内容损坏 |

真正的陷阱不在算法，在测量：文件刚写完还在系统缓存里，full 校验读的是内存不是磁盘。本项目实测出现过 sample 0.92 秒与 full 0.93 秒几乎相同的结果，这本身就是「full 没真读盘」的证据。**拿它论证「full 很便宜、可以设默认」是错的。**

### 1.6 复制怎么才能「停」

两条路，选一条走到底，不要混。

一是系统 API 的取消：`CopyFile2` 的回调返回 `CANCEL`，半成品自动清掉，函数返回 `ERROR_REQUEST_ABORTED`。语义干净，代价是必须逐字对齐回调签名。

二是自写分块循环：每块写完查一次取消标志，取消时按事务账回滚。控制力最强，代价是所有细节（属性、时间戳、ADS、ACL）都要自己搬。

本项目踩过的坑：用 `CopyFileEx` 的进度回调做取消时，把第三个参数当成 `lpData`，实际是 `StreamSize`，一按停就 `0xC0000005`。这类崩溃不会在正常复制时暴露，只在「取消」这条冷路径上暴露——**取消路径必须单独测**。

### 1.7 一个容易漏掉的新变量：块克隆

如果目标卷是 ReFS，复制可以变成元数据操作。

微软文档写得很明确：块克隆通过改虚拟簇到逻辑簇的映射完成复制，不读也不写底层数据，多文件共享同一批簇，写时再按簇分裂（allocate-on-write）。限制是同卷、簇对齐、单次小于 4 GB、最多 8175 个区域映射同一物理区域。**从 Windows 11 Moment 5（KB5034848）与 24H2 起，受支持的 Windows 复制操作会原生走块克隆。**

这条对清理工具的意义：普通用户盘绝大多数是 NTFS，用不上；但如果将来支持 ReFS 或 Dev Drive，「复制」这个动作的代价结构会彻底改变。这是一个应在架构上留口子的变量。

---

## 二 · 扫盘

*这一部分回答：为什么「数文件」比「读数据」更贵，MFT 直读快在哪、要付什么代价，USN 能省多少，开源项目都怎么做。*

### 2.1 为什么数文件名比读数据还慢

因为数文件是 N 次系统调用往返，读数据是顺序流。

微软迁移文档已经明说：大命名空间下，枚举速度可能比吞吐更影响总时间，1 TiB 小文件远慢于 1 TiB 大文件。学术侧的数字更直观：TýrFS 的测量显示，32 KB 文件时 **open 取元数据占总 I/O 时间的 90% 以上**，32 MB 文件时不到 35%。另一份 arXiv 上的存储评测也指出，元数据操作占了总 IOPS 的多数，必须单独度量而不是当作二阶效应。

直觉上「读 100 GB 肯定比列 100 万个文件名费劲」，实际常常相反。

### 2.2 `FindFirstFile` 有没有更快的用法

有，三个开关，但都要能优雅降级。

- `FindFirstFileEx` 配 `FindExInfoBasic`：不要短名（8.3），少一次名字生成；
- `FIND_FIRST_EX_LARGE_FETCH`：一次返回更大一批目录项，减少往返；
- 多 worker 分不同子树。

坑在兼容性：某些卷、某些网络位置不认这两个标志，返回 `ERROR_NOT_SUPPORTED (50)` 或 `ERROR_INVALID_PARAMETER (87)`。此时**必须摘掉标志重开**，否则一条都枚举不到。本项目在 E 盘上就出现过「只数到 1 个目录」，根因正是标志不被接受而没降级重试。

> **规则**：任何「更快但更挑环境」的 API，都要有一条能跑通的慢路径，并且要在真实盘上验证降级确实发生了。

### 2.3 直接读 MFT 为什么快，代价是什么

MFT 是一卷所有文件的定长记录表，顺序读一遍就等于拿到全部文件名。

Everything 的官方 FAQ 把原理写清楚了：直接读 NTFS 主文件表，用 USN 变更日志维持更新；NTFS 索引需要服务或管理员身份；全新 Windows 10（约 12 万文件）约 1 秒建库，100 万文件约 1 分钟，100 万文件约 75 MB 内存、45 MB 磁盘。

代价要列全：

- **只支持 NTFS**（ReFS 走 USN V3 是另一套）；
- **需要管理员**，或一个常驻提权服务；
- 要自己处理 USA fixup（每 512 字节一个更新序列）、属性链表、常驻/非常驻、稀疏与压缩；
- MFT 里只有父目录引用号，**完整路径要自己拼**，还要处理硬链接（一个文件多个父目录）。

### 2.4 这件事开源做到什么程度

不用从零写。Rust 生态里已经有三层现成实现，按需求挑：

| 项目 | 能力 | 代价 |
|---|---|---|
| `ntfs-reader` | 全量 MFT 扫描 + USN 读取 | 需提权；作者实测无缓存 12.3 秒、HashMap 缓存 4.98 秒、Vec 缓存 3.76 秒 |
| `usn-journal-rs` | `FSCTL_ENUM_USN_DATA` 枚举 + USN 迭代 + 路径解析（LRU 目录缓存） | 需管理员；路径缓存只适合稳定目录树 |
| `ntfs-core` | 取证级：MFT、属性、索引、LZNT1、`$UsnJrnl:$J`，含 Rewind 全路径重建 | 面向镜像与取证，API 重 |
| `ntfs-ng` | 零拷贝、并行 MFT 扫描、可配置路径策略 | 较新，生态小 |

其中 `ntfs-reader` 的那组数字很值得抄进设计里：**同一份 MFT，路径缓存的选型能把 12.3 秒压到 3.8 秒**。也就是说 MFT 读完之后，拼接路径的数据结构才是第二道瓶颈。

### 2.5 USN 能省掉多少重复扫描

省掉几乎全部重复扫描，但只对增量有效。

USN 是 NTFS 的持久变更流水，官方描述为「比检查时间戳或注册文件通知更高效」。接口两个：`FSCTL_ENUM_USN_DATA` 拿全量记录，`FSCTL_READ_USN_JOURNAL` 按条件读变更。

工程要点：

- 首次仍需全量（MFT 或遍历），之后只回放 USN；
- 日志会被截断（`maxsize` + `allocationdelta`），起点 USN 已不在日志里就必须**回退全量重建**；
- 一条记录只带文件引用号与名字，父目录关系要自己维护；重命名、移动会产生多条记录，需要合并。

开源侧的教训也在这里：`ntfs-core` 用「Rewind」两遍扫描（反向 + 正向）重建每个事件的完整路径，专门解决「MFT 记录被复用后路径变成 UNKNOWN」的问题；`usn-journal-rs` 则只做 LRU 目录缓存，明确标注「仅适合稳定的目录树」。两种策略的分歧点，就是**要不要为历史状态付内存**。

### 2.6 并行遍历什么时候反而更慢

单盘、目录浅、文件少的时候。

八个线程同时 `FindNextFile` 打在同一个目录上，会争同一把目录锁；机械盘上还会把顺序读打成随机寻道。判据：目录深、文件多、介质是 SSD/NVMe 时并行有收益，否则 4–8 个线程到顶。官方对 robocopy 的建议也是「两个线程每核通常安全，但要实测」。

### 2.7 索引里存什么、不存什么

存父引用、名字、大小、时间、属性；不存完整路径。

完整路径是 N 倍冗余：同一个 `C:\Users\...\AppData\Local\...` 前缀会在几十万条记录里重复。只在输出时按父链拼一次，内存能降一个量级。Everything 的 100 万文件 75 MB 是这个量级，本项目 92 万条 66–73 MB 也在同一档。

---

## 三 · 回收站与删除

*这一部分回答：一次删除的成本结构，批量口与逐文件的 150 倍差距从哪来，POSIX 删除到底换到了什么。*

### 3.1 删一个文件进回收站，系统做了什么

一次同卷改名，加一次小文件写。

取证资料把结构写得很细：`$Recycle.Bin\<SID>\` 下每个被删对象对应一对文件，`$R<随机>` 是原内容（改名而来），`$I<随机>` 是元数据记录。`$I` 的 v2 布局：偏移 0x00 八字节版本、0x08 原大小、0x10 删除时间（FILETIME）、0x18 路径字符数、0x1C 起 UTF-16LE 路径；v1（Vista–8.1）路径字段固定 520 字节；单条 `$I` 28–544 字节。

这条结构决定两件事：

- 逐文件删进回收站，成本 = 改名 + 写 `$I` + 关闭，比「真删」多一次小文件写，**天生更慢**；
- 自己实现「删除到回收站」必须写对 `$I`，否则用户无法还原，等于静默销毁数据。

### 3.2 清空回收站为什么能 10 毫秒

因为它是一次 shell 批量调用，不是 N 次删除。

`SHEmptyRecycleBin(hwnd, pszRootPath, dwFlags)`，`pszRootPath` 为 NULL 或空串时清空所有驱动器，标志支持 `SHERB_NOCONFIRMATION`、`SHERB_NOPROGRESSUI`、`SHERB_NOSOUND`。

本项目实测 250 个文件：整目录清空 **10 ms**，POSIX 语义删除 1.59 秒，旧通道逐文件删 1.51 秒。差距 150 倍，来源不是算法，是**调用次数**：一次 vs 250 次。

> **硬规则**：能整目录、整盘清的，绝不要逐文件循环删。

### 3.3 按规则挑文件删，慢在哪

慢在「选中」，不在「删除」。

规则清理必须先扫、再判、再删，三段都有每文件开销。真正的 `DeleteFile` 只占很小一部分，大头是三笔：

1. 遍历与匹配；
2. 每文件一次 `stat` 拿大小（如果大小没从枚举结果带过来）；
3. 进度回写——每文件一次加锁加字符串分配，最容易被忽略。

第 2、3 笔是「可以完全不做的开销」。本项目在两万个小文件的场景上做过两处降耗：进度里的文件名改为每 64 件刷新一次；删除回调直接接收枚举阶段已拿到的大小，不再对每个文件 `metadata`。等于省掉两万次系统调用与两万次锁竞争。

### 3.4 POSIX 删除值不值

值，但值在语义，不在速度。

官方定义：`FILE_DISPOSITION_POSIX_SEMANTICS`（0x2）配合 `FILE_DISPOSITION_DELETE` 使用，效果是**目录项在删除句柄关闭时立即从可见命名空间移除**，数据流仍可被已打开的句柄访问。同结构的 `FILE_DISPOSITION_IGNORE_READONLY_ATTRIBUTE`（0x10）允许删只读文件，不带就是 `STATUS_CANNOT_DELETE`。

Raymond Chen 讲得更透：POSIX 删除只是把「移除目录项」这一步提前，**空间回收是异步的**——最后一个句柄关闭后，系统把「回收空间、清理元数据」丢进后台工作队列，还要等一会儿。

所以有个说法要修正：POSIX 删除换来的是「路径立刻消失、不进回收站、不受 `$I` 结构限制」，**不是「空间立刻归还」**。实测 1.59 秒与旧通道 1.51 秒同量级，正好印证它的价值不在快。

两个实现坑：

- 不能对非空目录一次性 POSIX 删，NTFS 返回「目录非空」（145），必须**深度倒序逐条删**；
- 批量失败时不要静默退回慢通道——本项目曾因此让「POSIX 真删」从未真正执行，日志却一直显示成功。

### 3.5 删除能并行吗

能，但顺序和粒度要对。

同一目录多线程删会争目录锁，收益有限；正确姿势是**先并行遍历收集清单，再按深度倒序、按目录分组并行删**。兜底逻辑要显式：POSIX 批量失败 → 记录原因 → 退回并行 `DeleteFile`。

### 3.6 用户说的「卡住」通常是什么

通常不是删除慢，是**没有可见进展**。

本项目收到的反馈很典型：自定义清理里屏幕只显示一行 `...\index-dir\the-real-index`（Chromium IndexedDB 的 leveldb 索引路径），停着不动。后台其实在逐文件删，但界面只给一个路径，用户无法判断「在动」还是「死了」。同一台机器上清回收站很快——因为那走的是 `SHEmptyRecycleBin` 一次调用，两者不是同一件事。

对策三条：进度给三个量（件数、字节、阶段）；路径只作辅助；能整目录清的直接走批量口，并在文案上说清「清空 X 盘回收站」。

---

## 四 · 应用搬迁

*这一部分回答：官方允许到哪一步，搬完为什么打不开，junction 兜底的代价，ACL/ADS 这类隐形东西怎么处理。*

### 4.1 官方允许搬已经装好的 Win32 程序吗

不提供支持路径。

- **打包应用（Store / MSIX）**：有官方搬家 API，`Move-AppxPackage` 或 `MovePackageToVolumeAsync`，目标是一个已挂载的 AppxVolume；包卷里的文件不可变，非系统卷上的包会被加密以维持完整性保证。
- **传统 Win32 程序**：没有移动选项，只能卸载后重装并选新目录。
- **改 `ProgramFilesDir` 注册表**：不被支持。
- **装到映射盘**：不被支持。

一句话：**「搬完还能用」的所有社区方案，都得自己承担兼容性**，并且要把风险写进界面。

### 4.2 搬完为什么常常打不开

因为「装」从来不只是在某个目录放文件。

一个程序装完，至少留下这些绝对引用：

- 注册表：`InstallLocation`、服务 `ImagePath`、`InprocServer32`、`App Paths`、卸载信息；
- 计划任务、开机自启、快捷方式（`.lnk` 存绝对路径）；
- 部分程序自己做路径校验或写死缓存目录。

所以搬目录只解决了「文件在哪」，没解决「系统以为它在哪」。可行的策略只有三种，必须明确选一种：

1. **只搬数据型目录**（用户目录、缓存、下载、日志）——风险最低；
2. **重装到新盘**——最干净，需要安装包与用户配合；
3. **junction 兜底**——C 盘留重解析点，路径看起来还在 C，数据在 E。

### 4.3 Junction 兜底的代价

能用，但坑很实在。

做法本身简单：管理员下 `mklink /J "C:\原路径" "E:\新路径"`。坑在：

- **安装程序或更新程序会删掉 junction**，然后直接往 C 盘写，目录就此分裂；
- **跨卷 rename 不可用**，而 Windows 的更新、事务、回收站都大量依赖同卷 rename，于是出现「更新失败」「删不掉文件」；
- 盘符变化、目标盘离线，链接即断；
- 微软明确不支持重定位 `Users`、`ProgramData`，系统升级可能失败。

结论：junction 是**兜底**，不是**方案**。界面上应该写「程序仍认为自己在 C 盘，系统更新可能覆盖此设置」。

### 4.4 ACL、ADS、硬链接、长路径怎么办

先搞清哪些 API 会替你搬，哪些不会。

`CopyFile2` 文档写明：保留扩展属性、OLE 结构化存储、NTFS 备用数据流、文件属性；但**不复制安全属性**，要复制 ACL 得另用 `SHFileOperation`。这一句解释了「为什么搬程序目录比搬普通文件贵一个数量级」：

- 每文件额外复制 ACL（甚至所有者、审计项）；
- 每文件复制 ADS；
- 硬链接要按文件引用号识别，否则一个文件被复制成 N 份，体积翻倍；
- 超过 `MAX_PATH` 要加 `\\?\` 前缀。

本项目在这条路上撞了最硬的一堵墙：**install 档（逐文件复制 ACL 与 ADS）在 2 GB 量级跑了 10 分钟没结束**，比旧通道还慢。这是一条尚未解决的成本，也是 install 档绝不能做默认的原因。

### 4.5 搬一半失败怎么办

要有事务账，而且要把失败分支写全。

最小结构：每次操作前记一条 `{源, 目标, 阶段, 字节, 状态}`，追加落盘；完成再记 `done`。恢复时按日志倒序回放：

| 现场 | 处理 |
|---|---|
| 暂存目录存在 | 改名复原 |
| 暂存不存在、目标在、源没了 | 从目标整棵复制回源，校验通过再删目标 |
| 源在、目标半成品在 | 删目标 |
| 源在、目标不在 | 无需处理 |

第三、四行最容易漏。本项目就漏过第二行：搬完之后调 rollback，日志写「已复原」，实际什么都没搬，因为旧逻辑只检查了「暂存目录是否存在」，而暂存早已被删。**这类 bug 报成功但没做事，比报错更危险。**

### 4.6 怎么确认「真的搬完了」

三重校验，外加一条「源必须真空」：文件数一致、总字节一致、抽样内容一致，最后遍历源目录确认结果为空。

反面教材就是上一条：用「检查暂存目录是否存在」代替「检查数据是否回到源」，检查手段替代了检查目标，于是永远显示成功。

---

## 五 · 我们采取的策略

*这一部分是本项目的账：试错过什么，现在分层怎么做，哪些地方主动妥协。*

### 5.1 走过的错误路线

| # | 当时的做法 | 结果 | 教训 |
|---|---|---|---|
| 1 | 跨卷整目录一次 `MoveFileEx` | 系统内部退化成复制，无进度、不可取消、断点不可恢复 | 跨卷必须自己控制分块与事务 |
| 2 | 用 `CopyFileEx` 进度回调做取消 | 回调签名错（第三参是 `StreamSize` 不是 `lpData`），一按停就 `0xC0000005` | 冷路径（取消、失败、回滚）必须单独测 |
| 3 | install 档全量逐文件复制 ACL 与 ADS | 2 GB 量级 10 分钟未完成，比旧通道更慢 | 「更完整」不等于「更可用」，代价要前置告知 |
| 4 | POSIX 删除时先试一次摘整棵非空目录 | NTFS 返回 145，代码静默退回并行删除，「真删」从未执行 | 静默降级等于骗自己，降级必须记账 |
| 5 | rollback 只检查暂存目录是否存在 | 搬完后回滚报成功、实际没搬回 | 用「检查手段」代替「检查目标」是最隐蔽的假成功 |
| 6 | 进度每文件写一次名字、每文件 `stat` 一次大小 | 两万小文件时界面停在一行路径不动 | 热路径上每次「顺便」的调用，乘以 N 就是卡顿 |
| 7 | 把 full 校验设成默认 | 实测 0.93 秒，但读的是系统缓存，数字是假象 | 测量方法错了，结论一定错 |
| 8 | 遍历时无条件带 `LARGE_FETCH` | E 盘只数到 1 个目录、0 文件 0 字节，却「看起来跑完了」 | 加速开关必须配降级，并且验过降级真的发生 |
| 9 | 用整进程峰值估算索引内存 | 估算 21.7 MB，实测峰值 66–73 MB | 内存按峰值算，不按分配器估算算 |

### 5.2 现在这套分层

| 层 | 做对了什么 | 关键选择 |
|---|---|---|
| 索引 | 有管理员走 MFT 直读（8 MB 分块、USA fixup），无管理员走 `FindFirstFileEx` + `FindExInfoBasic` + `LARGE_FETCH` 8 worker；增量走 USN 快照与回放，日志断裂全量兜底 | 任何快路径都有慢路径，且降级会记账 |
| 复制 | 并行 worker（核数封顶 4）+ 逐文件通道；单文件 >256 MB 走 4 MB 分块；`Data`/`Install` 两档 profile；`Size`/`Sample`/`Full` 三档校验 | 默认 `Data` + `Sample`；保留 `DUSTLESS_COPY=legacy` 做对照 |
| 删除 | 回收站整目录 `MoveFileEx` 进 `$Recycle.Bin` 并补 `$I`；POSIX 深度倒序逐条 `FileDispositionInfoEx`；兜底 8 worker 并行删 | 批量口优先，逐文件是最后手段 |
| 搬迁 | 事务账 + 暂存改名 + 四分支回滚；取消时清半成品、复原源、账记 `cancelled` | 源完整优先于速度 |

### 5.3 妥协清单

| 妥协 | 换来什么 | 失去什么 |
|---|---|---|
| 默认 sample 校验，不做 full | 复制后校验几乎不占时间 | 不保证 100% 内容一致 |
| install 档不设默认，只给提示 | 不会让用户在不知情下等十分钟 | 「搬程序也完整」这件事还没做到 |
| 无管理员不做 MFT，直接退遍历 | 免 UAC，装上就能用 | 与 Everything 差一个量级 |
| 取消 = 回滚到起点，不做暂停续传 | 语义简单，可验证，源永远完整 | 大目录中断后要从头再来 |
| 只搬数据型目录，不改注册表与服务 | 不破坏系统，可回滚 | 程序目录搬完仍需 junction 或重装 |
| 自写 `$I` 用 548 字节定长布局 | 实现简单，能还原常规路径 | 超长路径（>260 字符）的还原未覆盖 |
| 路径只给辅助信息，进度以件数与字节为主 | 界面不再「看起来卡死」 | 用户看不到具体在删哪个文件 |

---

## 六 · 实测数据

*只有跑过的才写数字。每条注明口径；没跑过的单列。*

### 6.1 索引

| 项 | 数字 | 口径 |
|---|---|---|
| E 盘全量（遍历退路） | 920k–961k 条 / 151–153 GB | release，普通账户，三次 |
| 耗时 | 13.4 / 12.1 / 19.0 秒，中位 13.4 秒 | 同上 |
| 峰值工作集 | 66–73 MB | 同上 |
| MFT 直读、USN 回放 | **未测** | 读 `\\.\E:` 需管理员，普通账户 `os error 5` |

### 6.2 复制

| 项 | 数字 | 口径 |
|---|---|---|
| 586 文件 / 72.9 MB | 引擎 4.69 秒（3.90–7.06） vs 旧通道 19.0 秒 | release，普通账户 |
| 折算吞吐 | 16.3 MB/s vs 4.2 MB/s | 同上；绝对值受源盘与尺寸分布影响，4 倍不可外推 |
| 单文件 >256 MB 分块通道 | **未测** | 测试集没有这么大的单文件 |

### 6.3 校验

| 档位 | 数字 | 可用性 |
|---|---|---|
| size | 0.23 秒 | 可用 |
| sample | 0.92 秒 | 可用 |
| full | 0.93 秒 | **不可用**：刚写完，读的是系统缓存 |

### 6.4 删除

| 路径 | 250 个文件 | 说明 |
|---|---|---|
| 回收站（整目录批量） | 10 ms | 一次调用 |
| POSIX 语义删除 | 1.59 秒 | 深度倒序逐条 |
| 旧通道逐文件 | 1.51 秒 | 对照 |

### 6.5 取消与事务

| 项 | 数字 | 口径 |
|---|---|---|
| 400 MB 源按取消 | 1.0 秒按停，1.1 秒返回 | release |
| 取消后状态 | 账记 `cancelled`、暂存清空、源复原 | 人工核对 |
| rollback（搬完后回滚） | 数据从目标复制回源、size 校验通过 | 已补回归测试 |

### 6.6 外部对照（不同口径，仅供参考）

| 来源 | 数字 | 口径 |
|---|---|---|
| Everything 官方 FAQ | 12 万文件约 1 秒；100 万约 1 分钟；100 万约 75 MB 内存 | MFT 直读 + USN，需服务或管理员 |
| `ntfs-reader` 作者实测 | 全量 MFT 扫描：无缓存 12.3 秒 / HashMap 4.98 秒 / Vec 3.76 秒 | 需提权，机器未知 |
| Argonne 广域传输 | 每文件开销 66.5 ms（存储读 34 / 网络 25.3 / 写 10.1） | 跨站点，不可直接类比本地 |
| TýrFS | 32 KB 文件时元数据占 I/O 时间 >90% | 分布式文件系统 |

### 6.7 还没测的

- 冷缓存下的 full 校验；冷缓存下的 2 万小文件复制。
- 2 万文件删除（回收站 / POSIX / 兜底三条路各一次）。
- 管理员权限下 MFT 直读与 USN 回放。
- 单文件 >256 MB 通道。
- 回收站还原（点「还原」验证原路径能回去）。

这三组跑完，6.1–6.4 的表格里就没有空格了，「离完美还差多少」也才有分母。

---

## 资料来源

**学术**

- *Batch-file Operations to Optimize Massive Files Accessing*，ACM，[dl.acm.org/doi/fullHtml/10.1145/3394286](https://dl.acm.org/doi/fullHtml/10.1145/3394286)
- *TýrFS: Increasing Small Files Access Performance with Dynamic Metadata Replication*，CCGrid'18，[HAL](https://hal.science/hal-01892691v1/file/TyrFS___CCGrid_18.pdf)
- *Data transfer between scientific facilities — bottleneck analysis*，CCGrid'19，[ANL](https://www.mcs.anl.gov/~zcliu/file/ccgrid2019-zliu-pfs-trs.pdf)
- *PRISM: Evaluating POSIX Storage Systems for AI Research Workflows*，[arXiv](https://arxiv.org/html/2607.21746v2)

**微软官方**

- [robocopy 命令参考](https://learn.microsoft.com/en-ca/Windows-server/administration/windows-commands/robocopy)（`/MT` 1–128，默认 8）
- [SMB 文件传输速度缓慢](https://learn.microsoft.com/zh-cn/troubleshoot/windows-server/networking/slow-smb-file-transfer)（单线程缓冲 I/O、小文件创建开销）
- [用 RoboCopy 迁移](https://learn.microsoft.com/fil-ph/azure/storagE/files/storage-files-migration-robocopy)（枚举速度可成为瓶颈）
- [fsutil usn](https://learn.microsoft.com/zh-cn/windows-server/administration/windows-commands/fsutil-usn)
- [遍历变更日志记录缓冲区](https://learn.microsoft.com/id-id/windows/win32/fileio/walking-a-buffer-of-change-journal-records)
- [CopyFile2](https://learn.microsoft.com/zh-cn/windows/win32/api/winbase/nf-winbase-copyfile2)
- [PCOPYFILE2_PROGRESS_ROUTINE](https://learn.microsoft.com/zh-cn/windows/win32/api/winbase/nc-winbase-pcopyfile2_progress_routine)
- [Block Cloning](https://learn.microsoft.com/sl-si/Windows/win32/fileio/block-cloning)（ReFS，24H2 起复制原生走块克隆）
- [SHEmptyRecycleBinW](https://learn.microsoft.com/zh-cn/windows/win32/api/shellapi/nf-shellapi-shemptyrecyclebina)
- [FILE_DISPOSITION_INFORMATION_EX](https://learn.microsoft.com/zh-cn/windows-hardware/drivers/ddi/ntddk/ns-ntddk-_file_disposition_information_ex)
- [MS-FSCC: FileDispositionInformationEx](https://learn.microsoft.com/ja-jp/openspecs/windows_protocols/ms-fscc/2e860264-018a-47b3-8555-565a13b35a45)
- [用 PowerShell 管理 MSIX](https://learn.microsoft.com/en-us/windows/msix/desktop/powershell-msix-cmdlets)（`Move-AppxPackage`）
- [Package storage volumes](https://learn.microsoft.com/ja-jp/windows/msix/package/package-volumes)
- [归档：安装到映射驱动器不受支持](https://learn.microsoft.com/en-nz/archive/blogs/joy/installing-to-mapped-drive-is-not-supported)

**论坛与问答**

- [Microsoft Q&A：`$RECYCLE.BIN` 的用途](https://learn.microsoft.com/en-us/answers/questions/2421463/what-purpose-does-the-hidden-folder-recycle-bin-ha?page=3)
- [Microsoft Q&A：程序装到 C 盘之外（`ProgramFilesDir` 不受支持）](https://learn.microsoft.com/en-us/answers/questions/2551659/how-to-make-programs-save-run-in-other-than-c-driv)
- [Microsoft Answers：`mklink /J` 实践与风险](https://answers.microsoft.com/en-us/windows/forum/all/can-i-install-programs-and-games-on-other/8912790f-ea8c-4c69-a35c-0ebbfa53bcd3)
- [实例：安装程序删除目录联接](https://what.thedailywtf.com/topic/16104/xsplit-installer-removes-directory-junctions/23)
- [The Old New Thing：posix-style delete 到底做了什么](https://devblogs.microsoft.com/oldnewthing/20261203-00/?p=112918%2F)
- [Python Issue 42606：POSIX 删除与 delete-on-close 的实际行为](https://bugs.python.org/issue42606)

**开源与第三方**

- [voidtools Everything 官方 FAQ](https://www.voidtools.com/zh-cn/faq/)
- [voidtools 论坛：官方对原理的表述](https://www.voidtools.com/forum/viewtopic.php?t=9407)
- [`ntfs-reader`（MFT + USN，含缓存耗时对比）](https://crates.io/crates/ntfs-reader/range/%5E0.4.0)
- [`usn-journal-rs`（USN 迭代 + 路径解析）](https://crates.io/crates/usn-journal-rs)
- [`ntfs-core`（取证级 NTFS，含 Rewind 路径重建）](https://lib.rs/crates/ntfs-core)
- [`ntfs-ng`（零拷贝并行 MFT 扫描）](https://crates.io/crates/ntfs-ng/0.1.1)
- [`$Recycle.Bin` 的 `$I`/`$R` 结构与字段偏移](https://intel.mjolnirsecurity.com/artifact-recycle-bin)
- [Magnet Forensics：回收站取证与版本差异](https://www.magnetforensics.com/blog/artifact-profile-recycle-bin/)
- [Everything 与 Windows Search 架构对比](https://filelocator.net/compare/everything-vs-windows-search/)
- [Windows 10/11 移动已安装应用的边界](https://techdows.com/move-installed-apps-to-another-drive-settings-storage-in-windows-1011.html)

**本项目内部记录**

- `native/testlogs/bench-index.csv`、`bench-copy.csv`、`bench-delete.csv`
- `native/testlogs/engine-v24-report.md`
- `docs/ENGINE-NOTES.md`（引擎实现细节与常量）
- `ROADMAP.md`（版本与已知问题）