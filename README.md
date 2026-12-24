> [!NOTE]
> **这是自用增强版（不是上游原版）**，上游原始仓库：**https://github.com/darkmatter2048/WindowsCleaner**（找不到本版的下一手来源时，请从这里开始）。
> 产品名 **Dustless**（v0.16.0 起；旧名 OmniSweep），仓库名沿用 `WindowsCleaner-AI`（避免已发出去的下载链接失效）。
> 新增 AI 工具清理（19 款客户端）、微信/QQ 缓存、第三方软件缓存、开发缓存、系统升级残留、本地模型清理、绿色软件识别、回收站删除与一键撤销、危险项分级、C 盘空间体检、AI 分析（CLI / 导出诊断包 / 本机 MCP）。
> v0.10.0：主界面重做为深色极简（偈子标题、可用空间大字、C 盘卡直达专清），修好"托盘点不回来"，加单实例保护。
> v0.11.0：主窗改成 3:2 横版，偈子单行、内嵌宋体子集，右侧留出第二层；撤掉捐赠，关于页只留上游与本仓库两个地址。
> v0.12.0：界面从 Tauri（Rust + WebView2 + React）换成**纯 Rust + Slint 原生渲染**——同一个窗口不再需要浏览器内核，包体约 7 MB、常驻内存约为上一版的四分之一；补齐搬家迁移、撤销上次清理、托盘右键菜单、设置页排除路径可编辑，C 盘专清改成真清（先算再清，清完报数字）。
> v0.13.0：界面推翻重做——**单窗口 + 左侧栏切页**（不再一个功能开一个窗口），只有概览页是黑色，其余四页改成纸白；页面名改用道家语汇（虚室 / 涤除 / 徙 / 守静 / 玄同），字体子集扩到 GB2312 全表 6763 字，程序图标换成太极。
> v0.14.0：第二轮界面重做——概览页改成**左半边墨、右半边纸**，C 盘容量用**太极 + 八卦**读（甲螺旋 / 乙太极八卦 / 丙太极旋转三种读法，右上角可切），其他盘用**整朵莲花**（墨从底座往上浸）；清理时**黑水**从太极盘底流进左栏，卦环同步转 200°；新增「黄庭」（C 盘专清）、「自度」（自定路径清理）、「归藏」（按来源范围撤回）三页；标题栏补「铺满工作区」，**启动不再扫盘**（点太极才重新观测）。
> v0.15.0：**全屏真放大**（窗口不再写死尺寸，铺满工作区后重新排版）、**进页面一律不干活**（扫盘、量体积全部要人点一下，切页不再卡住）、拂拭加**墨线进度 + 剩余时间 + 正在清哪一项**、拂拭右边常驻**可清量**、清理时太极持续转、黑水一路流到左栏、清理记录**懒加载**（翻开才读）、自定义清理补回**原版自定义路径 + AI 专清 + 卡片式规则库**、七个页面名改回白话（古语降为副标题）。
> v0.16.0：改名 **Dustless**；修「已清比总量还大」的分母 bug；左栏可折到 56px 窄条（只留单字 + ≡ 展开）；标题栏改 − □ ×；「自定义清理」改成**我的路径 / AI 专清 / 规则库**三页签（切页签有一道墨线生长），规则库做成大卡片并标**绿=推荐 / 黄=谨慎 / 红=只读**，另加「导入 AI 建议」；归藏那把剑重画成等宽长方体刃、钝尖、斜指右下；全局字号提到 14/12，四页统一极简排版；铺满时窗口句柄按进程 + 标题定位，「□」不再虚点；盘容量改后台量、界面读缓存，点侧栏不再卡一下。
> v0.17.0：**清得动了**——缓存与临时文件改直接删（实测 2748 件/秒；同样的文件走回收站只有 63 件/秒，差四十倍），回收站留给「自度 → 我的路径」里自己指定、整目录一次送走的路径；清单改缓冲写、回收站配额按卷缓存；设置页新增「缓存直接删」开关，默认开，关掉即恢复全部进回收站；修掉「托盘冒出几百枚图标」（托盘项改按固定 GUID 注册，退出时主动删）、「双击 exe 不出窗口只能从托盘叫出来」（单实例改成广播唤醒，不再靠窗口标题找）、「按着任务栏切不走别的程序」（测试脚本把窗口钉成置顶，程序本身没钉）；清理途中首页「剩余」不再变成「—」，进度后面的「约剩 N 秒」改成「约剩 X MB」，正在清的那一行路径放不下就横向慢走；黑水改成真的在流（三层水脉每帧重算相位，只给「甲」，乙丙不画）；左栏重排并把收起改成**整条折到 0**（不留黑带），标题栏左侧浮一个融入白底的 ≡，展开/收起状态写进配置；最小化按钮改用减号。
> v0.18.0：**扫得快、说得清、停得住**——扫描器改手写 `NtQueryDirectoryFile` 批量取条目（原来每文件两次系统调用再加一次路径小写化），目录项属性/大小/时间一次带回；清理途中可以**停**（每批检查一次取消旗，停完不留半截等待）；首页进度区改三态：清理中给「后台清理中 · 可以先最小化 · 暂时别关」+「收进托盘」「停止」，清完给「清理完成 · 现在可以关了」+「关闭」，标题栏 × 悬停写明「关闭（下次启动继续收尾）」；进度条换成**落墨计时**（墨按进度往右浸、末端积墨脚，清完一滴墨落下去消失）+ 太极盘 6 秒一轮轻微呼吸；设置页补「清除缓存」（安全）与「重置全部数据」（二次确认，写明搬迁账本清掉后无法一键搬回）两颗按钮；归藏加一行朱红提示——缓存直接删的项不过回收站，那里也找不回来；清理中莲台行收起，把位置让给进度。
> v0.18.1：**回收站不再被当文件夹拆**——原来的「回收站」规则把 `C:\$Recycle.Bin` 挂成普通递归目录，只按扩展名删到了 `$I`/`$R` 里名字碰巧是 `.tmp`/`.log` 的那部分，结果是索引与数据错位（数据没了索引还在，点还原报错），空间也几乎没回收，而且只认 C 盘。现在遍历所有固定盘一次清一遍，量体积用 `SHQueryRecycleBinW` 查真实占用，不再遍历几十万文件。清空本身需要管理员权限（`$R` 继承的是原文件的 ACL，普通令牌删不动），所以点清理时会弹一次 UAC，提权后由程序自己删，清完把实际释放的字节数报回来；取消授权就明说没清，不假装成功。同时给所有清理规则加**路径护栏**：`$Recycle.Bin`、`User Data`、`IndexedDB`、`Local Storage`、`Session Storage`、`Sync Data`、`Service Worker`、`CacheStorage`、`System Volume Information`、`WinSxS` 一律不进入——这几处看着像缓存，实际装着浏览器登录态与网站数据库，此前「C 盘 *.log」从盘根递归会把 IndexedDB 的 leveldb 写前日志删掉，表现为隔一阵又要重新登录。
> v0.18.2：**回收站不再把界面卡死**——`SHQueryRecycleBinW` 在「数据已丢、索引还挂着」的回收站上会退化成几十秒到几分钟（实测 311 秒、CPU 只吃 19.8 秒，全在等 I/O），而且会漏报（C 盘 464 个残留文件它报 0）。量体积改为直接读 `$Recycle.Bin\<SID>\` 一层、`$R` 递归求和，1.7 万条目 2.5 秒量完、口径和实际占盘一致。拒绝 UAC 后也不再「尽力清理」——实测 350 秒只从 8.1 GB 里抠出 66 MB、剩下全是 `Access denied`，改为立刻收手并明说「这次没清，想清再点一次、弹窗点「是」」，整轮耗时从 350 秒降到 5.2 秒。测试 `flat_directory_deletes_files_on_multiple_workers` 的字节断言放宽为区间（Defender 会锁住刚建的两个 `.tmp`，v0.18.0 原始代码同样测到 2040），`cargo test` 31 passed / 0 failed。
> v0.19.0：**多了两件事——通用体检、事务化搬迁**。体检页按需扫 207 项（磁盘/应用/浏览器/通信/开发五块），每条都带具体出处（路径、注册表键、字节数），风险分安全/需确认/永不动三档，策略只能往更严改，「永不动」的项目后端会夹回询问、界面也不给修复按钮；修复只做单条，动手前先备份到 `%LOCALAPPDATA%\Dustless\backup\`；能导出 json/tsv/md。搬迁引擎 2 用 journal 事务：copy → verify → 建 junction → 记 done，中途被杀可以 resume 接上，也可以 rollback 把半截暂存清干净；单次抽样校验首尾字节，保留 ACL / ADS / 时间戳与只读隐藏系统属性；不杀进程，靠 `DeviceIoControl` 判断占用；浏览器 `User Data` 整目录拒绝并说明密钥原理，只放行 `Code Cache`。两个入口都能在命令行跑（`--health` / `--move2`）。这版同时把回收站卡死（v0.18.2 的修复）保留在主线，合并时两边无冲突。
> v0.20.0：**搬迁有界面了**。侧栏「工具 → 事务搬迁」：目标根可自选并记住（最近用过的 + 本机固定盘一键点），选一个目录先「检查」——护栏、占用进程、体积、目标盘容量一次问完，搬的时候复制 → 校验 → 建 junction → 记 journal，中途断电或被杀可以在列表里「接着搬」，半截暂存能「退干净」，搬完的能按单条「搬回」（不是批量）。六个默认目录（桌面/下载/音乐/图片/视频/文档）单列一张表，显示当前真实指向；桌面被 OneDrive 接管时直接拒绝并说明原理，不替你关同步。命令行的 `--move2` 全保留。
> v0.23.2：**搬迁页三块重排 · 哪搬到哪写成一句话**。「任意目录」原来把目标根与源目录排成两行同款，谁搬到谁全靠人脑拼；「个人文件夹」只列六行不给去向。这版两页改成同一套骨架：左卡是对象（要搬的目录 / 六个个人文件夹），右卡是目标（当前根、盘符芯片、这一条的去向：源 → 落点），右下只有一颗按钮，卡高 400、右卡 320、栏距 26，与应用页同一套间距字号。个人文件夹补「现在指向」与「占用」两列（体积后台逐项量、量完回填、重扫清缓存），整行可点选，右卡标题随选中变「X 的去向」，已在别的盘的那一项自动反向成「搬回 C 盘」。任意目录的去向行给出完整落点路径，同盘写「只改名」、跨盘写「才复制」，不给耗时估算。排版踩到一条真规律：**嵌套布局在交叉轴上不会被拉伸**——`horizontal-stretch: 1`、`width: parent.width`、外层包 `Rectangle` 三种写法都试过，卡片始终停在 preferred 宽度（左卡 247 逻辑 px，右边留 170 空白）；改用「外层 `Rectangle` + 左右卡显式 `x` 与 `width: parent.width - 346px`」定位后才与应用页同级对齐。
> v0.23.1：**搬迁四页重做 · 取消真的能取消**。v0.23.0 合并搬迁页时用新页顶掉了老入口，用户最喜欢的「应用搬家」逐项清单（哪些搬了、哪些没搬、哪些搬了一半）被藏到 `--move` 后面，而且搬迁完全没法中止。这版把老清单请回**「应用」页**，四个二级页按「搬什么」分：**应用 / 任意目录 / 个人文件夹 / 事务**（原「已知文件夹」改名，第一眼就能懂是桌面那六个目录）；事务页把 40 条目录事务与 20 项应用搬家合成一张卡、两段、整块一起滚，不再两块各露三行。页头下固定一条 34px 状态条：状态点 + 一句人话 + 3px 墨线 + 朱色「取消」。取消不是杀线程：复制/校验阶段取消 = 源目录原样不动、目标半成品删掉、事务账记 `cancelled: true`；删源阶段只承诺「还剩 N 个文件，可续删」。取消位每次按下按钮时清一次、在引擎入口不再清——否则「准备阶段（扫体积、校验空间）按下的取消」会被吃掉，界面表现为点了没反应（本轮实测抓到的真 bug，640 MB / 320 文件跨盘实测三种时机都验证过：源属性仍是 `Directory`、目标 0 残留、暂存 0 残留）。排版补两条新事实：布局子项在交叉轴上会被拉伸（3px 进度条变 22px 粗条，要 `VerticalLayout { alignment: center }` 包一层）、页内容高度上限是 643 逻辑 px（页头 + 状态条 + 页签固定吃掉约 165）。
> v0.23.0：**体检分六类 · 扫描两档 · 搬迁合一页**。体检原来把风险（安全/需确认/永不动）当一级，结果「安全」页里浏览器与系统还原点混在一起，等于没分；现在一级按归属分**总览 / 浏览器 / 通信 / 开发 / 软件 / 系统**，风险退成二级筛选片，每类带条数，切页不重扫。行内可勾选，底部攒着「修复所选」；「全选本类」按当前页与当前筛选算；「修复安全项」按钮上直接写条数，为 0 时变灰写「无可修安全项」；批量修复挪到后台线程，一条一句「正在修 12/62 · 名字」，不再把整窗按住几十秒。扫描分两档：30 分钟内有结果就直接用并写明「快速档：用的是 5 分钟前那一轮」，要实时值按新加的「深度重扫」；扫描途中标题行一直写「正在扫 通信 · 第 4/5 块 · 已用 60.8 秒」，某块超 3 秒补一句慢在哪。搬迁两页并成一页：侧栏一项「搬迁」，页内「搬一个目录 / 已知文件夹 / 最近事务」三个二级页。排版修掉三个真原因：布局子项写 `width: parent.width` 导致整块比视口宽 80px、被 `elide` 的 `Text` 不写 `min-width: 0` 会把右边两列挤出表外、`viewport-height` 取 `max(内容, 自身高)` 会让只有一行结果时那一行飘到表格正中间。
> v0.22.0：**搬迁看得见**。大目录搬到一半不再只有一句「处理中…」：提示下面多一条 3px 墨线，写「复制中 350.0 MB / 800.0 MB · 350 个文件 · f35.bin」，数字来自每个文件复制完的真实计数，校验段与收尾段各有各的说法，搬完自动收掉。事务搬迁页整页可滚，事务卡片高度跟条数走，不再把第二行裁成半截；已知文件夹六行提到事务列表上面，常用入口不被历史记录挤走。另外补了两处「话别误导」：点完「检查」立刻点「搬这一条」时，晚到的检查结果不会再拿「源旁边有残留暂存目录」盖掉「正在搬」；中断后源已被改名成 `.<名字>.dustless-moving` 时，直接说明「东西在，去事务列表点『接着搬』」，不再只报「源不存在」。
> v0.21.0：**权限摆在明面上**。标题栏最右加一颗胶囊：普通权限时写「普通权限 · 提权」，点它走标准 UAC 重新拉起自己——同意就换成管理员实例接着跑，拒绝就原地变「未提权 · 再试」并浮一句原因，什么都不改。提权重启会带上当前页号（`--page`），落回管理员实例还停在你刚才那一页。清理汇总里「无权限 N」后面直接接下一步：非管理员写「点右上角『提权』可再清一批」，已是管理员写「剩下的属系统自保护」。默认目录也能**搬回**了：复制回原位 → 逐项校验 → 改回原指向 → 删副本，任一步失败都停手、保留现状、说清卡在哪。搬迁页排版收了第二轮：目标根按钮分宽窄两档（纯盘符不再撑成一长条），事务行加时间戳、去掉裸 id 与重复的「已归档」，已知文件夹加分隔线与「搬回」。
> 下载：[GitHub Releases](https://github.com/HolyMelody/WindowsCleaner-AI/releases) · [Gitee Releases](https://gitee.com/xyh0817/WindowsCleaner-AI/releases)
> 功能与安全模型见 [AI-EDITION.md](AI-EDITION.md)，能力边界与未做项见 [ROADMAP.md](ROADMAP.md)，**算法与引擎的技术账**（问题、试过的方案、代价、竞品对照、可复用清单）见 [docs/ENGINE-NOTES.md](docs/ENGINE-NOTES.md)，**四个功能的速度边界**（官方文档 / 论坛 / 开源项目的调研长文）见 [docs/CLEANUP-SPEED.md](docs/CLEANUP-SPEED.md)，外部工具外包清单见下方"外部工具"一节，完整用法见下方[「用法」](#用法)。
<div align=center>
<img src="src-tauri/icons/logo.png" width="150" height="150">

<h1>Dustless</h1>

Windows 一站式清理：系统垃圾 + AI 客户端 + 社交软件缓存 + 开发缓存 + 第三方软件缓存，默认进回收站、可撤销、危险项分级。

[English version](README.en.md) | [Русская версия](README.ru.md)

<p>
<img src="https://img.shields.io/github/downloads/darkmatter2048/WindowsCleaner/total" alt="downloads" />
<img src="https://img.shields.io/github/stars/darkmatter2048/WindowsCleaner" alt="stars" />
<img src="https://img.shields.io/github/v/release/darkmatter2048/WindowsCleaner" alt="latest-release" />
</p>
<p>
<a href="https://dyblog.online/donate"><img src="https://img.shields.io/badge/Donate-Buy%20Me%20A%20Coffee-yellow" alt="Buy Me A Coffee" /></a>
<a href="http://qm.qq.com/cgi-bin/qm/qr?_wv=1027&k=Wgxe7QkwqIYfSkIqIP2hnwGHWKMdZY58&authKey=lam7sd2TUpdZ1VLrIR%2FyQzYYGcO3SDaLqDpIfWNw7hSA8Df0ZiyEWT5Wm3RTA6Rx&noverify=0&group_code=868824052"><img src="https://img.shields.io/badge/QQ群1-868824052-blue" alt="QQ Group" /></a>
<a href="https://qm.qq.com/q/dqyQ3sxSHC"><img src="https://img.shields.io/badge/QQ群2-1030016834-blue" alt="QQ Group" /></a>
<a href="https://t.me/+kRK2MIVK5d80MTA1"><img src="https://img.shields.io/badge/Telegram-Group-blue" alt="Telegram Group" /></a>
</p>
</div>

> [!CAUTION]  
> 
> #### 🔔 如有一般性问题请前往[Discussions](https://github.com/darkmatter2048/WindowsCleaner/discussions)讨论区，***Issues* 仅用于错误报告和功能请求！**

## 主界面

![主界面](readme/ui.jpg)

## 用法

### 0. 拿到什么

| 文件 | 说明 |
| --- | --- |
| `Dustless-v0.18.0.exe` | 主程序（原生版）。纯 Rust + Slint，双击即用，不装服务、不写注册表、不常驻后台 |
| `Dustless-v0.16.0.exe` | 上一版。新版出问题时可对照 |
| `OmniSweep-v0.15.0.exe` | 上一版（改名前）。新版出问题时可对照 |
| `OmniSweep-v0.14.0.exe` | 上一版（太极量规那版）。新版出问题时可对照 |
| `OmniSweep-v0.13.0.exe` | 上一版（左黑右白之前的一版）。新版出问题时可对照 |
| `OmniSweep-v0.12.0.exe` | 上一版（五个独立窗口）。单窗口版出问题时可对照 |
| `OmniSweep-v0.11.0.exe` | 上一版（Tauri / WebView2 界面），约 18 MB。原生版出问题时可对照 |
| `omnisweep-cli-v0.11.0.exe` | 命令行。给脚本、定时任务、任何有终端的 AI 用；只读清单 + 提建议 |
| `omnisweep-mcp-v0.11.0.exe` | 可选。MCP 服务端，给只有聊天界面、开不了终端的 AI 客户端用 |

不需要安装，也不需要卸载程序——删掉 exe 就没了。配置、日志、清理清单、迁移记录都在 `%APPDATA%\wc.dyblog.online\`（沿用上游应用 ID，升级不会丢配置）。

### 1. 一键清理

启动后只有一个 1040×680 的窗口（可铺满工作区，铺满后整页跟着重排）：左边 200px 常驻墨色栏，七个页名一律白话——概览 / C 盘清理 / 自定义清理 / 应用搬家 / 清理记录 / 设置 / 关于，点 ≡ 可把左栏折到 56px 窄条（只留单字），再点一次展开；切页只换右边那块内容，不为每个功能开新窗口。进页面不自动干活：扫盘、量体积、读清单都得点一下，「点不动」和「一卡一卡」就是这么消掉的（盘容量改在后台量，界面只读缓存）。

概览页是左黑右白：左半边就是那条墨色栏，右半边一张纸。纸中央一只 300px 的**太极**读 C 盘已用／未用——默认「乙」真太极 + 先天八卦，一卦一成二五，用掉的挂黑、没用的挂枯；右上角三格按钮切换甲（螺旋双鱼，按面积分黑白）、乙、丙（太极旋转，外环一青点当刻度）。太极下面是「剩余 X GB」，再下面一句「一念谓之离，一念谓之留」和一颗「拂拭」。底部一行**整朵莲花**，每朵是一个非 C 盘，墨从底座往上浸到已用比例。点太极即重新观测各盘，**启动时不扫盘**。

按下「拂拭」，太极持续转、墨从盘底拉成一道水脉一路流进左侧黑栏，按钮右边那颗小字是这一轮能清多少；清理期间按钮下方长出一条 1px 墨线，右边写「已清 / 总量 · 约剩 N 秒」，下面一行是**正在清的那一项的路径**——不用猜还剩多久。清完一行「清净灵台燕留痕」。动画只在清理这段时间开，按 15 帧限帧跑，平时静置不耗 CPU。其余六页一律纸白（#F7F6F2），装饰只用石青，朱色只给危险项。

页面名的古语来源留在副标题：《道德经》第十一章「当其无，有室之用」——器物的用处不在实心部分，在空出来的部分，正好是清理软件本身；「涤除玄览」「致虚极，守静笃」「和其光，同其尘」同理。导航只用白话，古语只当一句文案，不做滚动动画。

窗口是唯一的：程序启动只建这一个窗口，所有页面都是它的子树。点 X 按设置决定是退出还是收进托盘，托盘里点打开会把这个窗口重新叫到前面，不会再另起一个进程。后台的更新检查推到启动 15 秒后，不跟界面抢时间。

一键清理只跑"安全且推荐"的 20 项，危险项在代码层就被排除了，所以不会弹确认框，也不会有勾选陷阱。关闭按钮默认退出进程，可在设置里改成最小化到托盘。

### 2. 黄庭（C 盘专清）

黄庭页只看 C 盘，回答"空间都去哪了"和"能清掉多少"。上半是三行大字（剩余 / 已用 / 未用）和一条细进度线，接着「空间都去哪了」，下面是可勾的清项列表——28 项逐项量体积边量边填，整轮最多 9 秒、单项最多 900ms，量不完的标「未量」，不为一两个大目录把整张表拖住。

- **空间都去哪了**：Windows、Program Files、Program Files (x86)、ProgramData、AppData、回收站，外加 `pagefile.sys` / `hiberfil.sys` / `swapfile.sys`。打开时先给一份约 1 秒的快速估算，紧接着自动跑一遍精算（一般 5–60 秒，读盘慢的机器更久），回来把数字替换掉。精算结果缓存 24 小时，第二天打开是秒开。`C:\Windows` 只给 20 秒预算——它几十万文件，数完要几分钟，而它又不是能删的东西，所以那一行显示 `≥` 开头的下界并注明「只统计了一部分」。
- **能搬的地方**：npm、pnpm、pip、Cargo、Go、Gradle、Maven、NuGet、HuggingFace、Ollama、VS Code 扩展、Android 虚拟设备、Docker 的 WSL 数据、WSL 发行版 vhdx。每一项给出当前体积、默认路径、搬迁后的代价（是否要重新下载、IDE 会不会找不到）。界面只提供"复制命令"和"打开文件夹"，不替你改环境变量——搬开发缓存这事一旦自动化，坏的是编译环境。
- **新装软件默认去哪儿**：读注册表里 `ProgramFilesDir` / `ProgramFilesDir (x86)` 的现值，并给出一条可复制的 `reg add` 命令。它只影响之后新装的软件，已经装好的不动，需要管理员权限并重启。这里不自动写注册表：改错了，后面装的所有软件都会散到错的盘上。
- **四项只报告不删**（红框、写清代价）：Windows.old（回退上一版系统的唯一入口）、Maven 本地仓库、NuGet 全局包、`C:\Windows\Installer`（删了以后修复安装会缺文件）。这些只是"占地方"，不是"垃圾"。

对应命令行：

```powershell
omnisweep-cli disk           # 读缓存，秒回
omnisweep-cli disk --json    # 机器可读
omnisweep-cli disk --force   # 强制精算，忽略缓存
```

未数完的项在终端里同样显示 `≥` 下界，不会用偏小的数字冒充总量。

### 3. 自度（自定路径清理）

「自度」页管自己加的路径：点「+ 路径」选一个目录，加入列表，重扫量体积，一键清到回收站——每一条都记进清单，来源标「自度」，回不去就在归藏页按这一批撤回。加进去之前会做路径校验：系统目录、盘符根、桌面与文档这类地方直接拦下，父级误选也拦。

下面那份是规则库清单（28 项各自清什么、多大、删了会怎样），只读，只为"我到底在清什么"这个问题存在。

### 4. 涤除：28 项清项

分四组：系统垃圾、应用缓存、开发缓存、高风险操作。每张卡片带一个彩色标签：

- **绿色「推荐」**——默认勾上，删了会自动重建
- **灰色「不建议默认清」**——可以勾，但默认不勾，删了要重新配置或重新下载
- **琥珀色「不进回收站·不可恢复」**——目标在系统目录，回收站接不住，删了就是删了
- **红色「危险」**——系统还原点、休眠文件、清空回收站、系统升级残留；默认不勾，勾了要二次确认，一键清理和定时清理永远跳过

右上角「按推荐选择」一键回到推荐状态。上一次的选择会被记住，但危险项永远不会被继承——上次手滑勾过，下次不会替你再勾上。

### 5. 归藏（撤回）

归藏页把清掉的东西按来源列出来：全部 / 涤除 / 自度三个范围签，每一行是原路径、来源和体积，绿点表示还在回收站里、能拿回来，写了「已失效」的表示回收站里已经找不到了（被清空或被挤掉）。点「尽复此范围」只回滚这一批。

清单 `%APPDATA%\wc.dyblog.online\last-clean.tsv` 现在是三列（字节 / 来源 / 路径）滚动流水，追加写、超过 400 行自动裁头——清一次自度不会再抹掉涤除那批记录。旧的两列清单照样能读，来源记作「旧记录」。

一件东西比这条卷的回收站配额还大时，Windows 会绕过回收站直接永久删除（`FOF_ALLOWUNDO` 在"装不下"这件事上不生效）。程序现在先比配额，装不下的**跳过并标注**，不再假装它进了回收站。

程序关了也能救：

```powershell
.\scripts\restore-clean.ps1 -DryRun      # 先看清单里记了什么
.\scripts\restore-clean.ps1              # 从回收站搬回去
.\scripts\restore-clean.ps1 -Hours 72    # 扩大时间窗（默认 24 小时）
.\scripts\restore-clean.ps1 -RestoreAll  # 时间窗内回收站全部还原（慎用）
```

有 10 项（系统临时目录、系统日志、SoftwareDistribution、Prefetch、Windows.old 等）位于回收站接不住的位置，直接删除、无法撤销。结果弹窗会单独写一句"其中 N 项已直接删除、无法撤销"，不会把这两件事混着说。

### 6. 命令行（首选，给 AI 和脚本用）

`omnisweep-cli.exe` 不需要界面，输出就是 stdout，任何有终端的 agent 一行命令就能取到数据。

```powershell
omnisweep-cli scan                                  # 汇总表：28 项、各自多大、什么状态
omnisweep-cli scan --json                           # 机器可读，直接丢给模型或 jq
omnisweep-cli list --safe-only --min-mb 50          # 只列推荐且大于 50 MB 的项
omnisweep-cli list --json --limit 10                # 前 10 大
omnisweep-cli explain ai_tools                      # 单项：是什么、多大、删了会怎样
omnisweep-cli propose --ids user_temp,dev_caches    # 写建议文件，界面上弹出提示等你确认
omnisweep-cli export --out D:\tmp\snap.json         # 导出诊断包
omnisweep-cli scan --fresh                          # 重新扫一遍（默认读缓存，5–15 秒）
omnisweep-cli disk                                  # C 盘体检：读 24 小时缓存，秒回
omnisweep-cli disk --json                           # 同上，机器可读
omnisweep-cli disk --force                          # 强制精算（约 5–60 秒）
```

设计边界：

- **命令行不删东西**。删除要有回收站、清单、撤销链，这些只有主程序里那套逻辑齐全。命令行只到"提建议"为止，`propose` 写的是 `%APPDATA%\wc.dyblog.online\ai-proposal.json`，主程序读到后在界面上勾给你看，最后一下仍然由人点。
- **危险项在写入前就被剔除**。`propose --ids restore_points` 会被拒绝并打印原因，不是只在界面上拦。
- **退出码**：`0` 正常，`1` 运行错误，`2` 参数或 id 不存在，`3` 全部被拒。脚本里可以直接判断。

一次典型对话（agent 侧）：

```text
> omnisweep-cli list --json --safe-only --min-mb 100
[ { "id": "user_temp", "bytes": 5846571008, ... }, ... ]
> omnisweep-cli propose --ids user_temp,apps_cache --reason "例行清理"
已提交 2 项建议，界面会同步勾选（仍要自己点清理）
```

#### 无界面直跑（`--ai`，0.25 起）

给"一次跑完、只要一行结果"的场景：不做交互界面，直接出 NDJSON。

```bash
omnisweep-native.exe --ai list                              # 可清项清单（JSON 数组）
omnisweep-native.exe --ai scan --json                       # 只扫不删
omnisweep-native.exe --ai clean --items thumbnails --dry-run # 预演
omnisweep-native.exe --ai clean --items thumbnails          # 真删
```

- **开关必须跟在动词后面**：`--ai --dry-run` 是错的（exit 2），要写成 `--ai clean --dry-run`。
- **动词只有三个**：`list` / `scan` / `clean`。
- **退出码**：`0` 全成、`2` 参数错、`3` 部分失败、`4` 整批系统级项且未提权。
- **结束那一行的字段**（别只看 `freed_bytes`）：
  - `freed_bytes` —— 结束后盘面实际多出来的字节数。走回收站时通常≈0，因为文件搬进 `$R` 还没释放。
  - `processable_bytes` —— 本次成功移除的体积（成功处理量，与盘面差是两回事）。
  - `items_cleaned` —— 成功件数。
  - `recycled_items` / `channel` —— 进回收站的有几件；`channel` 是 `recycle` / `direct` / `mixed`，按实况计数推出来，不按配置猜。
  - `skipped_denied` / `skipped_locked` / `skipped_full` —— 因权限、占用、分区满跳过的件数。
- 完整字段表、样例行与实测表见 [`docs/AI-CLI-CONTRACT.md`](docs/AI-CLI-CONTRACT.md)。

### 7. AI 分析

清理规则解决的是"已知该删的地方"，规则之外的东西需要判断力。这里提供两条路，都不把删除权交给模型。

#### A. 导出诊断包，交给任意 AI

1. 自定义清理 → 右上角「导出 AI 诊断」
2. 桌面生成 `wc-ai-snapshot.json`（同时写一份到 `%APPDATA%\wc.dyblog.online\`），内容是每项的体积、风险、是否推荐、删了会怎样
3. 把文件丢给任意 AI，让它按文件里的 `instruction` 回答
4. AI 只回一个 JSON：`{"drop":["user_temp","cache_..."],"keep":["ai_tools"],"reason":"..."}`
5. 把这段保存成桌面的 `wc-ai-suggestion.json`
6. 回来点「导入 AI 建议」——合法 id 自动勾上，危险项一律拒绝，被拒的 id 会列在提示条里
7. 自己扫一眼，再点清理

#### B. 本机 MCP，让 AI 直接查

```json
{
  "mcpServers": {
    "omnisweep": {
      "command": "D:\\Wu\\OmniSweep\\release\\omnisweep-mcp-v0.7.0.exe",
      "args": []
    }
  }
}
```

四个工具：

| 工具 | 作用 |
| --- | --- |
| `scan_summary` | 各分项体积与风险汇总 |
| `list_candidates` | 候选清单；`safe_only` 只返回推荐且不危险的项 |
| `explain_option` | 单项是什么、删了会怎样、能不能撤销 |
| `propose_clean` | 把建议写进 `ai-proposal.json`，程序下次启动时弹提示，不执行删除 |

MCP 读的是同一份快照，所以要先在界面点过一次「导出 AI 诊断」。`propose_clean` 只改勾选状态，删除按钮仍然要人点。

### 8. 不打开界面，只跑脚本

```powershell
.\scripts\ai-cache-clean.ps1 -DryRun   # 只列清单和体积
.\scripts\ai-cache-clean.ps1           # 预览 → 确认后执行
.\scripts\ai-cache-clean.ps1 -Yes      # 不确认直接清
.\scripts\ai-cache-clean.ps1 -Residue  # 顺带扫卸载残留
```

脚本与程序用同一套路径规则，任何一台 Windows 上都能直接跑：目录不存在就跳过，文件被占用也跳过。

### 9. 配置

`%APPDATA%\wc.dyblog.online\config.json`，不存在时全部走默认值。

```json
{
  "recycle": true,
  "manifest": true,
  "exclude": ["D:\\我的资料", "E:\\工作"],
  "extra_roots": ["E:\\app", "D:\\Portable"]
}
```

| 字段 | 默认 | 作用 |
| --- | --- | --- |
| `recycle` | `true` | 是否走回收站。关掉=直接删除，不建议 |
| `manifest` | `true` | 是否写 `last-clean.tsv`。关掉就没有撤销 |
| `exclude` | `[]` | 路径前缀黑名单，命中一律跳过，不区分大小写 |
| `extra_roots` | `[]` | 额外扫描根目录，给装在 D:/E: 的软件用 |

### 10. 搬家与用户文件夹迁移

- **软件搬家**：选目录 → 目标位置 → 搬完自动建 junction 并写 `MovedApps\*.wc-move.json`
- **撤回**：同一面板的「迁移记录」列出全部搬迁，任何一条都能撤回；软件改了名、注册表项丢了也能撤回，因为记录是独立文件
- **用户文件夹迁移**（桌面、文档、下载等）：迁移时下拉选目标盘，原路径持久化在 `folder-moves.json`，重启程序后依然能撤回。复制失败自动重试 3 次
- **绿色软件**：不需要注册表，装在 `E:\app`、`D:\Tools` 这类目录下的免安装程序也能识别成搬家候选

### 11. 安全边界

1. 能进回收站的一律进回收站，只有回收站物理上接不住的目录才直接删
2. 危险项默认不勾、红色标记、执行前二次确认，定时与一键清理在代码层再拦一次
3. 只动缓存、日志、临时文件、更新包、缩略图。会话记录、登录状态、聊天内容、本地工作区、自己写的代码都在规则之外
4. 微信/QQ 只清 cache、temp、xweb、旧版 Applet、libcef；`msg\attach`、`msg\file`、`db_storage`、表情一条不碰
5. 不自动改注册表。Defender、Windows 更新、页面文件这类开关每项都带「恢复默认」
6. 每次清理留清单，不在清单里的文件不会被本工具动

### 12. 常见问题

**清理会不会丢会话？** 不会。会话在 `Local Storage`、`IndexedDB`、`Session Storage` 里，清理只碰 `Cache`、`Code Cache`、`GPUCache`、日志目录。

**为什么有的项显示 0 B？** 路径不存在，或者目标在磁盘根目录（`C:\*.tmp` 这类规则会被整盘跳过，避免遍历整个分区）。测量有 6 秒预算，显示的体积是下限估计。

**为什么清完后第一次打开软件变慢？** 缓存被删了，第一次要重建。之后恢复正常。

**和朋友一起用怎么分发？** 直接把 exe 发给对方，或者从 Releases 下载。项目是 CC BY-NC-SA 4.0：自用、修改、分享都行，别商用。

## 外部工具（外包说明）

这个增强版不重复造轮子。机器上如果已经装了专业工具，扫描与卸载这类"别人做得更好"的活直接外包给它；规则判定、危险分级、回收站删除、清理清单与撤销这些**必须自己做**的部分不外放，因为第三方工具不提供可撤回的保证。

| 外包给谁 | 用在哪 | 许可证 | 原始仓库 / 官网 |
| --- | --- | --- | --- |
| WinShun（Win顺） | 大文件榜：读它的全盘索引做 Top-N 排序（本机 173 万项，查询 0.4 秒） | MIT | https://github.com/LingCore/WinShun |
| Everything | 索引回退：Win顺 不在时用 `es.exe` 查询 | 免费闭源 | https://www.voidtools.com/ |
| Bulk Crap Uninstaller | 卸载与卸载残留交叉校验（`BCU-console.exe`，需管理员） | Apache-2.0 | https://github.com/Klocman/Bulk-Crap-Uninstaller |
| MangoDisk | 可视化深链：在应用里跳到对应目录的磁盘占用图 | GPL-3.0 | https://github.com/harry0703/MangoDisk |
| SpaceSniffer | 可视化深链（替代项） | 免费闭源 | http://www.udara.com/spacesniffer/ |
| Uninstalr | 批量卸载（替代项） | 免费闭源 | https://uninstalr.com/ |
| DISM（Windows 自带） | 组件存储清理（`Dism /StartComponentCleanup`） | 系统组件 | https://learn.microsoft.com/windows-hardware/manufacture/desktop/dism |

**降级策略**：这些工具都是可选的。探测不到就自动回退——Win顺 缺失 → Everything → 内置目录遍历，功能不会缺失，只是变慢。界面"磁盘分析"区会显示本次扫描用的到底是哪一层（`本次扫描来源：Win顺索引`），不会把内置扫描伪装成外部索引。

**为什么不全外包**：清理这件事的风险集中在"删错"和"删了回不来"。BCU 和 Win顺 都能删，但它们不负责给你一份可回放的清单、不接受回收站策略、也没有一键撤销。所以删除动作、撤销链、危险项颜色分级留在本工具内，这是它存在的理由。

## 贡献者

<a href="https://github.com/darkmatter2048/WindowsCleaner/graphs/contributors">
  <img src="https://contrib.rocks/image?repo=darkmatter2048/WindowsCleaner" />
</a>

## 鸣谢

我真的很感谢所有支持我在GitHub上的开源工作的优秀人士和企业。

<table>
  <tr>
    <td>
      <img alt="SignPath" src="https://signpath.org/assets/favicon-50x50.png" />
    </td>
    <td>
    Free code signing on Windows provided by <a href="https://signpath.io">SignPath.io</a>, certficate by <a href="https://signpath.org/">SignPath Foundation</a>
    </td>
  </tr>
  <tr>
    <td>
      <img alt="玄离199" src="https://i0.hdslb.com/bfs/face/8a70069e1dc9ab89c1d688c2cefd3596864315ea.jpg@240w_240h_1c_1s_!web-avatar-search-videos.webp" width="50" height="50" style="border-radius: 50%;" />
    </td>
    <td>
    感谢<a href="https://space.bilibili.com/67079745?from=dyblog.online">玄离199</a>的安利，很意外，也很惊喜🥳<a href="https://www.bilibili.com/video/BV1VmLozrEDE">视频地址</a>
    </td>
    </td>
  </tr>
  <tr>
    <td>
      <img alt="资源汇社区" src="https://i0.hdslb.com/bfs/face/49155e68a6271ee9f2129ae4318a59454841ca5b.jpg@240w_240h_1c_1s_!web-avatar-search-videos.webp" width="50" height="50" style="border-radius: 50%;" />
    </td>
    <td>
    感谢<a href="https://space.bilibili.com/175870152?from=dyblog.online">资源汇社区</a>的安利🥳<a href="https://www.bilibili.com/video/BV1h3gh6aEbJ">视频地址</a>
    </td>
  </tr>
  <tr>
    <td>
      <img alt="HungrySharkNet" src="https://avatars.githubusercontent.com/u/43377427?v=4" width="50" height="50" style="border-radius: 50%;" />
    </td>
    <td>
      感谢 <a href="https://github.com/HungrySharkNet">HungrySharkNet</a>（Alexander Balashov）贡献俄语本地化和俄语文档。
    </td>
  </tr>
</table>

## 收藏数

<a href="https://www.star-history.com/?repos=darkmatter2048%2FWindowsCleaner&type=date&legend=top-left">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=darkmatter2048/WindowsCleaner&type=date&theme=dark&legend=top-left&sealed_token=YcP5zIRg5ZbiDQmF65kGhWYS5iUR_r3kx8GxNaYJ6HX0VEVwn4OyDtxCJQN47Ud4Eu3hLxBZmP2_o2d0nIfz3DWvZAKa8gndcZdF7PuYkila75c64JlkCg" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=darkmatter2048/WindowsCleaner&type=date&legend=top-left&sealed_token=YcP5zIRg5ZbiDQmF65kGhWYS5iUR_r3kx8GxNaYJ6HX0VEVwn4OyDtxCJQN47Ud4Eu3hLxBZmP2_o2d0nIfz3DWvZAKa8gndcZdF7PuYkila75c64JlkCg" />
   <img alt="Star History Chart" src="https://api.star-history.com/chart?repos=darkmatter2048/WindowsCleaner&type=date&legend=top-left&sealed_token=YcP5zIRg5ZbiDQmF65kGhWYS5iUR_r3kx8GxNaYJ6HX0VEVwn4OyDtxCJQN47Ud4Eu3hLxBZmP2_o2d0nIfz3DWvZAKa8gndcZdF7PuYkila75c64JlkCg" />
 </picture>
</a>

## 友情推广

DaYe的朋友们的主页

<table>
  <tr>
    <td>
      <img alt="星之墨辰" src="https://i0.hdslb.com/bfs/face/a4857a7ced78847c725e87b0598f3e09f3ceb094.jpg@240w_240h_1c_1s_!web-avatar-search-videos.webp" width="50" height="50" style="border-radius: 50%;"/>
    </td>
    <td>
    <a href="https://space.bilibili.com/501149848?from=dyblog.online">星之墨辰</a>——互联网中的全能区UP，乃究极宝藏！关注他，你能得到不一样的惊喜！ 合作微信：ZHAO15943546500 粉丝群：149054683</a>
    </td>
  </tr>
  <tr>
    <td>
      <img alt="TC999" src="https://i0.hdslb.com/bfs/face/a584514df6ceaa8f2d5a87360cce8903bceb6aa0.jpg@240w_240h_1c_1s_!web-avatar-search-videos.webp" width="50" height="50" style="border-radius: 50%;"/>
    </td>
    <td>
    <a href="https://space.bilibili.com/648765401">陈生杂物房</a>——WindowsCleaner老版本贡献者之一，佛系UP，随缘更新，外语日本语
    </td>
  </tr>
  <tr>
    <td>
      <img alt="玄夜" src="https://www.sakuraxy.top/favicon.ico" width="50" height="50"/>
    </td>
    <td>
    <a href="https://www.sakuraxy.top/?from=dyblog.online">玄夜の资源站</a>：专心做好一件事——做最好的资源站
    </td>
  </tr>
  <tr>
    <td>
      <img alt="蓝创工坊" src="https://lcgf.xyz/logo-white-bg.webp" width="50" height="50" style="border-radius: 50%;" />
    </td>
    <td>
    <a href="https://lcgf.xyz/?from=dyblog.online">蓝创工坊OPC</a>：记录探索如何激发创新，创新如何产生价值，价值如何上升艺术
    </td>
  </tr>
  <tr>
    <td>
      <img alt="一只莫欣儿" src="https://i0.hdslb.com/bfs/face/36d5f78da5a12f5163efd00c8993151939d6a2e7.jpg@240w_240h_1c_1s_!web-avatar-search-videos.webp" width="50" height="50" style="border-radius: 50%;"/>
    </td>
    <td>
    <a href="https://space.bilibili.com/297566799?from=dyblog.online">一只莫欣儿</a>：我恨人类！！！！一只莫欣儿，成分：开发者、乐子人、动画师、废物</a>
    </td>
  </tr>
  <tr>
    <td>
      <img alt="vladelaina" src="https://vladelaina.com/assets/vladelaina.jpg" width="50" height="50" style="border-radius: 50%;" />
    </td>
    <td>
    <a href="https://vladelaina.com/">vladelaina</a>：信仰开源之道，崇尚 Arch 之美，沉溺二次元世界
    </td>
  </tr>
  <tr>
    <td>
      <img alt="Necream" src="https://avatars.githubusercontent.com/u/99577760?v=4" width="50" height="50" style="border-radius: 50%;" />
    </td>
    <td>
    <a href="https://github.com/Necream">Necream</a>：复刻并尝试二创WindowsCleaner
    </td>
  </tr>
</table>

> [!IMPORTANT]  
>
> ### 🥳 作者最新开源视频制作工具[`简辑`](https://github.com/darkmatter2048/JianJi)正式上线啦！
> ### 🥳 作者最新开源安卓软件[`表情大盗`](https://github.com/darkmatter2048/MemeCapture)正式发行啦！ 
> ### 🥳 作者开发的多功能图片工具箱[PhotoStudio 3](https://dps.dyblog.online/)正式上线啦！


## Copyright & License ⚖

Copyright © 2021-2026.DaYe

<p xmlns:cc="http://creativecommons.org/ns#" xmlns:dct="http://purl.org/dc/terms/"><a property="dct:title" rel="cc:attributionURL" href=#>WindowsCleaner</a> by <a rel="cc:attributionURL dct:creator" property="cc:attributionName" href="https://www.dyblog.online/">DaYe</a> is licensed under <a href="https://creativecommons.org/licenses/by-nc-sa/4.0/?ref=chooser-v1" target="_blank" rel="license noopener noreferrer" style="display:inline-block;">CC BY-NC-SA 4.0<img style="height:22px!important;margin-left:3px;vertical-align:text-bottom;" src="https://mirrors.creativecommons.org/presskit/icons/cc.svg?ref=chooser-v1" alt=""><img style="height:22px!important;margin-left:3px;vertical-align:text-bottom;" src="https://mirrors.creativecommons.org/presskit/icons/by.svg?ref=chooser-v1" alt=""><img style="height:22px!important;margin-left:3px;vertical-align:text-bottom;" src="https://mirrors.creativecommons.org/presskit/icons/nc.svg?ref=chooser-v1" alt=""><img style="height:22px!important;margin-left:3px;vertical-align:text-bottom;" src="https://mirrors.creativecommons.org/presskit/icons/sa.svg?ref=chooser-v1" alt=""></a></p>

---

## AI 工具清理与安全增强（本仓库新增）

> 本仓库是 [WindowsCleaner](https://github.com/darkmatter2048/WindowsCleaner) 的派生版，遵循上游 CC BY-NC-SA 4.0：可修改、可分发，须署名原作者，禁止商用。

- 「通用清理」新增 **AI 工具清理**（19 款客户端、105 条路径）与 **微信 / QQ 缓存**（自动识别移到其他盘的数据目录）。
- 「通用清理」还新增 **第三方软件缓存**（约 30 条规则）、**商店应用缓存**、**浏览器缓存**（全 Profile）、**开发缓存**（NuGet / Maven / VS Code / Unity / Android / vcpkg）。
- 删除默认进回收站，可在 `%APPDATA%\wc.dyblog.online\config.json` 里关闭；支持路径黑名单与额外扫描根目录。
- 每次清理把大小与路径记到 `%APPDATA%\wc.dyblog.online\last-clean.tsv`，便于事后核对。
- 路径解析不写死：应用配置 → 注册表安装路径 → 全卷浅层探测 → 用户自定义根目录。
- 自定义清理里，**推荐项默认勾上，危险项标红且默认不勾**；点「按推荐选择」一次到位。
- **AI 分析两种切口**：导出 `wc-ai-snapshot.json` 给外部 AI 判断该删哪些；或挂 `wc-mcp.exe`（stdio MCP，含 `scan_summary` / `list_candidates` / `explain_option` / `propose_clean`）让本机 AI 直接查询。AI 只出 id 集合，危险项在 Rust 层拦截。
- 只想跑脚本：`scripts/ai-cache-clean.ps1 -DryRun`。

详见 [AI-EDITION.md](AI-EDITION.md)、[AI-TOOLS.md](AI-TOOLS.md) 与 [ROADMAP.md](ROADMAP.md)。
