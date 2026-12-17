# GUI 人工级验收记录 B — 2026-12-17（发布候选 128592e 产物）

对象：`native/target/release-gnu/release/omnisweep-native.exe`，19,673,088 B，
sha256 `ccb638ddb90cffcaac08bd02beb8dc570fd5be728d975533d0487ced2777f8b5`，
sidecar `source_commit=128592eb7fa68cc4779dafa73c81b1a72e591299`、`source_dirty=false`、`profile=release`。

与 A 版（`docs/GUI-ACCEPTANCE-20261217.md`，对象 dbe9d5e 产物）的关系：A 版列出的缺陷 D1（悬停无变化）、
D2（按下无变化）、D3（未夹回最小尺寸）在本产物上逐项复测；渲染后端换成了 Slint 软件渲染器，
因此抓屏通道与四态样式在本产物上重新取证。A 版的其它项（Tab 焦点环、规则页渲染、磁盘页滚动/行选中）
本轮未重测，保持 A 版结论不改。

观测方式：真实指针注入（`SetCursorPos` + `mouse_event`），抓图为 DPI 感知的屏幕区域抓取（`CopyFromScreen`），
每次抓图前重读窗口矩形；像素差用 `LockBits` 全图比较。窗口 1800×1200 物理像素（逻辑 1200×800 @150%）。
脚本与证据：`.tools/tmp/gui-accept-v2/`（`measure-128592e.ps1`、`probe4.ps1`、`probe5.ps1`、`diffpair.ps1`）。

## 一、逐项判定（本产物）

| # | 项 | 动作与读回 | 判定 |
|---|---|---|---|
| 1 | 悬停 丙·量规 | 基线（指针移开静置）→ 悬停丙，矩形（相对窗口 1330,468 115×50）：`meanAbsDiff=8.12`、`maxDiff=67`、`changedPixels=4668 (81.2%)`；指针移开后回退到 `0.00 / 0 / 0` | PASS（`p4-a-base.png` → `p4-b-hover-bing.png`） |
| 2 | 悬停 甲·双鱼 | 同法，矩形 (1330,327 115×50)：`meanAbsDiff=7.94`、`maxDiff=67`、`changedPixels=4770 (83.0%)` | PASS（`p4-d-hover-jia.png`） |
| 3 | 按下 丙·量规 | 鼠标按下保持 500 ms 期间抓图：`meanAbsDiff=13.98`、`maxDiff=143`、`changedPixels=4694 (81.6%)` | PASS（`92-press.png`） |
| 4 | 选中 丙·量规 | 点击后把指针移开：`meanAbsDiff=22.36`、`maxDiff=170`、`changedPixels=4694 (81.6%)`（整盘同时切到量规视图） | PASS（`93-selected.png`） |
| 5 | 悬停 拂拭主按钮（只读预览） | 同法，矩形 (920,850 260×90)：`0.00 / 0 / 0` | 非缺陷：`home.slint:298` `sweep-hit.enabled = !root.busy && !root.preview`，只读预览下本就不响应悬停 |
| 6 | 主窗最小尺寸 960×620 | `SetWindowPos(1200,760)` → 读回 **1440×930**（被夹回）；`SetWindowPos(1440,930)` → 读回 1440×930 | PASS（修复生效） |
| 7 | 最小尺寸下的整窗外观 | 1440×930 抓图：侧栏 7 项、太极盘、图例、拂拭、双莲台齐全 | PASS（`94-min-1440x930.png`） |
| 8 | 屏幕抓取探针 `capture-screen.ps1 -Probe -Json` | `{"ok":true,"window":"w-15598096","title":"Dustless · 只读设计预览","width":1800,"height":1200,"x":114,"y":114,"white_ratio":0.0001,"variance":1359.25,"occluded":false,"dpi_aware":true}`，exit 0 | PASS |

## 二、通道备注

- 桌面前台被豆包窗口占着时，`capture-screen.ps1 -Probe` 如实报 `OCCLUDED`（foreground pid≠target pid），exit 4；
  用一次真实点击把目标窗提到前台后再跑即 `ok:true`（第 8 行）。抓屏脚本没被绕过，也没把遮挡画面当证据。
- 软件渲染器下 `CopyFromScreen` 拿到的就是窗口真实绘制内容（非白屏、非透明），与 `--preview-capture`
  的 `take_snapshot()` 位图（`cap-new-trace.png`）目检一致。
- 鼠标注入采用 SetCursorPos + `mouse_event`，窗口位置每次启动不同（实测落在 (76,76)/(114,114)/(152,152) 等），
  所有相对坐标都在当次读到的窗口矩形上换算。

## 三、未重测（保持 A 版结论或 NOT_OBSERVED）

- Tab / Shift+Tab 键盘焦点环在模式按钮、搜索框、列表行上的逐项复核（A 版只在侧栏与标题栏测过）。
- 规则页搜索与折叠的交互（A 版即 `NO_EVIDENCE`）。
- 真实删除 / 回收站 / 恢复 / 回滚与任何生产失败路径（`NOT_OBSERVED`）。
- `--preview-motion` 忙态动画的像素级复核（只验证了抓帧可用与空闲 CPU）。