# concept-engine

Pith 的文本层：EPUB / Mathpix 解析成章、段落号与页码，中英按段对齐。不联网、不碰数据库、不依赖 Tauri。包名、表名里的 `concept` 是旧名，不改。

## 规矩

- 角色、段落号、页码、对齐都由代码做，能从存下的文本重做。
- 段落角色不看 class 名：先按目录项文字分单元，再逐块认（`text/labels.rs` 的 `classify`）。「〔第四章导读〕」是导读不是章；数据表格整张算一段；注释的引用标记不进正文。
- 引用名全书唯一：正文 `I.i.3`、旁注 `I.i.3 旁注`、注释 `I.i 注 1`、标题 `I.i 标题`，译本前面加 `译:`。已存的引用靠它，不能改写法。
- **对齐的算法或默认权重变了就把 `align::VERSION` 加一**，App 读到旧版本会重算。默认权重是用两本真实《国富论》定的，改了要重跑 `tests/real_books.rs`。
- 夹具 EPUB 由 `fixture.rs` 现拼，不放二进制，所以 `zip` 是正式依赖；读真 EPUB 交给 engine-txt。

## 测试

```bash
cargo test -p concept-engine
```

两本真实 EPUB（默认忽略；书不进 Git，只打印聚合数字）：

```bash
PITH_BOOK_EN=local/samples/books/en-penguin-skinner.epub PITH_BOOK_ZH=local/samples/books/zh-yang-jingnian-2011.epub cargo test -p concept-engine --test real_books -- --ignored --nocapture
```

加 `PITH_EMBED_URL`、`PITH_EMBED_MODEL`（本机 OpenAI 兼容向量服务）再比较语义相似度。
