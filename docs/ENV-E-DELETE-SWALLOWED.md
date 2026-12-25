# 环境事实：E 盘的删除是「静默被吞」的（实测于 2026-12-26 05:0x）

这份不是产品文档，是**这台机器的事实记录**。写下来是因为它反复误导测试结论：
凡是「删了 / 清了 / 回收站空了」在 E 盘都不成立，而所有 `Delete` 调用都会返回成功。

## 现象（全部可复跑）

| 操作 | 代码 | 返回 | 实际结果 |
|---|---|---|---|
| 新建文件后删 | `[IO.File]::Delete($p)` | 不抛异常 | **文件还在** |
| 同上，PowerShell 删 | `Remove-Item -LiteralPath $p -Force` | 不抛异常 | **文件还在** |
| 同上，cmd 删 | `cmd /c del /f /q $p` | exit 0 | **文件还在** |
| 同上，走回收站 | `FileSystem::DeleteFile(..., SendToRecycleBin)` | 不抛异常 | **文件还在**（回收站里也没有） |
| 卷根下的新目录里删 | `E:\zz-delroot-probe\a.txt` | 不抛异常 | **文件还在** —— 不是 `zz-bench` 子树的问题，是整卷 |
| 批量删 19 586 个文件 | 逐个 `[IO.File]::Delete` + `Test-Path` 复核 | — | `files_ok=0 / files_fail=19586`，耗时 **297 930 ms**（约 15 ms/件全是白跑） |
| 批量删 4 000 个 0 字节文件 | 同上 | — | `files_ok=0 / files_fail=4000`，23 602 ms |
| 改名 | `Rename-Item` | 成功 | **真的改成了**（旧名不存在、新名存在） |
| 写入 | `Set-Content` | 成功 | **真的持久**（新进程读得到同内容） |
| 截断 | `FileStream.SetLength(0)` | 成功 | **真的回收空间**：200 MB 文件截断后卷空闲正好 +204 800 KB |
| 跨卷移动 E→D | `Move-Item` | 成功 | **两端都有**：D 盘副本出现了，E 盘原文件还在（复制成功、删除被吞） |

结论：**E 卷的 `IRP_MJ_SET_INFORMATION / FileDispositionInformation` 被吞掉，其它写路径正常。**

## 为什么这件事一直误导人

1. `.git/index.lock` 删不掉 → 每次 git 写操作都会 `fatal: Unable to create index.lock`。绕过办法只有改名：
   `Rename-Item .git\index.lock index.lock.stale-<时间戳>`。
2. 0.25.9 之前所有「E 盘夹具删了再测」的实验全是假的：删除报告成功，夹具还在，下一次扫描读到的是「根本没删」。
3. 夜班 E 盘子代理最后的做法（把 29 张截图 + 23 个 smoke 日志**截断成 0 字节**、并留 damage manifest）
   不是偷懒，是这卷上唯一能真正回收空间的写法。
4. 产品侧的 `detect_swallowed`（删完抽查一件是否真没了）在别的盘是保险，在这台机器的 E 盘是**必需**。

## 在这台机器上怎么办

- **要回收空间**：`SetLength(0)` 截断，或把内容重写成空；不要指望删除。
- **要「删掉」一堆文件**：先 `Rename-Item` 收进一个 `_trash` 目录（命名空间干净），再逐个截断到 0 字节（空间干净）。
- **要 git 干活**：写之前先把 `*.lock` 改名搬走。
- **要真删除**：需要管理员权限查过滤器与卷健康（`fltmc filters` 与 `chkdsk E: /scan` 都要提权，本轮被拒：
  `Access Denied as you do not have sufficient privileges`），或者重启后看是否恢复。**本轮没有做，不做结论。**

## 待验证（重启后再看）

1. `fsutil fsinfo volumeinfo E:`（提权）看有没有异常标志位。
2. `fltmc filters` / `fltmc instances -v E:` 看是否有第三方文件系统过滤器挂在这卷上。
3. `chkdsk E: /scan` 只读扫描。
4. 若重启后删除恢复 → 是驱动器/过滤器运行时状态问题；若仍被吞 → 卷级损坏，需要 `chkdsk /f` 或迁移该卷数据。

## 对产品测试的影响（写进测试纪律）

- 任何夹具**不要放在 E 盘**（截断/改名可用，删除不可用）。
- 自检夹具统一放 `D:\zz-bench\...`（D 盘删除实测正常：`after_exists=False`）。
- 测量清理吞吐时不要用 E 盘做输入，否则得出的是「这台机器的卷坏了」而不是「产品慢」。
