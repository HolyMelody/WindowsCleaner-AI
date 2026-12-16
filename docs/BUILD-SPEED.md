# 编译提速实测：release-fast profile + 固定快照 / 固定 target

> 范围：本地验证用构建提速方案与同机实测数字。本页面涉及的 `release-fast` 不是官方 release 口径，正式发布仍以 `[profile.release]` 为准。

## 结论速览

| 场景 | cargo 报告 | 脚本墙钟 | 产物字节 | 产物 sha256 | 日志 |
|---|---|---|---|---|---|
| 干净构建（release-fast，GNU ld，`--offline`） | 37m 43s | 2265.994 s（≈37m46s） | 24,134,144 | `43737b9f…25158` | `.tools/tmp/build-fast-clean.log` |
| 缓存命中（无改动二次构建） | 1m 24s | 85.728 s | 24,134,144 | `43737b9f…25158` | `.tools/tmp/build-fast-hit.log` |
| 增量重建（touch `main.rs`） | 17m 52s | 1074.225 s | 24,134,144 | `f91ea75a…3db4c` | `.tools/tmp/build-fast-incr.log` |

- 干净构建相对历史 a21b225 官方 release 40m31s：快 168 s（2m48s），约 6.91%。
- 相对 dbe9d5e 同目标重建 47m06s：快 563 s（9m23s），约 19.9%。
- lld 已按 rustup GNU 工具链附带的 `rust-lld.exe` 落地到 `.tools/lld/bin/ld.lld.exe`，版本 `LLD 23.1.5 (compatible with GNU linkers)`；但直接作为 rustc 链接器在该 MinGW 目标上链接失败，本轮构建沿用工具链默认 GNU ld。详见第 2 节。

## 1. 配置改动

### 1.1 `release-fast` profile（`native/Cargo.toml`）

```toml
[profile.release-fast]
inherits = "release"
lto = "thin"
codegen-units = 16
```

- 继承 `[profile.release]`：`opt-level = 3`、`strip = true`、`panic = "abort"` 保持不变。
- 相对官方 release 的两处差异：LTO 由 `true`（full）改为 `thin`；`codegen-units` 由 `1` 改为 `16`。
- `[profile.release]` 一行未改。

### 1.2 固定快照与固定 target

- 固定快照目录：`.tools/rc-src`。脚本按 HEAD 执行 `git archive HEAD | tar -x` 覆盖更新；HEAD 未变化时复用现有快照，不重置文件 mtime。清空操作只作用于该目录，不触碰 `.tools/` 下其它内容。
- 固定 target 目录：`native/target/release-fast-gnu`，与官方 `native/target/release-gnu` 完全隔离，两套指纹互不污染。

### 1.3 构建脚本用法

脚本：`scripts/build-fast.sh`（纯 bash，Git Bash 下直接运行）。

```bash
bash scripts/build-fast.sh clean     # 干净构建
bash scripts/build-fast.sh hit       # 缓存命中
bash scripts/build-fast.sh incr      # 单文件增量（临时 touch，不提交）
```

- 工具链：`1.100.1-x86_64-pc-windows-gnu`；`--offline`；PATH 前置 `.tools/mingw/mingw64/bin`。
- 每次运行写入记录 `.tools/tmp/build-fast-<tag>.record.txt`：commit、branch、snapshot_utc、elapsed_seconds、cargo_status、finished_line、exe、exe_bytes、exe_sha256；完整日志在 `.tools/tmp/build-fast-<tag>.log`。

## 2. lld 来源与启用结果

### 2.1 落地来源

- 源文件：`C:\Users\xyh\.rustup\toolchains\1.100.1-x86_64-pc-windows-gnu\lib\rustlib\x86_64-pc-windows-gnu\bin\rust-lld.exe`（约 218 MB，rust 官方附带）。
- 落地：复制为 `.tools/lld/bin/ld.lld.exe`。`.tools/` 已 gitignore，二进制不入库。
- 版本核验：`ld.lld --version` → `LLD 23.1.5 (compatible with GNU linkers)`。
- 回取：若 `.tools/lld` 缺失，从上述 rustup 工具链路径重新复制即可。

### 2.2 启用尝试与失败

尝试通过 `RUSTFLAGS=-C linker=<ld.lld.exe>` 替换默认链接器，现象如下：

1. 链接阶段先报 `unable to find library -lmingw32`、`-lkernel32`、`-lmingwex`、`-lpthread`、`-lgcc` 等：lld 不继承 GNU ld 内置的 MinGW 库搜索路径。
2. 为 lld 显式补充两个 `-L` 目录后库查找通过：
   - `.tools/mingw/mingw64/x86_64-w64-mingw32/lib`
   - `.tools/mingw/mingw64/lib/gcc/x86_64-w64-mingw32/16.2.0`
3. 链接仍失败，undefined symbol：`mainCRTStartup`、`atexit`——MinGW CRT 启动/退出符号未被 lld 解析。

**结论**：本轮未在构建中启用 lld；构建沿用工具链默认 GNU ld（self-contained `ld.exe`，bfd）。rust-lld 23.1.5 对该 MinGW PECOFF 目标的 CRT 与导入库支持不足，未继续联网获取 llvm-mingw / msys2 lld 重试。

### 2.3 对 MSVC 口径的影响

- `native/.cargo/config.toml` 未改动，未写入任何 gnu 专用或 linker 专用配置。
- 本机本轮未使用 `1.100.1-x86_64-pc-windows-msvc` 工具链构建；MSVC 默认口径未被触碰。

## 3. 实测数字

### 3.1 干净构建

- 产物：`native/target/release-fast-gnu/release-fast/omnisweep-native.exe`
- cargo Finished：`    Finished `release-fast` profile [optimized] target(s) in 37m 43s`
- 脚本墙钟：2265.994 s（≈37m46s）
- 产物字节：24,134,144
- sha256：`43737b9f12184cb07287a7c9622353002ee82cd4e7f9e50124a6a82c41725158`
- 日志：`.tools/tmp/build-fast-clean.log`

### 3.2 缓存命中

- 无改动二次构建；cargo 报告 `1m 24s`，脚本墙钟 85.728 s。
- 日志中 `Compiling` 行 0 条：编译层全部命中。
- 产物字节 / sha256 与干净构建一致：24,134,144 / `43737b9f…25158`。
- 这 1m24s 主要为指纹核对；期间本机另有其它项目的 cargo 进程并发，存在锁等待。

### 3.3 增量重建

- 仅 `touch` 快照内 `native/src/main.rs`（只改 mtime，不改内容）；工作树未提交该临时改动，快照副本用后即弃。
- cargo 报告 `17m 52s`，脚本墙钟 1074.225 s。
- 仅 `omnisweep-native` 一个 crate 进入 `Compiling`，依赖未重编。
- 产物字节：24,134,144；sha256：`f91ea75a1fb450bfe529434f2304358c3e00bcc633028422e3561da487e3db4c`。

### 3.4 阶段拆分（估算，非精确计时）

- 未启用 cargo `--timings`，构建日志不带时间戳，依赖编译 / 本机 crate 编译 / 链接三段无法从日志精确拆分。
- 按干净构建总时长减去增量本机切片估算：依赖编译 ≈ 1191 s（≈19m51s），本机 crate 编译 + 链接 ≈ 1072 s（≈17m52s）。链接段单独耗时未取得。

### 3.5 readiness 校验

- 侧车生成：`scripts/write-native-artifact.ps1`，参数 `-Profile release-fast`、`-SourceRoot` 固定快照绝对路径、`-SourceCommit` 当前 HEAD、`-SourceBranch codex/dustless-archive`、`-SourceDirty $false`、`-SourceSnapshotUtc`。
- 校验：`scripts/test-native-ui-readiness.ps1 -Exe <exe> -ExpectedSourceCommit <HEAD>`。
- 结果：`READY_FOR_MANUAL_GUI_REVIEW`，exit 0，checks 17/17 全部通过。
- 校验 JSON：`.tools/tmp/rc-readiness-92ee254.json`。
- 侧车记录：`omnisweep-native.build.json`，`profile = release-fast`，`artifact_sha256` 与磁盘产物一致。

### 3.6 只读 preview

- 产物副本以 `--disk-preview --preview-capture <fresh.bmp>` 启动；exit 0，未超时；stdout / stderr 无拦截或错误记录。
- BMP：8,640,054 B（1800×1200 RGB）；转换 PNG：`.tools/tmp/rc-preview-fast/disk-default.png`（184,954 B，1800×1200）。
- 画面：Dustless「文件与空间」只读预览，剩余 39.0 GB，分类与可清项列表、诗词页脚正常渲染。

## 4. 与历史构建对比

| 构建 | 提交 | 配置 | 墙钟 | 产物字节 | sha256 |
|---|---|---|---|---|---|
| 官方 release 干净构建 | a21b225 | lto=true，cgu=1，GNU ld | 40m31s | 19,661,824 | `daa10cac…`（历史记录截断） |
| 新快照路径同目标重建 | dbe9d5e | lto=true，cgu=1，GNU ld | 47m06s | 19,662,336 | `12d6023a…193b185` |
| release-fast 干净构建 | 92ee254 | lto=thin，cgu=16，GNU ld | 37m43s | 24,134,144 | `43737b9f…25158` |

结论：

- 相对 a21b225 干净 release 40m31s：快 168 s（2m48s），约 6.91%。
- 相对 dbe9d5e 同目标重建 47m06s：快 563 s（9m23s），约 19.9%。
- 单段编译提速主要来自 thin LTO + 16 CGU；固定路径 / 固定 target 解决的是重复重编问题，体现在命中与增量场景，不缩短单段编译时长。

## 5. 之前为何重编，固定缓存为何有效

- 历史快照每次落在新目录 `.tools/tmp/rc-src-<sha>`，绝对路径变化；cargo 指纹记录源码路径，路径变化导致指纹失效。叠加 full LTO（cgu=1）的长链接，即使共享同一 target 目录也整体重编（dbe9d5e 47m06s）。
- 固定方案：快照路径 `.tools/rc-src` 稳定；HEAD 未变复用快照、不重置 mtime；target 目录 `release-fast-gnu` 与官方隔离。二次命中编译层零重编；单文件改动只触发本机 crate 重建。
- 现状：`native/target/release-gnu`（约 1.7 G）为官方产物与历史缓存；`native/target/release-fast-gnu` 为本轮 release-fast 缓存。

## 6. 局限与未做项

- `release-fast` 不是官方 release 口径：正式发布仍使用 `[profile.release]`（full LTO，cgu=1）经 `scripts/native-dev.ps1`；本 profile 产物不得对外发布。
- lld 未打通：直接替换链接器在 MinGW CRT 符号上失败；未联网下载 llvm-mingw / msys2 lld 重试。
- 阶段耗时未用 `--timings` 精确拆分；链接段单独耗时缺失。
- 体积：release-fast 产物 24.13 MB，大于官方 release 的 19.66 MB（thin LTO 跨 CGU 内联不足所致）。
- 本轮仅 GNU 工具链；未在 MSVC 工具链上验证。
- 构建过程中一次提交被 amend 改写：干净 / 命中 / 增量三次运行的记录文件内 `commit` 字段为改写前的 `af5f038…`，树内容与最终 HEAD `92ee254…` 一致；侧车与 readiness 已按最终 HEAD 重新生成并校验。
- 未 push、未打 tag。

## 7. 复现命令

```bash
bash scripts/build-fast.sh clean
bash scripts/build-fast.sh hit
bash scripts/build-fast.sh incr
```

侧车、readiness 与 preview 步骤对应脚本：`scripts/write-native-artifact.ps1`、`scripts/test-native-ui-readiness.ps1`；preview 截图与中间产物均在 `.tools/tmp/` 下。
