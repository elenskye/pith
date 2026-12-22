# pith-word

Pith 的 Word 这一侧：引文写入与核对、Zotero 引文域转换、VBA 工程和 Word 模板（.dotm）生成、报告的封面和页眉域。包和 XML 树用 engine-word 的；整条链见[架构](../../docs/architecture.md#word)，为什么这样做见 [Word 决定](../../docs/decisions/word.md)。

## 规矩

- 正文一个字都不变：没改过的标签按原字节写回、没改过的部件按原压缩字节复制；永不改写输入文件。
- 写进 XML 的字先经 `xml.rs` 去掉 XML 1.0 不允许的控制字符，引擎的转义不去。
- .dotm 的生成结果必须确定：设置页靠哈希判断装着的是不是最新。
- 合成文献 `cite/refs.json` 前端 `src/cite/testing.ts` 也读；合成论文用 engine-word 的 `samples`（只在测试里）。

## 测试

```bash
cargo test -p pith-word
```

调试模板：`cargo run -p pith-word -- dotm <输出.dotm> --bas <模块.bas> --ribbon <customUI.xml>`；`vba-dump <vbaProject.bin>`。输出放 `local/tmp/`。
