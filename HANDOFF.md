# HANDOFF — 交接记录

> 规则：每轮开发结束必须更新本文件（`CLAUDE.md` 规则 1）。只写当前状态，历史看 git。

> 规则更新（2026-11-27）：`CLAUDE.md` 加了规则 10：Pith 用到的引擎（含间接用到的）可以直接改、照那边的规矩提交和打 tag（总仓库 `personal-engine-studio/docs/decisions/0009`）。规则 9：Pith 的会话对 visual-atelier 有全部权限，用到 Atelier 前先读它的 `CLAUDE.md`。

## 现在：1.2.0 第 3 期做完（2026-11-29），接着做第 4 期

你这一轮让做第 3、4 期（中间不停）。计划在 `docs/decisions/0042`，表在 `ROADMAP.md`。正式版还是 1.1.0（第 7 期才装）。第 1、2 期的细节看 git（`v1.2.0: phase 1…`、`phase 2…`）。

开工时问了两件（记进了 `0042`）：
- 页图什么时候给：**模型要时给，加上知识库检索命中 PDF 的段落自动附那几页**（一次最多 4 张）。
- 种一个集合：**一次性**，种的时候集合里有的 PDF。

### 第 3 期 PDF 进知识库（提交 `v1.2.0: phase 3, library pdfs in the knowledge base, page images`）

- **种进知识库**（`kb/pdf.rs`）：
  - 文献库详情里 PDF 那一行「种进知识库」（选一个库）；右键集合或选中的文献「种进知识库…」（`library/PlantPdfs.tsx`，能新建一个库）；知识库「＋ 种进来」多一组「文献库的 PDF」，多了能按标题找。
  - 一份 PDF 是一份材料（`source_kind = attachment`），全库一份；一大半页是本机识别的算「扫描件」。
  - 后台还没读完的先种着（卡片写「后台在读」），种进来的后台先读，读完了切块、补向量。
- **按页切块**：PDF 的字一行一行，先按短行认段、接行（西文行尾连字符去掉），再并短拆长；块不跨页，记附件、物理页码、页标签（migration 0014）。章用 PDF 的目录（第一层），没有目录 40 页以内一整份、再长每 20 页一章。概念研究从 PDF 解析的书，块也补上附件和物理页码，页码显示成页标签。
- **引用回到那一页**：页边注写「第 N 页」（印刷页码），多一个「在阅读器里打开」；知识库面板里 PDF 的段落点页码也是。`kb_passage_marks` 在那一页上用引擎的 `find` 找这一段的框（整段，找不到就开头、结尾各一句）。**旧阅读器只跳到那一页，亮出那一段在第 4 期的新阅读器里**。
- **页图给能看图的模型**（`gateway/images.rs`）：
  - `pdf_render` 打开；`pdf_read` 加 `images` 附页图，一次最多 4 张；`kb_search` 命中文献库 PDF 的段落自动附那几页（最多 4 张），状态行写「看了 2 页的页图」。
  - 图存成文件 `数据目录/chat-images/`，对话里只记 SHA-256；一次请求最多带最近 16 张。
  - DeepSeek 看不了图：没有 `pdf_render`，`pdf_read` 只给字，对话里有图也去掉、说一声。
  - 三家的编码：Anthropic `tool_result` 里几块、OpenAI `function_call_output` 里几项、Gemini 在函数结果后面跟 `inlineData`。
- 顺手：`pdf_read` 一页太长时引擎放在附件里的全文，现在接在结果后面给模型（以前丢了）。

### 改的文件

- 新：`src-tauri/src/kb/pdf.rs`、`src-tauri/src/gateway/images.rs`、`src-tauri/migrations/0014_passage_pdf.sql`、`src-tauri/fixtures/library-v13.json`（v13 的样本库，升级测试用）、`src/library/PlantPdfs.tsx`
- Rust：`kb/{passages,store,retrieve,cite,commands,mod}.rs`、`pdf/{store,index,tools,tests}.rs`、`gateway/{mod,catalog,anthropic,openai,gemini,deepseek,tests}.rs`、`harness/{mod,tools,tests}.rs`、`chat/{run,acceptance,tests}.rs`、`library.rs`、`paths.rs`、`db.rs`、`lib.rs`
- 前端：`shared/ipc.ts`、`chat/Reply.tsx`、`kb/KnowledgePage.tsx`、`library/{ItemDetail,ItemList,Collections,LibraryScreen}.tsx`、`reader/{Reader,useRead}.ts(x)`、`app/App.tsx`、`styles/app.css`、`dev/mockChat.ts`
- 文档：`docs/{architecture,schema,testing}.md`、`decisions/0042`、`ROADMAP.md`、本文件

### 测试

- `pnpm check` 全过：Rust 约 580 个（`pith` 372 个 + 别的 crate）、前端 29 个、Word 加载项 23 个。
- 新测试：一页的字认段接行；种进知识库（没读完先种、先读、读完切块、块记附件和页码、扫描页的字也切、再种同一份）；章照目录、页标签；集合里的 PDF；一段在那一页上有框、别的页没有；页图（最多 4 张、存成文件、看不了图的不给）；三家的页图编码；一次请求只带最近 16 张；页图只到能看图的模型。
- **真接口**（`live_page_images`，合计约 $0.011）：Claude Haiku 5.5、GPT-6 Luna、Gemini 3.5 Flash Lite、Gemini 3.8 Flash 各自调 `pdf_render`、只从页图里抄出那一页的头几个词，都对。Gemini 4 Argon 的免费额度今天用完了（没花钱）。
- 模拟界面（`?mock`）里看过：问「政治效能感…」→ 页边注「第 1 页 · 在阅读器里打开」→ 阅读器停在第 2 页（页标签 1）；知识库「毕业论文」里那份 PDF 的卡片和面板（每段带页码）；「种进来」里「文献库的 PDF」一组。

## 等你

1. 第 4 期接着做，做完再写这里。
2. **推送**：Pith `main`（计划、第 1–3 期）、engine-pdf `main`（计划一个提交，没有新 tag）。
3. 1.1.0 验收时留下的，还没回音：
   - 钥匙串的询问点「始终允许」；
   - Anthropic 密钥在 设置 › 模型与费用 里「换」成现在用的那把（刷新报 401）；
   - Vertex 要用的话先开 API：`gcloud services enable aiplatform.googleapis.com --project gen-lang-client-0389669195`。

## 已知的、没做的

- 第 6 期会查的：
  - 卡片滑的时候宽度一下变；
  - 洇开的圈里是静的；
  - 回答里的 `###`、`---` 没认；
  - 两层选框还没进 Atelier 的 Design System（待批）；
  - 下拉、菜单、`/@#` 菜单还各用各的定位；
  - 文献库那一屏比窗口宽（右边藏着的面板），焦点落进去时整屏会往左挪。
- 第 2、3 期留下的：
  - 后台读 PDF 的线程没调低优先级；
  - 文献库详情里还看不到每个 PDF 读没读完；
  - PDF 认段靠「短行收尾」：两栏、表格多的页，一块里可能并了两段（块不跨页，引用照样回到那一页）；
  - 页图文件 `chat-images/` 不进备份、删对话时不清（能从 PDF 重画，以后清理）。
- 不在 1.2.0：
  - 文献库表格没虚拟滚动；
  - 输入框下面换的是默认模型，不能每段对话各选各的；
  - 子代理只有「读」一种。

## 下一轮（第 4 期 阅读器换成引擎的）

1. engine-pdf `web/` 补「标注交给 App 存」「跳页亮框」「目录、缩略图只看」（照它的规矩提交，不打 tag，第 5 期收尾打 `v0.9.0`）。
2. Pith 的阅读器换成引擎的 `EditorViewer`：页标签、目录、缩略图、查找走 `pdf_find`；七种标注存库里；「导出带标注的 PDF」；引用点开亮出那一段（`kb_passage_marks`）。
3. 删旧阅读器（`reader/controller.ts`、`pdfjs.ts` 的大部分）。
