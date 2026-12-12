# v0.24.0 引擎层实测报告

日期 2026-12-12。分支 `feat/engine-v24`，基线 `main` = `54dc0f6`（v0.23.0）。

## 0. 结论

| 项 | 结果 | 判据 |
| --- | --- | --- |
| A 索引层（无管理员，遍历退路） | E: 961,017 条 / 119,296 目录 / 841,721 文件 / 143.35 GB，13.6 秒（三次 13,363 / 12,090 / 19,033 ms，中位 13,363） | `testlogs/bench-index.csv` |
| A 索引层（MFT 直读） | **NOT RUN**：读 `\\.\E:` 要管理员，本会话 `os error 5` | `--bench-index` 备注原文 |
| B 复制层 | 586 文件 / 72.9 MB：引擎中位 4.69 秒（7.06 / 3.90 / 4.69），旧单线程中位 19.0 秒（19.9 / 19.0 / 18.4），约 4.0 倍 | `testlogs/bench-copy.csv` |
| B 三档校验 | size 0.23 秒、sample 0.92 秒、full 0.93 秒（同一份 586 文件） | 同上 |
| B 取消 | 400 MB 源，1.0 秒按停：账记 `cancelled`、暂存清空、源目录复原、目标暂存清空，1,110 ms 返回 | 取消用例输出 |
| C 删除层 | 250 文件 / 415 KB：回收站 10 ms（整目录一次 rename）、POSIX 1,590 ms、legacy 1,506 ms | `testlogs/bench-delete.csv` |
| D 事务账 | `--txn-list` 一张账同时列 move2 与新引擎老记录（`legacy:` 前缀），倒序截 60 条 | CLI 输出 |
| E 自检口子 | `--bench-index` / `--bench-copy` / `--bench-delete` 不带 `--move2` 即接管 | 实测调用 |
| 单元测试 | 52 passed / 0 failed / 2 ignored | `cargo test` |

机器：i5-11300H（4 核 8 线程）、16 GB、Windows 10 家庭中文版，release 构建（`cargo build --release`，17 分钟）。全程普通账户，无提权。

## 1. 任务 A：索引层

**现状**：v0.23 没有卷索引，目录体积靠现场遍历，`dir_size` 每次重扫。

**改法**：新增 `native/src/index/`：
- `mft.rs` 直接读 `$MFT`：`FSCTL_GET_NTFS_VOLUME_DATA` 取簇与记录大小，8 MB 分块读，按 USA fixup 还原 FILE 记录，取 `$FILE_NAME(0x30)` 的父记录号与名字、`$DATA(0x80)` 的逻辑大小，建 `dirs/files/children`，DFS 出路径，按深度倒序把子树和累到父目录。覆盖不到 30% 判不连续，退回遍历。
- `walk.rs` 并行遍历退路：目录队列 + 8 个 worker（`min(8, 逻辑核)`），每目录一次 `FindFirstFileExW`（`FindExInfoBasic` + `FIND_FIRST_EX_LARGE_FETCH`），重解析点跳过并计数。
- `usn.rs` 增量：快照里存 `journalId` 与 `next_usn`，`FSCTL_READ_USN_JOURNAL` 只读快照之后的记录；目录改名过多或起点被回绕覆盖时判 `need_full`，交回整卷重扫。
- `bench.rs`：`--bench-index <盘符>`，跑索引 + 200 次 `dir_size` 延迟 + 同卷并行遍历对照 + 对账，写 `testlogs/bench-index.csv`。

**理由**：MFT 一次顺序读拿全卷元数据，比逐目录 `read_dir` 少几十万次系统调用；USN 是 NTFS 自带日志，自建 WAL 只会多一份会坏的账。

**基准**：

| 路 | 条数 | 体积 | 耗时 | 峰值工作集 |
| --- | --- | --- | --- | --- |
| 并行遍历（三次） | 920,808 / 948,684 / 961,017 | 151.5 / 153.1 / 153.6 GB | 18,796 / 12,090 / 19,033 ms | 65.9 / 70.3 / 73.0 MB |
| 同卷遍历对照（同一次运行内） | 与上一行同量 | 同 | 17,395 / 12,094 / 17,660 ms | — |

`dir_size` 200 次查询：中位延迟 4.7–9.2 µs，最差 40–94 µs（命中索引时）。内存估算 21.7 MB（8 字节 id + 名字 + 路径表）。

**风险**：
- MFT 路没有管理员权限就完全不可用，当前只验了「退回遍历」这一半。USN 同样未跑。
- 卷在变动（本次测试期间 E: 从 920k 涨到 961k 条），同一命令三次数字不可直接当同口径比较。
- 估算内存是按条目数算的，未用分配器实测；实际工作集 70 MB 是整进程（含 Slint 运行期）。

**回滚**：`git revert <A 提交>`。`index/` 是纯新增目录，删掉即回到 v0.23 行为；`mod.rs` 里只有一处 `#[path]` 挂载与四行分派。

## 2. 任务 B：复制层

**现状**：v0.23 单线程递归 `CopyFileExW`，每文件同步设时间戳与属性，进度靠一条全局回调。

**改法**：
- 双队列：普通 worker `workers-1` 个，大文件（>256 MB）单独一个通道，4 MB 缓冲分块读写，每块查取消位；生产者单线程递归建目录、边建边派任务，100 万文件也不会攒成 100 万条 PathBuf。
- 分级 `Profile::{Data,Install}`：路径含 `program files` / `windowsapps` / `appdata\local\programs`，或扩展名落在 exe/dll/sys/msi/mui 等集合里，按 install 档处理——多复制 ACL 与备用数据流（ADS），校验时也比流列表。
- 三档校验 `Verify::{Size,Sample,Full}`：size 只比长度与属性；sample 比首尾各 4 KB 的 FNV-1a；full 全文件 1 MB 缓冲并行算。
- 取消：全局 `AtomicBool`，复制、校验、删旧副本三处都查；取消不算失败，账上记 `cancelled`，删半截暂存、`staged → source` 改名复原。
- legacy 通道保留原单线程全套元数据路径，同一份二进制里做「改前/改后」对照（`DUSTLESS_COPY=legacy`）。

**基准**（586 文件 / 72.9 MB，源 D: → 目标 E:）：

| 路 | 三次耗时 | 中位 | 吞吐 |
| --- | --- | --- | --- |
| 引擎（4 线程） | 7,060 / 3,902 / 4,693 ms | 4,693 ms | 16.3 MB/s、125 文件/s |
| 旧单线程 legacy | 19,925 / 19,000 / 18,407 ms | 19,000 ms | 4.2 MB/s、32 文件/s |

校验：size 234 ms（只比元数据）、sample 915 ms（读回 3.4 MB）、full 928 ms（读回 72.9 MB）。install 档 76 文件 / 42.7 MB：3,387 / 7,198 ms。

**风险**：
- install 档按文件复制 ACL 与 ADS，单文件开销约几十毫秒。2 GB / 10,404 文件的 Qt 目录跑 install 档，10 分钟没跑完被手工掐断——**这是没解决的成本**，比 legacy 慢，不是快。
- 小文件吞吐受杀软实时扫描左右，同一配置三次能差一倍（3.9 s 对 7.1 s）。基准里给的是中位与全部原始值，没有挑最好的一次。
- 大文件通道只在 >256 MB 时启用，本次测试数据里没有这种文件，**大文件通道未实测**。

**回滚**：`git revert <B 提交>`，`copy.rs` 回到单线程全套元数据实现；`mod.rs` 里 `copy_options`、取消标志、`cancel_cleanup` 一并撤回。

## 3. 任务 C：删除层

**现状**：v0.23 只有 `remove_dir_all` 式的逐文件删，没有「进回收站」这一档。

**改法**：
- recycle：`MoveFileExW` 把整个目录一次搬进 `<卷>:\$Recycle.Bin\<SID>\$R<名字>`，同时写 `$I`（版本 2、补零到 548 字节），SID 走 `OpenProcessToken` + `TokenUser` + `ConvertSidToStringSidW`。整目录一次 rename，不做逐文件 IO。
- posix：`CreateFileW(DELETE|BACKUP_SEMANTICS)` + `SetFileInformationByHandle(FileDispositionInfoEx=21, DELETE|POSIX_SEMANTICS|IGNORE_READONLY)`，深度倒序逐条摘链（非空目录会被 NTFS 以 145 拒掉，所以必须先清空子项再摘目录）。任何一步被拒就整段返回 Err，由调用方退回并行删，并把降级原因写进备注。
- 兜底 `parallel_delete`：8 worker、深到浅，只在快路失败时用。

**基准**（250 文件 / 415 KB，同卷 E:）：

| 档 | 耗时 | 结果 |
| --- | --- | --- |
| recycle | 10 ms | 可恢复，去向 `E:\$Recycle.Bin\S-1-5-…-1001\$RDustless_r` |
| posix | 1,590 ms | 不可恢复，目录连根消失 |
| legacy（`remove_dir_all`） | 1,506 ms | 不可恢复 |

**风险**：
- recycle 会往真实回收站写 `$R` / `$I`。测试用的两棵 `$RDustless_*` 已手工清掉；正常使用时不清理，这是用户能看到的垃圾。
- 没有验证「从回收站还原回原路径」能否成功（没做还原动作），只验证了 `$I` 写入与原路径字段。
- POSIX 档对重解析点直接判 Err 交给兜底，不递归穿透 junction。

**回滚**：`git revert <C 提交>`，删掉 `purge.rs` 与 `bench.rs` 里的 delete 分派。

## 4. 任务 D：事务账

**现状**：move2 有自己的 journal，老引擎有 `list_move_records()`，两边各说各话，同一应用可能在扫描页显示「已搬」而在事务页查不到。

**改法**：`txn.rs` 新增 `TxnKind::{App,Dir,Known}` 与 `TxnRow`（`can_resume/can_rollback/can_back/can_undo`），`txn_all()` 把两处记录合成一张账（老记录前缀 `legacy:`），按 id 倒序截 60 条；`ledger_app_state(source)` 按源路径反查单条状态，`scan_software()` 末尾用它覆盖 `is_moved / moved_to / recovery_state`。

**基准**：`--txn-list` 输出 60 条以内，move2 记录在前，`legacy:` 在后；单测 `txn_all_is_sorted_and_bounded` 通过。

**风险**：老记录只能给到 `can_back/can_undo`，`resume/rollback` 恒 false——老引擎没有可续跑的阶段记录，这里如实标 false，不假装能续。

**回滚**：`git revert <D 提交>`，`move_engine.rs` 的覆盖逻辑与 `txn.rs` 一起撤回。

## 5. 任务 E：自检口子与基准

`--bench-index <盘符> [--out 路径]`、`--bench-copy <源> <目标> [--profile data|install] [--verify size|sample|full] [--legacy] [--workers N] [--cancel-after N]`、`--bench-delete <目录> --mode recycle|posix|legacy`、`--txn-list`。四个口子都不要求带 `--move2`，主程序把参数原样递过来即可。CSV 落 `native/testlogs/`。

## 6. 崩溃与恢复用例

| 用例 | 做法 | 结果 |
| --- | --- | --- |
| 复制中杀进程 → resume | 300 文件 / 300 MB，看到暂存目录出现后 `Stop-Process -Force`，再 `--move2 resume --id …` | 续跑完成，目标 300 文件齐全，源位置变成指向目标的 junction |
| 已搬完后 rollback | 上一步完成后 `--move2 rollback --id …` | 源目录复原为真实目录、300 文件齐全，目标副本删除 |

第一次跑 rollback 时发现旧逻辑只看暂存目录：搬完之后暂存早被删掉，于是「报成功、实际什么都没搬回来」。现在补了第四条分支——暂存不存在而目标存在、源缺失时，从目标整棵复制回源、size 校验通过再删目标。这条分支是本次新加的，测试数据 300 MB 通过。

## 7. 没做 / 没实测

| 项 | 原因 |
| --- | --- |
| MFT 直读、USN 回放 | 需要管理员；本会话 `CreateFileW("\\.\E:")` 返回 `os error 5`，全程普通账户 |
| 大文件通道（>256 MB 单文件） | 测试集里没有这种文件，未构造 300 MB 单文件验证 |
| install 档 2 GB 量级 | 10,404 文件跑 10 分钟未完成，手工掐断；只测了 42.7 MB / 76 文件 |
| 回收站还原回原路径 | 只写 `$I`、只验去向，没点「还原」 |
| 索引内存精确占用 | 只有估算（21.7 MB）与整进程峰值（70 MB），没有分配器级统计 |
| MFT 与遍历的对账 | MFT 未跑，只有遍历内部自洽，`对账` 一条没输出 |

## 8. 给界面的接口清单

不改 `native/ui/**`，不改 `main.rs`。可用：

- `--bench-index <盘符>`、`--bench-copy …`、`--bench-delete …`、`--txn-list`：四个新的命令行口子，旧参数语义（`--cli/--batch/--fields/--status/--quit`、`--move2` 原有子命令）一个没动。
- `--move2 purge <目录> --mode recycle|posix|legacy`：POSIX 必须再加 `--i-know-it-is-permanent`。
- 环境变量：`DUSTLESS_COPY=legacy`（回老复制路）、`DUSTLESS_VERIFY=size|sample|full`、`DUSTLESS_WORKERS=N`（1–32）、`DUSTLESS_TRACE=1`（打阶段轨迹到 stderr）。
- 接线方要接手索引层时，在 `main.rs` 加一行 `mod index;`，同时删掉 `move_engine2/mod.rs` 里那行 `#[path = "../index/mod.rs"]`（两边同时存在会把同一份代码编两遍）。

## 9. 原始日志

| 文件 | 内容 |
| --- | --- |
| `native/testlogs/bench-index.csv` | 每次索引的路、条数、体积、索引耗时、对照遍历耗时、查询延迟、内存估算 |
| `native/testlogs/bench-copy.csv` | 每次复制的源/目标/档/校验档/线程/文件数/字节/复制耗时/校验耗时/吞吐 |
| `native/testlogs/bench-delete.csv` | 每次删除的档、文件数、字节、耗时、可恢复、去向 |
| `D:\Wu\_ref\idx1.log`…`idx4.log` | 索引三次运行的完整 stdout |
| `D:\Wu\_ref\rel2.err` | release 构建日志（17 分 08 秒） |
| `D:\Wu\_ref\cancel-trace2.log` | 取消用例带 `DUSTLESS_TRACE=1` 的阶段轨迹（含修复前的崩溃点） |
