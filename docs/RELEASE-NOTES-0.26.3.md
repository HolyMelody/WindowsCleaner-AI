# 0.26.3 — 检查阶段不再装瞎，清理收尾不再挂「正在测量」

日期：2026-12-26

这一版只修夜班 GUI 实测留下的两个观察项（O1、O5）。两条都是「界面说了不算数」的那一类：
一条是检查说可以搬、实际搬不动；一条是干完了还挂着「正在测量」。

## O1：搬迁检查阶段对「读不动的目录」硬拒

**现象**（夜班证据 `E:\zz-bench\night\gui\evidence\b4-move-check\deny.out`）：

- 源目录被 DENY 掉读权限后，`--move-check` 报 `ok=true`、0 文件、0 字节；
- 一直到 apply 阶段改名失败（Win32 5）才回滚、按钮才灰掉。

界面结论没错（没半搬、理由点名 os error 5），但**检查阶段本该拦**。

**根因**：`target::footprint()` 里 `read_dir` 失败是安静地当 0 件，于是「读不动」和「空目录」在检查结果里长得一模一样。

**改法**（`native/src/move_engine2/mod.rs`，`prepare()` 里 footprint 之前）：

```rust
if let Err(e) = std::fs::read_dir(util::long_path(source)) {
    return Err(format!(
        "源目录读不动（{e}）：{}。检查阶段直接拒，不搬到一半才发现。",
        source.display()
    ));
}
```

**验证**：`cargo test` 153 passed。**没有**做「DENY 目录上真跑一次 `--move-check` 应返回失败」的端到端复验——单测里造不出稳定 ACL 拒读环境，这条标 `NOT_RUN`，下次有 GUI 手时补。

## O5：清理收尾把「正在测量速度 · 正在估算」清掉

**现象**（夜班证据 `…\b7-gui-clean\d3-clean-done.png`）：GUI 在文件与空间页清完 6 件后，
状态栏还挂着「正在测量速度 · 正在估算」，真正该看的「已释放 X」被挤在下面的提示行里，
读起来像「还没跑完」。

**根因**：进度泵停了，但 `disk_speed` / `disk_current` / `disk_progress_text` 保留最后一次写入，没人清。

**改法**（`native/src/main.rs`，`on_disk_run` 的完成回调）：

```rust
ui.set_disk_speed("".into());
ui.set_disk_current("".into());
ui.set_disk_progress(1.0);
ui.set_disk_progress_text(format!("完成 {}", human(r2.bytes_freed)).into());
```

**验证**：同上，只有编译与单测；界面上的实际观感 **`NOT_OBSERVED`**（主代理这轮 `omni_device_use` 仍超时，按不到像素）。

## 没做的

- O6（复生后清单仍标可复生）：`$R` 副本确实还在回收站，标记「可复生」在语义上不算错，改不改需要先定口径，未动。
- O2（体检首轮 60 s 跑不完）：是耗时问题不是功能问题，未动。
- O7（托盘菜单「退出」未拿到像素证据）：未动。

## 反驳位

- O1 的改法会让「真的是空目录但读权限怪」的情况从 `ok=true` 变成失败；宁可误拒，不可假过——但这是口径选择，不是必然正确。
- O5 改的是「文本不残留」，不是「有明确的已释放汇总块」；要真做汇总卡片是另一件事。
