# Dustless 0.24.0 性能审计（空闲 CPU / 内存 / 抓帧耗时）

被测：`E:\My_New\Dustless\native\target\release-gnu\release\omnisweep-native.exe`
（[profile.release]，`lto = true`、`codegen-units = 1`、`strip = true`、`panic = "abort"`）。

| | 修前 | 修后（发布候选） |
|---|---|---|
| 来源提交 | `67b01fa` | `128592e` |
| SHA-256 | `56babab34789e6961e5085e7979b6d730942dcd2dd7e4b0f2d764ad787b0fe1c` | `ccb638ddb90cffcaac08bd02beb8dc570fd5be728d975533d0487ced2777f8b5` |
| 字节数 | 19,667,968 | 19,673,088 |
| 渲染后端 | Slint 默认（femtovg / OpenGL） | Slint 软件渲染器 |

采样时间：修前 11:06–11:24，修后 17:14–17:16（本地时间 2026-12-17）。
采样方法：每秒读一次 `TotalProcessorTime` / `WorkingSet64` / `PrivateMemorySize64` / `HandleCount` / `Threads.Count`
（`audit-20261217/idle3.ps1`，修后用同一脚本同一参数）。期间整机 100% 负载来自与本项目无关的
`E:\My_New\Sampan-Pro\kensaku` 的 cargo 编译（不可动），所以墙钟噪声大，一律以进程 CPU 时间增量计。

## 结论

| 场景 | 指标 | 修前 | 修后 | 变化 |
|---|---|---|---|---|
| 正常启动后空闲（32 s） | CPU（单核均值） | 12.49%（3.938 s / 31.53 s） | **2.33%**（取 t≥3 s 的 28 个整秒） | ↓ 约 5.4× |
| | 工作集 WS | 135.06 MB | **44.55 MB** | −67% |
| | 私有字节 | 76.53 MB | **21.29 MB** | −72% |
| | 句柄 | 376 | **289** | −23% |
| | 线程 | 15 | **13** | −2 |
| 概览只读预览 `--home-preview --preview-mode 1`（32 s） | CPU（单核均值） | 16.95%（3.594 s / 21.2 s；逐秒 0–45% 脉动） | **0.21%**（29 个整秒里 28 个为 0） | ↓ 约 80× |
| | WS / 私有 | 140.79 MB / 82.05 MB | **33.75 MB / 16.66 MB** | −76% / −80% |
| | 句柄 / 线程 | 373 / 16 | **256 / 11** | −31% / −5 |
| 磁盘只读预览 `--disk-preview`（32 s） | CPU（单核均值） | 5.19%（0.828 s / 15.94 s；含启动头） | **0.16%**（27 个整秒里 25 个为 0） | ↓ 约 32× |
| | WS / 私有 | 132.36 MB / 60.92 MB | **34.34 MB / 16.52 MB** | −74% / −73% |
| | 句柄 / 线程 | 288 / 14 | **262 / 13** | −9% / −1 |
| `--preview-capture`（`--home-preview --preview-width 1200 --preview-height 800`，端到端 3 次） | 墙钟 | 14983 / 12024 / 13126 ms，中位 **13126 ms** | 2497 / 1115 / 906 ms，中位 **1115 ms** | ↓ 约 11.8× |

修后产物 `--preview-capture` 每次都 exit 0，产出 BMP 8,640,054 B（1800×1200，150% DPI 下的物理尺寸），
与修前产物同参数的 BMP 尺寸/格式一致。

## 定位

### 1. 概览页空闲 CPU：`animation-tick()` 的静态依赖

`native/ui/home.slint` 有两处绑定用 `animation-tick()`：L95–96 的旋转角、L385–386 的跑马灯位移。
Slint 对 `animation-tick()` 的依赖是**静态**的——绑定里一旦出现，就按帧重算重绘，与三元表达式实际走哪个分支无关。
同样跑 `install_min_window()` 的 `--disk-preview` 没有这两处，空闲恒 0–3.1%；有这两处的 `--home-preview`
脉动到 45%/s，这一对照锁定主因。

改法：`animation-tick()` 全部去掉（改后 `native/ui/*.slint` 里 0 处）。旋转角改绑 `root.spin`、跑马灯改绑
`root.phase`，由 `start_sweep_motion` 的 66 ms 定时器只在「忙」态推值；`reduce_motion` 或空闲时恒 0，画面与改前静态一致。

### 2. 首页呼吸：整窗重绘频率

`start_breath` 的定时器每跳一次就 `set_home_breath` → 一次整窗重绘。步长沿革：250 ms（4 Hz）→ `c93b774` 600 ms（1.67 Hz）→
`e30157f` 1000 ms（1 Hz，六步一轮 6 s）。修后 normal 空闲的 28 个整秒里 13 个为 0，其余多在 1.5–3%，偶有一次 16.37% / 8.3%
（1 Hz 重绘落在采样窗内那秒）。

### 3. `clamp_min_window()` 的 200 ms 定时器

修前每个 tick 都 `GetWindowRect` + `dpi_scale()`（`GetDpiForWindow`）。改为 `MIN_W / MIN_H` 两个原子缓存上次按 DPI
算出的物理下限：稳态每 tick 只做一次 `GetWindowRect`，达标即返回；只有首次、被拖小、换显示器才重算 DPI 并 `SetWindowPos`。

### 4. 内存：GL 后端的工作集随窗口尺寸线性涨

量过（修前产物）：960×620 → WS 132 MB；1200×800 → 147 MB；1600×1000 → 169 MB，私有 67 MB。
同一 exe 设 `SLINT_BACKEND=winit-software`：同窗口 WS 35 MB、私有 17 MB、线程 14、句柄 265；`--home-preview` 空闲 15 s 全 0%。

因此 `main.rs` 新增 `select_software_renderer()`（`static Once`，`slint::BackendSelector::new().renderer_name("software".into()).select()`，
失败只打 `eprintln` 回退），在三条 `Shell::new()` 之前调用（home-preview 分支、rules/disk-preview 分支、正常路径）。
内存 132–147 MB 在启动第 1 秒即形成、之后不涨——是首帧分配不是泄漏，换后端后整块消失。

### 5. `--preview-capture` 13 s：三层原因

1. 旧路径 `set_rendering_notifier` 等的是 `AfterRendering` 回调，而 Slint 1.16.1 里只有 femtovg 渲染器发这个通知；
   软件渲染器不发（`i-slint-renderer-software-1.16.1/lib.rs:1204` 的 `take_snapshot()` 自己重渲到缓冲、不依赖通知）。
   所以换后端后旧路径只会超时（实测 exit 1、约 21 s、无 bmp）→ 改为定时器到点直接 `take_snapshot()`，失败（含空帧）200 ms 后重试，最多 10 次。
2. 旧路径内置 1400 ms 预设等待（zidu 页 5000 ms）→ 400 ms / 1200 ms，可用 `DUSTLESS_PREVIEW_DELAY_MS` 覆盖。
3. `write_bitmap` 逐像素调 `write_all`（200 万次系统调用）→ 整幅先排进 `Vec` 再一次写出（`53ab1d9`）。

修后单次 trace（`DUSTLESS_PREVIEW_TRACE=1`，默认关闭）：

```
[cap +0ms] scheduled delay=400ms page=0
[cap +478ms] snapshot write ok=true
[cap +481ms] quit_event_loop
[cap +523ms] event loop returned
```

其余预览页抓帧（同一产物，均 exit 0，BMP 8,640,054 B）：

| 参数 | 墙钟 |
|---|---|
| `--rules-preview`（zidu 页，默认延迟 1200 ms） | 2753 ms |
| `--disk-preview` | 701 ms |
| `--disk-preview --preview-busy` | 780 ms |
| `--home-preview --preview-capture-frames 2`（两张：主文件 + `.frame-002.bmp`） | 1650 ms |

修后抓帧 vs 修前抓帧（同为 1800×1200、同参数）逐像素：meanAbsDiff(3 通道) = 3.64，changedPixels = 121,942（5.65%）。
差异集中在文字笔画边缘（GL 与软件渲染器字体抗锯齿不同）；目检整帧：标题、太极盘、卦爻、图例、拂拭按钮、莲台全部在位。
证据：`audit-20261217/cap-r128592e-{1,2,3}.bmp`、`cap-rules-128592e.bmp`、`cap-disk-128592e.bmp`、`cap-diskbusy-128592e.bmp`、
`cap-2f-128592e.bmp`（+`.frame-002.bmp`）、`.tools/tmp/cap-new-trace.png`；修前：`capture-1..3.bmp`。

## 改动清单

| 提交 | 内容 |
|---|---|
| `7657b49` | `home.slint` 去两处 `animation-tick()`；`start_sweep_motion` 推 `spin/phase`；`clamp_min_window` 缓存 DPI 下限 |
| `e30157f` | `start_breath` 600 ms → 1000 ms |
| `53ab1d9` | `write_bitmap` 整幅一次写出；`DUSTLESS_PREVIEW_TRACE` 时间戳追踪 |
| `128592e` | `select_software_renderer()` + 3 处调用；`design_preview.rs` 定时 `take_snapshot` + 10×200 ms 重试 + 延迟 400/1200 ms（`DUSTLESS_PREVIEW_DELAY_MS` 可覆盖） |

## 中间态（`e30157f`，仍 GL，release-fast 构建）

供对照，说明两个主因各自的贡献：去掉 `animation-tick()` 后、换软件渲染器前的 release-fast 产物，
`--home-preview` 多为 0%、偶发 1.6–3.1%（一次 20.3%），`--disk-preview` 0–3.1%，normal 启动 4 s 后 0–9.4%（均值约 2.5% 单核）；
WS 148–164 MB、句柄 354–389。即 **CPU 修在 `7657b49`/`e30157f`，内存修在 `128592e`**。

## 未做 / 限制

- 32 s 单轮采样，整机 100% 负载下进行；未做多轮重复取分布。
- 未测 `--preview-motion` 忙态下软件渲染器的 CPU（spin/phase 66 ms 定时器仍会以约 15 Hz 推整窗重绘，忙态外观未做像素复核）。
- 未测长时驻留（> 数小时）的内存曲线；只确认 32 s 内不涨。
- 未改 `main.rs` 里另一个 250 ms 常驻定时器（`wire_health` 段，`ui_scan_status()` 未扫时立即返回）；修后 normal 剩余的那点周期开销没有逐线归因到具体定时器。
- 五类真实删除/回收站/恢复/性能基准实测仍 `[暂缓，未运行]`（未获解禁）。