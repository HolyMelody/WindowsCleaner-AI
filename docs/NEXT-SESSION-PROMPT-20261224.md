# 下一窗口启动提示词（2026-12-24）

整段复制下面代码块，作为新窗口的第一条消息。本文自包含：现场、已定事实、实测数据、未做到的事、愿景指标、优先级队列都在这里，不依赖上一轮对话。

```text
你接手正在开发的 Dustless（仓库内部代号 OmniSweep）。不是从零开始，别重新论证已经定了的事。

一、现场与入口（先核实，再动手）
仓库 E:\My_New\Dustless（Git Bash 视角 /e/My_New/Dustless），分支 codex/dustless-archive，HEAD a5ce9ef（2026-12-24 已推 GitHub + Gitee）。正式入口 native/（Rust + Slint，单 EXE，产物名 omnisweep-native.exe，产品名 Dustless）；src-tauri/ 是冻结的旧链，不要动。
先读：docs/AUDIT-20261223.md（第 11–14 节是本轮体检与根因）、docs/PRODUCT-BLUEPRINT.md、docs/FEATURE-AUDIT.md、docs/CLEANUP-SPEED.md。已标历史的 NEXT-SESSION-PROMPT.md（内容指向 D:\Wu\OmniSweep）与 NEXT-STEPS.md 不要读。
公开发布版仍是 v0.24.9（GitHub release 492944212 / Gitee 1496411，tag→f76b646，19,767,808 B，sha256 fa7b9ba6b458d2c7eb8216c5352c60d177d13f02bac0bc7aacab0978390ba849）。a5ce9ef 之后的改动都还没发版。

二、这一档要打成什么样（愿景与指标）
定位：不是"又一个清理软件"，是扫盘 / 清理 / 复制 / 安全完整移动 / 可恢复 / 完整性 六项都在同一量级的工具。用户原话是"跟这些市面上最优秀的产品，至少要在同一个量级"。对标物：扫盘 Everything / WizTree；复制 robocopy / FastCopy / TeraCopy；清理 CCleaner / BleachBit + Winapp2 规则；搬迁 TeraCopy/FastCopy 的校验行为。
验收目标（目标，不是实测；当前值见第三节）：
1) 扫盘：C 盘 200 万条 ≤ 5 s、E 盘 80 万条 ≤ 3 s，峰值内存 ≤ 300 MB，对账差 ≤ 1%；
2) 清理：内置规则吞吐 ≥ 5,000 项/秒，越界路径拒绝率 100%，回收站 28 万条 ≤ 60 s；
3) 复制：以 C:\Windows\System32（19,526 文件 / 10.2 GB 混合小文件）为标尺，先追平 robocopy 的 65,227 ms（157 MB/s），再谈超越；校验零差异；
4) 安全完整移动：事务化（暂存 + journal），中断/取消后源目录复原、半截暂存清空、journal 记 cancelled；不做"宽容搬迁"，一条搬不动就整单停并保留源；
5) 可恢复：删除默认进回收站且能还原；不可还原路径必须显式提示；撤销记录可重放；
6) 完整性：复制/搬迁后按 size+时间或 sample hash 校验，跳过项必须计数并在界面/CLI 展示原因。
稳定性和"不编数据"优先于任何速度数字。

三、已经定了的（不要重新论证）
1) 扫盘走 $MFT（NtQueryDirectoryFile + FileIdBothDirectoryInformation 批量取目录项），$MFT 必须管理员权限，拿不到就退遍历并在文案里提示"点标题栏胶囊提权后重扫，索引快 3–5 倍"；
2) MFT 快照+USN 增量：目录改名不再整份作废，就地改名并 rebuild_paths；只有 USN 断档才退回全量；
3) 删除"假成功"已止损：动手前验盘（E 盘普通权限删除会被吞：调用返回成功但文件还在），跑起来验件，结果说人话；未提权时首句是"点标题栏胶囊以管理员重启后再清"；
4) 回收站清空：大小取 $I 侧车文件第 8..16 字节，数据走 min(核心数,12) 线程共享游标并行删；全删失败仍报错，不许报"完成"；
5) 复制有"宽容模式"（tolerant）：只给复制开（复制不动源），搬迁永不开；跳过条数与前 4 条原因必须打印；
6) git 署名固定 HolyMelody <2798425127@qq.com>；提交前缀 [代码]/[文档]/[实测]/[发布]；只 add 自己改的明确路径，禁 git add -A / reset --hard / git clean。

四、实测数据（全部来自本机实跑；原始日志见 testlogs/20261224-clean-c/ 与 native/testlogs/）
扫盘（2026-12-23，管理员）
- E 盘：MFT 6,419 / 8,473 ms（798,317 条 / 92,910 目录 / 128.78 GB / 内存 49.9 MB）vs 遍历 7,644 / 8,015 ms，对账 −0.25%
- C 盘：MFT 15,300 ms（1,981,000 条 / 489,975 目录 / 168.96 GB / 内存 206.5 MB）vs 遍历 71,595 ms，对账 −6.53%
- 分阶段（C）：read 2.75 s、parse 3.29 s、alist 补扫 1.1 s、路径 2.14 s、byPath 0.91 s
- 遍历提速后：E 盘 698,988 文件 7,259 / 6,352 / 6,358 ms（约 111k 件/秒）
扫盘（2026-12-24 复测，管理员）：C 盘 MFT 21,916 ms（2,046,284 条 / 499,461 目录 / 173.33 GB / 内存 210.6 MB）vs 遍历 114,128 ms，对账 −6.93%
- 两个口径差的原因：索引按"一条 MFT 记录算一次"，遍历按"一个目录项算一次"，硬链接重复计；另有 9,286 条孤儿记录（1.55 GB）与父链断开约 19.7 GB 按设计不计入。未解决，属已知偏差。
删除/清理（2026-12-24）
- 并行删 Temp\dustless-check2：4,580 文件 / 1.65 GB / 6,549 ms / 699 文件/秒 / 失败 0，删后 Test-Path=False
- 回收站旧实现（C 盘 28.7 万顶层条目 / 47.3 万文件 / 1.67 GB）：17 分钟、CPU 332 s、释放 0 字节，手动终止 → 已重写（见第三节第 4 条），新版尚未在安静窗口跑出干净读数
- 回收站不可稳定清空的现场原因：清的过程中条目数 285,824 → 287,919 持续增长，说明有别的进程/代理同时在往桶里倒垃圾；测速度要选安静窗口并记录外部写入
- E 盘普通权限删除：调用返回成功但文件仍在原地；同一 --probe-delete E:\My_New 在管理员下正常；fltmc filters 无第三方删除拦截器（bindflt、UCPD、WdFilter、storqosflt、wcifs、CldFlt、FileCrypt、luafv、npsvctrig、Wof、FileInfo）
复制（2026-12-23）
- robocopy C:\Windows\System32 → E:\zz-bench\rc1 /E /MT:8 /R:0 /W:0 /XJ：65,227 ms，目标实测 19,526 文件 / 10,245,817,922 B（≈157 MB/s）
- Dustless 同源同目标整份失败（C:\Windows\System32\Com\dmp 拒绝访问）→ 宽容模式已写好并入库，但还没跑出数字
- 历史线程对照：4 线程 24 MB/s、16 线程 56 MB/s、robocopy /MT:16 86 MB/s；CopyOptions::default workers = cores*2 clamp 1..16
C 盘空间（2026-12-24）
- 187.2 GB 已用 / 开跑时剩 16.04 GB → 清完 dustless-check2 后 17.22 GB（净增 1.18 GB，差额被其他进程写入吃掉）
- 顶层：Users 97.4 GB、Windows 30.1、Program Files 20.5、ProgramData 8.25、System Volume Information 5.6、C:\tmp 3.4
- AppData\Local 内部：kensaku-target 9.54 + kensaku-verify 6.86（另一项目的 cargo 产物，里面还有在用的 kensaku.exe / kensaku-cli.exe，未删）、Temp 10.87（含我们自己的 dustless-fast 2.95）、Doubao 7.28、wsl 4.23、Google 2.35

五、还没做到的（按类型分，别当成已完成）
功能缺口（产品矩阵）：重复文件查找、空目录清理、定时清理/计划任务、多语言/国际化；热键、主题、启动项管理待议。
工程欠账：
- 复制宽容模式未实测；verify_tree_opts 仍是严格口径，宽容跳过项会让校验报"目标缺少"，两边口径要统一（要么校验也记跳过并单列，要么复制时不跳过）；
- copy.rs 的 legacy 路径（约 line 1392）没接宽容分支；
- $MFT 打开卷句柄后第一次 ReadFile 固定 2.4–2.9 s，成因未确诊（标 NOT_OBSERVED），占 E 盘总耗时三分之一；
- 对账 −6.5% ~ −6.9% 的口径问题未收敛；
- 回收站新版只在被外部灌垃圾的环境里跑过，缺安静窗口的干净读数；
- 搬迁语义待拍板：搬迁遇到拒绝访问是"部分完成 + 拒绝删源"，还是"整单停"，产品侧还没定；
- 界面体验是弱项：用户原话"删一个东西，它居然全部跳过了，在那删半天，结果最后是全部跳过"。缺进度条、缺跳过原因、缺"已删 N / 跳过 M / 第一条原因"这类人话反馈；
- CLI 是"自检嘴"不是对外契约：--bench-index / --bench-copy / --bench-move / --bench-delete / --bench-empty / --bench-clean / --bench-probe / --probe-delete / --move2 purge / --rb-doctor / --clean-test / --home-preview。参数散、输出是中文行、没有 JSON、没有退出码约定、没有 skill 文档。用户原话："你现在对 AI 比对人友好，CLI 比如用户界面好用哈哈哈"——这是批评，不是夸奖；
- 未发版：改动都在 codex/dustless-archive，未合主干、未打 tag、未发 GitHub/Gitee release。
已知死路/限制：$MFT 必须管理员（普通权限 CreateFile \\.\X: 返 os error 5）；UAC 只有用户在场同意才过（本轮有一次被取消）；E 盘普通权限删除恒"成功但文件仍在"。

六、下一步优先级（按这个顺序做，每项都要有实测数字）
P0 回收站与删除：安静窗口跑 --bench-empty C: 出干净读数（目标 ≤ 60 s / 28 万条），把跳过原因与进度打进 CLI 与界面；补删不动的单测。
P1 C 盘结构性腾空间：把 CARGO_TARGET_DIR 挪到 E 盘（常驻释放 10 GB 以上）；DISM /StartComponentCleanup、vssadmin 还原点清理（都需管理员，先量化 System Volume Information 的 5.6 GB 再动）。每次清完记录"释放字节 / 耗时 / 失败数"。
P2 CLI + skill 契约：把自检嘴收成对外契约——JSON 输出、稳定退出码、--dry-run、--json、稳定的子命令名；写一份 dustless-cli 的 SKILL.md（给 AI 读的调用说明），人看的 README 同一份内容派生。
P3 复制对标：跑 --bench-copy C:\Windows\System32 E:\zz-bench --workers 8，与 robocopy 65,227 ms 对照；统一宽容/校验口径；给出 MB/s 与文件/s 双指标。
P4 功能补缺与发版：重复文件/空目录/定时清理按用户实际用法排序，先做能验收的最小版；然后按 scripts/write-native-artifact.ps1 → test-native-ui-readiness.ps1 -Exe -ExpectedSourceCommit → verify-ai-protocol.ps1 → .tools/tmp/publish-release.sh <tag> <sha> <exe> <notes> 走 v0.25.0（冷构建约 1 小时级）。

七、执行纪律（踩过的坑，别再踩）
构建（PowerShell 直调，避开 bash 包装）：
$env:PATH='E:\My_New\Dustless\.tools\mingw\mingw64\bin;'+$env:PATH
Set-Location E:\My_New\Dustless\native
$env:CARGO_TARGET_DIR='C:\Users\xyh\AppData\Local\Temp\dustless-fast'
& "$env:USERPROFILE\.cargo\bin\rustup.exe" run 1.100.1-x86_64-pc-windows-gnu cargo build --profile release-fast *> 日志
- 不加 --offline；target 必须放 C 盘（E 盘读写还是可以，但工具链 path 已在脚本里）；构建前先 Get-Process cargo,rustc | %{$_.Kill()}，并行两套 build 会把 9 分钟拖到 19–38 分钟；增量改一个文件约 14 分钟，冷构建 38 分钟以上。
- 单测另起 target（dustless-check2 之类）避免锁；用 cargo test --profile release-fast <过滤名>。
- 抓 Rust 中文输出必须 cmd /c "exe ... > out.txt 2>&1"（GUI 子系统无控制台）；传目录不要带尾反斜杠（"E:\" 会被 cmd 吃掉引号）。
- 管理员动作：把多行命令写成 %TEMP%\run-elev-*.bat（内部 >> 文件 2>&1），再 Start-Process -FilePath $bat -Verb RunAs -Wait；-Verb RunAs 不能与 -RedirectStandardOutput 同用。
- git 前先清锁：Get-ChildItem E:\My_New\Dustless\.git -Filter *.lock -Recurse -Force | % { Rename-Item $_.FullName ($_.Name + '.' + (Get-Random -Maximum 999)) }；推送加 -c http.proxy=http://127.0.0.1:7890（直连常失败），origin=github.com/HolyMelody/WindowsCleaner-AI.git，备用 gitee=xyh0817/WindowsCleaner-AI.git。
- 中文多行提交信息：Out-File -Encoding utf8NoBOM 写文件后 git commit -F。
- 调试开关：OMNI_MFT_DEBUG（MFTTIME/MFTDBG 分段耗时、orphans/orphan_bytes/attached_bytes）、OMNI_MFT_DEBUG2（MFTTOP 各顶层目录字节 + reachable/unreach/zero_size）、OMNI_MFT_NAMES、OMNI_TRACE、DUSTLESS_CLEAN_WORKERS、DUSTLESS_TIMES=defer|skip、DUSTLESS_ATTRS=0、DUSTLESS_COPY=legacy。
- 数据纪律：不许编造 hash/offset/耗时/文件数；没跑就标 NOT_OBSERVED 并给可复现命令；每个数字要能指回原始日志文件。
- 这台机器上还有别的 AI 在跑：清盘、量吞吐都可能被外部写入干扰（本轮回收站边删边涨就是实例）。量速前先看有没有别人的 cargo/robocopy/脚本在跑，把外部写入记进备注。
- 不要动别人的东西：AppData\Local\kensaku-target / kensaku-verify 是另一个项目的构建产物且在用的 exe，E:\My_New 之外的目录不要清。

八、三个要你拍板的问题（回答后再动对应项）
1) 搬迁遇到拒绝访问：选"部分完成 + 明确拒绝删源 + 列出没搬的条目"，还是"整单停并复原"？
2) 复制宽容模式与校验口径：校验也记跳过（复制算成功、校验报"跳过 N 条"），还是复制就不允许跳过（遇到权限目录直接整单失败）？
3) 发版节奏：先发一个只含本轮稳定性修复的 v0.25.0（快、风险低），还是等功能补缺（重复文件/空目录/定时）一起发？

开工先汇报：实际 git 状态、当前构建是否可用、C 盘空余、以及你选的第一个动作。不要重复向我索要已经给出的权限或背景。
```

## 附：本文件与既有文档的关系

- 本文件取代 `docs/NEXT-SESSION-PROMPT.md`（那份指向已废弃的 `D:\Wu\OmniSweep` 现场）。
- 数字来源：`docs/AUDIT-20261223.md` 第 13–14 节（扫盘/对账/提权提示）、`testlogs/20261224-clean-c/`（2026-12-24 的 C 盘占用、回收站与并行删除实测）、`native/testlogs/bench-empty.csv`、`bench-delete.csv`、`bench-index.csv`。
- 愿景与产品边界以 `docs/PRODUCT-BLUEPRINT.md`、`docs/FEATURE-AUDIT.md` 为准；本文只负责"从哪儿接着干"。
