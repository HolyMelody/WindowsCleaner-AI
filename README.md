> [!NOTE]
> **这是自用增强版（不是上游原版）**，上游原始仓库：**https://github.com/darkmatter2048/WindowsCleaner**（找不到本版的下一手来源时，请从这里开始）。
> 新增 AI 工具清理、微信/QQ 缓存、开发缓存、系统升级残留、本地模型清理、绿色软件识别、回收站删除与一键撤销、危险项分级。
> 功能与安全模型见 [AI-EDITION.md](AI-EDITION.md)，能力边界与未做项见 [ROADMAP.md](ROADMAP.md)，外部工具外包清单见下方"外部工具"一节。
<div align=center>
<img src="src-tauri/icons/logo.png" width="150" height="150">

<h1>Windows Cleaner</h1>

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

- 「通用清理」新增 **AI 工具清理**（18 款客户端、97 条路径）与 **微信 / QQ 缓存**（自动识别移到其他盘的数据目录）。
- 「通用清理」还新增 **第三方软件缓存**（约 30 条规则）、**商店应用缓存**、**浏览器缓存**（全 Profile）、**开发缓存**（NuGet / Maven / VS Code / Unity / Android / vcpkg）。
- 删除默认进回收站，可在 `%APPDATA%\wc.dyblog.online\config.json` 里关闭；支持路径黑名单与额外扫描根目录。
- 每次清理把大小与路径记到 `%APPDATA%\wc.dyblog.online\last-clean.tsv`，便于事后核对。
- 路径解析不写死：应用配置 → 注册表安装路径 → 全卷浅层探测 → 用户自定义根目录。
- 自定义清理里，**推荐项默认勾上，危险项标红且默认不勾**；点「按推荐选择」一次到位。
- **AI 分析两种切口**：导出 `wc-ai-snapshot.json` 给外部 AI 判断该删哪些；或挂 `wc-mcp.exe`（stdio MCP，含 `scan_summary` / `list_candidates` / `explain_option` / `propose_clean`）让本机 AI 直接查询。AI 只出 id 集合，危险项在 Rust 层拦截。
- 只想跑脚本：`scripts/ai-cache-clean.ps1 -DryRun`。

详见 [AI-EDITION.md](AI-EDITION.md)、[AI-TOOLS.md](AI-TOOLS.md) 与 [ROADMAP.md](ROADMAP.md)。
