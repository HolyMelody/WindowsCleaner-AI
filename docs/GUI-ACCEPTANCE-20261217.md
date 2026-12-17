# GUI 人工级验收记录 — 2026-12-17（候选 dbe9d5e 产物，HEAD e59f919）

对象：`native/target/release-gnu/release/omnisweep-native.exe`，19,662,336 B，
sha256 `12d6023a36df17d575f7ed6dded0accdf25e63a176717403338dbd601193b185`，
sidecar 记录 `source_commit=dbe9d5e`、`source_dirty=false`、`profile=release`。

观测方式：真实指针/键盘注入（SetCursorPos + mouse_event、keybd_event），抓图走屏幕区域抓取；
判定用像素差而不是"看起来像"。脚本与截图在 `.tools/tmp/gui-accept/`。

## 一、观测通道的结论（先修通道，否则证据是假的）

| 事实 | 证据 | 结论 |
|---|---|---|
| PrintWindow 与 agent-desktop screenshot 对这份 Slint 窗口返回**纯白** | `01-home-mode0-default.png`、`02-home-mode0-ad.png` 全白 1800×1200 | 这两条通道不能当验收证据 |
| 屏幕区域抓取可拿到真实内容 | `09-home-mode0-clean.png`、`32-min-960x620.png` | 验收统一改走屏幕抓取 |
| 未激活/被遮挡时会抓到别人的窗口 | `capture-screen.ps1` 返回 `OCCLUDED`（foreground pid≠target pid） | 抓前必须真实点击激活，用 `-Probe` 先判断可抓性 |
| UIA 整树读取超时 | `look.ps1 -Json` → `uia_error:TIMEOUT (10500ms)`, `channel:none` | 结构读不可用；键盘可达性不能靠 UIA 判 |
| OCR 可取回文字与坐标 | `see.ps1 -Window w-1180932 -Engine rapid -Json` → `count:63`，`elapsed_ms:39723` | 规则页可用 OCR 定位控件坐标 |
| 用户端 Sampan.exe 反复弹缺 DLL 模态框遮挡被测窗口 | `08-home-mode0-top.png`（Qt6Sql/Qt6Gui/Qt6Core 三连） | 每轮测试前 WM_CLOSE 清障，不点其按钮 |

## 二、逐项判定

| # | 项 | 动作 | 读回/数字 | 判定 |
|---|---|---|---|---|
| 1 | 窗口启动与渲染（1200×800 逻辑） | 启动 `--home-preview --preview-mode 0` | 1800×1200 物理 @150%，标题「Dustless · 只读设计预览」，侧栏/搜索/筛选/3 行列表/主按钮/双量规齐全 | PASS（`09-home-mode0-clean.png`） |
| 2 | 三模式切换 | 真实点击 甲/乙/丙 | 乙被选中后太极变八卦环，按钮转青绿选中态；丙选中后出现量规指针 | PASS（`13-mode1-bagua.png`、`14-mode2-gauge.png`） |
| 3 | 选中态可见 | 点丙 vs 基线 | 丙按钮矩形 `meanAbsDiff=13.61`、`changedPixels=3993 (99.8%)` | PASS |
| 4 | 悬停态 | 指针悬停丙 | 同矩形 `meanAbsDiff=0 maxDiff=0 changed=0` | **FAIL**：无任何可见反馈 |
| 5 | 按下态 | 按住丙 700ms 期间抓图 | 同矩形 `meanAbsDiff=0 changed=0` | **FAIL**：无按下反馈 |
| 6 | 键盘焦点可见性 | 点击激活后 Tab×3、Shift+Tab，每次抓全图算差 | Tab1 `changed=1292` bbox `1668,3..1798,62`（标题栏关闭/最大化钮出现焦点环，`32-min-960x620.png` 可见）; Tab2 bbox `21,3..1798,196`; Tab3 bbox `21,130..278,325`（焦点进入侧栏项） | PASS（焦点环可见，且逐次移动） |
| 7 | 最小尺寸 960×620 | SetWindowPos 到 1440×930 物理 | 实际 1440×930；全部侧栏项、主按钮、双量规可见（量规标签贴底） | PASS（`32-min-960x620.png`） |
| 8 | 最小尺寸强制 | SetWindowPos 到 1200×760 物理（=800×507 逻辑，低于 960×620） | 窗口**接受**了 1200×760，`33-underflow-attempt.png` 中底部量规整块消失、侧栏「清理记录与恢复/设置/关于」被截断 | **FAIL**：最小值未被 OS 层强制，且低于最小值时控件不可达 |
| 9 | 规则页渲染与控件在位 | `--rules-preview` + OCR | 63 条文本：搜索框「搜索应用、数据或路径」@(466,382)、筛选「全部类型」@(1449,384)、「全选建议」@(1456,448)、3 个应用分组、行「Google Chrome / 浏览器缓存 2.10 GB / Microsoft Edge 1.24 GB / 网易云音乐」、底部「检查所选（0)」@(1644,1146) | PASS（渲染与在位） |
| 10 | 规则页搜索与折叠 | 点击 + 输入 `md` | 点击坐标 (900,210) 落在标题区而非搜索框（OCR 显示搜索框在 (466,382)），三次抓图 `changed=0` | **NO_EVIDENCE**：触点错位，搜索与折叠未真正执行 |
| 11 | 磁盘页滚动 | 指针置于列表上滚轮 5 格 | `changed=295872 (13.698%)` bbox `345,529..1754,969` | PASS |
| 12 | 磁盘页行选中 | 点击行 | `changed=95136 (4.404%)` bbox `345,677..1754,745`（单行高度带） | PASS |
| 13 | busy 态外观 | `--disk-preview --preview-busy` | 页面渲染成功，未单独判定禁用色/进度文案 | NO_EVIDENCE |

## 三、缺陷表（待修）

| # | 现象 | 位置 | 修法 | 风险 |
|---|---|---|---|---|
| D1 | 模式按钮 hover 无任何视觉差 | `native/ui/home.slint:167-194`（mode-key 只有 `root.mode == m` 选中态与 `has-focus` 边框，无 `touch.has-hover` 分支） | 给 mode-key 增加 hover 态（底色 `T.hover` 或描边加深），用 `TouchArea.has-hover` 驱动 | 低：纯样式 |
| D2 | 模式按钮 pressed 无视觉差 | 同上（TouchArea 未暴露 pressed） | 增加 pressed 态（更深底色/内缩 1px） | 低：纯样式 |
| D3 | 最小窗口尺寸未被强制，低于 960×620 时控件被截断且不可达 | 窗口尺寸约束（Slint `min-width/min-height` 或 winit 侧 `with_min_inner_size`）未生效于 `SetWindowPos` | 在窗口后端显式设置最小内部尺寸并处理 `WM_GETMINMAXINFO`，使任何设置尺寸路径都被夹紧 | 中：动窗口创建路径 |

## 四、未观察（保持 NOT_OBSERVED）

- 真实删除 / 回收站 / 恢复 / 回滚行为
- 重复操作防护（genuine busy session 下的真实拦截）
- 帧时间与性能基准
- 规则页搜索/折叠的实际行为（本次触点错位，见 #10）
- 键盘焦点在模式按钮、搜索框、列表行上的可见性（本次只走到侧栏）

## 五、复现命令

    # 抓图（标准通道，带白屏/遮挡判定）
    pwsh -NoProfile -File "<skill>\scripts\capture-screen.ps1" -Window w-XXXX -Out shot.png -Json
    # 真实输入
    pwsh -NoProfile -File .tools\tmp\gui-accept\ui.ps1 -Action click|press|hover|wheel|key|text -X .. -Y ..
    # 像素判定
    pwsh -NoProfile -File .tools\tmp\gui-accept\diffbbox.ps1 -A a.png -B b.png
    pwsh -NoProfile -File .tools\tmp\gui-accept\measure.ps1 -Path a.png -Compare b.png -X 90 -Y 195 -W 100 -H 40
