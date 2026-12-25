# Dustless 0.25.5 发布说明（2026-12-25）

一句话：**「清掉了能还原」这件事，从壳变成了真能还原。** 起因是一条实测证据——旧清单 465 行里有 399 行带 `\\?\` 前缀、66 行是人读形态，还原代码却直接拿小写字符串比对，于是永远匹配 0 项。

## 1. 这一版修的是什么

| # | 症状（可复跑的现场） | 根因 | 修法 |
|---|---|---|---|
| 1 | `--undo-test` 报 `restored=0`，但 `scanned=2154`（扫得到 `$I`、一条也认不出） | 清单里写的是 `\\?\D:\...`（verbatim 前缀），回收站的 `$I` 里是 `D:\...`，`restore_scope` 用 `.to_lowercase()` 直接比，两种写法永不相等 | 新增 `path_key()`：剥 `\\?\`、`\\?\UNC\`→`\\`、尾分隔符，再小写；`read_entries` / `audit` / `restore_scope` 三处统一走它；显示仍用 `display_path()` 保留原大小写 |
| 2 | 清单是纯追加流水（超 64 KB 只留最后 400 行），「还原上一次清理」实际会把历史好几批一起搬回来 | 没有批次边界，`restore_scope(None)` 把整个清单当成一批 | `manifest::set_source` 每批首行写 `#batch <毫秒> <来源>`；新增 `read_last_batch()` 从尾部找最后一个 `#batch` 只取其后；`#` 行/空行/坏行由 `parse_line()` 返回 `None`，旧三列解析器（按 `\t` 切、首列转数字）会自然跳过，不破兼容 |
| 3 | 归藏页（清理记录）里「还在盘上 / 已被回收」的 live 标记恒为 false | 同一处前缀病 | `audit` 改用 `path_key()` 做集合比对 |
| 4 | `--version` 是壳：没有这个分支，进程开窗卡住、10 s 不退出、输出 0 字节 | 参数被忽略 → 进正常启动 | `main()` 里 `product_check::cli` 之前判 `--version/-V/-v`，打印后直接 `return`（实测 0.19 s、exit 0） |
| 5 | 搬迁页「检查」对读不到的文件零感知：同一夹具上 `--move-check` 报 `可以搬 · 40 KB / 20 个文件`，真搬立刻炸在 f17.bin | `prepare()` 只做计划、从不试读 | 新增 `probe_readable()` 抽样开前 64 个文件；打不开就在「检查」这一步拦下，文案写「抽样试读没过」，不写「全部可读」 |
| 6 | `--move-src` 自检看着像「检查没反应」：右栏 20 s 还写着「还没选软件」 | 检查的结论画在「任意目录」页（tab=1），页面却停在「应用」页（tab=0） | `--move-src` 同时 `set_move2_tab(1)` |
| 7 | 搬迁页「检查」线程一 panic 就静默返回，界面停在上一次的样子 | `let Ok(chk) = got else { return }` | 改成把「检查这一步自己出错了（已经拦下，什么都没动）」写到提示行 |
| 8 | 新增 `--move-check <目录> [--move-root <根>]`：把搬迁页「检查」搬进命令行，输出 json | 界面上的检查是开线程回填三格，结论进不了日志 | 复用同一份 `check()`，出 `{ok,name,path,size,busy,hint}`，缺参 exit 2 |

## 2. 端到端实测（不是单测，是真的搬了再真的还原）

夹具：`D:\zz-bench\zz-undo-fixture`，5 个 1 MB 文件。为了不污染用户配置，`%APPDATA%\wc.dyblog.online\custom-paths.json` 先备份为 `.zbak`，临时改写为只指向该夹具。

| 步骤 | 命令 | 输出 |
|---|---|---|
| 扫 | `--zidu-scan` | `bytes=5242880` |
| 清 | `--zidu-clean` | `moved=1 bytes=5242880 failed=[]`，夹具目录消失 |
| 清单尾部 | 读 `last-clean.tsv` | `#batch 1798167341757 自度` + `5242880<TAB>自度<TAB>D:\zz-bench\zz-undo-fixture`（**无前缀、drive 形态**） |
| 还原 | `--undo-test` | `empty=false restored=1 bytes=5242880 skipped=0 scanned=257`，6.7 s；**5 件全部回到原位，字节数一致** |

## 3. 单测

`cargo test -j1 --test-threads=4` → **144 passed / 0 failed / 1 ignored**（上一版 142；新增两条）：

- `undo::manifest_and_bin_paths_normalize_to_the_same_key`：verbatim 与人读两种写法必须归一到同一键。
- `undo::batch_marker_splits_manifest_into_batches`：两批之间用 `#batch` 切开，`read_last_batch` 只返回最后一批。

## 4. GUI 搬迁端到端：这一版把它从「未验」变成「验过」

dev 0.25.5，一条命令走完与界面点「开始搬迁」相同的链路（`on_move2_start → run_move`）。

| 场景 | 证据 | 结论 |
|---|---|---|
| 干净目录 `D:\zz-bench\zz-move-src2`（5 × 1 MB） | 界面 `搬完：…→…（677 ms）`（`E:\zz-bench\shots\move-ok.png`）；源路径属性 `Directory, ReparsePoint`；目标 5 件各 1048576 B；经源路径读 g01.bin 得 1048576 B | 真：同盘改名 + 原位联接，不是复制残留 |
| 含 deny 读文件 `D:\Download\zz-skipfix2` | 界面 `1 处复制失败；首条：打不开源文件 …\zz-skipfix2.dustless-moving\f17.bin`（`move-dev.t24.png`）；源 20 件仍在、目标根空、无 `.dustless-moving` 残留 | 真：整体退回，不半搬 |

## 5. 这一版**没有**修的东西（诚实清单）

| 项 | 现状 | 判定方式 |
|---|---|---|
| 试读探针只抽 64 件 | 第 65 个文件才 deny 的情况，「检查」查不出来，要到真搬才炸（仍会整体退回） | 代码事实，文案已写「抽样」 |
| 目录级还原 | 只验了「目录里的文件逐件回原位」，没验「整目录树按结构回建」 | 未跑 → `NOT_OBSERVED` |
| 逐字节内容比对 | 校验口径仍是 `Verify::Size`（只比字节数） | 代码事实 |
| 跨卷搬迁 + 删旧 | 未跑（本版只验了同盘改名那条） | `NOT_OBSERVED` |
| 非提权清空回收站 | 本机物理不可行：`rb-doctor` 报 `C:\ 件=20701 字节=4.47 GB 删不动(os error 5)`、`D:\ 件=172275 字节=6.00 GB 删不动(os error 5)` | `--rb-doctor` |
| journal 落地位置 | 目录其实是 `%LOCALAPPDATA%\Dustless\journal`（不是 `%APPDATA%`），本轮一直在错的地方找 | `journal.rs:58` |

## 6. 顺手记下的两个待查现象

- `--checkup-scan` 首轮（连同 `--checkup` 一起传）24 s 内主窗口没出现，只有 158x26 的托盘小窗；单独跑同一开关立刻正常（`MainWindowHandle=12060744`）。**未稳定复现，未定性**，可能是被杀的残留实例或扫描时机。不计入「已修」。
- release exe 冷启动到窗口可见明显偏慢（8 s 时截屏仍只有桌面），需要在下次迭代专门分段量（进程起→窗口建→首帧）。

## 7. 反驳位（这一版结论可以被下面这些事实推翻）

| 如果你发现 | 那么本文档哪条作废 |
|---|---|
| 清单里根本没有 `#batch` 行，而还原仍成功 | §1 第 2 条「无批次边界」错，或旧清单另有切分机制 |
| 另一台机器上 `path_key` 归一后仍匹配 0 项 | §1 第 1 条修法不完整（还有别的写法，如短路径 8.3 或大小写折叠差异） |
| `--zidu-clean` 在小文件（< 1 KB）上不进清单 | §2 的端到端只在 1 MB 档成立，小文件档需重测 |
| GUI 点击搬迁在 0.25.5 上仍写不出 journal | §4 第 2 条应升级为「GUI 搬迁是壳」，而不是「未验」 |
