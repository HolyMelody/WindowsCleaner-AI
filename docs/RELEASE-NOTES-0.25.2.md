# Dustless 0.25.2 发版说明（2026-12-25 06:40）

0.25.1 里新加的 `channel` 字段是**按配置猜的**，不是按事实。这一版改成按实况计数，并把
「direct 也可能被改道进回收站」这件本机事实写进契约——因为它是这台机器的物理行为，不是 bug。

## 1. `channel` 改成证据制

以前：`channel = 配置里 fast_cache/recycle 是什么`。
现在：`channel` 从 `recycled_items` 推——

| `recycled_items` | `items_cleaned` | `channel` |
|---|---|---|
| 0 | N | `direct`（走的是 unlink，不是外壳回收） |
| N | N | `recycle`（全部经回收站） |
| k | N (k<N) | `mixed`（两项都有） |

`recycled_items` 是新增字段，在三条回收路径上分别累加：逐件 `send_to_bin`、整目录
`purge::recycle_tree`、临时子树 `recycle_via_temp`。

实测（同一台机器，dev 版 0.25.2）：

```
# A 默认配置（回收站）
{"channel":"recycle","items_cleaned":3,"recycled_items":3,"processable_bytes":3145728,
 "freed_bytes":0,"errors":0,"exit_code":0}

# B fast_cache=true（直接删）
{"channel":"direct","items_cleaned":3,"recycled_items":0,"processable_bytes":3145728,
 "freed_bytes":0,"errors":0,"exit_code":0}
```

## 2. 本机事实：`direct` 不等于「真的释放了」

B 那一轮外面量到的是：回收站 **+33,839,535 B**、盘面 **-1,486,848 B**（没升反降）。
逐项对照实验（同样的 24 MB `[IO.File]::Delete`，两处不同目录）：

| 删除位置 | 回收站变化 | 盘面变化 |
|---|---|---|
| `%LOCALAPPDATA%\Microsoft\Windows\Explorer\`（缩略图缓存所在） | **+25,166,004 B** | **-331,776 B**（没释放） |
| `%TEMP%\` | **0 B** | **+24,969,216 B**（真释放） |

结论：这台机器上，Explorer 目录里的 `DeleteFileW` 被外壳/过滤驱动改道进了 `$R`；同一份代码
在 `%TEMP%` 下是真删。这不是 Dustless 的逻辑错，是环境行为——但它意味着**任何清理软件的
「永久删除」承诺都可能落空**，所以：

- `freed_bytes` 只认盘面差（那是物理事实，被改道时就是 0），不做「理论上释放」的美化；
- `processable_bytes` 是「已从原位置移除」的体积，被改道时它 > 0 而 `freed_bytes` = 0，
  这个差值本身就是「在回收站里」的证据；
- 契约文档（`docs/AI-CLI-CONTRACT.md`）第 4 节已写明这三栏互补、不可相加。

## 3. 门禁

| # | 项 | 结果 |
|---|---|---|
| 1 | 单测 | **139 passed / 0 failed / 1 ignored，4.01 s**，exit 0 |
| 2 | 写路径（回收站通道） | exit 0，3 件全成功，`recycled_items` 3 |
| 3 | 写路径（direct 通道） | exit 0，3 件全成功，`recycled_items` 0，journal `channel:"direct"` |

## 4. 还没修（诚实清单）

- **整目录搬运路径绕开 `direct`** 的疑点本轮已排除：`whole_dir` 的前置条件本来就带
  `!self.direct`（`file_cleanup.rs` 1068 行），实测 B 轮 journal 也是 `direct`，没有走 tree。
- `fast_cache` 打开时若项是 dangerous（回收站/还原点/休眠文件），仍按项本身语义处理，不受
  `channel` 影响。
- GUI 复制路径 `skip_sink` 仍未接（0.25.0 起挂着）。
- 回收站清空（需管理员）仍无实测，所以「搬进 $R → 真释放」这一段在这台机器上仍无法闭环。

## 5. 反驳位

1. 对照实验只覆盖了「Explorer 目录 vs %TEMP%」两处；别的目录（如 `C:\Windows\Temp`、
   第三方应用缓存）是不是也被改道，没测。
2. `mixed` 分支本轮没有真实夹具触发（A、B 各自纯粹），所以它是代码正确但未被现场验证的分支。
3. 把「被改道」写进契约，读者可能误以为 Dustless 一定删不干净；真正的判据是
   `freed_bytes` 与 `processable_bytes` 的差，文档里要反复强调这一点。
