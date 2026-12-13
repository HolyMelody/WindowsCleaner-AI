# 第三方组件与许可

本仓库包含以下第三方作品。凡未在此列出的代码均为本项目原创。

---

## Winapp2.ini

- 文件：`native/resources/Winapp2.ini`
- 版本：`251109`（文件头第 1 行）
- 条目数：3,714 个应用条目、11,057 条文件规则
- 来源：<https://github.com/MoscaDotTo/Winapp2>
- 许可：**CC-BY-SA-4.0**（Creative Commons Attribution-ShareAlike 4.0 International）

原文件版权归 Winapp2 项目及其贡献者所有。本项目按 CC-BY-SA-4.0 的要求使用该文件：

1. **署名**：保留原文件头部的版本号与许可声明，未做删改。
2. **相同方式共享**：本项目对 `Winapp2.ini` 不做修改（原样引入）；如后续修改该文件，修改后的版本同样以 CC-BY-SA-4.0 发布，并在本文件中注明改动。
3. **不改变许可**：本项目的自有代码不受 CC-BY-SA-4.0 约束（该许可只覆盖 `Winapp2.ini` 这一份数据文件及其衍生版本）。

许可全文：<https://github.com/MoscaDotTo/Winapp2/blob/master/License.md>

### 使用方式

`native/src/winapp2.rs` 在编译期用 `include_str!` 把该文件打进二进制，运行时解析。
解析器是本项目原创代码，不来自 Winapp2 项目。

---

## 参考但未引入代码的项目

以下项目只作为**机制与数据的参考**被阅读，没有一行代码进入本仓库：

- **LightC**（<https://github.com/Chunyu33/light-c>）：许可为自写的 “LightC Source Available License v1.0”，明确禁止分发修改版或将其包含进其他产品。本项目仅在论文 7.5.1 中做机制对标，不复制其代码。
- **Everything** / **WizTree**：闭源或未提供可再分发许可，只作为对照组做外部计时比较。

## 依赖

Rust 依赖的许可信息由 `cargo metadata` 或 `cargo deny` 给出，不在此手工罗列（手工罗列必然过期）。
如需生成完整清单：

```
cargo metadata --format-version 1 | jq -r '.packages[] | "\(.name) \(.version) \(.license // "UNKNOWN")"'
```