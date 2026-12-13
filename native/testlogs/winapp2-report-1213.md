# Winapp2 规则库分类报告（2026-12-13）

对应提交：`P1/P2`（`winapp2.rs` 保留 `LangSecRef`/`Section`，修三处解析 bug，新增 `--winapp2-report`）。

## 一、为什么要做

规则库 `native/resources/Winapp2.ini`（1.41 MB、3,714 条目、11,057 条 FileKey）原来在界面上只是**一个 `CleanOption::Winapp2`**：
3,714 个应用的规则全被压成一行，用户看不到哪块是浏览器缓存、哪块是游戏存档，也不知道能清多少。
`winapp2.rs` 里甚至写着一行注释「Ignore LangSecRef, Section, DetectOS」——分类信息被主动丢弃。

## 二、修掉的三处解析 bug

| # | 问题 | 后果 | 修法 |
|---|---|---|---|
| 1 | `detect()` 要求**所有** Detect 条件同时成立（AND） | 3,714 条里只有 **91 条**通过（2.4%），大量已装软件的规则被饿死 | 改为 OR：任一条件成立即算装了。真正的护栏在 `add_rule`（目录不存在或落在保护区一律不挂） |
| 2 | `expand_env()` 只认 9 个驼峰写法，`%ProgramFiles(x86)%`、`%Public%` 等原样留着 | 这些 DetectFile 永远判「不存在」 | 改成大小写不敏感的 18 项映射；`%Documents%` 单独展开成 `%USERPROFILE%\Documents`（原来错映射到 USERPROFILE 本身） |
| 3 | `Path::exists()` 判断带通配符的 DetectFile | `%LocalAppData%\Microsoft\Edge*`、`%LocalAppData%\Packages\*.LibreWolf_*` 永远 false，Edge 这类系统自带组件都被判「没装」 | 新增 `detect_file_exists()`：通配符在最后一段时枚举父目录 + `wildmatch`；父目录也带星则放弃（宁可漏，不可错） |

三处修完，本机命中从 **91 条目 / 456 规则** 涨到 **197 条目 / 1,130 规则**（2.5 倍）。

## 三、分类结果（本机，debug 构建）

`omnisweep-native.exe --winapp2-report --measure`：

```
大类           条目     本机     规则     可挂           可清    安全/可选/慎
Windows     906     13     58     12       0.0 MB    6/40/12
浏览器        1428    109    528     37    2125.2 MB  23/474/31
应用          848      7     62      5       1.0 MB   12/40/10
工具          458     10     66     14       0.0 MB    6/43/17
其他           74     58    416     83     448.2 MB   80/291/45
合计 1130 条规则，2574.4 MB
```

- 「条目」= 规则库里该类的条目数；「本机」= Detect 条件在本机成立、真正会挂规则的条目数。
- 「可挂」= `add_rule` 真的挂上计划的规则数（目录存在且不在保护区）。528 条只挂上 37 条不是 bug，是保护区和目录不存在在起作用。
- 「可清」= `measure_within(30s)` 逐类量的体积，一次全跑 **100.7 s**（debug；release 未测）。
- 「安全/可选/慎」按路径形态判定：含 `\cache` `\temp` `\prefetcsh` `\crashdumps` 等为安全；含 `\logs` `history` `report` `\dump` `\wer` `\backup` 为慎用；其余为可选。

## 四、两个可以直接用的结论

1. **浏览器类是最大的一块：2.1 GB。** 这台机器 C 盘只剩 28.4 GB，其中 2.1 GB 是这一类规则指到的缓存。原来界面上只有一个「Winapp2」选项，这个数字根本不可见。
2. **不能按类给一个风险标签。** 最初用「取该类最高风险级」，结果五类全是「慎用」——只要有一条 `\Logs` 规则就把整类染红，没有信息量。改成三档计数后，浏览器类 23 安全 / 474 可选 / 31 慎用，才有指导意义。

## 五、局限（写清楚，不掩盖）

- 体积是「整类一起量」的，无法回答「其中安全档占多少 MB」。要拆开就得按 tier 分别建计划，measure 时间 ×3（约 5 分钟）。产品里应改为实际扫描时按命中的规则累计，那时每个文件都知道自己属于哪条规则。
- `--measure` 只给 30 秒/类预算，扫不完就截断，所以「可清」是下限，不是精确值。
- 本机是干净的开发机，装的软件少（197/3,714 命中），换一台装满软件的机器数字会大不一样。
- 分类靠 CCleaner 的两套字段：2,175 条有 `LangSecRef`，1,539 条只有 `Section`（其中 955 条含 "Browser" 归浏览器，其余含 Games 归应用）。这个兜底是启发式，不是官方定义。

## 六、复现

```
# 只数条数，毫秒级
omnisweep-native.exe --winapp2-report

# 带体积，每类 30 秒预算，全程约 100 秒（debug）
omnisweep-native.exe --winapp2-report --measure

# 机器可读
omnisweep-native.exe --winapp2-report --json
```