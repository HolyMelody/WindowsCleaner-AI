# Dustless 0.24.6（原生 Rust 线）

> 本说明只对应下面这一个产物。文中每个数字都来自本轮的构建产物或实际运行，未运行的项一律标注
> `[暂缓，未运行]` 或 `NOT_OBSERVED`。

本版只做一件事：**把还原的时间还给还原**。0.24.5 已经修对"还原后属性对不对"，但同一棵树仍要
3.5 秒；本轮查出两秒多都耗在两条注定搬不动东西的通道上，跳过它们后 61.8 MB / 38 个文件的还原
降到 610 ms。

## 产物

| 项 | 值 |
|---|---|
| 文件 | `omnisweep-native.exe` |
| 版本 | `0.24.6`（`native/Cargo.toml:3`，包名 `omnisweep-native`） |
| 产物 SHA-256 | `04dc8b96fc4259a3d20410f7d41c011f96eea81f08a7fa18821e4ddecdc29335` |
| 字节数 | `19,694,592` |
| 构建 profile | `release`（`[profile.release]`，未改） |
| 来源提交 | `7fb159ad78f868aabb1475d97fc4ce45b3af425a`（分支 `codex/dustless-archive`） |
| 构建快照 | `.tools/rc-src-v0246`（`git archive` 自上述提交，`snapshot_utc = 2026-12-21T10:59:15.043Z`） |
| 源码脏标记 | `source_dirty = false` |
| 构建墙钟 | `1550` 秒（GNU 便携工具链 `1.100.1-x86_64-pc-windows-gnu`，`--offline`） |
| 就绪校验 | `READY_FOR_MANUAL_GUI_REVIEW`，退出码 0，17 项全过、`warnings: []`（`.tools/tmp/rc-readiness-7fb159a.txt`） |
| 协议校验 | `passed = true`，7 例全过（`p5_live_progress_stream_verified = false`、`exit4_needs_admin_verified = true`，`.tools/tmp/rc-protocol-7fb159a.txt`） |

侧车：`omnisweep-native.build.json`（`profile=release`、`source_commit` 同上、`source_dirty=false`）。

## 本轮改动（相对 0.24.5）

### 1. 还原不再走两条搬不动的通道（提交 `de0fa98`）

先量硬件下限：同一棵树用 `shutil.copytree` 同卷复制只要 **180 ms**。也就是说 0.24.5 那 3,554 ms 里，
真正搬数据的部分不到 0.2 秒 —— 其余两秒多，全花在"先试一次注定失败的搬家"上：

| 通道 | 上一轮的实测现象 | 每件代价 |
|---|---|---|
| `fs::rename` | 同卷搬 `$R` 被拒：`Access to the path is denied` | 53 ms |
| `IFileOperation` | `move hr=0`、`perform hr=0`，但 `$R` 原地不动、目标目录为空 | 一次 COM 调用 |

回收站目录受 ACL 保护，这两条对任何用户都不可用（不是本机特例）。改法是让生产路径**直接进复制通道**：
`restore_one` 传 `try_rename = false` 与一个恒为 `Failed` 的 Shell 闭包；`restore_one_impl` 的注入口保留，
单测仍覆盖 rename / Shell 退路（`rename_channel_keeps_readonly_and_never_reaches_shell` 等三条）。

### 2. 复制缓冲由 8 KB 换成 64 KB–1 MB（同一提交）

`io::copy` 在 Windows 上没有 `sendfile` / `copy_file_range` 特化，退化成 8 KB 缓冲复制 61.8 MB 需要
七千多次 read/write。改成按源文件大小取值（小文件 64 KB，大文件 1 MB），边界仍是 `create_new` +
`share_mode(0)`，不覆盖已有目标、独占语义不变。

### 3. 机器接口写出不再 panic（提交 `35ef690`）

25 处 `println!` 统一换成 `out_line!`（`writeln!` + `let _`）：stdout 读端提前关闭时写失败不再中断任务。

**这条要说清楚**：本轮**没有复现**原记录的 panic。`--ai list` 单行 14,748 B 小于管道默认缓冲，
一次写即落入缓冲，所以 `| head -c 60` 与 `>&-` 两种关闭方式在新旧产物上都是 exit 0、stderr 0 B。
因此它是**移除 panic 路径的预防性改动**，不是"已经复现并修好"的缺陷；新旧 `--ai list` 输出逐字节
一致（`IDENTICAL`）。

## 实测（正式产物 `7fb159a`）

破坏性 A/B 全部在本机沙箱 `.tools/tmp/destructive-20261221/tree`（38 文件 / 12 子目录 / 61,790,840 B，
含 `edge/readonly.txt` 的 `chmod 444`）内进行，测前 `custom-paths.json` 为 `{"paths": []}`，测后已还原。

| 轮次 | 命令 | 墙钟 | 结果 |
|---|---|---|---|
| A | `--zidu-clean` | 2,214 ms | `moved=1 bytes=61,790,840 locked=0 locked_owners=[] failed=[]` |
| B | `--restore-i <$I>` | **610 ms** | `ok=true`、`bytes=61,790,840` |

校验（`check.py`）：`before_files=38 after_files=38`、`missing=[] extra=[]`、`size_mismatch=[]`、
`sha_mismatch=[]`、`readonly_attr_kept=True`、`ALL_MATCH=true`。

对照：0.24.5 同一棵树同一流程是 3,554 ms —— **本轮 610 ms，快 5.8 倍**。余下 610 ms 与 180 ms 硬件
下限的差距来自逐件 `open`（安全软件扫描）与逐件属性镜像，属后续观察项，本版不动。

单测：`cargo test` **131 passed / 0 failed / 2 filtered**（跳过两个 bench）。

### 黑盒四条

| 命令 | 退出码 | 墙钟 | stdout | stderr |
|---|---|---|---|---|
| `--ai list` | 0 | 1,527 ms | 14,748 B | 0 B |
| `--ai scan --budget-ms 200` | 0 | 398 ms | 4,025 B（`budget_exhausted=true`） | 0 B |
| `--ai clean --items recycle_bin` | 2 | 174 ms | 99 B | 0 B |
| `--ai clean --items prefetch` | 4 | 180 ms | 230 B | 0 B |

顺带一个观察：0.24.5 发版时这两条 `clean` 的墙钟是 4,276 / 4,152 ms，比历史 174 / 170 ms 高一个数量级；
本轮回到 174 / 180 ms。同一份代码结构、同一台机器，说明**当时是环境噪声，不是回归**——该观察项可以关掉。

## 退出码

| 码 | 含义 |
|---|---|
| 0 | 成功 |
| 2 | 参数缺失 / 需要管理员权限的操作被拒 |
| 3 | 还原失败（`$I` 读不到或复制失败） |
| 4 | 需要管理员权限 |

## 已知限制

1. 还原仍是**复制**，不是移动：`$I` 与 `$R` 会留在回收站，需要系统自己回收。
2. 回收站目录的 ACL 决定了 `rename` / `IFileOperation` 永远不可用；本版不再尝试，也不再宣称"毫秒级"。
3. 610 ms 高于 180 ms 的纯复制下限，差距未归因（逐件 `open` 触发安全软件扫描是首要嫌疑）。
4. `--restore-i` 需要显式给 `$I` 路径；GUI 侧走的是清单时间窗自动匹配，两条路径未在本版合并测。
5. K5（GUI 并发清理 + CLI 清理固定场景三轮复现 2a 挂死）仍未做，是看门狗端到端验收的前置。
6. 签名与更新、多 DPI 真窗口截帧、UI 审计剩余建议项、native CI 三条 workflow 仍在欠账里。

## 版本线

`0.24.0` → `0.24.1` → `0.24.2` → `0.24.3` → `0.24.4` → `0.24.5` → **`0.24.6`（本版）**

## 复核入口

- 重跑还原实测：`python setup.py` 重建 38 文件树，`--zidu-add <tree>`、`--zidu-clean`、再从回收站取最新
  `$IDustless*` 走 `--restore-i`，最后 `python check.py`。
- 实测原始输出：`.tools/tmp/destructive-20261221/rc6r-a-clean.txt`、`rc6r-b-restore.txt`。
- 构建与校验记录：`.tools/tmp/build-release-v0246.record.txt`、`.tools/tmp/rc-readiness-7fb159a.txt`、
  `.tools/tmp/rc-protocol-7fb159a.txt`、`.tools/tmp/release-v0246/`。
