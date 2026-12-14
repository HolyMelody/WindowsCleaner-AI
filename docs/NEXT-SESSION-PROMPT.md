# 下一窗口启动提示词

复制下面代码块作为新 Codex 窗口的第一条消息。完整背景保存在 `docs/HANDOFF.md`、`docs/TASKS.md` 和 `docs/CLEANUP-SPEED.md`，本文件提供快速恢复现场的顺序与当前阻塞。

```text
你接手正在开发的 Dustless / OmniSweep，不是从零开始。仓库是 D:\Wu\OmniSweep，分支 feat/ui-v24。先读 docs/HANDOFF.md、docs/TASKS.md、docs/NEXT-SESSION-PROMPT.md，以及 docs/CLEANUP-SPEED.md 的 §6.4.1、§6.4.3、§7.1、§7.7、§7.8。不要读已标历史的 docs/NEXT-STEPS.md。

当前快照 HEAD 为 3df8f6e。先执行 git status --short 和 git diff，保留已有未提交改动。最近状态为 native/src/recycle.rs 有代码差异，本轮还改了 HANDOFF、TASKS 并新增本提示词。禁止 reset --hard、git clean、或用 checkout 覆盖工作区。git 可能不在 PATH，使用 C:\Program Files\Git\cmd\git.exe。

首要目标是完成可安全使用的产品，优先修回收安全，再验收 P3/P5/P6。当前不可宣称默认删除可还原。失败烟测 native/testlogs/product-recycle-2026-12-14-5d5057dbe2884589a66376df9a7d7543.ndjson 显示 moved=1、binΔ=0、源文件消失。仅检查源路径消失不能证明已进桶。先审查 recycle.rs 未提交差异，设计只使用可丢弃夹具的进桶确认和无损恢复验证。验证通过前不要对用户文件跑删除烟测，也不要清空回收站。拒绝网络路径属于现有改动的一部分，审查其行为再决定保留或修正。

执行上下文探针分 ctx=bin 与 ctx=perm。已有 ctx=perm 原始记录 native/testlogs/context-probe-2026-12-14-ctx-perm.ndjson，40 项、binΔ=0、1.33927 ms/项。论文也记有 ctx=bin 记录。普通 API 探针不能证明产品 send_to_bin 路径可还原。产品记录需要明确 product_route=send_to_bin，且用 bin_delta 独立确认实际入桶。两种上下文分别记录、分别成表，禁止混算或跨日直接相除。测量原始 NDJSON 文件名或首字段带 ctx=bin/perm，并记构建档、盘况、桶条目数、可用空间、CPU 负载。

P6 的 6,000 项进度烟测全因系统错误 124 失败，记录 native/testlogs/product-progress-2026-12-14.ndjson，成功数为 0，不用于 ETA 校准。先让安全删除验证通过，再修复失败/跳过情况下的已处理计数及进度事件，随后用新测试目录做 5,000–10,000 项成功长任务校准。要求 30% 进度处剩余时间偏差不超过 30%。P3 验五类 tab 切换、分类筛选和勾选状态。P5 验 NDJSON 进度流与退出码。测试保持精简，优先验证核心路径。

项目文档已有 T1 上下文订正，但 TASKS 仍有不少实测与发布欠账。先完成产品核心，再按 docs/TASKS.md 处理 E1-B/T3、A2 send_to_bin、G1 旧版、B3 真冷读、G3 桶规模等。需要管理员权限或不可逆的事项遵守表内授权要求，不能为了赶进度跳过安全条件。其它未运行事项必须标 [未运行] 并给可复现命令。所有数字必须来自原始记录。

构建前检查 E:\DustlessTarget\.measuring 锁，跑测时创建并收工删除。每个新 PowerShell shell 先执行：$env:PATH='C:\Users\xyh\.rustup\toolchains\1.100.1-x86_64-pc-windows-msvc\bin;'+$env:PATH；然后 cd D:\Wu\OmniSweep\native。始终 cargo.exe build --offline。debug 用 $env:CARGO_TARGET_DIR='D:\Wu\_build\tgt-dbg'，release 用 D:\Wu\_build\tgt-rel。release 全量预计约 16 分钟。构建与跑测不要并行。

当前只读到三个已完成的子代理，没有代理仍运行。并行工作前先核实代理列表和任务，不能把同一文件交给多个代理同时编辑。

每个小项完成后立即交付并提交。先检查 git status，只暂存该项涉及的明确路径，禁止 git add -A。提交署名固定为 git -c user.name=HolyMelody -c user.email=2798425127@qq.com commit，主题加 [代码]、[文档] 或 [实测] 前缀。不要把并行半成品带进提交。每次交付说明文件、差异、验证、回滚。报告分做了什么、数字与原始文件/行号、验证命令、剩余事项。

不要默认永久删除，不做批量搬迁，不覆盖桌面原件，不改官方 exe，不做无必要的形式化文档。开发优先，论文简短记录即可。release 构建并完成必要验收后，再核对远端状态、推送 GitHub/Gitee 并发布。当前估算是可用版本约 1–2 个工作日，剩余论文实测需要数个工作日，都是粗估，不得当成已完成事实。

开工后先汇报实际 git 状态、已恢复的事项和当前阻塞，再直接处理最高优先项，不要重复向我索要已经给出的权限或背景。
```
