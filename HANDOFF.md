# HANDOFF — 交接记录

> 规则：每轮开发结束必须更新本文件（`CLAUDE.md` 规则 1）。只写当前状态，历史看 git。

## 现在：1.2.0 第 7 期做完（2026-11-29），1.2.0 七期都做完；正式版装了 1.2.0

你这一轮让做第 7 期、收掉上一轮 HANDOFF 的问题、在正式版的真窗口里把要人工看的都点一遍。计划在 `docs/decisions/0042`（第 7 期定的两件也记进去了），验收记录在 `0043`。

开工时问了两件（记进 `0042`）：
- 真窗口验收用哪份数据：**测试目录 + 正式数据只看**。
- 标注拉大小、跨页（要改 engine-pdf）：**引擎的也这一期做**，engine-pdf 发 `v0.10.0`。

### 做了什么

**engine-pdf v0.10.0**（Web 套件，Rust 没动；tag 打了、没推）：`AppMarks` 选中后拉大小（`onResize`：框四个角，直线箭头两头，手绘照比例）、文字标注跨页（`acrossPages` + `continues`）、文本框在页上写字（`editText` / `onText`，双击也行）；`EditorViewer.goToPoint`（回到页里读到的地方）。都是加的、要 App 选用，Pomelo、Peck 不受影响。

**Pith**：
- 阅读器接上：拉大小（`annotations_update` 收 `reshaped`）、跨页高亮照 Zotero 存（只跨到下一页是一条，`nextPageRects`；跨更多页每页一条；导出、整理页面都跟着走，下一页挪开了就拆成两条）、建好文本框直接在页上写、记住页里滚到哪和缩放（照 Zotero 的 `top`、`left`、`scale`）。
- 上一轮留下的：后台读 PDF 的线程降到 utility 档；文献库详情里每份 PDF 写「全文能搜 / 在读 N/M 页 / 排着读 / 要密码，没读 / 读不了」；删对话时没人用的页图删掉（放了一小时以上的）。
- 钉引擎：Web 套件不再 `link:` 本机，`scripts/engine-web.sh --sync v0.10.0` 从引擎仓库取 tag 编译好放 `src/vendor/engine-pdf-web/`（`VERSION`、`SHA256SUMS`，进 Git），平时 `pnpm dev / check / app:*` 先核对。**Rust 还钉 `v0.8.0`**（`v0.8.0`–`v0.10.0` 的 Rust 一样），等你推了 `v0.10.0` 改钉（见「等你」1）。
- 真实验收（`0043`，**$0.55**，上限 $5）：Zotero 副本 + 三篇知网两栏 + 扫描件（一份 15 页的扫描版、两页真扫描）进测试目录，30 份 542 页读完、3419 块；四家真模型 11 轮：写了的 PDF 引用 15 个，库里都有、点开都亮得出那一段；页图（XGBoost 的图、交叉验证的图）说得对；Mathpix 识别一页扫描件、和本机识别比出错字。Gemini 3.8 Flash 两次挂着不回（换 3.5 Flash Lite 跑了，水平一般）。
- 正式版真窗口（整屏控制）：正式数据只看（升库有备份、25 份 PDF 读完、搜索带页码、阅读器、换配色水波、设置几页）；测试目录全套（引用跳页亮段、选字高亮、页上写文本框、拉大小、跨页高亮、便签手绘箭头删撤销、导出带标注给「预览」、整理页面、填表签名、密码三样、`###` `---`、卡片墙、窄窗口的弹出层）。

**真窗口里查出来、修了的**（详见 `0043`）：
1. 整理页面拖不动页：Tauri 默认的拖放处理把网页里的拖动都接走了 → 主窗口关掉 `dragDropEnabled`（Pith 不用「把文件拖进窗口」）。
2. 跨页选字（选择工具）的浮动工具条看不见：WebKit 里跨页选区的外框到下一页底，工具条照外框放到了窗口外（调试包里把选区显示出来查到的）→ 放在选区最后一行下面、收在窗口里；抬起鼠标那一刻记下选区，点颜色时放回去。调试包里点过：存成一条「第 1–2 页」的高亮。
3. 页边注底下的链接从中间断行 → 整个换行（Pith 这边覆盖；方案 `pith` 的 Sidenote 也该改，见「已知的」）。
4. 导出带标注的 PDF 说用「预览」打开、实际是默认程序（这台是别的浏览器）→ 用「预览」。
5. 暗色下知识库墨色的两种卡面深底深字 → 字用纸色。
6. 第一次打开 1.2.0 就起向量模型把整个知识库的向量建一遍（后台读完任何一份 PDF 都触发）→ 只有种进知识库的那份读完才补。**你的正式数据这一次已经建了一部分**，不影响什么。
7. 先读后种的扫描件一直标「全文」→ 种的时候就认。
8. 详情里附件那一行窄时名字被挤成两个字 → 按钮换到下一行。

### 改的文件

- 新：`docs/decisions/0043-v1.2.0-acceptance.md`、`src/vendor/engine-pdf-web/`（tag 编译好的）
- Rust：`reader.rs`（`nextPageRects`、`Reshaped`）、`reader/{copy,export,tests}.rs`、`library.rs`（`PdfText`）、`pdf/index.rs`（utility 档、只给种过的补向量）、`pdf/tests.rs`、`kb/pdf.rs`（`planted`、种的时候认扫描件）、`gateway/images.rs`（`sweep`）、`chat/commands.rs`、`chat/acceptance.rs`（`real_pdf_acceptance`）、`lib.rs`（导出用「预览」）、`Cargo.toml`（`libc`）、`tauri.conf.json`（`dragDropEnabled: false`）
- 前端：`src/reader/{Reader.tsx,marks.ts,marks.test.ts,colors.ts,AnnotationList.tsx,reader.css}`、`src/library/ItemDetail.tsx`、`src/kb/KnowledgePage.tsx`、`src/shared/ipc.ts`、`src/dev/mockIpc.ts`、`src/styles/app.css`、`package.json`、`pnpm-lock.yaml`、`vite.config.ts`、`.gitignore`、`scripts/engine-web.sh`
- 文档：`decisions/0042`、`docs/{architecture,testing}.md`、`THIRD_PARTY.md`、`ROADMAP.md`、本文件
- engine-pdf：`web/src/{marks,viewer}.ts`、`web/tests/marks.test.mjs`、`Cargo.toml`、`Cargo.lock`、`src/lib.rs`、`web/package.json`、`CHANGELOG.md`、`ROADMAP.md`、`HANDOFF.md`、`docs/toolkit.md`

### 测试

- `pnpm check` 全过（第一笔提交时）：Rust `pith` 385 个 + 别的 crate，前端 29 个，Word 加载项 29 个。之后改的（第 6、7 条修的、扫描件、`planted`）跑了相关的测试都过，最后一笔提交前又跑了一遍 `pnpm check`（见下「提交」）。
- 新测试：跨页高亮存一条、导出两页各一项、整理页面时跟着走 / 拆开；拉大小（文本框、箭头、手绘，文字标注和便签不能拉）；删对话清页图；先读后种的扫描件；`planted`；前端跨页拆条、拉大小的位置换算。engine-pdf：`resize`、`pagesOf`、`rectsOn`，`./scripts/check.sh` 通过。
- 真实验收：`docs/testing.md`「1.2.0 真实验收」的命令。

### 提交

- Pith：`v1.2.0: phase 7, resize and cross-page marks, text on page, reading position, pdf status`、`v1.2.0: phase 7, vendor the engine-pdf web kit`、（收尾一笔，见 git log）
- engine-pdf：`v0.10.0: resize marks, cross-page marks, text on page, go to point`，tag `v0.10.0`

## 等你

1. **推送**（被用的先推）：engine-pdf `main` 和 tag `v0.10.0` → 然后告诉我（或下一个会话）改钉：`src-tauri/Cargo.toml` 两处 `tag = "v0.8.0"` 改成 `"v0.10.0"`、`pnpm check`、提交、`pnpm app:install`。Web 套件已经是 `v0.10.0` 编译好的，不用动。最后推 Pith `main`。
2. **钥匙串**：重装正式版以后第一次用密钥会问，输登录密码点「始终允许」。Google 的密钥在这一轮的一次调试输出里露在了本机会话记录里（只在这台电脑的记录里，没发到别处）；介意的话去 AI Studio 换一把，再在 设置 › 模型与费用 里「换」。
3. `ROADMAP.md`「用户验收清单」里 1.2.0-7 那几条：在你自己的数据里种 PDF、问一句；一份真表单；「插入 PDF…」；减少动效。
4. 1.1.0 留下的：Anthropic 密钥「换」成现在用的那把；Vertex 要用的话先开 API。

## 已知的、没做的

- 引擎 `selectionBox().client` 是选区的外框，跨页时在 WebKit 里会到下一页底；Pith 自己算了最后一行。引擎下一版可以顺手交回最后一行的位置。
- 跨页选字时，PDF 里文字的顺序和看到的不一样的页（知网的页眉页脚、DOI 行），高亮会把夹在中间的那几行也带上（浏览器的选区按文字顺序走，Zotero 一样）。
- 知网论文 ⑩ 以上的圈码脚注取出来是「瑏瑤」这类字：要在 engine-pdf 的取字和查找里一起换，记进引擎下一版（`0043`）。
- 本机识别对差的扫描件错字多（系统 Vision 的上限），要准的页用 Mathpix。
- Gemini 3.8 Flash 这一天两次请求挂着不回（网关一次最多等 30 分钟，界面上能点停）。
- 知识库窗口最窄、面板开着时，「＋ 知识库」在标签那一排的淡出边上（能横着滑出来）。
- 方案 `pith` 的 Sidenote：链接不该在中间断行（Pith 里覆盖了），下次 Atelier 发版顺手改。
- 第 4 期留下的「文本框在右边写」「不能拉大小」「不能跨页」「只记页码」都做了；第 2、3 期留下的「线程没降档」「详情看不到读没读完」「页图删对话不清」做了，「两栏、表格多的页一块里可能并两段」在知网论文上看过：阅读顺序对、页眉表题偶尔并进一块，没改。
- 不在 1.2.0：文献库表格没虚拟滚动；输入框下面换的是默认模型；子代理只有「读」一种。

## 下一轮

1. 你推了 engine-pdf 以后：改钉 `v0.10.0`、`pnpm check`、提交、`pnpm app:install`（只换了 Rust 的版本号，不用再点一遍）。
2. 下一版 1.3.0「进知识库的路」（`0034`），等你说开工。
