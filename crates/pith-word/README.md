# pith-word

Pith 的 Word 插件这一侧：引文写入与核对、VBA 工程和 Word 模板（.dotm）生成。由 `src-tauri` 引用；命令行入口 `src/main.rs`（调试模板）。包和 XML 树用 engine-word 的；排版、读 Word 不在这里，见 `docs/architecture.md`「视觉和引擎怎么接」。

| 位置 | 管什么 |
| --- | --- |
| `cite/` | 引文写入、刷新计划、Zotero 引文域转换、Word 外改 .docx、独立核对 |
| `vba.rs` / `template.rs` | 从源码生成 vbaProject.bin（[MS-OVBA]）、RibbonX + VBA + 图标 → .dotm（结果确定） |
| `xml.rs` | engine-word 的 XML 树；写进去的字先去掉 XML 1.0 不允许的控制字符（引擎的转义不去） |

## 规矩

- 正文一个字都不变：没改过的标签按原字节写回、没改过的部件按原压缩字节复制（engine-word 的 `xml`、`package`）；永不改写输入文件。
- 合成文献在 `cite/refs.json`（前端 `src/cite/testing.ts` 也读它）；合成论文用 engine-word 的 `samples`（只在测试里）。

## 测试

```bash
cargo test -p pith-word
```

调试：`cargo run -p pith-word -- dotm <输出.dotm> --bas <模块.bas> --ribbon <customUI.xml>`；`vba-dump <vbaProject.bin>`。输出放 `local/tmp/`。
