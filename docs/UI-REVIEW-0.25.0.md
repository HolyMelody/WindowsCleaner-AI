# Dustless v0.25.0 界面像素审查（2026-12-25 04:20–04:40，已修订）

被测产物：`D:\zz-bench-target\release\omnisweep-native.exe` · 19,815,936 B
sha256 `4b1cf6f141eb123d1bf7d65e484b117407347d2f5dcb2dd35119659584e2b708`
构建账本：同目录 `omnisweep-native.build.json`（commit `c44096cc8f…ce47`，`source_dirty=true`）
产物自检：`test-native-ui-readiness.ps1` → `READY_FOR_MANUAL_GUI_REVIEW`，17/17 通过，exit 0。

方法：`scripts\capture-preview.ps1` 启动只读预览（`--home-preview` / `--rules-preview` /
`--disk-preview`）→ 截窗口 → 关进程。全程不扫描、不清删、不写日志库。

## 先说结论：第一版报的三条缺陷全部作废（都是我自己量错，不是产品错）

| 原编号 | 第一版的说法 | 复核结果 | 为什么错 |
|---|---|---|---|
| F-001 | 文件与空间页右下的深色圆角块被裁，疑似按钮半截 | **撤回** | 截图用 `GetWindowRect`（整窗矩形，含标题栏/边框），内容整体下移几十像素、底边被裁；换 `GetClientRect + ClientToScreen` 后「损之又损」按钮完整可见（`disk-preview-client-v0.25.0.png` 右下 132×40 深色按钮） |
| F-002 | `--preview-mode` 只改侧栏高亮，不改内容区 | **撤回** | 默认值本来就是 mode 1；拿 mode 1 跟默认比必然一样。补截 mode 0：甲·双鱼 选中、太极变环状（`home-mode0-shuangyu.png`）；mode 2：丙·量规、极性翻转（`home-mode2-lianggui.png`）。三种形态都生效 |
| F-003 | 侧栏与页面底部文字被窗口底边裁切 | **撤回** | 同 F-001，整窗矩形截图导致；客户区版里「时时勤拂拭 / Sweep each day, / lest dust gather.」三行完整 |

脚本已修：`capture-preview.ps1` 改成客户区截图，并把这坑写进脚本注释，避免下次再报假缺陷。

## 现在真实看到的（五张图，都在 docs/artifacts/）

| 图 | 内容 | 判断 |
|---|---|---|
| `home-preview-v0.25.0.png` | 概览：乙·八卦太极、剩余 39.0 GB、已用 58% / 可用 42%、拂拭按钮、预计可清理 99 MB、**v0.25.0**、检查更新、D 83% / E 78% 莲花格 | 版本号来自新二进制；中文标题可读；侧栏五组分区清楚 |
| `home-mode0-shuangyu.png` | mode 0：甲·双鱼，太极呈环状 | 形态切换生效 |
| `home-mode2-lianggui.png` | mode 2：丙·量规，极性翻转 | 形态切换生效 |
| `rules-preview-v0.25.0.png` | 规则库：发现范围 3.84 GB / 建议 2.10 GB / 本次已选 0 项；Chrome 临时缓存 1.24 GB，标注「仅处理内置定义目录、首次加载可能变慢」与 2.10 GB 分组小计 | 风险说明写到位；示例数据标注清楚 |
| `disk-preview-client-v0.25.0.png` | 文件与空间（客户区版）：剩余 39.0 / 92.9 GB；系统与应用 / 个人文件 / 其他占用各 18.0 GB；底部「已选 3 项 · 2.4 GB」+ 深色「损之又损」按钮；回收站标注「清空后无法恢复·需手动选择」 | 吸底操作条完整；危险项与普通项视觉区分正确 |

`home-mode1-shuangyu.png` 与 `disk-preview-v0.25.0.png` 属整窗矩形时代的旧图，留着当反例；
文件名里没有 `client` 的那张磁盘图不可用于结论。

## 仍然存在的真问题（不是像素，是路径）

- 生产写路径（真清理 + 回滚 + 失败恢复）本夜未跑，readiness 写死 `production_recovery =
  NOT_OBSERVED`。无人值守时不动真实数据，这是白天有人在场做的项。
- `--preview-mode` 默认值是 1（不是 0），自动化若按 0 起算会错一格；readiness 的 `repeat_modes`
  只写了 1,2。这是文档口径问题，不是功能缺陷。

## 没做的（NOT RUN）

- GitHub/Gitee Release 附件上传：需要 token，未执行。
- 托盘、最小化、通知、更新下载等交互路径：只截静态帧，未点。
