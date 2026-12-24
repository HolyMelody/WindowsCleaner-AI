# Dustless 0.25.1 发版说明（2026-12-25 05:15）

产物：`D:\zz-bench-target\release\omnisweep-native.exe` · **19,816,960 B** · sha256
`28c31e4bfc593eaf39829660bc66d321a796cdcdcdbd39cce9253a4316f65a5a` · 构建 18 min 28 s
（release，`-j1`，`CARGO_INCREMENTAL=0`，MinGW 1.100.1，目标目录 D）。
账本 `omnisweep-native.build.json`：`source_commit 8f0360a9…b697`、`source_dirty false`、
`source_identity_scope before_build`。产物自检 `READY_FOR_MANUAL_GUI_REVIEW`，17/17 通过，
exit 0，0 warning；二进制内 marker 与 `--ai list` 均报 `0.25.1`。

一句话：**修掉一个会让「默认走回收站」在整条路径上全部拒收的判定 bug**。此前这台机器上
真跑清理，13 件缩略图缓存 13 件全失败、释放 0 B，退出码 3——报错藏在日志里，界面只显示
「跳过 N」。修完之后同一夹具 4/4 成功、退出码 0。

## 1. 修的是什么

`native/src/recycle.rs::path_is_network` 原来只看路径前两个字符是不是反斜杠：

```rust
if raw.starts_with(r"\\") { return true; }
```

而枚举出来的路径经 `canonicalize` 之后是 verbatim 形式 `\\?\C:\users\...`，**同样以两个
反斜杠开头**，于是每一条本地路径都被判成「网络路径没有可靠的本地回收站」，`send_to_bin`
直接返回 `Unsupported`。结果：一件都删不掉，而且不算「被占用」「拒绝访问」，落到通用
`errors` 里，用户看到的信息是「失败 13」而不是「为什么失败」。

现在的判定：

1. 先剥掉 verbatim 前缀 `\\?\`；
2. 剩下以 `\\`（UNC）或 `UNC\` 开头的才是网络；
3. 盘符类型（`GetDriveTypeW`）在剥掉前缀后的路径上取首段再问。

## 2. 真机前后对照（同一台机器、同一规则）

| 阶段 | 夹具 | 结果 |
|---|---|---|
| 修复前（0.25.0 release） | `%LOCALAPPDATA%\Microsoft\Windows\Explorer\thumbcache_*.db` 13 件（7.37 MB） | exit **3**，`errors: 13`，`freed_bytes: 0`，24 ms；日志 13 条 `reason: network paths have no guaranteed local recycle bin` |
| 对照 A（不经程序） | 同批文件 | `[IO.File]::Delete` 逐个成功；`Microsoft.VisualBasic` 走回收站 **11/11 成功** —— 文件本身既能删也能回收，问题在程序判定 |
| 修复后（0.25.1 dev） | 新建 4 件 1 MB | exit **0**，`errors: 0`，`items_cleaned: 4`，留下 0 件 |
| 修复后（0.25.1 dev，复跑） | 3 件 1 MB | exit 0，`processable_bytes: 3145728`，`items_cleaned: 3` |
| 修复后（0.25.1 dev，复跑） | 2 件 1 MB | exit 0，`processable_bytes: 2097152`，`items_cleaned: 2` |
| 修复后（**0.25.1 release**，发版产物本体） | 5 件 1 MB | exit 0，`errors: 0`，`items_cleaned: 5`，`processable_bytes: 5242880`，`channel: recycle`，存活 0 件 |

日志证据：`%APPDATA%\wc.dyblog.online\logs\cleanup_20261225_043254.json`（修复前 13 条
failed）与 `cleanup_20261225_045010.json`（修复后 4 条 `ok:true`、`channel:recycle`）。

## 3. 顺手补的记账口径（这版新增字段，向后兼容）

同一个现场暴露了第二个问题：走回收站时**盘面差是 0**（文件只是搬进 `$R`，没释放），
`--ai clean` 只报 `freed_bytes` 就等于告诉调用方「一件没清」。现在 `done` 事件拆成四栏：

| 字段 | 含义 |
|---|---|
| `freed_bytes` | 盘面实测释放（走回收站时必然接近 0，这是物理事实，不是失败） |
| `processable_bytes` | 成功处理的体积（搬进回收站也算） |
| `items_cleaned` | 成功处理的件数 |
| `channel` | `recycle` / `direct`，说明这批走了哪条通道 |

## 4. 门禁

| # | 项 | 口径 | 结果 |
|---|---|---|---|
| 1 | 单测 | `cargo test -j1`（MinGW，`CARGO_INCREMENTAL=0`，E 目标） | **139 passed / 0 failed / 1 ignored，4.29 s**，新增回归用例 `recycle::tests::verbatim_local_paths_are_not_network` |
| 2 | 真清理写路径 | `--ai clean --items thumbnails` 真跑 | 修复前 exit 3 / 0 B；修复后 exit 0 / 4+3+2 件全成功（本版首次把写路径记成 OBSERVED，范围仅回收站通道） |
| 3 | 复制吞吐 | 维持 0.25.0 结论（默认 728 件/秒，门槛 690） | 未重测（本轮未改复制路径） |

## 5. 已知未修（写在这里，不藏）

- **direct 通道（`fast_cache` 开启时的永久删除）本轮未真跑对照**，只跑了默认回收站通道。
  下一轮用同一夹具把 direct 也跑一遍，才算两条通道都有实测。
- **回收站清空**需要管理员（非提权下 `SHEmptyRecycleBinW` 返 S_OK 但一件不删，见
  `docs/CLEAN-DISK-20261224.md` 第 12 节），所以「搬进回收站 → 真释放」这最后一段仍无实测。
- GUI 复制路径（`--copy` 界面）尚未接 `skip_sink`，宽容模式下「跳过 N 件」仍会计成
  N 处不一致（0.25.0 起一直挂在这里）。

## 6. 反驳位（留给下一个人打我）

1. 「139 passed」只是单测，不能证明回收站在**每一个** Windows 版本上都拿得到 `$R` 配额与
   ACL——我只在这台 Win10 22H2 上验过。
2. 用 `thumbcache_*.db` 做夹具是因为它同时具备「规则命中」「小体积」「可重造」三个条件；
   大文件、长路径、跨卷这三种情况本轮都没覆盖。
3. `processable_bytes` 与 `freed_bytes` 并列，容易被读成「两次记账」，需要 README 里说清
   两者是互补关系而不是相加关系——这条我还没写进 README。
