# 合成的网页和文件（原始格式）

原是 v0.3 事实调查的夹具。全部是虚构的（示例市、样本市、示例市统计局、示例大学劳动经济研究所、示例招聘平台、示例日报），数字不对应任何真实统计。

和 `crates/research-engine/fixtures/text/` 是同一批来源：那边是取出来的正文，这边是原件（HTML、CSV；XLSX 和 PDF 由 `src-tauri/src/fixtures/mod.rs` 用代码生成）。
`fixtures` 的测试会核对两边的文字一致。模拟模式（开发版、测试）下取网页取到的就是这些文件，走真实的保存快照和取正文。

- `*-r2.html`：第 2 轮（`round = 2`）同一个网址的新内容。
- `recorded/`：录制的接口回复（Anthropic 的 SSE、Tavily 的 JSON），Claude 网页搜索、Tavily 的解析测试用。内容同样是合成的。
