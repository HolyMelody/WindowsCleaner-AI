# 稳定性审计三项修复记录（2026-12-17）

基线：`v0.24.0`（`c0cb6d4`）之上，修复提交 `772dac44b0e2f0adbfaa42773a562cf579f8148d`。
对应审计：`docs/STABILITY-AUDIT-20261217.md`（下称「审计」）里的 O3（危险项未拦截）、索引 #1–#5（Mutex 毒化连锁）、O1/O2（`--budget-ms` 与截断不透明）。

验证产物：`release-fast` 快照构建（`.tools/rc-src`，marker = `772dac4`）→
`native/target/release-fast-gnu/release-fast/omnisweep-native.exe`，25,572,864 B，
sha256 `1c621117e34c35d322bac9ea643c7d497d01ce6ba95e4bddfd890cc8250b2715`（非发布产物，仅用于验证）。
原始输出：`.tools/tmp/audit-fix-run/`、`.tools/tmp/ai-protocol-772dac4.json`、`.tools/tmp/c-test-fix3.log`。

---

## 1. `--ai clean` 拒绝危险项（审计 O3）

**改动** `native/src/main.rs`（`--ai` 的 `clean` 分支，解析完 `--items` 之后、`--dry-run` 之前）：

```rust
let dangerous: Vec<String> = options.iter().copied()
    .filter(|option| option.danger()).map(option_id).collect();
if !dangerous.is_empty() {
    ai_argument_error(format!("refused: dangerous item requires interactive confirmation: {}", dangerous.join(",")));
}
```

- 覆盖 `is_dangerous()` 的四项：`recycle_bin`、`restore_points`、`hibernation`、`system_leftovers`；混合列表里带任一项即整条拒绝，`--dry-run` 也不放行（不给「预览」留擦边通道）。
- 依据：`clean.rs:87–96` 注释「不可自动执行、需要人当场确认的项：自动清理一律跳过」；GUI 快捷清理（`main.rs:480/502`）本来就以 `!o.danger()` 排除，只有 CLI 漏了。

| 命令 | exit | stdout（单行） |
|---|---|---|
| `--ai clean --items recycle_bin` | 2 | `{"error":"refused: dangerous item requires interactive confirmation: recycle_bin","event":"error"}` |
| `--ai clean --items recycle_bin --dry-run` | 2 | 同上（dry-run 不放行） |
| `--ai clean --items user_temp,restore_points --dry-run` | 2 | `…: restore_points`（只列危险项） |
| `--ai clean --items hibernation` | 2 | `…: hibernation` |

## 2. 整批系统级项 + 未提权：动手前先判 exit 4

**起因**：第 1 项修完后 `hibernation` 不再走到 exit 4（先被拒）。为给协议脚本另找 exit 4 的主体去实测时发现：非提权下 `--ai clean --items defender` 仍然删掉了 **77,824 B** 并以 exit 0 收尾（`{"elapsed_ms":70,"freed_bytes":77824,"exit_code":0,…}`）；此前审计 E 里 `prefetch` 也删掉 4,096 B。旧逻辑是「先真去删，删到 0 字节才说需要提权」，系统目录被动了半截，调用方还收不到提权信号。

**改动** `native/src/main.rs`（`clean` 分支，非 dry-run 路径执行 `clean::run` 之前）：

```rust
let admin_batch = options.iter().all(|option| option.needs_admin());
if admin_batch && !clean::is_elevated() {
    emit_json_line(json!({"event":"error","code":4,"reason":"elevation_required",
        "error":"整批项都是系统级目录、当前未提权，没有清理任何内容",
        "items": […],"elevated":false,"skipped_denied":0,"skipped_locked":0,"errors":0}));
    std::process::exit(4);
}
```

- 不再调用 `clean::run`，一个目录都不碰；原 `ai_clean_exit_code` 及其单测保留（纯函数）。
- 混合批（含用户级项，如 `user_temp,prefetch`）不走此闸门，行为不变（0/3）。
- 行为变化：`--ai clean --items prefetch` 非提权从「exit 0 且删 4 KB」变为「exit 4，零删除」；`system_logs` / `windows_temp` 等同理——调用方应先提权再整批重跑。

| 命令（非提权） | exit | stdout 关键字段 |
|---|---|---|
| `--ai clean --items prefetch` | **4** | `code:4, elevated:false, errors:0, items:["prefetch"], reason:"elevation_required"` |

## 3. Mutex 毒化连锁（审计索引 #1–#5）

- 8 个文件、**114 处** `.lock().unwrap()` → `.lock().unwrap_or_else(|e| e.into_inner())`（与 `index/mod.rs:118` 既有写法一致）：`rule_library.rs`（36 处，含 60 s expiry 定时器里的 `MEASURED_AT`/`OWNER_INDEX`）、`main.rs`（27）、`health/scan/mod.rs`（7）、`file_cleanup.rs`、`move_engine2/known_txn.rs`（13）、`product_check.rs`、`progress.rs`、`recycle_sink.rs`（7）。全仓 `.lock().unwrap()` 剩余 **0** 处。
- 审计 #3：`rule_library.rs` `on_zidu_cancel` 原来在持有 `RUN_PROGRESS` guard 期间调用 `p.cancel()`（外部代码）。改为先 `.clone()` 出 `Option<Arc<Progress>>` 释放锁，再调用 `p.cancel()`。

## 4. `--ai scan` 的 `--budget-ms` 成为总墙钟预算（审计 O1/O2）

**原状**：`for option in quick_options()` 每项各拿一份完整 `budget`，且 `Winapp2` 选项的规则挂载（解析 1.4 MB INI + 上千条根路径 `canonicalize`，静默机约 5.5 s）完全不受预算约束。`--budget-ms 200` 在静默机实测 **8,167 ms**（审计时负载机 26,319 ms）。

**改动**：

- `main.rs` `scan` 分支：整条 scan 共享一个 `deadline = started + budget`；每项取 `remaining = deadline − now`，`remaining == 0` 时直接跳过（不进目录、不挂规则库），该行 `bytes:0, truncated:true`。
- `clean.rs` 新增 `measure_within_report(option, budget) -> (u64, bool)`：返回「数字 + 是否完整」。规则挂载与目录遍历共用同一截止时刻；`RecycleBin` 走 `SHQueryRecycleBin`（只查不遍历）。
- `winapp2.rs` 新增 `append_file_rules_group_within(plan, group, deadline) -> (keys, complete)`：挂载循环里按截止时刻中断，没挂全即 `complete=false`（原 `append_file_rules_group` 签名不变）。
- 输出新增字段：逐项 `"truncated": bool`；顶层 `"elapsed_ms"`、`"budget_exhausted": bool`、`"truncated": bool`（任一项不完整即为 true）。

**实测**（同一台机、同一时段；新产物 = 上述 release-fast 快照，旧产物 = 已发布的 128592e release exe）：

| 命令 | 旧产物墙钟 | 新产物墙钟 | 新产物 `elapsed_ms` | 新产物 `budget_exhausted` | truncated 项数 |
|---|---|---|---|---|---|
| `--ai scan --budget-ms 200` | **8,167 ms**（审计时 26,319 ms） | **1,409 ms** | 201 | true | 20 / 20 |
| `--ai scan`（默认 400 ms） | — | 1,875 ms | 400 | true | 20 / 20 |
| `--ai scan --budget-ms 3000` | — | 4,257 ms | 3,014 | true | 18 / 20 |

- 墙钟 ≈ 进程启动（约 1.2 s，含 Slint 二进制初始化，与 `--ai` 无关的固定成本）+ 预算 + 收尾；`elapsed_ms` 只计 scan 本体，基本等于 `budget_ms`。
- 语义变化要说清：200 ms 总预算下 `total_bytes` 只有 16,869,448 B（旧产物 1,358,269,577 B 是每项各 200 ms 换来的 8.2 s 结果）；预算给大覆盖面才涨——3000 ms 时 `total_bytes = 3,780,380,473 B`，`user_temp`、`system_logs` 已完整（`truncated:false`）。
- 非提权下 `prefetch` 即使有预算也报 `bytes:0, truncated:true`：`%SystemRoot%\Prefetch` 当前用户不可枚举，属实测事实而非预算问题。

## 5. 验证

| 项 | 结果 | 证据 |
|---|---|---|
| `cargo check --offline`（工作树 772dac4） | EXIT=0，154 warnings（与改前同数） | `.tools/tmp/check-fix3.log` / `check-fix4.log` |
| `cargo test --offline -- --test-threads=1 --skip bench_delete_throughput --skip bench_scan_temp` | **124 passed; 0 failed**（旧 123 + 新增 1：零预算必得 `(0,false)` 与危险项清单锁定），35.61 s | `.tools/tmp/c-test-fix3.log` |
| `scripts/verify-ai-protocol.ps1`（更新后） | **7 / 7 通过**：`list`、`unknown_item`、`invalid_budget`、`misspelled_dryrun`、`progress_dry_run`、`clean_needs_admin`（`prefetch` → **exit 4**，`exit4_needs_admin_verified=true`）、新增 `dangerous_refused`（`recycle_bin` → exit 2） | `.tools/tmp/ai-protocol-772dac4.json` |
| 黑盒（新产物） | `list` exit 0；三条危险项命令均 exit 2；`prefetch` exit 4；三条 scan 均 exit 0 且字段齐全，stderr 全 0 字节 | `.tools/tmp/audit-fix-run/*` |

协议脚本的用例同步改了：`clean_needs_admin` 的主体 `hibernation` → `prefetch`（前者现在是 exit 2 拒绝，到不了 exit 4；后者在新产物上先闸门退出、零删除），并新增 `dangerous_refused`。

**未验证 / 如实说明**：

- 新产物是 `release-fast`，不是 `[profile.release]` 正式产物；正式 release 发布前仍需重编并按 `docs/RELEASE-NOTES-0.24.0.md` 流程重跑 readiness。
- Mutex 毒化路径没有构造真实 panic 注入来触发「毒化后继续工作」；结论依据代码替换与编译/单测。
- GUI 未在本轮重测（改动只触及 `--ai` 分支与锁的 panic 路径，未改 UI 代码）。
- 本轮实测期间为找 exit 4 主体，对本机执行过一次 `--ai clean --items defender`（旧 exe，非提权），真实删除 77,824 B 的 Defender 扫描历史；未做其他真实删除。

## 6. 回滚

```bash
git revert 772dac4    # 代码与协议脚本分开提交，可单独 revert 脚本提交
```

（`verify-ai-protocol.ps1` 的改动在紧随其后的独立提交里。）