# 交接：Dustless / OmniSweep 当前状态

> 2026-12-15 19:50（UTC+08:00）更新：下文构建路径、SHA 和“最终验收”均为历史快照。当前滚动状态以 `docs/REALTIME-RECOVERY-AUDIT.md` 为准。冻结源码 `6cf1c04` 的 known-folder 四项定向测试已全部通过（退出码 0，编译 8m23s）；包含新安全修复的 Release 尚未构建，勿把旧 exe 当作当前版本。新 Release 必须带相邻 `.build.json`，并使用 `scripts/test-native-ui-readiness.ps1 -Exe <路径> -ExpectedSourceCommit <完整SHA>` 核对后再做 GUI 验收。

## 最新状态（2026-12-15）

### 2026-12-15 后续迭代

- 首页拂拭取消点击后最多 2 秒的逐项预扫描，直接进入清理队列；未缓存总量时进度保持「正在估算」。清理结束后的建议量改走统一规则计划，避免按选项重复遍历；完整清理页扫描完成时再刷新首页建议量。
- 应用清理「推荐清理」增加全选 / 取消全选，范围只包括完整且未过期扫描中有命中的低风险建议项；忙碌、未扫描、部分扫描或示例预览时不可用，原先当前筛选批选继续保留。
- 原生页面共享视觉调整覆盖清理、应用清理、体检、搬迁、记录、设置、关于：浅灰工作区、白色内容层、收敛标题字距与边距、统一边框和圆角、浅色侧栏。首页三种太极、八卦、诗句和莲台不改。
- 验证：native-dev.ps1 -Action check 通过；native-dev.ps1 -Action test -Filter zidu_rule 7 passed；native-dev.ps1 -Action build 通过，产物 D:/Wu/_build/tgt-dbg/debug/omnisweep-native.exe；Cargo.lock SHA-256 仍为 7A39BA39CF959B0FDBA8265F1A0435B4492C8A0E587AEC6E2E7C33BC8CD6973D。
- 本次没有运行真实清理或论文五维基准，也没有测 UI 响应/帧时间、复制/移动、扫盘、回收站速度；这次减少了首页开工前的额外遍历，但不能据此声称达到最快基线或完全解决卡顿。正式 release 和各页视觉复核仍待做。

分支 codex/dustless-restructure，最新提交 52b4251；工作区干净。下列状态覆盖本文件内日期较早的快照和互相冲突的历史记录。

- 最终源码 check、全量测试、debug 和 release 编译均通过；全量测试 111 passed、0 failed、1 ignored。最终 release 详情见下方验收记录。
- 已从隔离私有桌面查看 1200×800 首页、960×620 窄首页、旋转态首页和示例应用清理页；复核三种太极、八卦、诗句、莲台和底部操作栏。
- 首页保留甲双鱼、乙太极八卦、丙旋转量规、原诗句和莲台。旋转动效遵循 Windows 减少动画设置；预览示例无清理回调。D/E 莲台点击仍使用纯盘符。
- 应用规则页使用 owner 反向索引汇总；磁盘容量、应用识别和已知文件夹体积等工作移出 UI 线程。没有帧时间或 UI 响应采样，不能宣称卡顿已经解决或达到顶级速度。
- 指定的复制/剪切/移动、扫盘、回收站速度、删除可还原性及搬迁安全五类实测仍暂缓。不得运行真实清理、回收站清空、还原、搬迁或论文基准。
- Cargo.lock 构建前后哈希一致：7A39BA39CF959B0FDBA8265F1A0435B4492C8A0E587AEC6E2E7C33BC8CD6973D。

最终验收结果：最终源码的 native check 通过；全量单测 111 passed、0 failed、1 ignored。规则界面隔离预览使用示例数据，未连接扫描和清理动作；已目视复核甲双鱼旋转帧、乙八卦、丙指针、紧凑首页及完整应用清理页面。Debug 与 release 的 AI 协议检查都通过，报告将 p5_live_progress_stream_verified 标为 false；这不是长任务进度流验收。

- 最终 release：D:/Wu/_build/omnisweep-release-20261215/omnisweep-native.exe，SHA-256 8A29F0F76257E7D5467FEC266BCB4696F9ED41D2F340379EE9CA63ED2034096B，大小 19,456,000 字节。release 编译耗时 15m49s。
- 构建前后 Cargo.lock 字节哈希一致：7A39BA39CF959B0FDBA8265F1A0435B4492C8A0E587AEC6E2E7C33BC8CD6973D。git diff --check 通过。
- 只读动画检查的三张 700ms 间隔帧具有不同图像哈希；这证明状态在变化，不作为帧率或流畅度基准。
- 仍未测 UI 响应延迟、帧时间、复制/移动速度、扫盘速度、回收站速度、删除可还原性及搬迁安全。不得把结构优化或编译成功表述成性能纪录或安全验收。

> **当前工作区快照（2026-12-14）**：分支 `codex/dustless-restructure`，HEAD `d2dfe2559396d0e7effd642141473dfe25ed8b83`，未提交工作全部保留、未暂存。规则库重组和正式构建入口已继续实现；能力接线及缺口见 PRODUCT-BLUEPRINT.md。
>
> 正式桌面入口确认为 `native/` 的 Rust + Slint 程序。根目录 React/Vite 与 `src-tauri/` 是另一套完整实现，现阶段冻结功能开发，待逐项映射后才判断删除。旧 `move_engine` 和事务 `move_engine2` 均有现存入口及账本兼容，暂不删除。
>
> 本轮收尾：规则页已改为左侧应用、右侧用途分组和规则、独立范围详情。`native-dev.ps1 -Action check` 及 `-Action test -Filter rule_` 通过（15 项）；`git diff --check` 通过，Cargo.lock 已恢复开工字节。新布局已链接至 `D:/Wu/_build/dustless-review/dustless-rules-redesign.exe`，用 `--rules-preview` 打开隔离预览；原顶层 exe 被旧预览占用，标准 build 最后复制失败。用户按 Esc 停止界面操作，新布局尚未视觉验收，卡顿改善尚未实测。下方旧快照中的分支及“尚未构建”仅为历史记录。
>
> 指定的五类实测全部 `[暂缓，未运行]`：复制/剪切/移动速度、扫盘速度、回收站清理速度、删除可还原性、搬迁安全。基本功能和架构完成并获用户明确同意前，不运行这些测试、校准或相关烟测。

测量纪律：每份 NDJSON 的首字段必须带 ctx=bin 或 ctx=perm。删除路由取决于执行上下文，两种口径分开落盘、分开报表，不混算、不跨日直接相除。

写给下一个接手的人。这一份只讲**现在是什么样、还差什么、怎么继续**，不重复论文里的论证。
唯一的事实来源：仓库 `D:\Wu\OmniSweep`，当前分支 `codex/dustless-restructure`。

---

## 0. 一句话现状

历史会话状态如下方旧快照所述；它与当前开工工作区状态不一致，请以本文件开头及文末新快照为准。
实测侧 X1 恢复税定价已完成（`5d73180`）：交替口径把逐件删除拆成 `$I` 1.815 / 跨目录改名 2.974 / 句柄 0.600 ms，自建回收站比系统桶贵 26%，「自己做更快」被证伪。
论文 §7.5.2 已回写产品侧；§6.4.3、§7.1、§7.8 已按 X1 回写。T1 执行上下文订正已提交（`545b40e`、`e9a61e3`）。GitHub / Gitee 已推送至 `486f1cb`，新版 release 待构建验收。

---

## 1. 仓库与 Git

- 仓库：`D:\Wu\OmniSweep`，当前分支 `codex/dustless-restructure`。工作区正在集成，修改前先确认 `git status --short`，不得 reset 或覆盖。
- 远端：
  - `origin` = https://github.com/HolyMelody/WindowsCleaner-AI
  - `gitee` = https://gitee.com/xyh0817/WindowsCleaner-AI
  - `upstream` = https://github.com/darkmatter2048/WindowsCleaner （上游原作者，**不可署成他**）
- 署名固定：`git -c user.name=HolyMelody -c user.email=2798425127@qq.com commit`。提交前**只 add 自己负责的路径**（文档线只有 `docs/**`），禁止 `git add -A` 把别人的半成品带进来。
- "LF will be replaced by CRLF" 是正常提示，不是错误。
- push 需要 `HTTPS_PROXY=http://127.0.0.1:7890`；调 GitHub API 需要 `NO_PROXY=api.github.com,github.com,uploads.github.com`。
- GitHub / Gitee 已推送至 `486f1cb`；新版 release 尚未发布。

历史产品与论文提交：

| 提交 | 内容 |
|---|---|
| `76f8087` | P0/P1/P2：Winapp2 署名合规；规则库分五类 + 风险分级 + `--winapp2-report`；修三处解析 bug |
| `3cfc567` | P4 清理日志 + P5 `--ai list/scan/clean` |
| `a037f1f` | P3 部分：五类拆成可勾卡片；修 `append_rules_for` 旧 bug |
| `a204549` | 论文 §7.5.2 补（六）；TASKS 状态更新 |
| `5d73180` | X1 恢复税定价：交替口径拆 `$I` / rename / 句柄；自建桶证伪；§6.4.3、§7.1、§7.8、TASKS 回写 |
| `545b40e` | T1：给实测 NDJSON 标注删除上下文并记录三次 ctx=bin 探针 |
| `e9a61e3` | T1：收窄旧报告中执行上下文结论 |

历史提交：`d878830`（NEXT-STEPS 标为历史）、`0535507`（新增 TASKS.md）、`17c0aed`（论文 7.5.1 LightC 对标）、`fe1591f`（扫盘第二刀）。

---

## 2. 构建与运行

`cargo` 不在 PATH，**每次新开的 shell 都要先加**：

```powershell
$env:PATH='C:\Users\xyh\.rustup\toolchains\1.100.1-x86_64-pc-windows-msvc\bin;'+$env:PATH
cd D:\Wu\OmniSweep\native
```

**debug（增量 50–110 s）**

```powershell
$env:CARGO_TARGET_DIR='D:\Wu\_build\tgt-dbg'
cargo.exe build --offline
# 产物 D:\Wu\_build\tgt-dbg\debug\omnisweep-native.exe
```

**release（全量约 16 分钟）**

```powershell
$env:CARGO_TARGET_DIR='D:\Wu\_build\tgt-rel'
cargo.exe build --offline --release
# 产物 D:\Wu\_build\tgt-rel\release\omnisweep-native.exe
```

- **一律带 `--offline`**：裸 `cargo build` 会静默卡在索引更新上空转十几分钟，看起来像卡死，实际什么都没编。
- 编译产物有 **145 条 warning**，全是既有的 unused 之类，不是本轮引入的，不要试图一次清完。
- `cargo test`：54 passed / 0 failed / 1 ignored（P2 之后跑过，7.54 s）。
- **已知未处理**：启动时 `ICU4X data error: No segmentation model for complex script: Chinese/Japanese` 刷屏（`--help` 也会刷几十行）；debug 启动 10–15 秒。

**2026-12-14 本轮进度与安全状态**：此前增量 debug 构建通过（Rust 1.100.1，1m07s，147 条 warning）。`--ai list` 返回 JSON 且退出 0；无效 item / budget 返回 stdout JSON 且退出 2。当前 PowerShell 探针记录为 `ctx=perm`，40 次普通删除、binΔ=0、1.339 ms/件，见 `native/testlogs/context-probe-2026-12-14-ctx-perm.ndjson`。该探针只标记普通删除调用的上下文，不证明产品删除路径安全。

**回收站烟测失败，禁止据此宣称删除可还原**：`product-recycle-2026-12-14-5d5057dbe2884589a66376df9a7d7543.ndjson` 记录显式删除 API 报 `moved=1`，但 binΔ=0，测试源文件已消失。后续已退回 `SHFileOperationW + FOF_ALLOWUNDO`。当前未提交的 `native/src/recycle.rs` 增加网络路径拒绝和源路径状态检查；源路径消失仍不能证明文件已进桶。需要先建立可核实的无损回收与恢复验证，再运行产品删除烟测。默认删除的可还原保证仍未验收。

**P6 清理长任务烟测未通过**：`native/testlogs/product-progress-2026-12-14.ndjson` 记录 6,000 项全部失败，首个错误为 `SHFileOperationW` 返回系统错误 124，完成数为 0，不能用于 ETA 校准。修复回收路径后再用新 root 复测，命令为 `& 'D:\Wu\_build\tgt-dbg\debug\omnisweep-native.exe' --product-check progress --root 'E:\DustlessTarget\product-check-progress-next' --out 'native\testlogs\product-progress-<date>-ctx-<bin-or-perm>.ndjson'`；执行前先记录 ctx 与盘况。

### PowerShell 陷阱（踩过，会静默出错）

- `Get-Content -Raw` 拿到的 CRLF 字符串，`.Replace()` 跨行**会静默失效**。跨行改文件一律用 Edit 工具。
- `.cmd` / `.bat` 必须 CRLF；`.ps1` 必须 UTF-8 BOM。
- PowerShell 7.6.4，`&&` / `||` 可用；`;` 不按成功与否短路。
- 跑 exe 后用 `$LASTEXITCODE` 判退出码；`& $exe ... | ConvertFrom-Json` 时要注意 stdout 里不能混人类文案。

### 测量陷阱（12 月 13 日晚踩过）

- **构建一律 `--offline`**：见上，裸 `cargo build` 卡索引更新，不是编译。
- **`mix` 交替口径才是本轮的定价口径**：同一轮内五条原语对五组互不重叠的文件轮流测，差值不受时段漂移影响。隔离口径（同种操作连跑）与交替口径可差 27–48%，只能作交叉核对，不能混用（6.4.3）。
- **桶条目会被测量本身撑大**：每删一件 +2 条（`$I`+`$R`）。本轮 E 卷桶 252,066 → 350,126 条；C 组每轮 unlink 4,000 件、桶 +8,000 条。桶规模会反过来影响删除成本，所以桶规模斜率还没测出来（G3；下一条命令见 6.4.3 末条）。
- **编译会污染测量**：6.4.2 那次临时子树 3.15 → 7.27 s、rename 0.94–1.10 → 2.3 ms；6.4.3 的 C 组第 5/6 轮同段运行编译，整段作废。测的时候不要编、不要跑 release。

### 环境变量旋钮

`DUSTLESS_CLEAN_WORKERS`、`DUSTLESS_DELETE_CHUNK`、`DUSTLESS_TEMP_SUBTREE`、`DUSTLESS_NO_JOURNAL`、`OMNI_TRACE`、`OMNI_MFT_DEBUG`、`OMNI_MFT_DEBUG2`、`OMNI_MFT_NAMES`、`APPDATA`（隔离测试配置）。

---

## 3. 产品侧：本轮做完的

### P0 署名合规（`76f8087`）

全仓库 Grep `Winapp2|CC-BY|MoscaDotTo` 原本 **0 命中**——在用却无署名。
新建 `THIRD-PARTY.md`（CC-BY-SA-4.0、署名、同协议共享、不改原文件、LightC 仅机制参考未引代码）；`native/ui/about.slint` 加一行署名；`main.rs` 的 `on_about_open_url` 加 `"winapp2"` 分支。

### P1/P2 规则聚合与风险分级（`76f8087`）

`native/resources/Winapp2.ini`：1.41 MB、3,714 条目、11,057 FileKey、CC-BY-SA-4.0、版本 `251109`。
原来 `winapp2.rs` 主动丢弃 `LangSecRef` / `Section`，全部拍平成**一个** `CleanOption::Winapp2`，界面上只有一行。

改动：

- `Entry` 加 `lang_sec` / `section`；拆 `parse_all()` 与 `parse_and_detect()`。
- 新增 `GROUP_NAMES`、`group_of()`、`rule_tier()`（三档：安全/可选/慎用）、`CategoryStat`、`report()`。
- `--winapp2-report [--measure] [--json]` CLI 分支。

**顺带修掉三个真 bug**：

1. `detect()` 原本要求所有 Detect 条件同时成立（AND），3,714 条只有 **91 条**通过；改为 **OR**。安全护栏仍在 `add_rule`（目录不存在或落保护区一律不挂）。
2. `expand_env()` 只认 9 个驼峰写法，`%ProgramFiles(x86)%`、`%Public%` 原样留着导致 DetectFile 永远 false；重写为 18 项大小写不敏感映射，`%Documents%` 单独展开。
3. `Path::exists()` 对带通配符的 DetectFile 永远 false；新增 `detect_file_exists()`（末段通配枚举父目录，父目录带星则放弃）。

修完命中从 **91 条目 / 456 规则 → 197 条目 / 1,130 规则**（2.5 倍）。

实测（debug，`--winapp2-report --measure`，100.7 s）：

```
大类      条目   本机  规则  可挂      可清      安全/可选/慎
Windows   906    13    58    12     0.0 MB    6/40/12
浏览器    1428   109   528    37  2125.2 MB   23/474/31
应用      848     7    62     5     1.0 MB    12/40/10
工具      458    10    66    14     0.0 MB    6/43/17
其他       74    58   416    83   448.2 MB    80/291/45
合计 1130 条规则，2574.4 MB
```

两个可用结论：浏览器类 2.1 GB（这台机 C 盘只剩 28.4 GB），原来完全不可见；风险分级不能用"取该类最高级"，那会把五类全染成"慎用"，必须报三档计数。

**局限（已写进论文，别当结论用）**：体积是整类一起量；`--measure` 每类 30 秒预算会截断，数是下限；本机是干净开发机（197/3,714 命中）；Section 兜底是启发式。

### P4 清理日志（`3cfc567`）

新建 `native/src/cleanlog.rs`：

- `Item { path, size, channel, ok, reason }`，`static ITEMS: Mutex<Vec<Item>>`，上限 50,000。
- 默认开（日志是证据链不是调试开关），`DUSTLESS_NO_JOURNAL` 可关。
- `flush()` 写 `%APPDATA%\wc.dyblog.online\logs\cleanup_YYYYMMDD_HHMMSS.json`，字段 `version / started / finished / count / truncated / freed_bytes / failed / items[]`；`rotate(dir, 20)` 按 mtime 删最旧。
- 时间戳用 `kernel32!GetLocalTime`，不引 chrono。

**核心设计是粒度按删除方式分**，不是按文件逐个记：

| channel | 什么时候写 | 记几条 |
|---|---|---|
| `recycle` | 逐件 `delete_sized` 进桶 | 每文件一条 |
| `direct` | `fs::remove_file` 直删 | 每文件一条 |
| `tree` | 整目录 `recycle_tree` 成功 | **整树一条**，reason 记「N 个文件整目录搬运」 |
| `temp-tree` | 经临时子树搬运 | **整树一条**，注明还原后落在 `~dltmp` |

`tree` 只记一条不是偷懒：回收站对整树也只写一个 `$I`。日志比系统细，日后就对不上账。

实测：50 个 1 KB 文件走整目录搬运 → 日志 1 条 `tree`，`freed=51200`。**第一次测日志一条都没落盘**，因为整目录搬运绕过了 `delete_batch`；补上 tree / temp-tree 两处记账才修好。

开销：3000 个 `.tmp` + 1000 个 `.dat`，带日志 194.44 s vs `DUSTLESS_NO_JOURNAL=1` 195.16 s，差 −0.4%（噪声内）。但这只证明"没变慢"：debug 单件 65 ms，release 单件 3.1 ms，日志占比在 release 下会放大 20 倍。**release 档的理论上界 6 MB / <1 ms 未单独实测，论文里标为欠账。**

### P5 `--ai` 接口（`3cfc567`）

```
omnisweep --ai list
omnisweep --ai scan [--budget-ms 400]
omnisweep --ai clean --items a,b [--dry-run] [--budget-ms N]
```

- 只输出 JSON 到 stdout，退出码固定：0 成功 / 2 参数错 / 3 部分失败 / 4 需要提权。
- `list` 走 `all_options()`（33 项，含 Winapp2 五类）；`scan` 走 `quick_options()`（20 项）——scan 不含五类，因为每类都要解析 1.4 MB INI。
- `scan` 每项带 `predicted_ms`，一律 `confidence: "low"` + `basis` 说明依据（3.1 ms/件）。
- `--dry-run` 的预算由 `--budget-ms` 控制，默认 400 ms。

实测：`scan --budget-ms 300` 耗时 **3.6 s**，可清合计 **2,137,894,931 B（2.14 GB）**。最大项微信/QQ 缓存 1,723,108,560 B（26,292 件，预测 81.5 s）。
局限：`winapp2` 一项在 300 ms 内量出 0（背后 1,130 条规则），所以 `total_bytes` 是**下限**。

### P3 五张卡（`a037f1f`，部分完成）

`CleanOption` 加五个变体 `Winapp2Windows / Browser / Apps / Tools / Other`，保留 `Winapp2` 作"全部"。
`winapp2::append_file_rules_group(plan, Some(i))` 按 `group_of()` 过滤——执行路径与报表路径共用同一个分类函数。
`main.rs` 的 `all_options()` 加入五项（**不进 `quick_options()`**，否则首页每次开工多解析五遍 INI）；`default_checked()` 返回 false（与"全部"同开会双倍计体积）。

**修掉的旧 bug**：`append_rules_for()` 只转 `add_option_rules()`，而 Winapp2 系在那个 match 里是空分支——**「Winapp2 规则」这一行的体积从加进来那天起一直显示 0**。不是慢，是看不见。

修后两条路径交叉验证：

| 大类 | `--winapp2-report --measure` | `--ai clean --dry-run`（15 s/类） |
|---|---|---|
| 浏览器 | 2,125.2 MB | 2,228,426,685 B |
| 其他 | 448.2 MB | 445,541,537 B |
| 应用 | 1.0 MB | 1,053,453 B |
| Windows | 0.0 MB | 2,188 B |
| 工具 | 0.0 MB | 0 B |

浏览器、其他两类量级一致 → 分类没串味。工具类两边都是 0，**不判"真的没有"**：可挂 14 条规则不等于有内容，也可能预算内没走完。

### X1 恢复税定价（`5d73180`，12 月 13 日晚）

目标：把「3.1 ms/件」与「1.4 ms 裸 API」之间那 1.7 ms 拆成可指名的单项。

前两轮都不能用：A 轮夹具脏页没落盘，写通道轮间跳 2–6 倍，作废；B 轮 rename 与 unlink 相隔五分钟，时段漂移全记进差值，只保留作隔离列。第三轮改成 `mix`：一轮内五条原语对五组互不重叠的文件逐件轮流，4000 件 × 5 轮取中位。

| 原语 | 每件 | 极差 | 调用 |
|---|---|---|---|
| 读属性 | 0.260 ms | 0.227–0.626 | `GetFileAttributesW` |
| 开+关句柄 | 0.600 ms | 0.578–0.671 | `CreateFileW` + `CloseHandle` |
| 写一条 `$I` | 1.815 ms | 1.560–2.494 | create + write + close |
| 跨目录改名 | 2.974 ms | 2.639–3.569 | `MoveFileExW`，同卷 |
| 进桶删除 | 3.582 ms | 3.273–4.667 | `DeleteFileW`（本机被改道，实际 `$I`+`$R`） |

三项（句柄 + `$I` + 改名）合计 5.389 ms，比实测删除 3.582 ms 高 50%：系统复用同一句柄，不能串行相加。能写进论文的只有单项价与占实测份额（`$I` 51%、改名 83%）。

自建回收站被证伪：系统桶 4.534 ms（3.704–5.135），自建 `$I`+rename 5.729 ms（4.225–8.226）贵 26%；`$I` 落盘 + `MOVEFILE_WRITE_THROUGH` 7.120 ms（6.777–7.987）贵 57%，极差从 1.95 收到 1.18——买到的是稳定，不是速度。

永久删除参照线已在 ctx=perm 旧实测线中出现。X1 恢复税数据属于 ctx=bin。两者尚未按同一夹具、同一天和同一负载带配对，不能直接相除。G3 父目录效应已有实测，但曲线非单调、拐点不可靠；桶规模斜率仍为 `[未运行]`，需按 CLEANUP-SPEED.md §6.4.3 末尾命令在 ctx=bin 下做至少 +10 万条梯度。

原始记录：`native/testlogs/bench-tax-1213-{A,B,C,D}.ndjson`。A 第 1–84 行（第一轮，作废）、B 第 1–56 行（隔离列）、C 第 1–12 行（桶梯度）、D 第 1–10 行（交替主表；flat4000 为第 2/4/6/8/10 行）。

---

## 4. 还差什么

### P6 进度与剩余时间（实现未验收，长任务校准未完成）

需求：滑动中位 + 区间 + 「正在估算」+ 阶段重置。相关实现已在近期提交中集成，当前工作区只有 `native/src/recycle.rs` 未提交。验收判据仍是 30% 处预测与真实剩余偏差 ≤ 30%（论文 F1）。

**为什么尚未验收**：这条只能用几千件、几分钟的真实长任务反复校准。短夹具测不出偏差，编个数出来就是假的。做它需要：
1. 造一个 5,000–10,000 件的夹具（约 2–4 GB）；
2. 跑 release，每 5% 采一次实际剩余；
3. 调中位窗口与阶段重置点，直到 30% 处偏差进 30%；
4. 把校准过程与偏离写进论文 —— **包括没调进去的那几档**。

相关代码入口：`native/src/progress.rs`（`Progress::tick`）、`clean.rs::run_clean_options_with` 的 `run_observed` 回调、`main.rs` 的 `--progress-test`。

### P3 分类 tab（卡已提交，tab 待验收）

五类卡与 `TabBtn` 已存在。需构建并确认五类切换、卡片筛选和勾选状态后再判完成。

### 论文实测欠账（唯一状态以 `docs/TASKS.md` 为准）

优先级最高的三项改为：

- **E1-B 基线漂移治理**（2–3 h）：写满 N GB → 删除 → 等 TRIM 60 s 的预热流程，按 ctx=bin/perm 分开记录；同一夹具各 5 次极差目标 ≤15%。旧 ctx=perm 结果极差 16.4%，未达标。
- **X2 扫盘对手补数**：WizTree / Everything 均无 CLI，只能人工掐表，误差以秒计，可能最终判"不写数字"。
- **G3 桶规模斜率**（2 h）：父目录效应已有记录，曲线非单调，拐点不可靠；桶规模斜率仍未运行，需 ctx=bin 下做至少 +10 万条量级梯度。

E1-MFT 是已完成的全量扫描项，E2 USN 增量仍待测。X1 的永久删除参照线在 ctx=perm 的旧实测中出现，但尚无同夹具、同日、同负载带的 T3 配对数据。

其余以 `docs/TASKS.md` 状态为准。已完成但旧表未勾选的包括 B4、C3，G3 父目录效应有结果，G1 只有新版峰值；各自仍有未完成的补项。A2 的整目录/逐件 unlink 与 posix 有历史记录，逐件 send_to_bin 三轮尚未跑。

### E0 未确证

「删除被改道进回收站」的执行者仍未证实（UCPD 名义上不管文件删除，怀疑是 agent 沙箱 API 层）。需要提权跑 `fltmc filters`，当前非提权返回 0x80070005。十项排查已做过。

### 发布

R1（push 两个远端）、R2（发 release）都未做。release 产物 `D:\Wu\_build\tgt-rel\release\omnisweep-native.exe` 还是 P4/P5 之前的版本，**要发版必须先重编**。

---

## 5. 用户红线（明确拒绝过，别再提）

- 不做不可还原的默认删除。可还原是第一性，`safe_mode: false` 那套不学。
- 不砍可见性换取速度；不给人日估算；不编造基准数字。
- 不给每个文件弹确认框（用户被"逐个问要不要彻底删除"烦到过）。
- 不批量搬迁、不覆盖桌面原文件、不改官方 exe、不仓库改名、不前端换 WPF。
- 论文不写成学术格式（不要摘要/关键词/参考文献那种壳）。
- 资源可以换但要有预算：峰值 ≤64 MB 且 ≤1.5 倍、CPU ≤30%，并且留开关。**"提速不能靠资源换，但资源不要换太多的情况下还是可以换"**——这是原话，别理解成绝对禁止。
- 测试机配置与"哪些因素影响、哪些不影响"必须写进论文（已在 §6.0）。
- 笔记/论文对外传播时去掉工具署名、编辑过程说明、第一人称自指。
- 选书偏好一手文献；资料评估要分项评级附判据；凡称"实测"须能取回原文。
- 找本机文件用 everything-fast-file-search 技能，**禁止全盘递归扫描**；需要浏览器用 ego-browser 技能；选开源库/审计依赖用 mekiki；桌面操作用 agent-desktop CLI（不用豆包内置电脑控制）。

---

## 6. 已验证做不通的路（省得重试）

- WMI `Win32_Process Create` 不提权；`schtasks /rl HIGHEST` 被拒；`fltmc filters` 非提权 0x80070005。
- `SHEmptyRecycleBinW` 在本会话超 2 分钟不返回；本会话进程删桶内条目被拒（必须 WMI 拉起）。
- `agent-desktop mouse-click` 只接受 `--xy` 且需 `--headed`；`screenshot` 用位置参数不是 `--out`；Slint 窗口 UIA 树只有 statictext、`ref_count=0`。
- `omni_device_use` 通道在这台机不可用，勿反复重试。
- `https://api.github.com/repos/.../contents/...` 经 web_fetch 返回 "Link crawl failed"；改用 `github.com/.../tree/main/...` 或 `raw.githubusercontent.com`。
- LightC 无 CLI、扫描按硬编码白名单 → 无法用自定义夹具做速度对标，只能机制对标。
- 自建回收站（写 `$I` + rename）不是提速手段：4000 件 5.729 ms/件，比系统桶 4.534 贵 26%；加 `MOVEFILE_WRITE_THROUGH` 后 7.120 ms，贵 57%（6.4.3）。逐件档交给系统桶。

---

## 7. 论文导航

主文件 `docs/CLEANUP-SPEED.md`（约 168 KB，同步副本在 `C:\Users\xyh\Doubao\chats\2026-12-09\new-chat-9\论文\清理这件事.md`）。

- §6.0 测试机与口径（LENOVO 82NC、i5-11300H、15.8 GB、SK Hynix NVMe 477 GB 单盘三卷、Win10 19045）
- §6.1.1 扫盘（含"第二刀"，MFT 直读，中位 5.53 s）
- §7.1 符号表与预测公式（含 `t_raw0`、失效条件 9/10、预测表）——**"和理论值差多少"的答案在这里；X1 已回写 `t_r` / `t_h` / `t_i` 与 `t_s` 的口径注**
- §7.5 外部同机基线
- §7.5.1 LightC 机制对标（八小节）
- §7.5.2 证据链与机器接口（本轮新增，七小节）
- §7.8 五维表 + 任务表 A1–G3 + "什么叫这一维做完了"三条

原始数字在 `native/testlogs/`：`bench-tax-1213-{A,B,C,D}.ndjson`（X1 五原语、隔离列、桶梯度）、`bench-mft-1213.md`（十五节）、`winapp2-report-1213.md`、`bench-index.csv`、`bench-copy.csv`、`bench-delete.csv`、`engine-v24-report.md`。

关键历史数字：单目录 4000 件 79 ms（分段 scan 48.9 / 整搬 12.7 / 逐件 0）；逐件档 23.4 → 12.4 s（3.1 ms/件）；临时子树 3000 件 3.15 s；复制中位 114 ms（1.5 ms/件，比 `Copy-Item` 336 ms 快 2.9 倍）；MFT 扫盘 5.53 s（条数 −0.004%、字节 +0.87%）。

X1 数字：交替口径 `$I` 1.815 / 改名 2.974 / 句柄 0.600 ms，实测 unlink 3.582；隔离列 `$I` 2.695 / rename 2.497 / unlink 4.534；自建桶 5.729 / 落盘档 7.120，均贵于系统桶 4.534。

---

## 8. 接手第一步建议

1. 先读 `docs/NEXT-SESSION-PROMPT.md` 与 `docs/TASKS.md`，再确认 `git status --short`。不得覆盖当前 `native/src/recycle.rs` 未提交改动。
2. 按 HANDOFF §2 的离线构建命令验证当前代码，核对回收安全、P3/P5/P6 后逐项提交。
3. 依 `docs/TASKS.md` 的顺序完成 E1-B 与 T3 配对测量，再处理 A2 send_to_bin、G1 旧版、G3 桶梯度和其他未完成项。每份 NDJSON 首字段写 ctx 标签。
4. 最后构建 release、更新版本说明，再推送 `origin`/`gitee` 并发 release。

## 9. 2026-12-14 会话切换快照

- 仓库：`D:\Wu\OmniSweep`，分支 `feat/ui-v24`，快照 HEAD `3df8f6e`。
- 当前工作区包含本轮文档修改，以及此前已有的 `native/src/recycle.rs` 未提交差异。不要 reset、checkout 覆盖或清理这些内容。
- 最近一次已记录的增量 debug 构建在本轮回收代码改动前通过。本次会话没有运行构建或测试，也没有后台构建进程。
- 最新普通删除探针为 `ctx=perm`，40 项、binΔ=0、1.33927 ms/项，原始记录 `native/testlogs/context-probe-2026-12-14-ctx-perm.ndjson`。这只说明该 shell 的普通删除探针口径，不能证明产品路径安全。
- 产品回收烟测失败记录：`native/testlogs/product-recycle-2026-12-14-5d5057dbe2884589a66376df9a7d7543.ndjson`。报告 `moved=1`、binΔ=0 且测试源路径消失，不能宣称可还原。当前 `recycle.rs` 增加网络路径拒绝与源路径状态检查，仍缺少可靠的进桶确认和无损恢复验证。
- 进度烟测 `native/testlogs/product-progress-2026-12-14.ndjson` 中 6,000 项全部因系统错误 124 失败，成功数为 0，不能作为 ETA 校准样本。
- 本轮可见的三个子代理均已结束，没有代理仍在运行。静态审查建议产品记录明确写 `product_route: send_to_bin`，并以 `bin_delta` 验证实际进桶。
- 当前剩余优先顺序、下一步命令和可复制提示词见 `docs/NEXT-SESSION-PROMPT.md`。时间仅为粗估：可用版本收尾约 1–2 个工作日，论文实测欠账整体还需数个工作日，均非承诺。

## 10. 当前工作区快照（本轮盘点后）

本节覆盖上面的旧快照和旧“接手建议”。当前分支为 `feat/ui-v24`，HEAD 为 `d2dfe2559396d0e7effd642141473dfe25ed8b83`。开工时没有 staged 差异。

已有工作区内容如下，全部保留且尚未由本轮改写：

- 已修改：`native/src/custom_paths.rs`、`file_cleanup.rs`、`main.rs`、`move_engine2/purge.rs`、`product_check.rs`、`progress.rs`、`recycle.rs`、`undo.rs`。
- 未跟踪：`native/src/recycle_sink.rs`、`scripts/verify-ai-protocol.ps1`、`native/testlogs/product-recycle-2026-12-14-com01-ctx-perm.ndjson`、`com02`、`com03` 三份记录。
- 开工 diff 统计为 838 行新增、154 行删除（8 个已修改文件）。未对其做 reset、清理、暂存或覆盖。

本轮只读盘点确认 `native/` 为正式 Rust + Slint 桌面入口。React/Tauri `src-tauri/` 包含完整 UI、独立 Rust 后端、CLI/MCP 和额外能力，当前不能当作无入口重复代码删除；参见 `docs/PRODUCT-BLUEPRINT.md`。`move_engine` 仍连接旧软件搬家页面，`move_engine2` 有独立事务 UI 且读取旧 manifest，也不能直接删。

当前构建/测试状态：开工后尚未运行构建、测试或 UI 检查。历史 handoff 中构建通过记录早于上述工作区差异；旧 recycle 失败记录仍是失败记录，不代表本轮安全验收。

指定的五类测试均保持 `[暂缓，未运行]`：复制/剪切/移动速度、扫盘速度、回收站清理速度、删除是否能还原、搬迁是否安全。产品基本功能与架构完成且用户明确同意前，不运行测试、长任务校准、清理/还原/搬迁烟测。

## 11. 应用清理重构续接（2026-12-14，覆盖旧状态）

- 实时分支 `codex/dustless-restructure`，HEAD `d2dfe2559396d0e7effd642141473dfe25ed8b83`；保留全部已有改动，无暂存、推送或发布。
- 应用清理改为应用/用途双层列表，推荐、全部、残留线索和全局已选视图；确切路径在详情，执行前核对所有来源的已选范围。
- 计量修复 FileKey 根目录通配符未展开与原时间截止；应用规则、AI 和已有内置缓存共享 owner-set 去重。单后台任务，可取消、批次更新；自定义路径仍单独估算。
- 发现量不代表安装大小或全盘垃圾总量。权限/取消/盘根范围限制会保留下限；硬链接未按文件身份去重。未知用途、账号/历史数据默认保留。
- desktop-tree PrintWindow 成功读取真实 Dustless，并核验“全部应用”切换；后续窗口被最小化，未恢复或抢焦点。完整导航、窄窗口、键盘和执行路线仍需 UI 验收。
- 五类实测仍全部 `[未运行]`，未执行清理、还原或搬迁。回退参考 `D:/Wu/_build/dustless-application-before-1797256416984/`，只逐项对比撤回本轮，不重置工作区。
