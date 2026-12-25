# 0.26.4 — 首页「预计可清理」不再是「—」

日期：2026-12-26

## 这条为什么算「糊弄」

`docs/HONESTY-AUDIT-20261225.md` 第 2 条把它判成**半真**：

> 概览：「预计可清理」= 界面长期显示「—」：没有汇总估算，占着位置不办事（不撒谎，但没用）。

根因不是没算，是**只肯用扫描缓存**：`sweep_cleanable()` 从 `SWEEP_CACHE` 取数，
而 `SWEEP_CACHE` 只有点过「扫描」才会被 `update_sweep_cache_from_scan()` 填上。
所以第一次启动、没扫过的机器上，这行永远是「—」。

## 改法

1. 新增 `start_sweep_estimate(ui)`（`native/src/main.rs`）：启动后起一个后台线程，
   用 **2.5 秒硬预算** 量一遍首页默认要清的那几项（`clean::measure_options(&sweep_options(), 2500ms)`），
   量到多少就先摆多少。
2. 估算**不许覆盖实测**：写缓存前检查 `cache.is_some()`，已有实测值就直接让位。
3. 新增 CLI `--sweep-estimate [--budget-ms N]`，跑的是同一个函数，输出一行 JSON：

```
{"event":"sweep-estimate","ok":true,"bytes":…,"human":"…","budget_ms":2500,
 "elapsed_ms":…,"options":[…],"note":"预算到点就是下界，不是完整值"}
```

界面里的数字和这条命令是**同一个函数**算的，所以这条命令能当界面的读数凭证。

## 实测读数（release 构建，`sha256 9895ef97…`、19 874 816 B）

```
> omnisweep-native.exe --sweep-estimate --budget-ms 2500
{"budget_ms":2500,"bytes":1092255629,"elapsed_ms":1416,"event":"sweep-estimate",
 "human":"1.0 GB","note":"预算到点就是下界，不是完整值","ok":true,
 "options":["Prefetch","UserTemp","WindowsTemp","SystemLogs","SoftwareDistribution",
 "BrowserCache","TempFilesC","DeliveryOptimization","Thumbnails","Defender","InetCache",
 "WerReports","ShaderCache","NvidiaDebugLogs","WpsBackups","AiTools","DevCaches","AppsCache"]}
exit=0
```

18 项在 1 416 ms 内走完，没撞 2 500 ms 预算，所以这台机器上这一轮是**完整值**而不是下界；
换台慢盘就会是下界——两种情况的 JSON 都长一样，唯一的区别是 `elapsed_ms` 顶到 `budget_ms`。

## 诚实边界

- 预算到点的数字是**下界**，不是完整值。界面上写的是「预计可清理」，语义对得上；JSON 里也带着 `note`。
- 估算是在后台线程跑的，只在「还没有任何实测值」时生效；跑完会 `refresh_cleanable` 刷一次界面。
- 界面观感（那行小字真的从「—」变成数字）**本机没法截图确认**：`omni_device_use` 仍超时。可核的是 CLI 同函数读数。

## 反驳位

- 「预计」两个字是否足以覆盖「预算截断的下界」这个误差？如果用户把它当准确值，就是新一轮承诺过大。更稳的做法是给数字加个 `≥` 前缀——没做，因为 Slint 那行是单行大字，加符号会破坏排版。
- 2.5 秒预算是我拍的，没有按机器档位调。慢盘（机械盘、满盘）上这条估算会明显偏小。
