# research-engine：研究用的纯逻辑

原是 v0.3 Fact Research（`docs/decisions/0020-v0.3-plan.md`）的纯逻辑部分。调查的流程 2.0.0 第 16 期（`decisions/0069`）改成插件 `research` 的技能和报告工具，旧调查的读取和九张表 2.0.3 删了；这里只留别处在用的。不联网、不碰数据库、不依赖 Tauri 和 macOS。

| 模块 | 作用 | 谁在用 |
| --- | --- | --- |
| `ports` / `model` | 模型、搜索、下载的接口和它们交换的数据（`Hit`、`Source`、`ModelRef`） | 概念研究（`concept-engine`）、联网（`src-tauri` 的 `web`、`gateway::port`） |
| `trust` | 可信度等级表：按数据生产者的类型分高 / 中 / 低；默认表把中国政府官方统计列为低，设置可以覆盖 | 报告的来源等级、`source_rank` |
| `numbers` | 认数：千分位、小数、负数、万 / 亿、% / ‰ / 百分点、常见单位、区间；日期和编号不当成数 | 报告的核对 |
| `dec` | 精确的十进制小数（不用浮点），除法保留 8 位、四舍五入 | 报告的核对、`calculate` |
| `fold` | 文字折叠：去空白、全角换半角 | 概念研究的找原文、`numbers` |
| `render` | 与格式无关的文档 `Doc` 和它的 Markdown | 概念研究、报告的导出（Word 在 `src-tauri` 的 `report::docx`） |
| `fixture` | 合成夹具（虚构的示例市几份来源的正文）和模拟搜索 | 开发版、测试里的联网 |

## 测试

```bash
cargo test -p research-engine
```

各模块自己的单元测试（数值解析、折叠、等级、渲染）。夹具见 `fixtures/README.md`。
