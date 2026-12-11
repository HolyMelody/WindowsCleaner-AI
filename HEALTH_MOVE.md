# Dustless v0.18.0 · 通用体检 + 应用搬迁引擎

分支 `feat/health-move`，基于 v0.17.0（d71255d）。本文件只覆盖这两块，主题、首页动画、扫描加速、内存优化、清理逻辑不在本分支。

## 先给命令

编译（每次新开 PowerShell 都要重设环境，不继承）：

```powershell
$env:PATH='C:\Users\xyh\.cargo\bin;C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Tools\MSVC\14.44.35207\bin\Hostx64\x64;'+$env:PATH
Set-Location native
$env:CARGO_TARGET_DIR='D:\Wu\_ref\slint-probe-2\target'
cargo build
```

体检：

```powershell
omnisweep-native.exe --health            # 复用 600 s 缓存
omnisweep-native.exe --health --fresh    # 强制重扫（连计划任务缓存一起重查）
omnisweep-native.exe --health-export out # health.json / health.tsv / health.md
omnisweep-native.exe --health-task       # 只查计划任务，45 s 上限
omnisweep-native.exe --health-fix <id> [--yes]
omnisweep-native.exe --health-policy <id>=auto|ask|off
omnisweep-native.exe --health-policy-list
```

搬迁：

```powershell
omnisweep-native.exe --move2 scan
omnisweep-native.exe --move2 check <源目录>
omnisweep-native.exe --move2 move <源> [--to <目标根>] [--dry-run]
omnisweep-native.exe --move2 resume --id <id>
omnisweep-native.exe --move2 rollback --id <id>
omnisweep-native.exe --move2 back <源目录|--id <id>>
omnisweep-native.exe --move2 journal [--id <id>]
omnisweep-native.exe --move2 targets / target-set
omnisweep-native.exe --move2 known desktop|documents|... --to <目录>
omnisweep-native.exe --move2 browser-cache <User Data 根>
```

`DUSTLESS_TRACE=1` 打开分段计时（体检的模块/阶段、搬迁的 copy/verify/busy 分段）。

`main.rs` 的挂载（本分支没有改 main.rs，由主工作区加）：

```rust
mod health;
mod move_engine2;
// main() 开头：
if health::health_cli(&std::env::args().collect::<Vec<_>>()) { return Ok(()); }
if health::move2_cli(&std::env::args().collect::<Vec<_>>()) { return Ok(()); }
```

两个函数都返回 `bool`：true 表示这一轮命令行已处理完、主程序应当退出。

---

## 一、通用体检

### 目录

```
native/src/health/
  mod.rs        CLI 入口、缓存、摘要打印
  model.rs      Item / Risk / Status / Policy / Fix / Evidence
  policy.rs     策略存储与上限夹紧
  util.rs       卷信息、长路径、预算、进程名、注册表文本、带超时命令
  lnk.rs        .lnk 解析（只解 Unicode 段，解不出就报「无法解析」）
  fix.rs        单条修复：备份 → 执行 → 校验 → 失败回滚
  export.rs     json / tsv / md
  scan/mod.rs   模块调度、总预算、id 去重、scan.budget 项
  scan/disk.rs  apps.rs  browser.rs  comm.rs  dev.rs
native/ui/health.slint
```

### 为什么这么分层

体检的失败模式不是「漏检」，是「说了句没有出处的话」。所以结构上先把**证据**定成硬约束：`Item.evidence` 是 `Vec<{kind, target, detail}>`，`target` 必须是具体路径 / 注册表键 / 服务名 / 任务名，`detail` 必须带数字（字节数、条目数、错误码）。写法上不做「检测到异常」这种句式，测不出来就 `Unknown` 并写清为什么测不出来。

第二条是**预算在时间上，不在内存上**。全部检查按模块跑，每模块一个硬预算（disk 20 s / apps 24 s / browser 10 s / comm 8 s / dev 12 s），模块内部每若干条就 `budget.expired()`，超了就停、置 `truncated`，最后统一由 `scan.budget` 那一项告诉用户「哪些模块只是下限」。不做常驻监控、不建全盘索引、不预生成位图。

第三条是**外部命令必须有上限**。有些信息只能借系统命令拿（`vssadmin`、`schtasks`），这类命令的耗时不由本程序决定。`util::run_within` 给子进程硬超时，超时杀掉、结论标 `Unknown`，不让整轮扫描陪等。

### 三级风险与策略上限

- `risk: Safe | Confirm | Never` —— 开发时定死，用户不可改。
- `policy: Auto | Ask | Off` —— 用户可调，但有上限：Safe 三档任意；Confirm 只能 Ask / Off；Never 上限锁在 Ask，永远不能 Auto。

为什么 Never 不能变 Auto：Never 这几类（删 Cookies / Login Data / History、改 `Local State` 的 `os_crypt`、动卸载表、动 OneDrive 目录内文件、提权改所有权）的共同点是**不可逆且后果延迟显现**。Cookie 删掉当天没感觉，第二天所有站点重新登录；`os_crypt` 改掉之后旧 Cookie 永久解不开；卸载表删错等于从「程序和功能」里抹掉一个还装着的东西。这类操作交给「用户在设置里点一下自动」就等于把不可逆后果包装成一次点击。所以上限锁死，`policy::clamp` 在存储层夹紧，UI 的「自动」按钮在 Never 行同时置灰——两处都有，任一被改回去都还有另一处挡着。

`--health-policy-list` 会同时打印 `requested` 与 `effective`，用户能看到「我要的」和「实际生效的」差在哪。

### 检查项

磁盘与系统：卷剩余、卷脏标记、回收站、休眠文件、页面文件、系统还原、Windows.old、临时目录、更新缓存、PATH 失效项、失效快捷方式。

应用与安装：卸载表僵尸项（InstallLocation / DisplayIcon / UninstallString 全落空）、同软件多版本、App Paths 失效、自启项失效、计划任务指向不存在的程序、服务 ImagePath 指向不存在的 exe。

浏览器（Edge / Chrome / Firefox / Brave）：profile 清单与 last_used（只标「疑似废弃」）、重解析点、`Local State` 可解析性与 `os_crypt.encrypted_key` 是否存在、`SingletonLock/Cookie/Socket` 残留、`Preferences` / `Secure Preferences` 可解析性、扩展清单条数 vs 磁盘目录数 + enabled/disabled、Cookies 能否打开与最近写入、缓存目录体积分布。

通讯与同步：微信 / QQ / 钉钉 / 飞书数据目录体积与位置；OneDrive / 坚果云 / Dropbox 重定向状态。

开发环境：`node_modules` 体积 Top N、pip / npm / cargo 缓存、Docker 镜像占用、多版本 JDK / Python。

### 三处实测踩到的坑（都写进了代码注释）

1. **注册表三视图重复枚举**：原来的写法是 `[0, KEY_WOW64_32KEY, KEY_WOW64_64KEY]`，64 位进程里 0 等价于 64 视图，同一批键枚举三遍，同一项出三个同 id 的条目。改成两视图 + `BTreeSet` 去重后，apps 模块 38 s → 3.2 s，重复 id 归零。
2. **卸载表的存在性判断会卡在网络路径上**：`InstallLocation` 里有指向已拔移动盘、UNC 共享的字符串，直接 `GetFileAttributesW` 会等 SMB 超时。`util::quick_exists` 先挡 UNC 和不存在的盘符（盘符表用 `OnceLock` 缓存），再落盘判断——"不存在"的结论不变，但不再等网络。
3. **计划任务只能借 `schtasks`**：普通账户读 `System32\Tasks` 目录被拒、读 `HKLM\...\Schedule\TaskCache\Tree` 也被拒，唯一可用的是 `schtasks`。`/V` 要为每个任务重算「上次运行时间」，本机 257 个任务实测 15.8 s ~ 84 s；最终改成 `/FO CSV /NH` 只取任务名（7.7–31 s，波动来自 Task Scheduler 的 RPC），再按名字直读任务 XML 拿 `Command`/`Arguments`（Rust 单文件读亚毫秒）。三个细节是必须的：`/NH` 不输出 HostName 列，所以按「第一个以 `\` 开头的字段」定位任务名而不是数下标；CSV 按当前代码页编码，必须先用 `chcp.com 65001` 把子进程代码页切到 UTF-8，否则中文任务名是 GBK 字节，拼出的路径必然找不到；`schtasks` 要用绝对路径调用，因为进程 PATH 未必含 System32。

计划任务结果单独缓存 10 分钟（`%LOCALAPPDATA%\Dustless\health\cache\tasks.json`），`--health --fresh` 与 `--health-task` 强制重查。

### 单条修复

一次只修一条（`--health-fix <id>`），不做批量。执行前把 `fix.impact` 原样打印（将删什么、影响什么、可不可逆）。改动前把被改的键值 / 文件复制到 `%LOCALAPPDATA%\Dustless\backup\<时间戳>\`，备份路径入 journal；执行后校验，失败自动回滚。`Ask` 策略要求 `--yes`，`Never` 项没有可执行的修复路径，只有提示。

### 导出

`--health-export <dir>` 一次写三份：

- `health.json`：完整结构，含 `generated_at_utc`、`machine`、`elevated`、`build`、`risk_legend`、每项 `evidence`。
- `health.tsv`：一行一项，制表符分隔，便于 Excel。
- `health.md`：按 risk 分组的人读版，先写三级定义，再列 safe / confirm / never。

导出里带 `source=scan|cache`，用缓存时会写明。

---

## 二、搬迁引擎 2

### 目录

```
native/src/move_engine2/
  mod.rs      CLI、plan、状态推进、rollback、move_back、已知文件夹流程
  journal.rs  id 生成、journal 读写、resume_point、快照
  copy.rs     复制（ACL/时间戳/ADS/属性）、单次抽样校验
  link.rs     DeviceIoControl 直建 junction、读回、删除、校验
  busy.rs     占用检测：进程/模块/服务/自启/计划任务/Restart Manager
  target.rs   目标根校验（NTFS/固定盘/非网络盘）、空间余量、最近使用记忆
  guard.rs    浏览器红线与缓存白名单
  known.rs    SHSetKnownFolderPath、OneDrive 重定向判定
```

起点是上游 `software_move_engine.rs`（1139 行），骨架保留、七处改造。

### 事务模型

一个搬迁一个 id（`时间戳-Z-fnv8-名字`，fnv8 由 FNV-1a 归一化路径得出，同一源目录恒定）。全程追加写 `%LOCALAPPDATA%\Dustless\journal\<id>.jsonl`，同目录放 `<id>.snapshot.json`（源、暂存、目标、目标根、文件数、字节数、守卫结果）。

```
plan ──▶ reserved ──▶ renamed(.moving) ──▶ copy_start ──▶ copy_done
                                                    │
                                                    ▼
                                              verify_done ──▶ link_created ──▶ backup_removed ──▶ done
     │            │              │                │
     └────────────┴──────────────┴────────────────┴──▶ failed(stage, error) ──▶ rolled_back
```

任一步失败或断电：`--move2 resume --id` 从最后一条记录继续，`--move2 rollback --id` 退干净。同一源目录用命名互斥量全局互斥，两个进程不会同时动一个目录。

关键顺序（上游这里是对的，保留）：

1. 源目录同卷 `rename` 成 `.moving`：O(1)，失败立刻改回，不会留半截状态。
2. 复制到目标盘 `.dustless-tmp` 暂存目录。
3. 校验通过后 `rename` 成正式名。
4. 写 manifest。
5. 源 `.moving` 改名 `backup`。
6. 建 junction 指向目标。
7. 删 `backup`，落 `done`。

搬回是反方向：先把 junction 改名 `link-backup`，目标目录改回源名，删 `link-backup`。

### 七处改造

| 上游 | 现在 | 为什么 |
|---|---|---|
| `taskkill /F` 强杀进程 | 不杀。命中占用就停下，列出进程 / 服务 / 自启项 / 计划任务 | 强杀是这工具最伤用户的一步：浏览器被强杀会丢 WAL 里的登录写入，编辑器被强杀会丢未保存内容 |
| `fs::copy`（丢 ACL / ADS / 创建时间） | 长路径 + `GetNamedSecurityInfoW`/`SetNamedSecurityInfoW` 复制 ACL、`FindFirstStreamW` 枚举并复制备用数据流、`SetFileTime` 复制三个时间戳、属性位单独设置 | 搬家不是复制内容，是让程序在新位置仍然能跑：没有 ACL 的程序会读不了自己的配置，没有 ADS 的文件会丢「来自网络」标记 |
| 校验做两遍全量 | 只校验一次：文件数、总字节、每文件大小 + 首尾 4 KB 哈希 + ADS 流列表 + 属性位 | 100 GB 目录全量读两遍等于读 300 GB。首尾抽样能抓到截断、错位、写零这类实际故障 |
| `cmd /c mklink /J` | `DeviceIoControl(FSCTL_SET_REPARSE_POINT)` 直接建 | 不依赖 shell、不受代码页影响、能精确构造 REPARSE_DATA_BUFFER |
| manifest 复制完才写、无 journal | journal 逐条 append，manifest 与 snapshot 同目录 | 中断不再留永久残骸 |
| 占用检测只比 exe 路径 | 进程主模块 + 已加载模块（Toolhelp 快照）+ 服务 ImagePath + 自启项 + 计划任务 Action + Restart Manager 兜底 | 只比 exe 会漏掉「DLL 被别的进程映射」「服务在跑」「计划任务下次会启动它」 |
| 目标根写死 `{盘}:\MovedApps` | 自选 + 记忆，最近使用列表，同 app 下次默认上次的根 | 用户可能只有一块盘有空间 |

占用检测的实测优化路径：`--move2 check` 在 2.5 GB 目录上原本 18.8 s，其中进程段 14.9 s（服务 106 ms / 自启 3 ms / 计划任务 0 ms / RM 26 ms）。三次改动：(a) 跳过 Windows 自身组件进程（System32 / SysWOW64 / WinSxS / WindowsPowerShell，保留 explorer / dllhost / rundll32 三个 shell 宿主）→ 6.8 s；(b) 分片并行只到 5–8 s，说明瓶颈在跨进程读 PEB 而非线程数；(c) 换成 `TH32CS_SNAPMODULE` 模块快照读 `szExePath`，进程段 0.59–0.85 s，整条 check 0.85–1.1 s。

顺带修掉一个进程名截断：`PROCESSENTRY32W` 里多写了一个 `prio: u32` 字段，`szExeFile` 整体后移 4 字节，读出的名字丢前两个字符（`explorer.exe` → `plorer.exe`）。删掉该字段后正常。

### 目标根

`--move2 targets` 看最近使用，`--move2 target-set` 设默认。校验拒绝：非绝对路径、UNC 网络盘、可移动盘、非固定盘、非 NTFS。空间检查留 5% + 64 MB 余量（ACL / ADS / 簇对齐会多占一点），不够就提前拒绝、不做任何改动。

### 浏览器红线

整目录搬 `...\User Data`、`...\Google\Chrome`、`...\Microsoft\Edge`、`...\Firefox\Profiles`，或同时存在 `Local State` + `Login Data`，或存在 `SingletonLock`——一律拒绝，只允许搬缓存子目录：`Cache`、`Code Cache`、`GPUCache`、`ShaderCache`、`GrShaderCache`、`DawnCache`、旧版本号目录，以及 `Service Worker\CacheStorage`。

为什么（这段写进 `guard.rs` 注释，防止以后被人改回去）：

Chromium 系的登录态由三样东西共同构成——Cookie 文件、`Local State` 里 `os_crypt.encrypted_key`（被 DPAPI 保护的 AES 密钥）、以及 SQLite 的 `-wal` 增量。整目录搬会同时破坏后两者：

1. 新实例启动时若 `Local State` 没跟着正确落地，浏览器会重建密钥 → 旧 Cookie 永久解不开（DPAPI 不可逆，搬回去也救不回来）。
2. 强杀进程会让 `-wal` 未 checkpoint → 最新的登录写入直接丢。
3. `SingletonLock` 跨盘复制后失效 → 浏览器判定 profile 损坏 → 走恢复流程 → `Preferences` 与 `extensions.settings` 回滚 → 用户看到的现象就是「插件全没了」。

缓存子目录没有这些状态，删了还能再下回来，所以只搬缓存。

### 默认目录（桌面 / 下载 / 音乐 / 图片 / 视频 / 文档）

走 `SHSetKnownFolderPath`，不用 junction。顺序：复制 → 校验 → 指过去 → `SHChangeNotify` → 再删旧目录。

桌面额外两条检测：`User Shell Folders` 里 Desktop 值是否含 OneDrive / `%OneDrive%`；`C:\Users\Public\Desktop` 是否有内容。

命中 OneDrive 重定向就拒绝，提示原话：「这个目录正被 OneDrive 备份，请先在 OneDrive 设置 → 备份 → 管理备份里关掉『桌面』，再回来搬」。

三条后果写清楚，是为了让用户明白为什么不能替他关：

1. 被 OneDrive 备份的桌面，本地文件是占位符或半同步状态；搬走后 OneDrive 侧会当成删除，云端副本跟着被移进回收站。
2. `SHSetKnownFolderPath` 改的是本地已知文件夹，OneDrive 的备份注册还在，下一次 OneDrive 启动会把桌面重新指回它的目录，出现两个桌面。
3. 自动替用户关备份等于改他的云同步配置，出问题时用户不知道是谁改的。

### 已知文件夹的额外保证

复制阶段走与搬迁相同的 `copy_tree`（ACL / 时间戳 / ADS），校验同样只做一次抽样。搬完 `SHChangeNotify(SHCNE_UPDATEDIR)` 让 shell 立刻刷新，再删旧目录——顺序反了会出现「桌面空了」的几秒。

---

## 三、测试矩阵执行结果

原始日志在 `testlogs/`（`matrix-*.txt` 为实测输出，`*.ps1` 为当时的测试脚本）。凡标「实测」的数字都能在这些文件里搜到。

| # | 项目 | 结果 | 实测摘录 |
|---|---|---|---|
| 1 | 小目录（< 100 MB，单层）：搬 → 校验 → 启动原程序 → 搬回 → 再启动 | 通过 | move 435 ms、back 390 ms；经 junction 启动输出正常（`matrix-1.txt`） |
| 2 | 大目录（> 10 GB，多层，含中文名与空格）：同上，记耗时 | 通过 | 12,884,916,739 B / 14 文件：copy 34,084 ms、verify 47 ms（`checked_bytes=106,499`，证明只抽样首尾）、back 47,586 ms（`matrix-2.txt`） |
| 3 | 含 ADS 的文件 | 通过 | `streams.txt` 的 `MyMeta`(14 B)、`Zone.Identifier`(3 B) 搬后仍在（`matrix-34.txt`） |
| 4 | 只读 / 隐藏 / 系统属性 | 通过 | `readonly.txt :: ReadOnly`、`hidden.dat :: Hidden`、`sys.dat :: System` 搬后一致（`matrix-34.txt`）。首次尝试曾因属性位比较把 Archive 位算进去而失败，掩码统一为 `0x27` 后通过（失败与修复过程见 `matrix-345.txt`） |
| 5 | 目标已存在同名目录 | 通过 | 「目标已存在同名目录：E:\DustlessTarget\dup-app。绝不覆盖」；源未动、目标 `keep.txt` 原样（`matrix-345.txt`） |
| 6 | 搬一半 kill → resume | 通过 | 命中 `copy_start` 时杀进程；残留 staged+tmp、源已改名；`resume` 打印「上次失败=否」并接上 `backup_removed → done`；junction 建立、2,684,369,411 B / 42 文件一致、程序可启动（`matrix-6.txt`、`matrix-67.txt`） |
| 7 | 搬一半 kill → rollback，源必须完好可启动 | 通过 | kill 时半截暂存目录 134,217,728 B；`rollback` → 「源目录已复原」、journal `rolled_back {"ok":true}`；源 2,684,369,411 B / 42 文件、无 staged/tmp/dest 残留、`run.exe` 正常输出（`matrix-7.txt`） |
| 8 | 目标盘剩余空间不足 | 通过 | 目标 30 GB 文件、E 盘剩 22.89 GB → 「这次要 30.00 GB，留余量后需要 31.56 GB」，无新 journal、源未动、无残留（`matrix-89.txt`） |
| 9 | 目录正被进程占用 | 通过 | `ping.exe` 常驻 → 列出「主模块在目录里」并停下，进程仍活着，源与目标均未动（`matrix-89.txt`） |
| 10 | 浏览器 User Data | 通过 | 整目录 `check`/`move` 均拒绝并给出密钥原理；`Default\Code Cache` 允许；`browser-cache` 只列 7 个白名单子目录；搬后 `Local State` / `Login Data` / `Cookies` / `SingletonLock` / `Extensions` 全在原地（`matrix-89.txt`） |
| 11 | 每条检查项造异常状态，确认能检出 | 通过（3/3） | 失效快捷方式（先指向真实文件再删目标）→ `disk.shortcut.c66d8f02`；HKCU 僵尸卸载项 → `apps.uninstall_zombie.fa3cae56`；计划任务指向不存在程序 → `apps.task.c2f79e90`（`matrix-11.txt`） |
| 12 | Never 项无法被设成 Auto | 通过 | 39 个 Never 项，`=auto` 全部夹回 `effective=ask`；Confirm 项 `=auto` 同样夹回；Safe 项 auto/ask/off 三档均可（`matrix-1214.txt`、`matrix-12b.txt`） |
| 13 | 导出可解析、evidence 非空 | 通过 | `JSON.parse=ok items=207 empty_evidence=0 missing_fields=0 bad_evidence=0`；tsv 208 行（含表头）；md 分 `safe 69 / confirm 99 / never 39`（`matrix-1214.txt`） |
| 14 | 无管理员权限不崩，提权项报 Unknown | 通过 | `IsInRole(Administrator)=False`，扫描 exit=0，unknown=4（三个卷脏标记 + 系统还原）且 detail 写明原因，未报 Bad（`matrix-1214.txt`） |

### 体检性能实测（同一台机器，波动来自并行编译争用）

| 轮次 | 总耗时 | disk | apps | browser | comm | dev | 备注 |
|---|---|---|---|---|---|---|---|
| 优化前 | 73.7 s | — | 38 s | — | — | — | 卸载表三视图重复枚举 |
| 优化后 | 40.7 s | 19.2 s | 3.2 s | 0.4 s | 2.4 s | 12.0 s（截断） | 两视图去重 |
| 计划任务接入后（首次） | 57.7 s | 14.4 s | 25.1 s | 2.1 s | 4.1 s | 12.0 s（截断） | tasks 首次枚举 |
| 计划任务走缓存 | 27.8–43.6 s | 4.7–5.5 s | 16.2–21.5 s | 0.6–1.4 s | 1.7–2.7 s | 12.0 s（截断） | `tasks.json` 命中 |

计划任务单项：修复后 257 个任务 7.3 s（含逐条读 XML），波动区间 7.7–31 s（`schtasks /FO CSV /NH` 的 RPC 本身不稳定）。dev 模块在本机长期触 12 s 上限（`node_modules` 全盘枚举），这是设计上的「只看 Top N + 标注 truncated」，不是回归。

### 没跑 / 跑不了的，如实标注

- `jq` 与 `python` 不在本机 PATH。测试 13 的严格 JSON 校验用 Node v22.23.2 的 `JSON.parse` 完成，脚本在 `testlogs/t1214.ps1`，`check13.js` 内容见该脚本内嵌部分。
- 测试 2 的 12.88 GB 目录是 `fsutil` 零填充文件（生成 2 s），复制速度不代表真实混合数据；该测试证明的是流程、抽样校验与事务，不是吞吐基准。
- `resume` 在更早一轮出现过一次「exit -1 且无输出」，未能复现；本轮两次 resume、一次 rollback 均正常。
- 计划任务夹具最初用 `/SC ONLOGON` 被拒（非管理员建不了登录触发任务），后改 `/SC ONCE /ST`；`/SC ONLOGON` 的路径未验证。
- 自然扫描出的 46 条「卸载表僵尸项」含 Chrome、Steam、Node.js 等看起来仍在使用的软件，疑似本机应用被搬到 `E:\app` 后注册表路径未更新。工具只报「InstallLocation / DisplayIcon / UninstallString 全落空」这一事实，不判定软件是否还想用。
- 明确不做：判断 profile 是「废弃」还是「另一个身份在用」（只看 last_used 与 mtime，只能报「疑似」）；恢复已丢的登录态（DPAPI 被覆盖即不可逆）；判断 OneDrive 云端文件是否同步完成；修复加密 / 损坏的 SQLite。

---

## 四、文件改动清单

新增：

```
native/src/health/                 （12 个文件）
native/src/move_engine2/           （8 个文件）
native/ui/health.slint
testlogs/                          （14 条测试的原始输出与脚本）
HEALTH_MOVE.md
```

修改：

```
native/ui/move.slint               末尾追加 Move2Txn / KnownFolderRow / Move2Pane，既有 MovePane 属性与回调未动
```

`native/Cargo.toml` 本次没有新增依赖（`serde` / `serde_json` / `winreg` 仓库里已有）。`native/src/main.rs` 未提交任何改动，挂载由主工作区完成。
