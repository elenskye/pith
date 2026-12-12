# concept-engine

Pith 的文本层：EPUB / Mathpix 解析成章、段落号与页码，中英按段对齐。不联网、不碰数据库、不依赖 Tauri；存取、命令在 `src-tauri/src/concept/`。包名和表名沿用以前的 `concept`。

## 规矩

- 角色、段落号、页码、对齐都由代码做，能从存下的文本重做。
- 段落角色不看 class 名：先按目录项文字分单元（篇、章、节、导读、注释、前后附；「〔第四章导读〕」是导读不是章），再逐块认标题、旁注、注释区（`text.rs` 的 `classify`）。数据表格（每格 ≤ 300 字）整张算一段，格之间是制表符。注释的引用标记不进正文。
- 引用名全书唯一：正文 `I.i.3`、旁注 `I.i.3 旁注`、注释 `I.i 注 1`、标题 `I.i 标题`；译本里加前缀 `译:`。
- 中英对齐（`align`）：章按（篇, 章）对；段数相同按顺序一对一，不同做单调动态规划（允许 1-2、2-1、1-3、3-1 和落空）；代价用长度差、共有锚点（数字、保留的拉丁词）、调用方给的相似度（可选，没有向量就退回长度和锚点）。置信度低于 0.85 标 `low`，低于 0.4 这一章不对。**算法或默认权重变了就把 `align::VERSION` 加一**，App 读到旧版本的对齐会重算。默认权重用两本真实《国富论》定的（`tests/real_books.rs`）。
- 夹具 EPUB 现拼（`fixture.rs`，不放二进制），所以 `zip` 是正式依赖；读真 EPUB 交给 engine-txt。

## 测试

```bash
cargo test -p concept-engine
```

两本真实 EPUB（默认忽略；书不进 Git，只打印聚合数字）：

```bash
PITH_BOOK_EN=local/wealth-of-nations/en-penguin-skinner.epub PITH_BOOK_ZH=local/wealth-of-nations/zh-yang-jingnian-2011.epub cargo test -p concept-engine --test real_books -- --ignored --nocapture
```

加 `PITH_EMBED_URL`、`PITH_EMBED_MODEL`（本机 OpenAI 兼容向量服务）再比较语义相似度。
