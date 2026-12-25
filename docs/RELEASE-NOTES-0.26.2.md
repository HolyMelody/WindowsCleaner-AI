# 0.26.2 — 托盘菜单落点（D1）

日期：2026-12-26

## 一句话

托盘点「设置」跳到「搬迁」、点「搬家迁移」跳到「应用与自定义」——这是确证缺陷 D1，本版修掉，并用单测把「菜单项 → 页码」这张表钉死，防止再被手改回去。

## 缺陷是什么（不是猜的）

夜班子代理按 pid 枚举到隐藏窗 `OmniSweepTrayWnd`，`PostMessageW(0x8001, WM_RBUTTONUP)` 唤起托盘菜单，按像素坐标点菜单项，再读标题栏与左栏高亮：

- 轨道（左侧导航）点「设置」→ 标题「设置」、5 个开关、左栏设置高亮（对照基线）
- 托盘菜单点「设置」→ 标题变成「搬迁（旧引擎）」、body 是「应用搬家」、左栏搬迁高亮

证据：`E:\zz-bench\night\gui\evidence\b7-diversion\d1-rail-settings2.png`、`d1-after-settings2.png`、`d1-menu4-zoom.png`；缺陷单 `E:\zz-bench\night\gui\defects.md`。

源码根因（0.26.1 及以前 `native/src/tray.rs`）：

```rust
CMD_MOVE     => crate::request_page(2);  // 2 = PAGE_ZIDU  「应用与自定义」 ← 文案是「搬家迁移」
CMD_SETTINGS => crate::request_page(3);  // 3 = PAGE_MOVE  「搬迁（旧引擎）」 ← 文案是「设置」
```

页常量（`native/src/main.rs`）：`PAGE_HOME=0 / PAGE_DISK=1 / PAGE_ZIDU=2 / PAGE_MOVE=3 / PAGE_GUIZANG=4 / PAGE_SETTINGS=5 / PAGE_ABOUT=6 / PAGE_HEALTH=7 / PAGE_MOVE2=8`。

## 改法

`tray.rs` 里把「菜单项 → 页码」抽成纯函数：

```rust
pub(crate) fn menu_page(cmd: usize) -> Option<i32> {
    match cmd {
        CMD_DISK     => Some(crate::PAGE_DISK),      // 1
        CMD_MOVE     => Some(crate::PAGE_MOVE2),     // 8  导航条上的「搬迁」
        CMD_SETTINGS => Some(crate::PAGE_SETTINGS),  // 5
        _ => None,
    }
}
```

`show_menu()` 的 `match` 里 `CMD_OPEN` / `CMD_QUIT` 单独处理，其余走 `if let Some(page) = menu_page(other)`。

之所以抽函数而不是就地改数字：这一版的问题是「数字和标签对不上」，而数字对不上**看代码看不出来**——必须能被断言。

## 单测

```rust
#[test]
fn tray_menu_items_land_on_the_pages_their_labels_promise() {
    assert_eq!(menu_page(CMD_DISK), Some(crate::PAGE_DISK));
    assert_eq!(menu_page(CMD_MOVE), Some(crate::PAGE_MOVE2));
    assert_ne!(menu_page(CMD_MOVE), Some(crate::PAGE_MOVE));
    assert_eq!(menu_page(CMD_SETTINGS), Some(crate::PAGE_SETTINGS));
    assert_ne!(menu_page(CMD_SETTINGS), Some(crate::PAGE_MOVE));
    assert_eq!(menu_page(CMD_OPEN), None);
    assert_eq!(menu_page(CMD_QUIT), None);
}
```

`assert_ne!` 是这次的关键：正面断言只证明「等于 8」，`assert_ne` 证明「不等于旧的错值 3」，改回去会红。

## 没做的事（别当已经做完）

- **托盘菜单像素级复验没有做**：本机 `omni_device_use` 连续失败（`BrowserUse sending window binding timed out`），主代理按不了 GUI。本版只证到「代码路径 + 单测」，`0.26.2 二进制上点托盘菜单真的落到设置页` 这一条标 `NOT_RUN`。
- 观察项 O1（搬迁检查阶段对 deny 目录不硬失败）、O5（清理完成不给「已释放 X MB」汇总）、O6（复生后清单仍标可复生）本版未动。

## 反驳位

- 单测证明的是「常量表对」，不是「托盘回调真的跑这张表」；若 `show_menu` 里还有别的分支吞掉 `picked`，单测看不出来。
- 夜班证据来自 **0.25.8 快照二进制**（`night-0258.exe`，sha256 `8B7DB2E2…`），不是 0.26.x。D1 在 0.26.1 源码里仍在（`tray.rs` 592-594 当时是 `request_page(3)`），所以判定成立；但「0.26.2 已修」只有编译与单测支撑。
