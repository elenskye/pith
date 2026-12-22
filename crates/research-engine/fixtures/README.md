# 合成夹具

全部虚构：地名（示例市、样本市）、机构和数字都不对应任何真实统计。

`text/` 是各个来源的正文，同一批来源的原件（HTML、CSV）在 `src-tauri/fixtures/web/`，XLSX 和 PDF 由 `src-tauri/src/fixtures/mod.rs` 生成。两边的文字要一致，改一边就改另一边（那边的测试会核对）。`*-r2` 是同一个网址更新后的内容。
