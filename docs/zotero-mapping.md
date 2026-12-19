# Zotero 导入

代码：`crates/zotero-import/`（`reader.rs` 只读读取，`model.rs` 中间模型，`audit.rs` 核对）；落库在 `src-tauri/src/import/zotero.rs`。依据 Zotero 9.0.3、userdata schema 125。

原则：先**无损**读进中间模型（保留 Zotero 字段名和原始值，不清洗），再导入层落到 `library.db`。所有表怎么读以代码为准，下面只写代码里看不出的规矩。

## 要一份副本（给站主）

Agent 不碰 `~/Zotero/`，只用副本（放 `~/Documents/Sandbox/zotero-copy/`，不进 Git）。步骤：

1. 完全退出 Zotero（⌘Q）；运行时数据库被独占锁定，复制会不完整。
2. `mkdir -p "$HOME/Documents/Sandbox/zotero-copy"`
3. `sqlite3 -readonly "$HOME/Zotero/zotero.sqlite" ".backup '$HOME/Documents/Sandbox/zotero-copy/zotero.sqlite'"`
4. `rsync -a "$HOME/Zotero/storage/" "$HOME/Documents/Sandbox/zotero-copy/storage/"`
5. 之后可重开 Zotero；副本是快照，要刷新就重做。`styles/`、`translators/` 不用复制。

链接文件（Linked File）不在 `storage/`，导入时报「找不到」，不报错。真实副本的测试：`ZOTERO_COPY_DIR=<副本> cargo test -p zotero-import -- --ignored`。命令行 `zotero-probe read <目录> --out <目录> [--base-dir <目录>]`。

## 读取的规矩

- 身份：每条记录存 `(来源="zotero", library_id, key)`，重复导入靠它认。
- 只读 user / group 库，跳过 feed 库；自定义类型 / 字段走 `*Combined` 表。
- 字段保留全部原值；title / date / DOI / ISBN / 期刊提到列上做排序和搜索。类型专属字段（章节的 `bookTitle`）不换成基础字段，生成 CSL 时再映射。
- **date** 是「`YYYY-MM-DD 原文`」，未知月日写 `00`：拆成可排序日期，显示原文也存。**extra** 常含 CSL 变量，原样存。
- **语言**字段不可靠（中文标题的条目常不填），搜索和引用按内容判断中文。
- 作者保留 `fieldMode`；中文单栏姓名不拆；不限作者个数。
- 笔记是 HTML，原样保留；笔记内嵌图片用 `data-attachment-key` 引用，导入时改写成新 ID。

## 附件

- linkMode 0 / 1（导入的文件、网页快照）在 `storage/<附件 key>/<文件名>`；2（链接文件）是绝对路径或 `attachments:相对路径`，相对路径的根在 Zotero 首选项里、不在数据库，要用 `--base-dir` 给；3（链接网址）无文件；4（笔记内嵌图片）父条目是笔记。
- 每个存在的文件同时算 SHA-256（去重、认回来用）和 MD5（对照 Zotero 的 `storageHash`）；原件放进 Studio 的 `Library/<条目号>/`（`docs/decisions/data.md`「原件」）。
- `.zotero-ft-cache`、`.zotero-ft-info`、`.zotero-reader-state` 不算附件内容；其余文件进 `extra_files`。
- 文件缺失是一种状态，不能因为缺文件就拒绝整条记录。

## 标注

`type`：1 高亮、2 笔记、3 图片、4 墨迹、5 下划线、6 文字。`position` 是 JSON `{"pageIndex":0,"rects":[[x1,y1,x2,y2]]}`（PDF 用户空间 pt），墨迹是 `paths`。Pith 自己的标注锚点用同一格式，迁入不用转换，也对得上 pdf.js 坐标。图片标注的缓存在 Zotero 的 `cache/`，迁移只留区域，要图时从 PDF 重截。

## 回收站

父条目在回收站时，子附件和子笔记不写进 `deletedItems`，但界面里随父条目在回收站；读取器沿父链判断，标 `in_trash = true, deleted_at = null`。集合同理。回收站内容不丢弃、原样导入：只在直接删除的记录上写 `deleted_at`，子条目随父条目。

## 不迁移（报告里计数）

全文索引（`fulltextItems`、`fulltextWords`、`.zotero-ft-cache`，可从 PDF 重建）、阅读位置、`savedSearches`、同步账户设置、feed 库。
