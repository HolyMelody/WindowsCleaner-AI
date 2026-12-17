# Dustless 0.24.0 稳定性只读审计（CLI 黑盒 · panic 面 · 协议脚本覆盖）

日期：2026-12-17　分支 `codex/dustless-archive`　工作树 HEAD：`b01fd07`

被审产物（不改、不重建）：

| 项 | 值 |
|---|---|
| 路径 | `native/target/release-gnu/release/omnisweep-native.exe` |
| SHA-256 | `56babab34789e6961e5085e7979b6d730942dcd2dd7e4b0f2d764ad787b0fe1c` |
| 字节数 | 19,667,968 |
| mtime | 2026-12-17 09:54:13 +08:00 |
| 侧车 `source_commit` | `67b01fac892cc6a49225df7d07ea83412d00fe05`（`source_dirty: false`，快照 `.tools/rc-src-v0240`） |

> 该 exe 来源是 `67b01fa`，不是当前 HEAD `b01fd07`，也不是最终构建的 `c93b774`。以下所有黑盒数字、行号均属 `67b01fa`：源码取 `git archive 67b01fa native/src` 解到 `.tools/tmp/stability-audit-20261217/src67b/`，不读工作树（发布代理正在改 `main.rs` / `design_preview.rs` / `home.slint`）。全程只读：未改 `.rs` / `.slint`、未跑 `cargo`、未改 `scripts/`、未改 `docs/RELEASE-NOTES-0.24.0.md`。
>
> 原始输出（gitignore 内）：`.tools/tmp/stability-audit-20261217/*.out|*.err`、`panic-scan.txt` 同目录 `scan.awk`、`src67b/`。

---

## 1. CLI 黑盒 6 条

执行环境：本机 Windows，PowerShell 7.6.4 会话 `IsInRole(Administrator) = False`（非提权）；每条经 Git Bash 5.3 `timeout 60` 运行、`$?` 取真实 exit code，stdout/stderr 落盘到 `.tools/tmp/stability-audit-20261217/`。

| # | 命令原文 | exit | 耗时 | stdout 关键字段 | 判定 |
|---|---|---|---|---|---|
| A | `omnisweep-native.exe --ai list` | 0 | 9085 ms | 单行 JSON，14060 B；键 `tool` / `version` / `verbs` / `items`；`items` 共 140 项，每项字段 `id` / `label` / `danger` / `permanent`（**无 `needs_admin` 字段**）；前 5 个 id：`recycle_bin`、`prefetch`、`user_temp`、`windows_temp`、`system_logs` | PASS |
| B | `--ai scan --budget-ms 200` | 0 | **26319 ms** | 单行 `{"budget_ms":200,"event":"scan","items":[…],"total_bytes":…}`；`prefetch` 项 `bytes:0, est_files:0, confidence:"low", basis:"3.1 ms/件（逐件进回收站，4000 件实测中位）"`；`user_temp` 项 `bytes:3523579, est_files:53, predicted_ms:164` | PASS（形状）；耗时见 O2 |
| C | `--ai clean --items user_temp --dry-run` | 0 | 8655 ms | 单行 `{"event":"dry-run","items":[{"id":"user_temp","would_free":41906320}]}`（71 B），不落地 | PASS；与 B 同项差 12 倍，见 O1 |
| D1 | `--ai bogus` | 2 | 7976 ms | `{"error":"unknown verb: bogus","event":"error"}`，stderr 0 B | PASS |
| D2 | `--ai scan --budget-ms 0` | 2 | 8298 ms | `{"error":"--budget-ms must be greater than zero","event":"error"}`，stderr 0 B | PASS |
| D3 | `--ai clean --items not_a_real_item --dry-run` | 2 | 11682 ms | `{"error":"unknown item: not_a_real_item","event":"error"}`，stderr 0 B | PASS |
| D4 | `--ai clean` | 2 | 23140 ms | `{"error":"missing --items","event":"error"}`，stderr 0 B | PASS |
| E | `--ai clean --items prefetch`（非提权） | **0** | 54 ms（stdout `elapsed_ms:54`） | `{"elapsed_ms":54,"errors":0,"event":"done","exit_code":0,"freed_bytes":4096,…}`——**真删了 4096 B** | 不适用 exit 4（见下） |
| E2 | `--ai clean --items hibernation`（非提权） | **4** | 5766 ms | 单行 `{"code":4,"elevated":false,"error":"整批项都是系统级目录、当前未提权，没有清理任何内容","errors":1,"event":"error","items":["hibernation"],"reason":"elevation_required","skipped_denied":0,"skipped_locked":0}`，stderr 0 B | **PASS** |
| F1 | `--ai list --json` | 2 | 2154 ms | `{"error":"unexpected argument for list: --json","event":"error"}` | PASS（见 F 结论） |

补充（不计入 6 条）：`--ai clean --items software_distribution --dry-run` → exit 0，33646 ms，`{"event":"dry-run","items":[{"id":"software_distribution","would_free":0}]}`；`--ai clean --items hibernation,prefetch` 之类的「部分成功仍走 3」**NOT RUN**（需再触发真实删除，未执行）。

逐条说明：

- **第 1 条 `--ai list`**：exit 0，单行 JSON 而非多行 NDJSON；`items` 140 项，字段 `id`/`label`/`danger`/`permanent`；`recycle_bin` 标 `danger:true, permanent:true`。
- **第 2 条 `--ai scan --budget-ms 200`**：exit 0，只读；`budget_ms:200` 但墙钟 **26319 ms**（catalog 加载 + 多项各自的预期耗时累加，不是总墙钟上限，见 O2）。`prefetch` 在 200 ms 预算下 `bytes:0, est_files:0`，`user_temp` 只数到 53 件 / 3,523,579 B。
- **第 3 条 dry-run**：exit 0，不落地；同一 `user_temp` 在 B（200 ms）为 3.5 MB、在 C（默认预算）为 41.9 MB（`would_free:41906320`），差约 12 倍——预算截断让 scan 估算静默偏小（O1）。
- **第 4 条 非法参数**：D1/D2/D3/D4 全部 exit 2、stdout 仅一行 `{"error":…,"event":"error"}`、stderr 0 字节；耗时 8–23 s（启动 + catalog 加载的固定成本，见 O2）。
- **第 5 条 非提权 exit 4**：当前会话非提权（`IsInRole(Administrator)=False`）。先前设想用 `--ai clean --items prefetch` 触发 exit 4，实测 **exit 0 且真实删除 4096 B**：`prefetch` 在 `CleanOption::needs_admin()`（`clean.rs:69–85`）里，但该目录里有普通用户可删的 4 KB 文件，触发「清了东西」→ 不满足 `nothing_done`（`main.rs` `ai_clean_exit_code`：仅当 `admin_batch && !is_elevated() && items_cleaned==0 && bytes_freed==0` 才返回 4）。改用 `hibernation`（`clean.rs:88–96` dangerous、`needs_admin`；非提权下 `powercfg /h off` 只会失败报错，不改系统）→ **exit 4**，`code:4, reason:"elevation_required", elevated:false, items:["hibernation"], errors:1`。注意：
  - 输出里的字段名是 `reason:"elevation_required"`，**不是**字面 `needs_admin`；`needs_admin` 只是代码属性 `CleanOption::needs_admin()`；
  - `errors:1` 仍被 exit 4 短路（4 的判定先于 errors→3）；
  - 与 `docs/RELEASE-NOTES-0.24.0.md` §4 的 JSON 样例形状一致（`event/code/reason/items/elevated`）。
- **第 6 条 `ctx=bin|perm` 与 `--json`**：
  - `--json`：`validate_ai_arguments`（`main.rs:1598` 起）对每个 verb 只放行白名单旗标，`--ai list --json` → exit 2 `unexpected argument for list: --json`。所有 `--ai` 命令**不带** `--json` 也输出单行 JSON（每行一个对象）。
  - `ctx`：所有黑盒输出 `.out` 里 `grep ctx` **0 命中**；`67b01fa` 的 `main.rs` 无 `ctx` 字段。`ctx=bin|perm` 出自 `--bench-disk` 的上下文探针（`native/src/bench_disk.rs:18` / `:46` / `:62`，`println!("context ctx={ctx} …")` 与 NDJSON 首字段）以及 `docs/CLEANUP-SPEED.md:802–804` 的删除上下文标签（"逐条标签见各 NDJSON 首字段"，指 bench 探针 NDJSON，不是 `--ai`）。**文档没有把 `ctx` 写成 `--ai` 的输出**；`--ai` 不是 `ctx=bin|perm` 口径，也没有 `--json` 旗标。判定：与文档一致 PASS。

---

## 2. `unwrap()/expect()/panic!` 快扫（`67b01fa`，非测试代码）

方法：`git archive 67b01fa native/src` → `scan.awk` 逐文件以第一个 `#[cfg(test)]` 行号截断，只计其前的行；模式 `\.unwrap\(\)|\.expect\(|panic!\(|unreachable!\(|todo!\(|unimplemented!\(`，另单列固定下标 `\[[0-9]+\]`。原始命中：`panic-scan.txt`（同目录另有 `/tmp` 中间文件，未入库）。

- **全量（含测试）312 处**：`undo.rs` 50、`rule_library.rs` 39、`move_engine2/known_txn.rs` 35、`file_cleanup.rs` 35、`main.rs` 31、`health/fix.rs` 24、`move_engine.rs` 18、`bench_disk.rs` 16、`move_engine2/mod.rs` 10、`product_check.rs` 8、`health/scan/mod.rs` 7、`recycle.rs`/`disk.rs` 各 5、`scan.rs`/`index/walk.rs`/`gauge.rs`/`custom_paths.rs` 各 4、`recycle_sink.rs`/`progress.rs`/`clean.rs` 各 3、`move_engine2/purge.rs` 2、`index/mod.rs`/`health/lnk.rs` 各 1。
- **非测试 73 处**：`rule_library.rs` 38（全部 `.lock().unwrap()`）、`bench_disk.rs` 16（`expect`/`unwrap`，无 `#[cfg(test)]` 截断，开发者探针）、`health/scan/mod.rs` 7（`.lock().unwrap()`）、`scan.rs` 4（`try_into().unwrap()`）、`main.rs` 4（`.lock().unwrap()`）、`move_engine.rs` 2、`undo.rs` 1、`index/mod.rs` 1。其余文件非测试为 0。
- **固定下标/切片非测试 81 处**（`scan.awk` 的 `idx`）：逐条目检，未发现可被外部数据直接越界的点（见 Top 10 末条）。

### Top 10（按「在后台线程 / 用户输入路径上是否可触发」排序）

| # | 位置（67b01fa） | 现状 | 能否触发 / 判断 |
|---|---|---|---|
| 1 | `rule_library.rs:113,132,325,329,337,241,242,265,272,284,475,558,587,654,676,677,897,898` 等 38 处 `.lock().unwrap()` | 全局 `Mutex`（`zidu_rule_sizes` / `zidu_sizes` / `zidu_tools_state` / `MEASUREMENT_GATE` / `RUN_PROGRESS` / `SCAN_NOTE` / `OWNER_INDEX` / `MEASURED_AT`）一律 `.lock().unwrap()` | **最高风险**：后台测量线程（`main.rs:1074` 起，`catch_unwind` 包着）与 UI 刷新/点击回调都走这些锁；`catch_unwind` 只救首次 panic，Mutex 一旦被持锁 panic 毒化，之后 UI 线程所有 `.lock().unwrap()` **连锁 panic**。建议统一 `unwrap_or_else(\|e\| e.into_inner())`（`index/mod.rs:118` 已是此写法） |
| 2 | `rule_library.rs:661,670,677`（`measurement_is_fresh` / `refresh`） | `MEASURED_AT.lock().unwrap()`、`OWNER_INDEX.lock().unwrap()` | 调用点是 **60 秒 expiry 定时器**（`rule_library.rs:456–466`）和每次 `refresh`；slint 定时器回调无 `catch_unwind` 兜底，毒化后果最重。同 #1 修复 |
| 3 | `rule_library.rs:449`（`on_zidu_cancel`） | `RUN_PROGRESS.lock().unwrap()` 的 guard 跨 `p.cancel()` 用户代码 | 用户点「停止」路径；guard 持有期间调用外部闭包，若其 panic 即毒化。先 clone 出 `Arc` 再释放 guard，或 `into_inner` |
| 4 | `main.rs:1085`（后台测量线程 `zidu_scan`） | `zidu_sizes().lock().unwrap()` 持有期间遍历 `report.items` 并 `list.iter().find` | 在 `catch_unwind` 里但毒化会留给 UI 的 `rule_library.rs:898`；同 #1 |
| 5 | `main.rs:1062,1064,1255`（`on_zidu_scan` 点击回调 / 清理完成回调 / 工作线程） | `zidu_rule_sizes()`、`zidu_sizes()`、`zidu_tools_state()` `.lock().unwrap()` | 用户点击「扫描」或清理结束回调；毒化后即 panic。同 #1 |
| 6 | `health/scan/mod.rs:56,57,62,63,75,76,130` | `P_START.lock().unwrap()`、`P_PHASE_AT.lock().unwrap()`；`progress_text()` 被 UI 每 250 ms 轮询 | **低**：两把锁只在单条赋值语句内持锁，不存在跨用户代码持锁，实际无法毒化；只是形式未走 `into_inner` |
| 7 | `bench_disk.rs:67,72,73` | `CONTEXT.get().expect("先跑上下文探针")`、`value.as_object().cloned().expect("NDJSON 记录应为对象")` | 仅 `--bench-disk` / `--bench-tax` 探针路径，命令行可达但属开发者工具；跳过 ctx 探针直接进子阶段会 panic（进程以 Rust panic 退出码而非干净错误退出） |
| 8 | `bench_disk.rs:621,635,700,783,978,999,1175,1185,1262,1272,1343,1363` | `Sink::new(&out).expect("写不了 NDJSON")`、`create_dir(...).expect`、`build_flat/build_big(...).expect` | 同属 `--bench-disk` 探针：输出路径不可写 / 建夹具失败即 panic，不是 `Result` 错误 |
| 9 | `scan.rs:186–201` | `u32::from_le_bytes(bytes[off + OFF_.. .. off + OFF_.. + 4].try_into().unwrap())` 四处 + `u64` 一处；后有 `unsafe from_raw_parts` | **按当前不变量不可触发**：`while off + OFF_NAME(104) <= used` 保证所有切片（最大到 `off+68`）落在 `[0, used)`；`used = iosb.information.min(buf.len()*2)`；`name_len` 也有 `off + 104 + name_len <= used && name_len >= 2` 守卫；定长切片 `try_into` 不可能失败。属「外部内核缓冲 + unsafe」高风险形状、已被守卫，硬化可改 `get(..)` + `?` |
| 10 | `move_engine.rs:820,827`；`undo.rs:372`；`index/mod.rs:120` | `target.clone().unwrap()`；`moved.into_iter().next().unwrap()`；`g.as_mut().unwrap()` | 三处均由相邻判据保证：`target_exists = target.as_ref().is_some_and(…)` 为真才走 `unwrap`；`moved.len()==1` 分支；前一行刚 `*g = Some(HashMap::new())`。不可触发 |

固定下标/切片抽样（非测试 81 处）逐条判定均为受守卫或定长：`health/scan/browser.rs:274,723` 在 `locks.is_empty()` 的 `else` 分支内；`health/fix.rs:558–617` 先校验 `parts.len() != 3 / != 2`；`recycle.rs:101–104` 先 `from.len() >= 3`、`:149` 先 `stem.len() == 4`；`health/scan/apps.rs:607` 先 `fields.len() < 2 || …` 短路；`index/mft.rs:739–747` 先 `usa_off + usa_count*2 > rec_size` 返回且 `at+2 > rec_size` break；`gauge.rs:132` 形参 `[(f32,f32); 4]`；`winapp2.rs:282–286` DP 维度 `n+1`×`p+1`；`tray.rs:498` 常量 `ICO`；`progress.rs:329` `windows(2)`；`health/util.rs:347` 定长 `out` 缓冲且 `ok != 0` 才读；`health/util.rs:789` 局部 `[0u8; 6]`；`clean.rs:982–983`、`disk.rs:158`、`file_cleanup.rs:888–891,1174` 均先 `len()` 判断。**未发现索引越界风险点。**

---

## 3. `scripts/verify-ai-protocol.ps1` 覆盖评审（只读，未改）

脚本在 `67b01fa` 与 HEAD `b01fd07` 完全相同（`git diff 67b01fa HEAD -- scripts/verify-ai-protocol.ps1` 为空）。

### 3.1 阻断缺陷（先于覆盖结论）

**第 94 行把 `list` 与 `unknown_item` 两个 `Invoke-ProtocolCase` 写在同一个物理行且无语句分隔符**：PowerShell 把整行解析成 1 条调用（AST：19 个 CommandElements，`unknown_item` 的所有参数成为 `list` 调用的位置参数），脚本全部调用点只有 5 个（94、95、98、99、113）。用现成 exe 实跑（`-OutPath .tools/tmp/stability-audit-20261217/proto-run-check.json`）：

```
verify-ai-protocol.ps1: Cannot bind parameter because parameter 'Name' is specified more than once. …
exit = 1，report 未生成
```

即：**脚本当前跑不起来，产不出 `__PROTOCOL__` 报告；`clean_needs_admin`（113 行）永远到不了。** 修复归发布代理：94 行在 `-ExpectedEvent 'list'` 与第二个 `Invoke-ProtocolCase` 之间断行（或加 `;`）。

### 3.2 5 个调用点实际覆盖

| 用例 | 参数 | 期望 | 备注 |
|---|---|---|---|
| `list` | `--ai list` | exit 0，单行 JSON，`tool == 'dustless'`，`items != null` | 实际因 94 行与 `unknown_item` 粘连而失败 |
| `unknown_item` | `--ai clean --items __invalid_item__ --dry-run` | exit 2，单行 `event=error` | 被 94 行吞掉，未作为独立用例执行 |
| `invalid_budget` | `--ai clean --items user_temp --dry-run --budget-ms not-a-number` | exit 2，单行 `event=error` | 合法 |
| `misspelled_dryrun` | `--ai clean --items user_temp --dry-run --dryrun` | exit 2，单行 `event=error` | 合法（防旧 exe 静默忽略未知旗标） |
| `progress_dry_run` | `--ai clean --items user_temp --progress --dry-run` | exit 0，单行 `event=dry-run` | 只验预览形状；报告自认 `p5_live_progress_stream_verified=false` |
| `clean_needs_admin`（条件） | `--ai clean --items software_distribution` | exit 4，单行 `event=error` 且 `code=4` | 仅非提权跑；提权时进 `skipped_cases`（`skip_reason=elevated_shell`） |

校验维度：`ExitCode == ExpectedExitCode`、每行均可 `ConvertFrom-Json`、解析后恰 1 条、`event` 名（或 `list` 的 `tool/items`、`error` 的 `code`）。不校验键集/类型、不校验 stderr 为空、**无超时**（`Start-Process -Wait` 无上限）。

### 3.3 缺口清单（未覆盖）

1. `--ai scan` 一条都没有（最慢路径，实测 200 ms 预算跑 26.3 s；也是挂起风险最高的路径）。
2. `--ai clean` 缺 `--items`（实测 D4：exit 2，`missing --items`）。
3. 未知 verb（`--ai bogus`，实测 D1：exit 2）。
4. 非法 `--budget-ms` 数值 `0` / 负数（实测 D2：`--budget-ms must be greater than zero`）；只覆盖了非数字 `not-a-number`（且挂在 `clean` 上，不在 `scan` 上）。
5. `validate_ai_arguments` 其余分支：`--budget-ms` 给 `list`、`--items` 给 `scan`、重复旗标（`--items a --items b`）、值以 `-` 开头（"requires a value"）、`--ai` 不在 `args[1]`。
6. `--json` 旗标被拒（实测 F1：`--ai list --json` → exit 2 `unexpected argument for list: --json`）。
7. 退出码 3（部分失败 / `skipped_locked` / `skipped_denied` / `errors` 非空 / 记录写失败）——完全无覆盖。
8. 退出码 4 的反例分界：`admin_batch` 但确实清了 ≥1 字节时应为 0/3 而非 4（"部分成功仍然走 3"）。实测 `--ai clean --items prefetch`（`needs_admin()` 但非提权可删 4096 B）→ exit 0，正是这个分界；脚本未覆盖。
9. 退出码 4 的正例只选了 `software_distribution`：其 dry-run 实测 `would_free:0`（33.6 s），逻辑上应走 4，但**本次未直接跑它的真实 clean**（exit 4 由 `hibernation` 实测确认）；该项若某天用户在 `Download` 有可写残留，会退化成 0/3。
10. 真实成功清理路径（exit 0，`event=done` + `freed_bytes/errors/elapsed_ms`）无覆盖——设计上不做真实删除可以理解，但应显式记为 NOT_OBSERVED，而不是留白。
11. `--progress` 实时进度事件流（脚本 note 已承认 `p5_live_progress_stream_verified=false`；只有 dry-run 预览）。
12. `dry-run` 的 `would_free` 语义（只查 `event=dry-run`；0 与 >0 都算过；实测 B 与 C 同项 3.5 MB vs 41.9 MB，脚本无法发现预算截断偏差）。
13. 多值 `--items a,b` 逗号列表、重复项/大小写。
14. stderr 必须为空（8 条命令实测全 0 字节，但脚本只记录不判定）。
15. 输出 schema 稳定性（`tool`、`version`、`verbs`、键集与类型；`list` 只验 `tool` 与 `items` 非 null）。
16. 超时保护（`Start-Process -Wait` 无上限；应带 60 s 上限并记 FAIL）。

---

## 4. `docs/RELEASE-NOTES-0.24.0.md` 数字核对（只报告，不改它）

该文件为未跟踪草稿（`?? docs/RELEASE-NOTES-0.24.0.md`），含 13 处未填占位符：`__SHA256__`、`__BYTES__`、`__COMMIT__`、`__ELAPSED__`、`__READINESS__`、`__HOVER__`、`__PRESS__`、`__SELECTED__`、`__CLAMP__`、`__PROBE__`、`__MINSHOT__`、`__PROTOCOL__`、`__SHORTSHA__`。

| 项 | RELEASE-NOTES 写法 | 对照（HEAD `b01fd07` / `b01fd07` 文档） | 结论 |
|---|---|---|---|
| §3 盘径约束 | `min(378px, min(height*0.45, max(140px, height-374px)))`（来自 `5166674`） | `native/ui/home.slint:59`：`min(378px, min(root.height * 0.45, max(140px, root.height - 386px)))`，`:57` 注释「合计 386px」（`b6dcbe6` 改为 386） | **不一致**：按 HEAD 应为 `height-386px` |
| §4 exit 4 口径 | 整批 `needs_admin` + 未提权 + 一字节未清 → exit 4；部分成功仍走 3 | 实测 E2 `hibernation` → exit 4 + `reason:elevation_required` + `code:4` + `elevated:false`；「部分成功仍走 3」**NOT_RUN** | 正例一致；3 的分界未验证 |
| §4 协议用例 | 「`scripts/verify-ai-protocol.ps1` 新增 `clean_needs_admin`，本轮报告 `__PROTOCOL__`」 | 用例存在（113 行），但脚本因 94 行绑定错误无法运行（3.1），报告无法产出 | **待修**：先修 94 行才能得到 `__PROTOCOL__` |
| §测试 | 123 passed / 0 failed / 0 ignored / 2 filtered | 与 `67b01fa` 提交信息一致 | 一致（未复跑 cargo，归发布代理） |
| §「本轮修复」列表 | 只列 home.slint 悬停/按下/焦点、最小尺寸 960×620、莲台 `height-374px`、exit 4 | `b01fd07` / `578d3c7` / `f926e35` 的 UI 审查修复：`ink-3 #74757B→#6A6B72`（on paper 4.22→4.87）、47 处 ink-4 文字→ink-3、9.5→10.5px、accent-2 风险小字 2 处→accent、S1 左栏 960×620 裁「关于」、Z1–Z4 规则页、ST1 设置页滚动、D1 disk busy 悬停 | **缺项**：release notes 未提及任何 UI 审查修复；若最终产物含 `f926e35` 之后的提交，此节与 HEAD 不一致（只报告） |
| 跨文档（UI-AUDIT 第 4 行） | — | `docs/UI-AUDIT-20261217.md:4` 写改前抓帧 exe「对应 `4fb06e7`」；同一 exe 的侧车 `source_commit = 67b01fa…`，sha256 `56babab3…` 一致 | 建议订正为 `67b01fa`（只报告，本轮不改 UI-AUDIT） |
| §1 像素差数字 | 选中丙 `meanAbsDiff=13.61`、`changedPixels=3993 (99.8%)` | `b01fd07` 范围明确排除 `home.slint`（`UI-AUDIT:9`），无对应数字可比 | 不在本次可核对范围（不判对错） |

---

## 5. 非 panic 稳定性观察（只报告）

- **O1 预算截断导致估算静默偏小**：`--ai scan --budget-ms 200` 对 `user_temp` 报 `bytes:3523579, est_files:53`；同项 `--ai clean --items user_temp --dry-run`（默认预算）报 `would_free:41906320`。同项差约 12 倍，且输出无「预算已截断/下界」标记。建议 scan 项加 `truncated:true` 或按项固定最小预算，或在 `total_bytes` 旁标注 `budget_exhausted`。
- **O2 `--budget-ms` 不是总墙钟上限**：`scan --budget-ms 200` 实测墙钟 26319 ms；`--ai list` 9085 ms；`--ai clean` 缺参 23140 ms；`--ai clean … --dry-run` 8655–33646 ms。CLI 调用方若按 `budget_ms` 设超时会误杀；`verify-ai-protocol.ps1` 无超时保护（3.2）。
- **O3（高危，只报告）`--ai clean` 未强制跳过 `is_dangerous()` 项**：`clean.rs:88–96` 注释写「不可自动执行、需要人当场确认的项：自动清理一律跳过」，`is_dangerous()` 含 `RestorePoints | Hibernation | RecycleBin | SystemLeftovers`；但 `run_clean_options_with`（`clean.rs:615` 起，691–693 行直接调 `clean_restore_points()` / `disable_hibernation()` / 清空回收站）**没有**按 `is_dangerous()` 过滤，`is_dangerous` 只用于 `--ai list` 的 `danger` 字段。结果：`--ai clean --items recycle_bin`（或 `restore_points` / `system_leftovers`）在无确认下即可执行；`recycle_bin` 在 `--ai list` 里标 `danger:true, permanent:true`。`--ai clean --items` 是命令行用户输入路径，且 `verify-ai-protocol.ps1` 也未覆盖危险项拒绝用例。建议：在 `--ai clean` 的 verb 分发处对 `is_dangerous()` 项返回 exit 2（如 `refused: dangerous item requires interactive confirmation`）。
- **O4 `needs_admin` 是整批判定属性，不是逐项必然失败**：`prefetch` 属 `needs_admin()`，但非提权下 `--ai clean --items prefetch` 实测 exit 0 且真删 4096 B（普通用户可删的一个 Prefetch 文件）。release notes §4 的「整批 + 一字节未清」措辞与此一致；但测试/文档不应把 `prefetch` 当作 exit 4 的测试项。

---

## 6. 复现命令

```bash
cd /e/My_New/Dustless
EXE=./native/target/release-gnu/release/omnisweep-native.exe      # sha256 56babab3…，67b01fa
D=.tools/tmp/stability-audit-20261217
sha256sum $EXE
cat native/target/release-gnu/release/omnisweep-native.build.json | grep source_commit

# 6 条黑盒（每条 60 s 超时，stdout/stderr 落盘，$? 为真实 exit code）
timeout 60 $EXE --ai list                                               > $D/A-list.out 2> $D/A-list.err; echo $?
timeout 60 $EXE --ai scan --budget-ms 200                               > $D/B-scan.out 2> $D/B-scan.err; echo $?
timeout 60 $EXE --ai clean --items user_temp --dry-run                  > $D/C-dryrun.out 2> $D/C-dryrun.err; echo $?
timeout 60 $EXE --ai bogus                                              > $D/D1-bogus.out 2> $D/D1-bogus.err; echo $?
timeout 60 $EXE --ai scan --budget-ms 0                                 > $D/D2-budget0.out 2> $D/D2-budget0.err; echo $?
timeout 60 $EXE --ai clean --items not_a_real_item --dry-run            > $D/D3-unknownitem.out 2> $D/D3-unknownitem.err; echo $?
timeout 60 $EXE --ai clean                                              > $D/D4-noitems.out 2> $D/D4-noitems.err; echo $?
timeout 60 $EXE --ai clean --items hibernation                          > $D/E2-admin-hibernation.out 2> $D/E2-admin-hibernation.err; echo $?   # 4
timeout 60 $EXE --ai clean --items prefetch                             > $D/E-admin.out 2> $D/E-admin.err; echo $?                          # 0，已删 4096 B
timeout 60 $EXE --ai list --json                                        > $D/F1-json.out 2> $D/F1-json.err; echo $?                          # 2
timeout 60 $EXE --ai clean --items software_distribution --dry-run      > $D/E-softdist-dryrun.out 2> $D/E-softdist-dryrun.err; echo $?     # 0，would_free:0
grep -l ctx $D/*.out ; echo "(应为空)"

# panic 面（源码基准 67b01fa，不读工作树）
git archive 67b01fa native/src | tar -x -C $D/src67b
find $D/src67b -name '*.rs' | sort | xargs awk -f $D/scan.awk > $D/panic-scan.txt

# 协议脚本（只读评审：解析 + 实跑一次，报告落 $D，不进 .tools/tmp 之外）
pwsh -NoProfile -File scripts/verify-ai-protocol.ps1 -ExePath "$(cygpath -w "$EXE")" -OutPath "$(cygpath -w "$D/proto-run-check.json")"
```