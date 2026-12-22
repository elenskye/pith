# research-engine

研究用的纯逻辑，不联网、不碰数据库、不依赖 Tauri。包名是旧名，不改。

- `dec`：精确十进制小数，`calculate` 用，不许换成浮点；除法保留 8 位四舍五入。
- `ports`：按量计费的接口查月上限时的错误类型。
- `fixture`、`fold`：虚构的「示例市」合成夹具和核对用的文字折叠，见 [fixtures](fixtures/README.md)。

```bash
cargo test -p research-engine
```
