# docx-engine

Word 文档引擎：按规范只改格式的排版器、独立校验器、引文写入与核对、VBA 工程和 Word 模板（.dotm）生成。由 `src-tauri` 引用；命令行入口 `src/main.rs`。

| 位置 | 管什么 |
| --- | --- |
| `format.rs` / `verify.rs` / `plan.rs` | 排版器、独立校验器（另一个解析器 roxmltree 抽文字和 30 类结构计数）、文档计划 |
| `structure.rs` / `verify_structure.rs` | 结构类排版（分区、页眉页码、三线表、脚注编号）及其核对 |
| `outline.rs` / `checks.rs` | 只读的结构摘要、预览会改到哪些段落；字数、关键词、参考文献条数等只检查项 |
| `cite/` | 引文写入、刷新计划、Zotero 引文域转换、Word 外改 .docx、独立核对 |
| `vba.rs` / `template.rs` | 从源码生成 vbaProject.bin（[MS-OVBA]）、RibbonX + VBA + 图标 → .dotm（结果确定） |
| `xml.rs` / `package.rs` | 可编辑 XML 树、zip 读写 |

## 规矩

- 正文一个字都不变：没改过的标签按原字节写回（`xml.rs`），没改过的部件按原压缩字节复制（`package.rs`）；永不改写输入文件。
- 排版结果必过 `verify::verify_all`（保真、受保护分节、规范、结构、段前分页、自带缩进六类独立核对）；`apply` 写出前自动做，不通过退出码 1。
- 规范 `spec::Page` 每项可不写：不写就保留原值。样式按名字匹配（不区分大小写），目标样式缺失按内置名新建。
- 受保护分节（封面）不清理、不映射；样式改动会改变外观时把原外观写成直接格式，`verify --plan` 逐段核对。
- 样式 ID 仿中文版 Word；合成夹具 `fixture::build` / `build_real_like`。`spec/thesis-sample.json` 是合成规范，不代表任何学校；真实规范和论文在 `local/real-thesis/`（不进 Git）。
- 已知限制：只支持 A4；公式编号位置、四线表、表注、章节编号、目录生成没做；目录和交叉引用页码是缓存，排版后要在 Word 里更新域（或开 `update_fields_on_open`）；页眉章名是 `STYLEREF` 域，Word 里才取到文字；图表、SmartArt、嵌入对象只报告。

## 测试

```bash
cargo test -p docx-engine
RL_WORD_DOCX=<绝对路径> cargo test -p docx-engine --test format -- --ignored   # Word 真存过的文档
```

调试：`cargo run -p docx-engine -- apply <.docx> --spec <规范.json> [--plan <计划.json>] --out <输出> --report <报告.md>`；`verify <前> <后> --spec ...`；`dotm`、`vba-dump` 看模板和 VBA 工程。输出放 `local/tmp/`。
