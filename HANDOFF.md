# HANDOFF — 交接记录

> 规则：每轮开发结束必须更新本文件（`CLAUDE.md` 规则 1）。只写当前状态，历史看 git。

> 规则更新（2026-11-27）：`CLAUDE.md` 加了规则 10：Pith 用到的引擎（含间接用到的）可以直接改、照那边的规矩提交和打 tag（总仓库 `personal-engine-studio/docs/decisions/0009`）。规则 9：Pith 的会话对 visual-atelier 有全部权限，用到 Atelier 前先读它的 `CLAUDE.md`。

## 现在：1.2.0 第 5、6 期做完（2026-11-29），等你说「进入下一期」开第 7 期

你这一轮让做第 5、6 期（中间不停）。计划在 `docs/decisions/0042`，表在 `ROADMAP.md`。正式版还是 1.1.0（第 7 期才装）。第 1–4 期的细节看 git。

开工时问了四件（记进了 `0042`）：
- 设密码的那份：**另存到你选的地方**，不进文献库；去掉密码照计划存成新附件。
- 新附件带不带原来的标注：**复制一份跟着页走**。
- 第 6 期给方案 `pith` 加组件：**这一期里发版并同步**（做了：`pith-v1.4.0`）。
- 第 6 期在真 App 里点：**末尾用整屏控制**。**没做成**：请求 Pith 的控制权限时卡片超时关了（你可能不在电脑前），按规矩不能再弹，等你回一句再点（见「等你」）。

### 第 5 期 整理页面、表单、签名、密码（提交 `v1.2.0: phase 5, organize pages, forms, signatures, passwords`）

都在阅读器「⋯」里；改出来的另存成**同一条文献下的新附件**，存好就打开那一份，提示条上「回原来那份」：
- **整理页面**（`src/reader/Organize.tsx`）：盖住阅读器的一层。页面：缩略图一格一格，悬停转 90°、删；拖着换位置；「插入 PDF…」把本机的另一份插在选中的页后面。目录：改名、上下挪、往里缩、往外提、删，加一条指向选中的那一页。「存成新附件」→「…（整理过）」。有表单的调了页序，引擎要先烧平：自动烧平，提示「表单变成了页面上的字」。
- **填表**：直接在页上填（PDF.js 画的控件）。底下浮出一条「表单改过了，还没存 · 放弃 · 存成新附件「填好的」」；关阅读器先问。
- **签名**（`Signature.tsx`）：手写、打字、图片三种；勾「存下来」存进 Pith（migration 0015 的 `signatures` 表），下次点一下就签。放到这一页后能拖、拉大小（Esc 放好），存成「签好的」（和填的表一起）。
- **密码**（`Passwords.tsx`）：打开有密码的 PDF 先问密码（输错了说不对、清空），密码只在这次打开时记在内存里，每次调用交给 Rust（`Zeroizing`）。有密码的（含只设了权限密码的）「⋯」里整理、签名、导出是灰的，多一个「去掉密码…」：要权限密码，存成新附件「去掉密码」。「设密码另存一份…」：打开就要密码，或能打开、打印复制修改要密码；可带上库里的标注；存到你选的地方、在访达里显示。
- **标注跟着页走**（`src-tauri/src/reader/copy.rs`）：库里的标注复制一份到新附件（删掉的页上的不带，复制的页每份都带，转了的页坐标不用改），标签、页标签跟着；附件的标签、独立附件的集合也带上；新附件马上后台读字。
- 查出来、修了：PDF.js 签名旁边的「删掉」小工具条在暗色下看不见图标（换成方案的颜色），提示是英文（换成「删掉」）。
- 引擎这边没要补的（用已有的 `PageOrganizer`、`OutlineEditor`、`captureFields`、`insertSignature`、`edit::apply` 的 `Save`）；engine-pdf **发了 `v0.9.0`**（版本号、CHANGELOG、HANDOFF；接的时候记下的：`Lock` 的打开密码不能和权限密码一样，「打开就要密码」时 Pith 随机生成权限密码）。

### 第 6 期 界面排查和旧页面重画（提交 `v1.2.0: phase 6, one popover placement, settings redrawn, pith 1.4.0`）

在浏览器预览里（`?mock`）每一屏、每个弹出层在 900 × 560 和宽窗口、明暗下过了一遍。查过什么、修了什么：

| 哪里 | 查出来的 | 改成 |
| --- | --- | --- |
| 所有弹出层 | 下拉、菜单、右键菜单、`/@#` 单子、选模型、用量各用各的定位；阅读器「⋯」在窄窗口出了右边；菜单最后一个字被省略（量宽时正演出场动画、缩着 0.985） | 一套定位 `useAnchoredPop`（贴按钮或那一点、放不下翻过去、按内容定宽、收在窗口里、高出来的滚）；`Menu`、`/@#` 单子（挪到 body 上）都用它；量排版的宽 |
| 设置 | 窗口矮时点左边的项，枝桠被挤上去、「设置」看不见；换一页还停在上一页滚到的地方 | 枝桠 `overflow: clip`；换页回到顶上 |
| 文献库 | 焦点落进右边藏着的面板，整屏往左挪 | 外框 `overflow: clip`（试过：Tab 进面板不挪） |
| 知识库卡片墙 | 面板滑出来、四列变两列时卡的宽一下就变了 | 宽跟着滑一起慢慢变（量过：260 → 341 px 约 0.4 秒），滑完再排一次落定 |
| 换配色 | 洇开的圈里露出的新样子是静的 | 整页跟着水波的节奏轻轻漾（只做合成层的位移缩放）。**只在 App 里看得到**，还没在真 App 里看 |
| 回答 | `###标题`（没空格）、前面有空格、结尾带 `#` 的小标题认不出；`---` 是一行字 | 都认；`---`、`***`、`___` 是一道短线；`#暂存箱` 这种不当标题；# 和 ## 的小标题大一号 |
| 设置的旧块 | 技能（事实调查、概念研究、排版）、Word 与引文、导入、数据这几块是旧的 Tailwind 样子：灰框、小字、等宽字、系统样子的下拉、字段挤出右边 | 照「模型与费用」重画：一行一项（`.st-*`，在 `app.css`）、衬线的值、行尾的链接、按钮只在要拍板的地方；窄窗口下字段换行不挤出去 |
| 技能页（对话里的排版、调查、概念） | 共用部件（标签、提示框、小标题、输入框、开关）和约 60 个按钮是旧样子 | 共用部件重画（`format/parts.tsx`），按钮换成方案的；页里的标签页、筛选、列表行没动（1.4.0、1.5.0 改成插件时重画） |
| 阅读器 | 900 × 560、暗色下工具栏、菜单、签名框、整理页面 | 没毛病（第 5 期修了签名旁的小工具条） |
| 选模型 | 没进方案；没密钥那一行是珊瑚色的字（珊瑚不写字） | 方案 `pith` 1.4.0 加了两层选框 `Pick`（待批），Pith 的选模型改用它、删了自己那份 CSS；那一行改成绯红 |

- **方案 `pith` 1.4.0**（Atelier 提交 `v1.0.3: pith 1.4.0, two-level pick`，tag `pith-v1.4.0`）：`Pick`（待批）、`pith-link` 不能点时变淡、`Select` 的定位写进 README、DESIGN.md 第 5、7、9 节。`qa` 168 项、`check:ds` 20 个预览明暗都过。同步进了 `src/vendor/pith/`（你在开工时同意了）。
- 设置的旧块、导入页、技能页共用部件的重画由三个子代理照同一套写法分头做，我在预览里一页页看过、改了一处重复的样式。
- **没查的**：减少动效（CSS 都写了停住的样子，浏览器预览里没法模拟）；真 App（WKWebView）里的样子（等你授权）。

### 改的文件

- 新：`src-tauri/migrations/0015_signatures.sql`、`src-tauri/src/reader/{copy,signatures}.rs`、`src/reader/{Organize,Signature,Passwords}.tsx`
- 改：`src-tauri/src/{lib,reader,edit,db,transfer}.rs`（`edit::attachment_add_as`；命令 `reader_pdf_info`、`reader_pdf_annotations`、`reader_save_copy`、`reader_lock_export`、`reader_source_read`、`signatures_*`；`reader_find`、`annotations_export` 收密码）、`reader/{export,tests}.rs`、`src/reader/{Reader.tsx,reader.css}`、`src/app/App.tsx`、`src/shared/ipc.ts`、`src/dev/mockIpc.ts`（合成 PDF 第 3 页一个能填的框）
- 第 6 期：`src/shared/{controls.tsx,masonry.ts,ui.tsx}`（`Checks`）、`src/chat/{Composer,ModelPicker,Reply}.tsx`、`chat/markdown{,.test}.ts`、`src/app/water.ts`、`src/settings/*`、`src/metadata/MetadataSettings.tsx`、`src/import/ImportPage.tsx`、`src/format/*`、`src/research/*`、`src/concept/*`、`src/styles/app.css`，新 `src/styles/{st-word,st-skills,st-import,skill-parts}.css`；`src/vendor/pith/`（同步来的 1.4.0）
- Atelier：`schemes/pith/{scheme.json,DESIGN.md}`、`design-system/{bundle.css,README.md}`、`components/{Pick,Select,Buttons}/`、`CHANGELOG.md`、`ROADMAP.md`、`README.md`
- 文档：`docs/{architecture,schema}.md`、`decisions/0042`、`ROADMAP.md`、本文件
- engine-pdf：`Cargo.toml`、`Cargo.lock`、`src/lib.rs`（0.9.0）、`web/package.json`、`CHANGELOG.md`、`ROADMAP.md`、`HANDOFF.md`

### 测试

- `pnpm check` 全过（第 6 期提交时）：Rust 599 个（`pith` 381 个）、前端 27 个、Word 加载项 29 个。engine-pdf `./scripts/check.sh` 通过（第 5 期收尾、打 `v0.9.0` 前）。
- 第 6 期新测试：回答里的小标题、分隔线（`markdown.test.ts`）。卡片墙的宽跟着变、弹出层的位置是在预览里量的（见上表），没写自动测试。
- 第 5 期新测试（用引擎的样本 PDF）：新附件的标题；页的对应（删、复制、插入）；整理过的新附件挂在同一条文献下、标注跟着页挪、带标签、原附件的不动、回收站里的不能存；填表（字段的值读回来对）、有表单的转页自动烧平、签名是那一页上的一张图；密码：问密码、错密码、有密码的只能去掉密码、只有打开密码去不掉（要权限密码）、去掉后没有密码、设密码两种（打开要密码 / 能打开但不能打印复制）、带上标注；签名存、去重、删、检查。
- 模拟界面（`?mock`）里试过：整理页面（转、插入一份、目录里看页码跟着变、改名）→ 存成「整理过」打开；第 3 页填表 → 底下一条 → 手写签名放上去 → 存成「签好的」（交给 Rust 的是一张签名图 + 填的字）；有密码的样本（`local/reader-p5/locked.pdf`，`?mock&pdf=/local/reader-p5/locked.pdf`）问密码、输错、输对、「⋯」里只剩去掉密码和设密码。**没在真 App 里点过**（见「等你」1）。

## 等你

1. **在真 App 里点一遍**：回一句「可以」，我就弹出 Pith 的控制权限卡片（你点允许），用开发版点一遍新阅读器（选字高亮、画、整理页面、签名、密码）、各屏的弹出层、换配色的水面。开发版已经编好：`target/debug/bundle/macos/Pith.app`（数据在 `~/Pith Dev`，不碰正式数据；不要从「应用程序」里开正式版）。也可以留到第 7 期装正式版时一起点。
2. **推送**（先推 engine-pdf，被用的先推）：engine-pdf `main` 和 tag `v0.9.0`；visual-atelier `main` 和 tag `pith-v1.4.0`；Pith `main`。Pith 现在 Rust 钉 `v0.8.0`、Web 套件 `link:` 本机，第 7 期改钉 `v0.9.0`（要先推上去）。
3. 方案 `pith` 1.4.0 的两层选框 `Pick` 待批（bench `/#/ds/pith`）。
4. 1.1.0 验收时留下的，还没回音：钥匙串的询问点「始终允许」；Anthropic 密钥在 设置 › 模型与费用 里「换」成现在用的那把（刷新报 401）；Vertex 要用的话先开 API（`gcloud services enable aiplatform.googleapis.com --project gen-lang-client-0389669195`）。

## 已知的、没做的

- 第 6 期留下的：
  - 真 App（WKWebView）里没点过（「等你」1）；换配色时圈里轻轻漾只在 App 里看得到。
  - 减少动效没模拟着看过（CSS 写了停住的样子）。
  - 技能页（对话里的排版、调查、概念）只换了共用部件和按钮，标签页、筛选、列表行还是旧的，1.4.0、1.5.0 改成插件时重画。
- 第 4 期留下的：
  - **新阅读器没在真 App（WKWebView）里点过**：浏览器预览里的拖拽选不了字（预览工具的限制），选字和画是用脚本合成的事件试的。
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

## 下一轮（第 7 期 真实验收和正式版）

1. 先把「等你」1 的真 App 那一遍做了（要是你还没让做）。
2. 真文件（Zotero 副本里的 PDF、engine-pdf `local/` 的知网论文、扫描书、中文两栏）、真模型：问 PDF、引用跳页、扫描件能找能引、Mathpix 几页；整理、签名、密码在真文件上各做一次；记进验收决策（上限 $5）。
3. 你推了 engine-pdf 的 `v0.9.0` 以后：`Cargo.toml` 改钉 `v0.9.0`，`package.json` 的 Web 套件从 `link:` 改钉 tag（`scripts/engine-web.sh` 跟着改）。
4. 装正式版（`pnpm app:install`），写验收清单。
