# research-engine

研究用的纯逻辑：按量计费的接口的出错、精确小数、文字折叠、合成夹具。不联网、不碰数据库、不依赖 Tauri。

| 模块 | 谁在用 |
| --- | --- |
| `ports`：按量计费的接口查月上限时的 `PortError` | `src-tauri` 的 `gateway::port_meter`（Mathpix、引擎里按量计费的工具） |
| `dec`：精确十进制小数，不用浮点，除法保留 8 位四舍五入 | `calculate` |
| `fold`：文字折叠（去空白、全角换半角） | 合成夹具的核对 |
| `fixture`：合成夹具（虚构的示例市） | 开发版、测试的合成网页 |

```bash
cargo test -p research-engine
```
