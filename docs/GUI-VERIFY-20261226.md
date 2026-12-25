# 界面按钮实测收口（2026-12-26 夜班）

这份文档回答一个问题：**「按钮到底是不是摆设」**。
夜班子代理对 90 个界面控件逐个按过，带 before/after 截图与读数；主代理只做收口与判定，不改它的读数。

## 口径（必须先看）

- 被测二进制：`E:\zz-bench\night\bin\night-0258.exe`，19 843 072 B，sha256 `8B7DB2E2451151B13547A1A33F8CD747BC6F0746281DEB7E28BE56A3A19AD999`，党组串 `Dustless 0.25.8 · native`。
- **不是**已发布的 0.25.9、**不是** HEAD 的 0.26.x。
- 原始报告：`E:\zz-bench\night\gui\report.md`（24 293 B）、缺陷单 `defects.md`、控件表 `buttons.csv`、证据目录 `evidence\b1-* … b7-*`。
- 覆盖率：计划 90 件，开窗实测 38（42.2%），计入 CLI 旁证与可见条目 42（46.7%）。判定分布 PASS 31 / PASS-OPEN 2 / PASS-TRIGGER 5 / CLI-PASS 3 / PRESENT 1 / fail 1 / BLOCKED 4 / NOTRUN 43。

**42% 就是 42%。** 剩下 43 个没点过——大部分是各页的次级按钮与错误分支按钮。所以「界面全部按钮都验过」这句话现在还不能说。

## 已经按过、有读数的

| 域 | 读数 | 证据 |
|---|---|---|
| 导航落页 | 8/8 页全部正确（概览/文件与空间/应用与自定义/体检/搬迁/清理记录/设置/关于） | `evidence/b1-*` |
| 设置页 5 开关 | 每次点击都落盘：`config.json` 前后 diff 5/5 全中（`fast_cache`、`temp_subtree`、`recycle`、`manifest`、`tray_on_close`） | `evidence/b2-*` |
| 清除缓存 | `home_mode 1→0`，8 个状态文件前后清单不变（`last-clean.tsv` 保留） | `evidence/b2-clear-cache/result.json` |
| 文件与空间·扫描 | 按钮变「重新扫描」，提示「扫描完成·勾选后清理」，清单 7 行；回收站 danger 行禁勾生效 | `evidence/b3a-disk*` |
| 应用与自定义·扫描 | 19/19 范围、3653 文件、7 处未完整；发现 ≥1.7 GB、建议 ≥235 MB、4 个应用组 | `evidence/b3b-zidu` |
| 体检·重新扫描 | 按钮灰显「扫描中…」，进度「第 2/5 块 · 62.7 秒」（60s 窗口内未跑完，结果行未截到） | `evidence/b3c-health` |
| 搬迁正向/回迁（20 件） | 字节 + sha256 + mtime 100ns tick **20/20 全中**，remain=0 | `evidence/b4-move-d-act`、`b4-move-d-back` |
| 搬迁 deny 文件 | 点名 `locked.dat`（os error 5），按钮「检查没过，不能搬」灰态，dst 0 复制，整体退回不半搬 | `evidence/b4-deny-file-act` |
| 搬迁 deny 目录 | 改名失败 Win32 5，stage=failed 回滚，dst 0 复制，按钮禁用 | `evidence/b4-deny-dir-act` |
| 清理 → 还原（批5） | 4 件（含只读位、非整秒 tick `639333306001234567`），bytes/SHA/tick/只读位 **4/4 全相等** | `evidence/b5-clean-a`、`b5-restore-i-cli` |
| GUI 内真清理（批7） | 6 件全中，含非整秒 tick `134422074001234567`，随后归藏页复生 4 项 **6/6 全中** | `evidence/b7-gui-clean/pre-d.tsv`、`post-d.tsv`、`d3-restore-done.png` |
| 单实例 | 第二实例原文取证：`already running: 另有一个 Dustless 正在运行…（exit 0）` | `evidence/b6-*` |
| 托盘图标开关 | 两态实测（托盘开/关） | `evidence/b6-*` |

## 确证缺陷

**D1（唯一 fail）：托盘菜单「设置」落到「搬迁（旧引擎）」页。**
静态根因 `native/src/tray.rs: CMD_SETTINGS => request_page(3)`；3 是 `PAGE_MOVE`、设置是 `PAGE_SETTINGS=5`。同时 `CMD_MOVE => request_page(2)`，2 是「应用与自定义」，与文案「搬家迁移」也不符。
**已在 0.26.2 修**，并把「菜单项 → 页码」抽成纯函数加断言（详见 `RELEASE-NOTES-0.26.2.md`）。但 0.26.2 二进制上的托盘点击**没有复验**（主代理侧 `omni_device_use` 连续超时）。

## 观察项（不判缺陷，但要记住）

- **O1** 搬迁检查阶段对「拒读目录」枚举出 0 文件仍报 `ok=true`，要到 apply 阶段才被改名失败挡住。界面结论是对的（点出 Win32 5、按钮禁用、不半搬），但**检查阶段本该拦**。未修。
- **O2** 体检首轮 60s 内跑不完，按钮停在「扫描中…」。是否属正常耗时未判。
- **O5** GUI 清理完成后状态栏停在「正在测量速度 · 正在估算」，没给「已释放 X MB」汇总；释放字节只能从清单行读。**属反馈缺口，未修。**
- **O6** 复生后清单行仍标绿色「可复生」（回收站 `$R` 副本未清）。是否应转「已复生」未定。
- **O7** 托盘菜单「退出」本轮未闭环（前台抢占导致点击落空），退出分支 `EXITING=true` + `PostMessage WM_CLOSE` 未拿到像素证据。

## BLOCKED / NOTRUN 说明

- BLOCKED 4：原生文件夹对话框（2，能弹出但脚本选不了目录）、托盘左键图标、菜单「退出」。
- NOTRUN 43：各页次级按钮、错误分支、危险确认弹窗等。这些**没有证据**，不许当成能用。

## 反驳位

- 所有证据来自 0.25.8 快照；0.26.0/0.26.1/0.26.2 的界面改动（页路由、清单裁剪、扫描并行）没有在这套截图里体现。
- 单实例、托盘两态这类结论依赖进程枚举，脚本自身出过「按进程名杀错」的错（见 `defects.md` 已排除项），说明 harness 有误报史。
- 「38/90 通过」不等于「产品成熟」：通过项集中在主路径，错误处理与边界几乎空白。
