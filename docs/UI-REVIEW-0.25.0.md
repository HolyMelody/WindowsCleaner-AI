# Dustless v0.25.0 界面像素审查（2026-12-25 05:30）

被测产物：`D:\zz-bench-target\release\omnisweep-native.exe`
19,815,936 B · sha256 `4b1cf6f141eb123d1bf7d65e484b117407347d2f5dcb2dd35119659584e2b708`
构建账本：同目录 `omnisweep-native.build.json`（source_commit `c44096cc8f…ce47`，source_dirty true）
产物自检：`scripts\test-native-ui-readiness.ps1 -Exe … -ExpectedSourceCommit c44096cc… -AllowDirtySource`
→ `status = READY_FOR_MANUAL_GUI_REVIEW`，17/17 检查通过，exit 0，1 条 warning（dirty source 允许）。

方法：`scripts\capture-preview.ps1` 启动只读预览 → 截窗口 → 关掉。只跑 `--*-preview`，不扫描、
不清删、不写日志库。DPI 150% 下必须先 `SetProcessDPIAware`，否则截图整体偏移并裁掉右边（第一版
就踩了，已写进脚本注释）。

## 看到的是什么（四张图，均在 docs/artifacts/）

| 图 | 内容 | 结论 |
|---|---|---|
| `home-preview-v0.25.0.png` | 概览：太极（乙·八卦选中）、剩余 39.0 GB、已用 58% / 可用 42%、拂拭按钮、预计可清理 99 MB、**v0.25.0**、检查更新、D 83% / E 78% 莲花格 | 版本号正确来自新二进制；中文标题可读；侧栏五组分区清晰 |
| `home-mode1-shuangyu.png` | `--preview-mode 1` | 内容区不变，**侧栏高亮跳到「系统体检」**（见 F-002） |
| `home-mode2-lianggui.png` | `--preview-mode 2`：太极极性翻转，丙·量规选中 | 三种太极形态确实存在，切换可见 |
| `rules-preview-v0.25.0.png` | 规则库：发现范围 3.84 GB / 建议 2.10 GB / 本次已选 0 项；Chrome 临时缓存 1.24 GB，带「仅处理内置定义目录、首次加载可能变慢」说明与 2.10 GB 分组小计 | 风险说明与「回答为什么」写到位；示例数据标注清楚 |
| `disk-preview-v0.25.0.png` | 文件与空间：剩余 39.0 / 92.9 GB 盘、系统与应用/个人文件/其他占用各 18.0 GB、7 个可清项、回收站标注「清空后无法恢复·需手动选择」 | 信息层级可用；危险项与普通项视觉区分正确 |

## 三条待修（按严重度）

1. **F-001 文件与空间页右下角有一枚被裁掉的深色圆角块**（`disk-preview-v0.25.0.png` ≈ (1390,1030)–(1540,1070)），
   疑似 CTA 按钮压在窗口底边，窗口 1200×800 高 DPI 下露出半截。判据：把窗口拉到最小尺寸仍应
   完整显示或整体隐藏；不允许"半截按钮"留在可视区。
2. **F-002 `--preview-mode N` 只改侧栏高亮，不改内容区**（与 readiness 脚本的 "repeat_modes 1,2"
   预期不符）。要么预览模式应切换主页三形态并同步侧栏，要么该参数只该影响太极；两者不一致
   会让自动化审查得出假绿。
3. **F-003 侧栏底部与页面底部文字被窗口底边裁切**（两处「时时勤拂拭 / Sweep each day…」只露半行）。
   判据：1200×800 与 1800×1200 两种尺寸下都不许裁字。

三条都不影响数据安全：预览路径全程不落盘、不清删，`gui_started` 仍按脚本口径记录为已启动只读预览。

## 没做的事（标 NOT RUN）

- 生产路径（真扫描 + 真清理 + 失败恢复）：`production_recovery = NOT_OBSERVED`，本夜没有用真数据
  跑一次清理，也不该在无人值守时跑——这是明天有人在场做的项。
- GitHub/Gitee Release 附件上传：需要 token，未执行。