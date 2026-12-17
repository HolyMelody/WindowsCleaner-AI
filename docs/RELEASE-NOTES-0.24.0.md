# Dustless 0.24.0（原生 Rust 线）

> 本说明只对应下面这一个产物。文中每个数字都来自本轮的构建产物或实际运行，未运行的项一律标注
> `[暂缓，未运行]` 或 `NOT_OBSERVED`，没有把预览当验收、也没有引用旧结论。

## 产物

| 项 | 值 |
|---|---|
| 文件 | `omnisweep-native.exe` |
| 版本 | `0.24.0`（`native/Cargo.toml:3`，包名 `omnisweep-native`） |
| 产物 SHA-256 | `ccb638ddb90cffcaac08bd02beb8dc570fd5be728d975533d0487ced2777f8b5` |
| 字节数 | `19,673,088` |
| 构建 profile | `release`（`[profile.release]`：`opt-level = 3`、`lto = true`、`strip = true`、`codegen-units = 1`、`panic = "abort"`，`native/Cargo.toml:24–29`，本轮未改） |
| 来源提交 | `128592eb7fa68cc4779dafa73c81b1a72e591299`（分支 `codex/dustless-archive`） |
| 构建快照 | `.tools/rc-src-v0240`（`git archive` 自上述提交，`source_identity_scope = before_build`） |
| 源码脏标记 | `source_dirty = false` |
| 构建墙钟 | `2960` 秒（GNU 便携工具链 `1.100.1-x86_64-pc-windows-gnu`，`--offline`，构建期未跑其它 cargo） |
| 就绪校验 | `READY_FOR_MANUAL_GUI_REVIEW`，退出码 0，17 项全过（`.tools/tmp/rc-readiness-128592e.txt`） |

侧车：`omnisweep-native.build.json`（`profile=release`、`source_commit` 同上、`source_dirty=false`）。

## 本轮修复（都在这次构建里）

### 1. 模式按钮的悬停 / 按下 / 键盘焦点

`native/ui/home.slint` 里「甲 · 双鱼 / 乙 · 八卦 / 丙 · 量规」三个按钮此前只有选中态和焦点边框，
鼠标悬停与按下时**一个像素都不变**。现在：

- 悬停：底色退到 `T.soft`、描边换 `T.worn`
- 按下：底色换 `T.selected`、描边换主色 `T.accent`
- 键盘焦点：统一 2px 主色环（与标题栏按钮同一套）
- 拂拭主按钮补按下态（`T.accent-2`）

同一窗口、同一坐标、同一套像素差工具（`measure.ps1` / `diffbbox.ps1`）的对照：

| 状态 | 修前 | 修后 |
|---|---|---|
| 悬停丙按钮 | `meanAbsDiff=0`、`maxDiff=0`、`changedPixels=0 (0%)` | `meanAbsDiff=8.12`、`maxDiff=67`、`changedPixels=4668 (81.2%)`；指针移开后回退到 0 |
| 按下丙按钮 | `meanAbsDiff=0`、`maxDiff=0`、`changedPixels=0 (0%)` | `meanAbsDiff=13.98`、`maxDiff=143`、`changedPixels=4694 (81.6%)` |
| 选中丙按钮（对照项） | `meanAbsDiff=13.61`、`changedPixels=3993 (99.8%)` | `meanAbsDiff=22.36`、`maxDiff=170`、`changedPixels=4694 (81.6%)` |

（矩形：相对窗口 (1330,468) 115×50，物理像素；证据 `.tools/tmp/gui-accept-v2/p4-*.png`、`92-press.png`、`93-selected.png`。
悬停 甲 同法得 `7.94 / 67 / 4770 (83.0%)`；只读预览下拂拭主按钮不响应悬停是 `sweep-hit.enabled = !root.busy && !root.preview` 的设计。）

### 2. 主窗最小尺寸 960×620

窗口此前可以被压到 800×507（逻辑），底部量规整块消失、侧栏「清理记录与恢复 / 设置 / 关于」被截断。
现在 200ms 一次把窗口夹回逻辑 ≥960×620（≈150% DPI 下的 1440×930 物理）。

第一版实现按标题**等号**匹配找窗，而只读预览窗标题是「Dustless · 只读设计预览」，所以夹回从未生效；
实测 `1200×760` 请求仍被接受即为此。改为按 pid + 标题**前缀**匹配后复测：

| 请求尺寸（物理） | 修前读回 | 修后读回 |
|---|---|---|
| 1200×760（逻辑 800×507） | `1200×760`（被接受，控件截断） | `1440×930`（被夹回） |

抓屏探针（`capture-screen.ps1 -Probe -Json`）：`ok:true`、`white_ratio=0.0001`、`variance=1359.25`、`occluded=false`、`dpi_aware=true`，exit 0（桌面前台被豆包窗口占着时如实报 `OCCLUDED`；用一次真实点击把目标窗提到前台后复测通过）。

### 3. 960×620 下底部莲台标签贴边

盘径 `ts` 增加固定块高度约束（`min(378px, min(height*0.45, max(140px, height - 386px)))`），
底部留白 16px → 20px。960×620（1440×930 物理）下的整窗截图：`.tools/tmp/gui-accept-v2/94-min-1440x930.png`。

### 4. `--ai clean` 的退出码 4（需要提权）

此前 `4` 只在注释里声明，代码路径不产出。现在：整批请求项都属系统级目录（`CleanOption::needs_admin`）、
当前进程未提权、且一个字节都没清走时，stdout 只输出一条

```json
{"event":"error","code":4,"reason":"elevation_required","items":[...],"elevated":false,...}
```

进程退出 4；**部分成功仍然走 3**，不因未提权改判。
协议用例在 `scripts/verify-ai-protocol.ps1` 里新增 `clean_needs_admin`（非提权会话下断言 exit 4 + 单条 error 且 `code=4`），
本轮报告：6 个用例全过——`list`、`unknown_item`（exit 2）、`invalid_budget`（exit 2）、`misspelled_dryrun`（exit 2）、`progress_dry_run`（exit 0）、`clean_needs_admin`（**exit 4**）；`exit4_needs_admin_verified=true`、`p5_live_progress_stream_verified=false`；脚本 17.9 s 退出 0（`.tools/tmp/ai-protocol-128592e.json`）。

修脚本时顺带修了 `verify-ai-protocol.ps1` 第 94 行的两个 `Invoke-ProtocolCase` 粘连（PowerShell 报
`parameter 'Name' specified more than once`、脚本 exit 1 不产报告）；该用例的项由 `software_distribution`
改为 `hibernation`——实测非提权的 `software_distribution` 会被真删掉 5,025,792 B 并以 exit 3 结束，
`hiberfil.sys` 则必被拒、无副作用。

### 5. 空闲 CPU 与内存

实测见 `docs/PERF-AUDIT-20261217.md`（同一台机器、同一采样脚本、修前 `67b01fa` 对照）：

| 场景 | 指标 | 修前 | 修后 |
|---|---|---|---|
| 正常启动后空闲（32 s） | CPU（单核均值） | 12.49% | **2.33%** |
| | 工作集 / 私有 / 句柄 / 线程 | 135.06 MB / 76.53 MB / 376 / 15 | **44.55 MB / 21.29 MB / 289 / 13** |
| `--home-preview --preview-mode 1` | CPU（单核均值） | 16.95%（逐秒 0–45%） | **0.21%** |
| | 工作集 / 私有 / 句柄 / 线程 | 140.79 MB / 82.05 MB / 373 / 16 | **33.75 MB / 16.66 MB / 256 / 11** |
| `--disk-preview` | CPU（单核均值） | 5.19% | **0.16%** |
| | 工作集 / 私有 | 132.36 MB / 60.92 MB | **34.34 MB / 16.52 MB** |

改了什么：

- `home.slint` 两处 `animation-tick()`（脉动主因，依赖是静态的）+ 由 66 ms 定时器只在忙态推 `spin/phase`（`7657b49`）
- 首页呼吸节拍 600 ms → 1000 ms（`e30157f`；此前 250 ms → 600 ms）
- `clamp_min_window()` 缓存按 DPI 算出的下限，稳态每 tick 只 `GetWindowRect`（`7657b49`）
- 默认改用 Slint **软件渲染器**（`select_software_renderer()`，失败回退）：femtovg/GL 后端的工作集随窗口尺寸线性涨
  （960×620 132 MB → 1600×1000 169 MB），换软件渲染后 34–45 MB（`128592e`）

### 6. `--preview-capture` 端到端 13.1 s → 1.1 s

同参数（`--home-preview --preview-width 1200 --preview-height 800`）3 次：修前 14983/12024/13126 ms（中位 13126），
修后 2497/1115/906 ms（中位 **1115**）；每次 exit 0，BMP 8,640,054 B（1800×1200 @150% DPI）。
三层原因都改了：等 `AfterRendering` 通知（软件渲染器不发）→ 定时 `take_snapshot()` + 失败 200 ms×10 重试；
内置等待 1400/5000 ms → 400/1200 ms（`DUSTLESS_PREVIEW_DELAY_MS` 可覆盖）；BMP 逐像素写 → 整幅一次写出。
其余页：`--rules-preview` 2753 ms、`--disk-preview` 701 ms、`--disk-preview --preview-busy` 780 ms、
两帧抓帧 1650 ms。与修前抓帧的逐像素差 meanAbsDiff 3.64、changedPixels 5.65%（字体抗锯齿差异，内容在位）。

## 测试

`cargo +1.100.1-x86_64-pc-windows-gnu test --offline -- --test-threads=1 --skip bench_delete_throughput --skip bench_scan_temp`
（于提交 `128592e` 的仓库工作树执行，日志 `.tools/tmp/c-test-128592e.log`）：

结果：**123 passed；0 failed；0 ignored；2 filtered out**（两个 benchmark 按要求跳过），测试执行 62.60 s（整机 100% 无关负载下）。

## 退出码口径（与二进制实际行为一致）

| 码 | 含义 | 触发条件 |
|---|---|---|
| 0 | 成功 | 没有跳过、没有错误 |
| 2 | 参数错 | `--items` 缺失/未知项/预算非法等 |
| 3 | 部分失败 | 有占用、被拒、回收站满或记录到错误 |
| 4 | 需要提权 | `--ai clean` 整批项都属系统级目录 + 未提权 + 一个字节都没清走 |

## 已知限制 / 本轮未验证

1. **[暂缓，未运行]** 真实删除、回收站清空、恢复、回滚：本轮未在真实数据上执行，`NOT_OBSERVED`。
2. 吞吐类性能基准（`bench_delete_throughput` / `bench_scan_temp`）按要求跳过；空闲 CPU / 内存 / 抓帧耗时已实测（见 §5、§6 与 `docs/PERF-AUDIT-20261217.md`）。
3. **[暂缓，未运行]** `--ai` 真实进度流（长任务）：只验证了 `--dry-run` 预览形状。`--ai clean`「部分成功仍走 3」本轮未运行。
4. 规则页搜索/折叠的交互复测仍 `NO_EVIDENCE`；disk 页 busy 态已能抓到整帧（`audit-20261217/cap-diskbusy-128592e.bmp`），逐项判定见 `docs/GUI-ACCEPTANCE-20261217-B.md`。
5. 最小尺寸靠 200ms 轮询夹回：拖动边框时会短暂变小后回位，不是 `WM_GETMINMAXINFO` 级别的硬约束。
6. 预览夹具不代表生产失败/恢复行为；就绪脚本只校验字节、侧车与来源声明，`source_commit` 是构建前声明。
7. 性能采样为 32 s 单轮、整机 100% 负载下进行；未测 `--preview-motion` 忙态与长时驻留。
8. 审计只报告未改的三处：`--ai clean` 未按 `is_dangerous()` 过滤、`rule_library.rs` 等 `.lock().unwrap()` 毒化连锁、`--ai scan --budget-ms 200` 实测耗时约 26 s 超预算（见 `docs/STABILITY-AUDIT-20261217.md`）。

## 版本线说明

本仓库有两条 tag 线：老 Tauri 线 `v6.6.4-ai.1 … v6.6.4-ai.13`，原生 Rust 线 `v0.14.0 … v0.23.0`。
`v0.24.0` 属原生 Rust 线，与 `v6.6.4-ai.x` 不混用、不互相替代。

## 复核入口

- 构建记录：`.tools/tmp/build-release-v0240.record.txt`、`.tools/tmp/build-release-v0240.log`
- 侧车：`native/target/release-gnu/release/omnisweep-native.build.json`
- 就绪报告：`.tools/tmp/rc-readiness-128592e.txt`
- 协议报告：`.tools/tmp/ai-protocol-128592e.json`
- 性能审计：`docs/PERF-AUDIT-20261217.md`、`.tools/tmp/audit-20261217/`
- GUI 验收记录：`docs/GUI-ACCEPTANCE-20261217.md`、`docs/GUI-ACCEPTANCE-20261217-B.md`