# Dustless v0.24.7

**这一版解决的是"每次升级都得手动下载 exe 覆盖一遍"** —— 程序现在能自己检查并升级到最新版，且升级前必须通过 sha256 校验。

## 产物

| 项 | 值 |
|---|---|
| 文件 | `omnisweep-native.exe` |
| 大小 | 19,723,776 B |
| sha256 | `a78716c35ababc553727b364af033a5065f119cd8be6bfc9407f76f1d0d17f11` |
| 源码提交 | `9711a65` + 文档提交 |
| 构建档 | `[profile.release]`（LTO / strip / codegen-units=1），构建 1,323 s |
| 验收 | 就绪 17/17（`warnings: []`）、协议 7/7（`passed=true`） |

## 本轮改动

### 1. 自更新通道（新功能）

两条命令行入口：

```bash
# 只检查：输出一行 JSON（current / latest / newer / asset_url / size / sha256）
omnisweep-native.exe --update-check

# 检查 + 下载 + 校验 + 替换（已是最新或校验不过都不会动你自己）
omnisweep-native.exe --update-apply
```

实现要点：

- **不引入新依赖**：下载用系统自带的 `curl.exe`（Windows 10 1803+ 都有），sha256 用系统 bcrypt，复用 `product_check::sha256_file`。
- **网络路径**：先读环境变量（`DUSTLESS_UPDATE_PROXY` → `HTTPS_PROXY` → …），再读系统「Internet 选项」里的代理（Clash / v2rayN 开"系统代理"时写这里）；代理失败会自动回退直连，不会因为代理没开就让检查更新整体失败。
- **断点续传**：下载用 `-C -`，中断后重跑从断点接着下（GitHub 返回 `206` 已实测）。
- **安全底线**：下载完成后比对大小 → 比对 `sha256`（取自 GitHub API 的 `digest` 字段）→ 都通过才替换。校验不过立即丢弃下载文件，自身一个字节都不动。
- **原子替换**：同目录 `rename(exe → exe.old)`（Windows 允许重命名正在运行的可执行文件）→ `rename(exe.new → exe)`；第二步失败会自动把 `.old` 改回原名，不留半成品。
- **限流可读**：匿名访问 GitHub API 是每 IP 每小时 60 次；撞上时给的是中文说明和出路（稍后重试 / 设 `DUSTLESS_UPDATE_TOKEN` / 手动去 Releases 下载），不是一句解析错误。

### 2. 为什么更新源只做 GitHub

实测过 Gitee 的附件下载：

| 端点 | 结果 |
|---|---|
| `https://gitee.com/xyh0817/WindowsCleaner-AI/releases/download/…` 匿名 | **403 Forbidden**（带 UA / Referer 也一样） |
| 加 `?access_token=` 查询参数 | 才可下 —— 但令牌不能打进公开发布的 exe |

所以 Gitee 那端继续作为镜像发布渠道，程序内自更新只走 GitHub。

## 实测

### 网络基线（本机，2026-12-21）

| 项 | 直连 | 走 127.0.0.1:7890 |
|---|---|---|
| `api.github.com` 取 latest | HTTP 200 / 1.01 s | HTTP 200 / 1.17 s |
| `releases/download` 取产物 | **31 KB/s**（60 s 只到 1.9 MB） | **643 KB/s**（19.7 MB 用 30.6 s） |

结论：API 那一步直连就够快，**真正需要代理的是 20 MB 的产物下载**，所以代理优先级与回退做在下载链路上。

### 功能实测（4 组，都是真跑）

| 场景 | 出口 | 结果 |
|---|---|---|
| `--update-check`（0.23.0 测试版） | 0 | `newer:true`、`latest:v0.24.6`、size 19,694,592、sha256 与官方产物一致、`proxy_used=http://127.0.0.1:7890` |
| `--update-apply` 正常升级 | 0 | 30.6 s 下完 19,694,592 B → sha256 与官方 `04dc8b96…c29335` 逐字一致 → 替换成功；`.old` 保留旧文件作回滚点；`.new` 不残留 |
| `--update-apply` 校验失败（`DUSTLESS_UPDATE_TEST_CORRUPT=1` 故意改 1 字节） | 3 | `applied:false`、报"sha256 校验失败，已丢弃下载文件（期望 …，实际 84927da4…）"、**exe 仍是原文件（149,399,333 B 未变）**、`.new` 已删 |
| `--update-apply` 已是最新（0.24.7） | 3 | `applied:false`、"已是最新版本（当前 0.24.7）" |
| 匿名撞限流 | 3 | 中文提示 + 三条出路，不是裸解析错误 |

`cargo test`：**132 passed / 0 failed**（新增版本比较用例；sha256 用例复用既有 `product_check::hash_tests`）。

其中"已是最新（0.24.7）"两行就是用**最终正式产物**（本版 exe 本体）跑的：`current` 报 0.24.7、`latest` 报 v0.24.6、`newer:false`，`--update-apply` 拒绝执行且产物目录只留下 `omnisweep-native.exe` 一个文件（`"已是最新版本（当前 0.24.7）"`，exit 3）。

## 用法

1. 想升级时跑 `omnisweep-native.exe --update-check`，看 `newer` 是否为 `true`。
2. 是就跑 `--update-apply`；成功会输出 `applied:true` 和新旧版本号。
3. 出问题可把同目录 `omnisweep-native.exe.old` 改回 `omnisweep-native.exe` 回滚。

## 已知限制

- **仍无代码签名**：没有真实受信证书，SmartScreen 首次运行仍可能提示"未知发布者"。不做自签冒充——自签证书同样过不了 SmartScreen 的声誉检查，只会多一层虚假提示。
- **匿名 API 限流**：每 IP 每小时 60 次。多人共用出口（公司/校园网）可能撞上；程序会给明确提示。
- **目录不可写时无法自替换**：装在 `Program Files` 且非管理员启动时 `rename` 会失败，程序会原样退出并报"目录可能不可写"，此时需手动下载。
- **GUI 里还没有"检查更新"按钮**：本版只有命令行通道，界面入口待下一轮。
- **只支持 GitHub 源**（理由见上）。
- 测试钩子 `DUSTLESS_UPDATE_TEST_CORRUPT`（只认环境变量 `=1`，用来验证校验拒绝路径）随产物编译，正常运行不会触发。

## 版本线

v0.24.0 → 0.24.1 → 0.24.2 → 0.24.3 → 0.24.4 → 0.24.5 → 0.24.6 → **0.24.7（本版）**

## 复核入口

```bash
# 检查更新（需要能访问 api.github.com）
omnisweep-native.exe --update-check

# 校验产物
certutil -hashfile omnisweep-native.exe SHA256
```

GitHub：https://github.com/HolyMelody/WindowsCleaner-AI/releases/tag/v0.24.7
Gitee：https://gitee.com/xyh0817/WindowsCleaner-AI/releases/tag/v0.24.7
