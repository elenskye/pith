# research-engine

研究用的纯逻辑：模型、搜索、下载的接口，可信度等级，认数和精确小数，与格式无关的文档。不联网、不碰数据库、不依赖 Tauri。

| 模块 | 谁在用 |
| --- | --- |
| `ports` / `model`：模型、搜索、下载的接口和 `Hit`、`ModelRef` | concept-engine、`src-tauri` 的 `web`、`gateway::port` |
| `trust`：来源可信度（按数据生产者类型分高 / 中 / 低；默认表把中国政府官方统计列为低，设置可覆盖） | 报告的来源等级、`source_rank` |
| `numbers`：认数（千分位、负数、万 / 亿、%、百分点、单位、区间；日期和编号不算数） | 报告核对 |
| `dec`：精确十进制小数，不用浮点，除法保留 8 位四舍五入 | 报告核对、`calculate` |
| `fold`：文字折叠（去空白、全角换半角） | concept-engine 找原文、`numbers` |
| `render`：与格式无关的文档 `Doc` 和 Markdown | concept-engine、报告导出（Word 在 `src-tauri/src/report/docx`） |
| `fixture`：合成夹具（虚构的示例市）和模拟搜索 | 开发版、测试 |

```bash
cargo test -p research-engine
```
