# HANDOFF — 交接记录

> 规则：每轮开发结束必须更新本文件（`CLAUDE.md` 规则 1）。只写当前状态，历史看 git。

> 规则更新（2026-11-27）：`CLAUDE.md` 加了规则 10：Pith 用到的引擎（含间接用到的）可以直接改、照那边的规矩提交和打 tag（总仓库 `personal-engine-studio/docs/decisions/0009`）。规则 9：Pith 的会话对 visual-atelier 有全部权限，用到 Atelier 前先读它的 `CLAUDE.md`。

## 现在：1.2.0 第 5 期做完（2026-11-29），接着做第 6 期

你这一轮让做第 5、6 期（中间不停）。计划在 `docs/decisions/0042`，表在 `ROADMAP.md`。正式版还是 1.1.0（第 7 期才装）。第 1–4 期的细节看 git（`v1.2.0: phase 1…` 到 `phase 4…`）。

开工时问了四件（记进了 `0042`）：
- 设密码的那份：**另存到你选的地方**，不进文献库（加了锁的附件后台读不了字、进不了知识库）；去掉密码照计划存成新附件。
- 新附件带不带原来的标注：**复制一份跟着页走**。
- 第 6 期给方案 `pith` 加组件：**这一期里发版并同步**。
- 第 6 期在真 App 里点：**末尾用整屏控制**。

### 第 5 期 整理页面、表单、签名、密码（提交 `v1.2.0: phase 5, organize pages, forms, signatures, passwords`）

都在阅读器「⋯」里；改出来的另存成**同一条文献下的新附件**，存好就打开那一份，提示条上「回原来那份」：
- **整理页面**（`src/reader/Organize.tsx`）：盖住阅读器的一层。页面：缩略图一格一格，悬停转 90°、删；拖着换位置；「插入 PDF…」把本机的另一份插在选中的页后面。目录：改名、上下挪、往里缩、往外提、删，加一条指向选中的那一页。「存成新附件」→「…（整理过）」。有表单的调了页序，引擎要先烧平：自动烧平，提示「表单变成了页面上的字」。
- **填表**：直接在页上填（PDF.js 画的控件）。底下浮出一条「表单改过了，还没存 · 放弃 · 存成新附件「填好的」」；关阅读器先问。
- **签名**（`Signature.tsx`）：手写、打字、图片三种；勾「存下来」存进 Pith（migration 0015 的 `signatures` 表），下次点一下就签。放到这一页后能拖、拉大小（Esc 放好），存成「签好的」（和填的表一起）。
- **密码**（`Passwords.tsx`）：打开有密码的 PDF 先问密码（输错了说不对、清空），密码只在这次打开时记在内存里，每次调用交给 Rust（`Zeroizing`）。有密码的（含只设了权限密码的）「⋯」里整理、签名、导出是灰的，多一个「去掉密码…」：要权限密码，存成新附件「去掉密码」。「设密码另存一份…」：打开就要密码，或能打开、打印复制修改要密码；可带上库里的标注；存到你选的地方、在访达里显示。
- **标注跟着页走**（`src-tauri/src/reader/copy.rs`）：库里的标注复制一份到新附件（删掉的页上的不带，复制的页每份都带，转了的页坐标不用改），标签、页标签跟着；附件的标签、独立附件的集合也带上；新附件马上后台读字。
- 查出来、修了：PDF.js 签名旁边的「删掉」小工具条在暗色下看不见图标（换成方案的颜色），提示是英文（换成「删掉」）。
- 引擎这边没要补的（用已有的 `PageOrganizer`、`OutlineEditor`、`captureFields`、`insertSignature`、`edit::apply` 的 `Save`）；engine-pdf **发了 `v0.9.0`**（版本号、CHANGELOG、HANDOFF；接的时候记下的：`Lock` 的打开密码不能和权限密码一样，「打开就要密码」时 Pith 随机生成权限密码）。

### 改的文件

- 新：`src-tauri/migrations/0015_signatures.sql`、`src-tauri/src/reader/{copy,signatures}.rs`、`src/reader/{Organize,Signature,Passwords}.tsx`
- 改：`src-tauri/src/{lib,reader,edit,db,transfer}.rs`（`edit::attachment_add_as`；命令 `reader_pdf_info`、`reader_pdf_annotations`、`reader_save_copy`、`reader_lock_export`、`reader_source_read`、`signatures_*`；`reader_find`、`annotations_export` 收密码）、`reader/{export,tests}.rs`、`src/reader/{Reader.tsx,reader.css}`、`src/app/App.tsx`、`src/shared/ipc.ts`、`src/dev/mockIpc.ts`（合成 PDF 第 3 页一个能填的框）
- 文档：`docs/{architecture,schema}.md`、`decisions/0042`、`ROADMAP.md`、本文件
- engine-pdf：`Cargo.toml`、`Cargo.lock`、`src/lib.rs`（0.9.0）、`web/package.json`、`CHANGELOG.md`、`ROADMAP.md`、`HANDOFF.md`

### 测试

- `pnpm check` 全过：Rust 599 个（`pith` 381 个）、前端 26 个、Word 加载项 29 个。engine-pdf `./scripts/check.sh` 通过。
- 第 5 期新测试（用引擎的样本 PDF）：新附件的标题；页的对应（删、复制、插入）；整理过的新附件挂在同一条文献下、标注跟着页挪、带标签、原附件的不动、回收站里的不能存；填表（字段的值读回来对）、有表单的转页自动烧平、签名是那一页上的一张图；密码：问密码、错密码、有密码的只能去掉密码、只有打开密码去不掉（要权限密码）、去掉后没有密码、设密码两种（打开要密码 / 能打开但不能打印复制）、带上标注；签名存、去重、删、检查。
- 模拟界面（`?mock`）里试过：整理页面（转、插入一份、目录里看页码跟着变、改名）→ 存成「整理过」打开；第 3 页填表 → 底下一条 → 手写签名放上去 → 存成「签好的」（交给 Rust 的是一张签名图 + 填的字）；有密码的样本（`local/reader-p5/locked.pdf`，`?mock&pdf=/local/reader-p5/locked.pdf`）问密码、输错、输对、「⋯」里只剩去掉密码和设密码。**没在真 App 里点过**（第 6 期末尾一起点）。

## 等你

1. **推送**（先推 engine-pdf，被用的先推）：engine-pdf `main` 和 tag `v0.9.0`；Pith `main`。Pith 现在 Rust 钉 `v0.8.0`、Web 套件 `link:` 本机，第 7 期改钉 `v0.9.0`（要先推上去）。
2. 1.1.0 验收时留下的，还没回音：钥匙串的询问点「始终允许」；Anthropic 密钥在 设置 › 模型与费用 里「换」成现在用的那把（刷新报 401）；Vertex 要用的话先开 API（`gcloud services enable aiplatform.googleapis.com --project gen-lang-client-0389669195`）。

## 已知的、没做的

- 第 6 期会查的：
  - 卡片滑的时候宽度一下变；
  - 洇开的圈里是静的；
  - 回答里的 `###`、`---` 没认；
  - 两层选框还没进 Atelier 的 Design System（待批）；
  - 下拉、菜单、`/@#` 菜单还各用各的定位；
  - 文献库那一屏比窗口宽（右边藏着的面板），焦点落进去时整屏会往左挪。
- 第 4 期留下的：
  - **新阅读器没在真 App（WKWebView）里点过**：浏览器预览里的拖拽选不了字（预览工具的限制），选字和画是用脚本合成的事件试的。第 6 期界面排查在 App 里过一遍。
  - 文本框的字在右边列表里写，不在页上直接打字；标注能挪、不能拉大小。
  - 阅读位置只记页码和缩放（不记一页里滚到哪）。
  - 文字标注不能跨页（选字跨页时浮动工具条不出来）。
- 第 2、3 期留下的：
  - 后台读 PDF 的线程没调低优先级；
  - 文献库详情里还看不到每个 PDF 读没读完；
  - PDF 认段靠「短行收尾」：两栏、表格多的页，一块里可能并了两段（块不跨页，引用照样回到那一页）；
  - 页图文件 `chat-images/` 不进备份、删对话时不清（能从 PDF 重画，以后清理）。
- 不在 1.2.0：
  - 文献库表格没虚拟滚动；
  - 输入框下面换的是默认模型，不能每段对话各选各的；
  - 子代理只有「读」一种。

## 下一轮（第 6 期 界面排查和旧页面重画）

1. 每一屏、每个弹出层、新阅读器在宽窄窗口（到 900 × 560）、明暗、减少动效下过一遍；弹出层统一用 `useAnchoredPop`；上面「第 6 期会查的」几条。
2. 重画技能页、导入页、设置里的旧块（照 R1；新组件先进 Atelier 方案 `pith`、标待批，发版同步，你已同意）。
3. 末尾在开发版 App 里用整屏控制点一遍（新阅读器、整理、签名、密码）。
