# Dustless 0.24.8

概览页多了一行字：`v0.24.8 · 检查更新`。点它查，有新版再点它升，升完提示关掉重开即生效。

上一版（0.24.7）把自更新做进了命令行，普通用户摸不到；这一版把它搬到界面上，不动键盘也能升级。

## 产物

| 项 | 值 |
| --- | --- |
| 文件 | `omnisweep-native.exe` |
| 大小 | 19,754,496 B |
| SHA-256 | `0e459ed1afa9c454a4654a4bc54e8f523ebacb2bfb1918293521d986776f4a18` |
| 构建提交 | `2095522` |
| 构建耗时 | 1,101 s（18 min 19 s） |
| 就绪校验 | 17/17 passed，`warnings: []`，exit 0 |
| 协议校验 | 7/7 passed（`p5_live_progress_stream_verified=false`，与历史一致） |

## 这一版改了什么

**入口**：概览页「预计可清理」下方、莲台之上，一行 10.5px 小字，整行可点。清理进行中不显示，避免误触。

**四种状态同一行地方换字**：

| 状态 | 文案 |
| --- | --- |
| 空闲 | `v0.24.8 · 检查更新` |
| 查询中 | `v0.24.8 · 正在查…` |
| 无新版 | `v0.24.8 · 已是最新` |
| 有新版 | `0.24.8 → v0.24.9 · 点此升级` |
| 下载中 | `正在下载 v0.24.9 · 43%` |
| 完成 | `已升级到 v0.24.9 · 关掉重开即生效` |
| 失败 | `没升成 · …（点此重试）` |

**实现要点**：

1. 状态机用一个 `AtomicU8`（IDLE / CHECKING / HAS_UPDATE / DOWNLOADING / DONE），查到的版本信息放 `Mutex<Option<Info>>`，界面线程只读不阻塞。
2. 下载进度不解析 `curl` 输出（那玩意儿带编码和缓冲），改成一个 400 ms 的轮询线程读暂存文件的字节数，除以预期大小出百分比；文件不存在就停在原状态。
3. 所有跨线程回写走 `slint::invoke_from_event_loop` + `Weak<Shell>`，窗口关了也不会往已释放的对象上写。
4. 点击直接复用 0.24.7 的 `update::check` / `update::apply`——查、下、校验、替换全在一个函数里，界面只是把结果翻译成人话。
5. `--home-preview` 只读预览分支也放了真实版本号，截图能核对字号和位置（不写死示例值）。

**为什么不做自动重启**：程序自己把自己替换掉之后，正在跑的进程还是旧映像。自动重启要重新走单实例锁、托盘注册和窗口恢复，失败面比收益大。提示「关掉重开」是当前最稳的口径。

## 已知限制（与上一版相同，未解决）

| 限制 | 说明 |
| --- | --- |
| 无代码签名 | 没有受信证书，SmartScreen 会提「未知发布者」。不做自签冒充，那同样过不了声誉检查，只多一层假提示。 |
| 只走 GitHub | Gitee 的 release 附件匿名下载 403（带 UA / Referer 仍 403），只有带 token 能下，token 不能进 exe。Gitee 继续当镜像发布渠道。 |
| 匿名限流 | GitHub 接口匿名 60 次/小时/IP，撞上会给中文提示；可用 `DUSTLESS_UPDATE_TOKEN` / `GITHUB_TOKEN` 提额度。 |
| 目录不可写 | 程序放在 `Program Files` 这类没有写权限的目录时，替换会失败并回滚，原文提示只读目录。 |
| 下载慢 | `releases/download` 直连约 31 KB/s，走系统代理约 643 KB/s；程序会先读 `DUSTLESS_UPDATE_PROXY` / `HTTPS_PROXY` 和注册表代理，失败自动回退直连。 |

## 版本线

0.24.1 → 0.24.2 → 0.24.3 → 0.24.4 → 0.24.5 → 0.24.6 → 0.24.7（自更新命令行）→ 0.24.8（界面入口）

## 复核

```bash
# 命令行仍然可用
omnisweep-native.exe --update-check
omnisweep-native.exe --update-apply

# 只看界面，不碰单实例锁
omnisweep-native.exe --home-preview --preview-mode 1 --preview-capture home.bmp --preview-width 1180
```


