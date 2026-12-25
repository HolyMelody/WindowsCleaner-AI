# Dustless 给 AI 调用方的 CLI 契约（`--ai`）

这份文件只写**机器可读那一条线**：`omnisweep-native.exe --ai <verb> [...]`。人用界面、预览、
bench 都不在这里。所有数字都来自本机实跑，命令附在每节末尾，能照着重跑。

## 1. 调用形状

```
omnisweep-native.exe --ai <verb> [--items id[,id] ...] [--dry-run] [--progress] [--budget-ms N]
```

- 开关**必须跟在动词后面**。`--ai --dry-run`、`--ai scan --json` 都是参数错，直接 exit 2，
  并打一行 `{"event":"error","error":"unknown verb: --dry-run"}` 或
  `{"error":"unexpected argument for scan: --json"}`。
- `--json` 不是独立开关：`scan` 与 `clean` 的输出天然就是 NDJSON。
- `--dry-run` 只对 `clean` 合法；`--items` 只对 `clean` 合法；`--budget-ms` 对 `scan` 与
  `clean` 合法。

## 2. 三个动词

| 动词 | 作用 | 是否动文件 |
|---|---|---|
| `list` | 列出所有可清理项（id / label / danger / permanent） | 否 |
| `scan` | 只量体积，带预算；超预算就截断并标注 | 否 |
| `clean` | 真删（默认走回收站）；`--dry-run` 时只报 would_free | 是（dry-run 除外） |

`list` 的项 id 有两种形态：内置 id（`user_temp`、`windows_temp`、`browser_cache`、`thumbnails`
…）与 Winapp2 规则 id（`winapp2:63b834b571af518e` 这种 16 位十六进制）。

实测（0.25.0，本机）：

```
--ai list   → 一条 JSON，items 数组 130+ 项，verbs ["list","scan","clean"]，version "0.25.0"
```

## 3. 退出码

| 码 | 含义 | 调用方该怎么办 |
|---|---|---|
| 0 | 全清（没有失败、没有跳过） | 记成功 |
| 2 | 参数错（动词错、开关位置错、开关不认识） | 修命令行，不要重试同一行 |
| 3 | 部分成功：有跳过（占用 / 拒绝访问 / 回收站满）或有错误 | 看 `done` 里的 `errors`/`skipped_*` 分栏，别当成「什么都没做」 |
| 4 | 整批都是系统级项 + 当前没提权 + 一件没清 | **提权后原批重跑**，不要换项重试 |

`4` 的判定写死在 `ai_clean_exit_code`：`admin_batch && !is_elevated() && items_cleaned == 0
&& bytes_freed == 0`。它出现时程序**在动任何目录之前**就退出了，系统目录没被碰过。

### 3.1 例外：`--rb-doctor` 用 2 表示「发现坏盘」

这个入口是体检，不是清理：它没有「全清 / 部分清」的概念。
`exit 2` 在这里的意思是**扫到了删不动的盘**（`broken > 0`），不是参数写错。
调用方看到 2 时先看首行是 `回收站体检：…` 还是 `unknown verb`，别一律当成命令行写错了。
（2026-12-25 复查时确认：这个撞码没有改，因为可能已有脚本按 2 判坏盘。）

### 3.2 例外：`--move-check` 永远 exit 0，结论只在 `.ok`

检查搬迁可行性不是清理动词，它答的是「能不能搬」这个问题本身。
所以 0.26.3 实测：源目录被 DENY 掉读权限时，它照样 `exit 0`，只在 JSON 里给
`{"event":"move-check","ok":false,"hint":"源目录读不动（拒绝访问。 (os error 5)）：…"}`。

调用方**必须读 `.ok`**，不能拿 `exit 0` 当「可以搬」。缺参仍是 `exit 2`。

## 4. NDJSON 事件

每行一个对象，字段按事件类型：

### `progress`（只有加 `--progress` 才有，约 250 ms 一行）

```
{"event":"progress","stage":"删除","frac":0.0,"done_items":15,"done_bytes":0,
 "items_per_sec":59.68,"estimating":true,"total_bytes":7369432,
 "total_is_lower_bound":true,"t_ms":256}
```

`total_is_lower_bound: true` 表示分母是预算内的估算，不是精确总量；进度条不该把它当 100%。

### `done`（每次 `clean` 结束必有，一行）

| 字段 | 含义 | 注意 |
|---|---|---|
| `freed_bytes` | 盘面实测释放 | **走回收站时必然接近 0**：文件搬进 `$R` 了，空间没释放。这是物理事实，不是失败 |
| `processable_bytes` | 成功处理的体积（搬进回收站也算） | 与 `freed_bytes` 互补，**不能相加** |
| `items_cleaned` | 成功处理的件数 | 判断「有没有干活」看这个，不要只看 `freed_bytes` |
| `channel` | `recycle` / `direct` / `mixed` | 按**实况**判定，不看配置：`mixed` 表示这批既有搬进回收站的、也有直接 unlink 的 |
| `recycled_items` | 其中经回收站搬走的件数 | 与 `items_cleaned` 一起推 `channel`；0 表示没走外壳回收 |
| `errors` | 通用失败件数 | 原因在 `%APPDATA%\wc.dyblog.online\logs\cleanup_*.json` 的 `reason` |
| `skipped_locked` / `skipped_denied` / `skipped_full` | 占用 / 拒绝访问 / 回收站满 | 有值时 `locked_owners` 会带上持有者 |
| `elapsed_ms` | 本次耗时 | |
| `exit_code` | 与进程退出码一致 | 方便只读 stdout 的调用方 |

实测两行（同一台机器，同一规则）：

```
# 回收站通道，3 件 1 MB，全成功
{"channel":"recycle","elapsed_ms":81,"errors":0,"event":"done","exit_code":0,
 "freed_bytes":0,"items_cleaned":3,"locked_owners":[],"processable_bytes":3145728,
 "skipped_denied":0,"skipped_full":0,"skipped_locked":0,"total_is_lower_bound":false}

# 参数错（开关位置不对）
{"error":"unknown verb: --dry-run"}
```

### `error`（参数错或提权不足）

提权不足时是 `{"event":"error","code":4,"reason":"elevation_required",...}`，进程随即 exit 4。

## 5. `scan` 的预算语义

```
--ai scan [--budget-ms N]
```

输出带 `budget_ms`、`budget_exhausted`、`confidence`、`basis`。预算内量不完时，`confidence`
降档、`basis` 说明是被预算截断而不是量完了。实测：400 ms 预算下 `user_temp` 报
174,708,660 B / 约 2,665 件，`budget_exhausted: true`。

调用方纪律：`budget_exhausted` 为真时，体积只能当**下限**用，不要拿去做「清完能腾出多少」的
承诺。

### 5.1 「direct 也可能没释放」——这台机器的实测事实

同一份 24 MB 文件，用同一个 `DeleteFileW` 在两处删，结果不同（2026-12-25 实测）：

| 位置 | 回收站 | 盘面 |
|---|---|---|
| `%LOCALAPPDATA%\Microsoft\Windows\Explorer\` | +25,166,004 B | **没释放** |
| `%TEMP%\` | 0 B | +24,969,216 B |

也就是说 `channel: "direct"` 只代表「调用的是 unlink，不是外壳回收 API」，**不代表物理释放**。
判据永远是 `freed_bytes`（盘面差）；`processable_bytes - freed_bytes` 约等于「躺在回收站里等
清空」的量。任何「清完能腾 N GB」的对外说法，都必须以 `freed_bytes` 为准。

## 6. 这次实测改掉的两处（0.25.1）

1. **重写 `path_is_network` 判定**：原来把 `\\?\C:\...`（verbatim 本地路径）当网络路径，
   导致默认回收站通道在整条路径上拒收——真跑 13 件全失败、`freed_bytes 0`、exit 3。
   修完同夹具 4/4 成功、exit 0。详见 `docs/CLEAN-DISK-20261224.md` 第 18 节。
2. **`done` 补 `processable_bytes` / `items_cleaned` / `channel` 三栏**：见第 4 节表格。

## 7. 没做的（别当已有）

- `scan` 不接受 `--json`，`clean` 的 `--dry-run` 之外没有「只报不进回收站」的模式。
- 没有 `--items all`；要清全部得自己从 `list` 取 id 拼。
- 没有 offset/分页：`list` 一次全量。
- **`--about` / `--disk` / `--custom` / `--move` / `--undo` / `--settings` / `--checkup` 是页切开关，不是 CLI 命令**：
  它们开窗、停在你指定的那页、**不会退出**。当 CLI 用会挂住，当成「取信息」会一无所获。
- **产品是单实例的**：已经有一个 Dustless 在跑时，第二个实例立刻 `exit 0`，
  只在带参数时打一行 `already running: … 本次请求（…）没有执行`（0.25.6 起），
  它不会把请求转给那个在跑的窗口。自动化跑页切入口前必须先清场：
  `Get-Process omnisweep-native | Stop-Process -Force`。
- **入口分层要记牢**：`--version` / `--ai *` / `--move-*` / `--update-check` 等在单实例检查**之前**处理；
  `--undo-test` / `--cleanlog-test` / 页切开关在**之后**。所以 GUI 一开，`--undo-test` 可能回
  `already running`（实测 0.25.8：`--ai list` 能出 JSON，`--undo-test` 被吞）。
  绕过办法：设环境变量 `OMNI_NO_SINGLE=1`（0.25.5 起就有，专供自检）。

重跑本文所有样例：

```powershell
$exe = 'D:\zz-bench-target\release\omnisweep-native.exe'
cmd /c "`"$exe`" --ai list > $env:TEMP\ai-list.log 2>&1"
cmd /c "`"$exe`" --ai scan --budget-ms 400 > $env:TEMP\ai-scan.log 2>&1"
cmd /c "`"$exe`" --ai clean --items thumbnails --dry-run > $env:TEMP\ai-dry.log 2>&1"
```
