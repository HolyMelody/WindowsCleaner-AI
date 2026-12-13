# 删维实测原始记录（2026-12-13，论文 6.4.2 的底稿）

机：本机 Windows，单盘 SKHynix_HFS512GDE9X084N，C/D/E 同盘不同卷
构建：debug（CARGO_TARGET_DIR=D:\Wu\_build\tgt-dbg）
夹具：`E:\DustlessTarget\pN`，4000 个 1 KB 文件，跑前用 mkfix.ps1 重建
命令：`omnisweep-native.exe --bench-clean <dir> [--mode direct] [--pattern '*.dat']`
说明：本机所有删除都被改道进回收站（见论文 6.4.1），所以「direct 档」= 逐件 DeleteFileW 进桶。

## 1. worker 数对照（direct 档，4000 件全命中）

| 线程 | 墙钟 |
|---|---|
| 1 | 14419 / 15906 ms |
| 2 | 15058 / 15147 ms |
| 4（改前默认） | 19140 / 20505 / 22801 ms |
| 8 | 19000 / 19559 ms |

4 线程那三次的分段：delete=75514.8 / 79812.7 / 89882.1 ms（累计），即累计/墙钟 ≈ 3.9。

## 2. 加删除锁之后（扫描并行、删除排队）

| 线程 | 墙钟 | 分段 |
|---|---|---|
| 4 | 12209 ms | dirs=1 files=4000 scan=62.3 delete=47094.3 batches=32 items=4000 remove=11985.5 |
| 4 | 12555 ms | dirs=1 files=4000 scan=17.5 delete=47104.1 batches=32 items=4000 remove=12332.5 |
| 1 | 12839 ms | scan=23.8 delete=12768.3 remove=12654.3 |
| 1 | 14967 ms | scan=59.1 delete=14892.1 remove=14716.9 |

注：delete 累计 47.1 s 对 remove 12.0 s，差的 35 s 是等锁。

## 3. 部分命中：三种路径（4000 件，3000 个 .dat 命中、1000 个 .keep 保留）

| 路径 | 墙钟 | 分段要点 |
|---|---|---|
| 外壳逐件（`--pattern '*.dat'`，recycle） | 94417 / 96719 ms | items=3000 remove=94294.0 / 96577.0 |
| `DeleteFileW` 逐件（同上 + `--mode direct`） | 8804 / 9157 ms | — |
| 临时子树（`DUSTLESS_TEMP_SUBTREE=1`） | 2902 / 3397 ms | whole_ok=1 temp=2809.5 / 3299.6 temp_items=3000 |
| 临时子树（走 config.json 的 `temp_subtree:true`，隔离 APPDATA） | 4712 ms | scan=170.4 temp=4534.6 temp_items=3000 |

每次跑完都数过：`Get-ChildItem E:\DustlessTarget\pN -File` → 1000，未命中的原样留着。

## 4. 全命中整目录（参照，不带 pattern）

| 次 | 墙钟 | 分段 |
|---|---|---|
| 1 | 29 ms | scan=16.7 whole=10.3 whole_ok=1 delete=0 |
| 2 | 50 ms | scan=29.9 whole=18.3 whole_ok=1 delete=0 |
| 3 | 29 ms | scan=16.5 whole=10.4 whole_ok=1 delete=0 |

## 5. 回归

`cargo test` → 54 passed / 0 failed / 1 ignored（与改前一致）。