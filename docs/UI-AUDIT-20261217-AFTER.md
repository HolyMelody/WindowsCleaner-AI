# Dustless 0.24.0 界面改后的帧复核（0.24.1 正式 exe）

日期：2026-12-18　被复核项：`docs/UI-AUDIT-20261217.md` 里全部标 `改后帧 NOT_VERIFIED` 的条目

抓帧 exe：`native/target/release-gnu/release/omnisweep-native.exe`（v0.24.1 正式 `[profile.release]` 产物，
SHA-256 `1cfc76808948f4de6cd0f48f950688c09fb61dd9c89e0e409e66869e12bc18ce`，19,669,504 B，来源提交 `b5f98af`，
tag `v0.24.1` 指向 `046147a`——比来源提交只多一份发布说明）。

本机 150% 缩放：落盘 BMP 物理像素 = 逻辑尺寸 ×1.5。下文带「物理」的是 BMP 里的像素行号，带「逻辑」的是 ÷1.5 后的视口坐标。
帧文件在 `.tools/tmp/ui-audit-20261217/`（不入库），同名 `.bmp` 为原始产物，`.png` 为便于查看的转码；全部抓帧 `exit 0`、stderr 0 B。

## 复现命令

```bash
cd /e/My_New/Dustless
EXE=./native/target/release-gnu/release/omnisweep-native.exe
OUT='E:\My_New\Dustless\.tools\tmp\ui-audit-20261217'
$EXE --disk-preview                 --preview-width 1200 --preview-height 800  --preview-capture "$OUT\after-disk-1200x800.bmp"
$EXE --disk-preview                 --preview-width  960 --preview-height 620  --preview-capture "$OUT\after-disk-960x620.bmp"
$EXE --disk-preview --preview-busy  --preview-width 1200 --preview-height 800  --preview-capture "$OUT\after-busy-1200x800.bmp"
$EXE --disk-preview --preview-busy  --preview-width  960 --preview-height 620  --preview-capture "$OUT\after-busy-960x620.bmp"
$EXE --disk-preview                 --preview-width 1600 --preview-height 1000 --preview-capture "$OUT\after-disk-1600x1000.bmp"
$EXE --rules-preview                --preview-width 1200 --preview-height 800  --preview-capture "$OUT\after-rules-1200x800.bmp"
$EXE --rules-preview                --preview-width  960 --preview-height 620  --preview-capture "$OUT\after-rules-960x620.bmp"
$EXE --rules-preview                --preview-width 1600 --preview-height 1000 --preview-capture "$OUT\after-rules-1600x1000.bmp"
# 补充帧：960 宽（强制注释折两行）但足够高，让首张规则卡完整落在可视区里
$EXE --rules-preview                --preview-width  960 --preview-height 1000 --preview-capture "$OUT\after-rules-960x1000.bmp"
```

量测仍用审计里的 `rows.ps1`（`docs/UI-AUDIT-20261217.md`「范围与方法」）。

## 结论

| 编号 | 项目 | 判定 | 依据 |
|---|---|---|---|
| S1 | 960×620 左栏露出第 7 个入口「关于」 | **通过** | `after-disk-960x620`：左栏末组导航墨迹 744..764（物理），x=44..125，即逻辑 y 496..509 的「关于」；改前同法在 751..772 之后直接是页脚（无「关于」） |
| S2 | 左栏页脚两行贴底、不再随窗高被拉开 | **通过** | `after-disk-1200x800`：「时时勤拂拭」1094..1107（物理），斜体两行 1130..1139、1151..1164；两行间距 23 物理 ≈ 15 逻辑（改前 129 物理 ≈ 86 逻辑）。`after-disk-1600x1000`：1394..1407、1430..1439、1451..1464（逻辑 929..976，1000 高窗口内贴底） |
| Z1 | 规则页标题行 60px，副标题不再压统计卡 | **通过** | `after-rules-960x620`：标题 104..139、副标题 161..177、「发现范围」标签 211..227（物理）→ 副标题到标签 34 物理 ≈ 22.7 逻辑；改前标签在 182..199，间距仅 5 物理 ≈ 3.3 逻辑 |
| Z2 | 规则卡 118px：窄宽下两行注释 + 页脚同卡可见 | **通过**（见注 1） | `after-rules-960x1000`（960 宽强制折两行）：注释两行 740..757、767..783，页脚（建议清理 / 待扫描 / 查看范围）807..825，全部在同一张卡内且卡底有留白。`after-rules-1200x800`：单行注释 + 页脚同卡完整可见 |
| Z3 | 统计卡标签不再贴圆角上沿 | **通过** | `after-rules-1200x800` x=360 列扫描：卡白底起于 197，标签墨迹起于 215（物理）→ 18 物理 ≈ 12 逻辑；改前同列 187 起墨（≈3.5–5 逻辑） |
| Z4 | 应用条目 74px，三行文字不再贴底 | **通过** | `after-rules-1200x800` 左列：三行墨迹 575..596 / 607..624 / 637..653，下一条目 686 起；标题行距 111 物理 = 74 逻辑（改前 102 = 68）；末行墨迹到条目底约 21 物理 ≈ 14 逻辑（改前 9 物理 ≈ 6） |
| D1 | busy 时行悬停底色不再出现 | **通过（静态 + 帧）** | `native/ui/disk.slint:279` 条件已含 `&& !root.busy`；`after-busy-1200x800` / `after-busy-960x620` 无行悬停灰底，底部为「处理中」进度条。预览无法注入鼠标悬停，悬停态本身未取帧 |
| C1 | `ink-3` / `rail-text-2` 压深到 `#6A6B72` | **通过** | `native/ui/theme.slint:10,26` 均为 `#6A6B72`；WCAG 实算：paper 4.87、card 5.30、selected 4.56、soft 4.57（改前 4.22 / 4.59 / 3.95 / 3.95） |
| C2 | `ink-4` / `accent-2` 不再承载正文信息 | **通过，另有 1 处新发现（已修，见下）** | 全仓 `color: T.ink-4` 只剩 3 处：`disk.slint:54` 装饰副题（审计保留）、`home.slint:201` busy 禁用态、`move.slint:599` 图形圆点（审计保留）；`accent-2` 文字用途 0 处（`move.slint:1275/1589` 为审计保留的 ↓ 箭头）。`home.slint:390` 初查仍是 `ink-4`，见「新发现」 |
| T1 | `< 10px` 字号清零 | **通过** | `grep -rnE "font-size: (0\|[1-9](\.[0-9]+)?)px" native/ui/` → 0 命中 |
| ST1 | 设置页 960×620 可滚到底 | **未取帧（仅静态）** | 设置页无命令行预览入口；`settings.slint:32` 为 `page-flick := Flickable`，`:37` `viewport-height: max(body.preferred-height, self.height)`，`Rectangle { vertical-stretch: 1 }` 撑杆在。真实窗口滚到底的帧仍 `NOT_VERIFIED` |

注 1：`after-rules-960x620` 里首张规则卡在标题行之后被列表可视区裁掉——右侧规则列表是 `ListView`（滚动条可见），
可视高度约 150 逻辑 px，小于「分组头 40 + 卡位 134」。这是滚动可视区的必然裁切，不是卡片内部溢出；滚到该卡后内容完整（由 960×1000 帧证明）。
960×620 下首屏要看全一张规则卡仍需滚动，属布局预算问题，本轮不改。

## 新发现（本轮已修，随 0.24.2 构建生效）

**N1 · 概览页「当前清理项」路径字仍用装饰色 `ink-4`**

- 位置：`native/ui/home.slint:390`（`home.slint` 不在 UI-AUDIT 范围，这处漏了）。
- 现状：`progress-item`（Rust 端 `snap.current`，即正在清理的当前文件路径）在 10.5px 下用 `T.ink-4 #92939A`，纸底 `#F5F5F7` 上对比度 **2.81:1**，正文不达 4.5:1。
- 改法：改 `T.ink-3 #6A6B72` → 纸底 **4.87:1**；只改颜色常量，不动布局。已改并提交（见下）。
- 验证：Slint 编译重跑（独立 build script，`OUT_DIR=.tools/tmp/slint-check-after`）生成 `app.rs` 10,937,754 B、零告警（改前审计 10,937,648 B）；`cargo check --offline` 600 s 超时被杀（本机同时有无关 cargo 构建，未跑完，`NOT RUN`）。
- 改后帧 `[暂缓，未运行]`：该行只在 `clean-state != 0` 时显示，`--home-preview` 不注入 `clean_state`；正常路径可用 `--demo-progress` 打开窗口目检。0.24.2 正式产物已构建并通过就绪/协议校验（见 `docs/RELEASE-NOTES-0.24.2.md`），该帧仍未取。
- 另两处 `ink-4`（`home.slint:201` busy 下的禁用态模式标签）属禁用控件，不改。

## 未覆盖 / 限制

- 本复核只覆盖有命令行预览的三页（概览、文件与空间、应用与自定义）× 三档窗口；系统体检 / 搬迁 / 设置 / 关于 / 国藩横幅仍只有静态审查。
- 预览无法注入键盘焦点与鼠标悬停，焦点环、悬停态只用代码条件核对（D1）。
- `--home-preview` 的概览页未在本轮重抓（0.24.1 相对 0.24.0 未改 `home.slint` 之外的东西；概览页 2402 帧见 `docs/RELEASE-NOTES-0.24.0.md` 与 `docs/PERF-AUDIT-20261217.md`）。
- 全部帧为只读预览，不执行扫描/清理，不触碰真实文件。

## 提交

| 提交 | 内容 |
|---|---|
| 本文件 | `docs/UI-AUDIT-20261217-AFTER.md` |
| 紧随的 `[代码]` 提交 | `native/ui/home.slint:390` `T.ink-4 → T.ink-3`（N1） |

## 0.24.2 复核（AC1 落地）

- **AC1 已实现**（提交 `86760a5`）：`native/ui/*.slint` 全部 12 处 `animate` 的时长与 1 处 `delay` 改为 `root.reduce-motion ? 0ms : 原值`；`NavRow` / `WinBtn` / `DiskPane` / `GuizangPane` / `MovePane` 新增 `in property <bool> reduce-motion: false`，`shell.slint` 将其透传到各实例。默认 `false`，行为不变。
- **G1 未按建议改**：Slint 编译报 `Unknown property vertical-alignment in Rectangle`，`guizang.slint` 圆点 `y:` 保持原样。
- **静帧对比**：0.24.2 正式 exe 重抓同参数 9 帧（`v242-*.bmp`），与 0.24.1 的 `after-*.bmp` 逐像素差异 **0**（9/9，exit 0、stderr 0 B）。
- **未取**：`reduce-motion = true` 分支实机帧（预览只读系统 `SPI_GETCLIENTAREAANIMATION`）；N1 的概览页改后帧。
- 完整数据见 `docs/RELEASE-NOTES-0.24.2.md`。