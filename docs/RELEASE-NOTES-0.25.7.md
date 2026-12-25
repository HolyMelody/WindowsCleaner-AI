# 0.25.7 —— 「清理了能还原」这条从空壳变成真的

日期 2026-12-25。承接用户一句直问：「清理了能还原这件事是个空壳。那现在呢？」

## 1. 空壳是怎么来的（复现 + 根因）

复现（release 0.25.5，2026-12-25 14:35）：

```
D:\zz-bench\zz-undo 里放 5 个 1 MB 文件
& exe --cleanlog-test D:\zz-bench\zz-undo
  → 目录真没了，日志 freed=5242880 items=1
& exe --undo-test
  → undo-test empty=true restored=0 bytes=0 skipped=0 scanned=0
```

`empty=true` 说明还原这一侧连「要还什么」都不知道。查下去三层：

1. **清理用的不是逐件通道**，是「整目录一次搬进回收站」（`purge::recycle_tree`）。
   回收站里因此只有**一条** `$I`，写的是原目录路径，载荷是一个 `$R` 目录。
   日志如实记成 `channel="tree"`。
2. **清单（`last-clean.tsv`）压根没写这一条**。`file_cleanup` 的 tree 分支只写了
   `cleanlog`（日志），没写 `manifest`（清单）；逐件分支（第 1201 行那段）才写了。
3. 还原只认清单（`undo::restore_last_batch` → 清单里的路径 × 回收站 `$I` 的原路径求交集）。
   清单没有这条 → 交集为空 → `empty=true`，一件都不还。

也就是说：**东西确实躺在回收站里、系统「还原」能拿回来，我们自己的还原按钮拿不回来。**
用户说「空壳」是准确的，不是我之前解释的「缓存直接删本来就不能还」。
（那句「缓存直接删的项不过回收站，这里也找不回来」只说对了 direct 通道那一条。）

## 2. 改了什么

| # | 位置 | 改动 |
|---|---|---|
| 1 | `file_cleanup.rs` tree 分支 | 整目录搬进回收站成功后，清单记一条 `record_sized(dir, bytes)` + `flush()` |
| 2 | `file_cleanup.rs` 临时子树分支 | `recycle_via_temp` 多返回临时子树路径；清单记**临时子树**（这才是那条 `$I` 的原路径，记 `dir` 永远匹配不到） |
| 3 | `undo.rs` 单测 | 新增 `directory_payload_restores_whole_tree`：目录载荷整棵复制 + 只读位跟回来 |
| 4 | `progress.rs` 停滞看门狗 | 「还在干活」的 CPU 门槛 100 ms → 700 ms（1.5 s 窗口内 ≈47%）。原来 6.7% 就算「忙」，等于任何背景线程都能把报警压掉 |
| 5 | `main.rs` 单实例 | 第二个实例不再完全静默：带参数时打一行 `already running: … 本次请求（…）没有执行（exit 0）` |
| 6 | `main.rs` `--cleanlog-test` | 缺参从 `exit 0` 改为 `exit 2`（打印用法不算成功） |
| 7 | `ui/move.slint` + `main.rs` | 搬成功后按钮写「已搬完」，不再写「检查没过，不能搬」（刚搬完就告诉你没搬成，自相矛盾） |

第 4、5、6、7 条都是这轮自检顺带抓出来的：不是新功能，是「说了却没做」或「做了却被吞掉」。

## 3. 证据（都是这台机器上的真实读数）

### 3.1 整目录通道的还原：闭环跑通

```
夹具 D:\zz-bench\zz-undo7   5 × 1 MB，随机内容
基线 sha256（前 16 位）      r1 7E512E52104848E2 r2 D778BD92C47705B1 r3 1EA2BE8F9CD620A0
                            r4 5630836FA746C155 r5 61BE764226D11CBD

--cleanlog-test D:\zz-bench\zz-undo7
  → 日志 cleanup_20261225_151108.json freed=5242880 errors=0 items=1
  → 目录消失
  → 清单末行：5242880	涤除	d:\zz-bench\zz-undo7        ← 0.25.7 才有这一行

--undo-test
  → empty=false restored=1 bytes=5242880 skipped=0 scanned=214   用时 11 s
  → 目录回来，5 件，体积各 1048576
  → 5 条 sha256 与基线逐位一致（差异 0 行）
```

`restored=1` 不是「只还了一个文件」，而是**这次清理就是一个单元**（回收站里也只有一条 `$I`）。

### 3.2 临时子树通道的还原：也跑通

```
夹具 D:\zz-bench\zz-temp7   130 × 4 KB 的 *.bin + 10 × *.keep
DUSTLESS_TEMP_SUBTREE=1 --cleanlog-test <dir> --pattern "*.bin"
  → freed=532480 items=1，清后剩 10 件（.keep 原样留着）
  → 清单末行：532480	涤除	d:\zz-bench\zz-temp7\~dltmp-10068-1   ← 记临时子树

--undo-test
  → restored=1 bytes=532480 skipped=1 scanned=227   用时 7 s
  → ~dltmp-10068-1 回来，130 件，哈希集合与清理前完全一致
```

还原后落在 `~dltmp-*` 下（不是原位）——这是这条通道的既定代价，界面与日志一直这么写。

### 3.3 单测

`cargo test -j1`：**146 passed / 0 failed / 1 ignored**，EXIT=0，耗时 499 s
（新增 1 条目录载荷还原用例；`stall_watch_reports_when_nothing_beats` 由红转绿）。

## 4. 已知边界（别当已做）

- **direct 通道仍然不可还原**：直接 unlink 不写 `$I`，没有回收站载荷可往回搬。
  界面归藏页那句「缓存直接删的项不过回收站，这里也找不回来」是对的，保留。
- **清单被 400 行滚动截断**：清得够多时最老的记录会被切掉，那些条目还原时同样匹配不到。
- **同一目录被清两次**：清单里两条同路径，`$I` 会挑后写入的那条，先删的那份拿不回。
- 还原走**复制**而不是 rename（回收站目录 ACL 不让 rename，见 `DESTRUCTIVE-20261221.md`），
  所以 5 MB 用了 11 s；大目录会按体积线性变慢，没有做多线程还原。

## 5. 反驳位（留给下一个 AI 推翻）

| 可能被推翻的点 | 怎么验 |
|---|---|
| 「清单记一条目录就够了」——回收站里一条 `$I` 对应一个载荷，但如果某些盘/某些情况下 `recycle_tree` 会拆成多条 `$I`，那 align 会错 | 在 C/D/E 各盘各跑一次整目录清理，数 `$I` 条数 |
| 「还原后与删前完全一样」——本机只验了内容 sha256 与只读位，**没有**验创建/修改时间 | 取清理前后 `Get-ItemProperty` 的 `CreationTime`/`LastWriteTime` 对比 |
| 700 ms 的 busy 门槛仍是拍的 | 在慢盘整目录搬运时观察看门狗是否误报，或压到 30% CPU 看是否还报 |
| 临时子树还原的落点是 `~dltmp-*`，用户可能认为「等于没还」 | 拿真实用户场景（浏览器缓存）走一遍，判断是否改为「还原后 rename 回原位」 |
