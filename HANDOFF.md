# HANDOFF — 交接记录

> 规则：每轮开发结束必须更新本文件（`CLAUDE.md` 规则 1）。只写当前状态，历史看 git。

## 现在：1.2.1 做完（2026-11-30）；正式版装了 1.2.1（钉 engine-pdf `v1.0.0`）

这一轮只做一件事：engine-pdf 跟着 Peck 1.4.0 发了 `v1.0.0`（完全体，总仓库 `decisions/0015`），Pith 改钉、回归、装正式版。记录在 `docs/decisions/0045`。

开工时问了一件：main 已经在 1.3.0 中间（第 1、2 期，没装正式版，engine-web 还指本机）。定的是 **1.2.1 补丁**：从 1.2.0 最后一笔（`04ccc32`）开分支 `1.2.1` 做完、装正式版，再合回 main（main 照旧 1.3.0，带上新钉）。

### 做了什么

- 版本号 1.2.1（三处）。`src-tauri/Cargo.toml` 两处 engine-pdf `v0.10.0` → `v1.0.0`，features 照旧；`Cargo.lock` 只动了 engine-pdf 和 engine-core（`v0.4.1` → `v0.5.0`）。
- Web 套件 `bash scripts/engine-web.sh --sync v1.0.0`：编出来的 `dist/` 和 v0.10.0 一字不差，只变了版本号、`VERSION`、`SHA256SUMS`。
- 引擎这一版只多了 `mathpix::convert` 转格式失败隔 15 秒再交一次。Pith 只用 `mathpix::run` 要 `lines.json`、建 `Options` 用 `..Default::default()`，没有自己重试转格式的代码，**Pith 的代码一行没改**。
- `THIRD_PARTY.md` 的 engine-pdf、engine-core、Web 套件版本。
- 装了正式版 1.2.1（`pnpm app:install`，签名验过）。

### 改的文件

- `package.json`、`src-tauri/Cargo.toml`、`src-tauri/tauri.conf.json`、`Cargo.lock`
- `src/vendor/engine-pdf-web/{package.json,VERSION,SHA256SUMS}`
- 文档：`docs/decisions/0045`（新）、`docs/decisions/README.md`、`THIRD_PARTY.md`、`ROADMAP.md`、本文件

### 测试

- `pnpm check` 全过：Rust `pith` 387 个 + 别的 crate，前端 29 个，Word 加载项全过。
- 真实副本回归（不花钱）：`cargo test -p pith --lib -- --ignored real_copy_pdfs --nocapture`（`~/ResearchLab-test` 的 PDF 逐份读：每页有字、没有读不了的）；`ZOTERO_COPY_DIR=~/ResearchLab-test/zotero-copy cargo test -p pith --lib -- --ignored real_copy_background_reading --nocapture`（24 份 490 页 4.5 秒读完，「political efficacy」「政治效能感」「random forests」都带 PDF 命中的页）。
- 升级：1.2.1 没有 migration（数据库还是 v15）。正式版指到 1.2.0 建的测试目录副本 `local/acceptance-1.2.1/data` 打开正常（首页、用量 $0.54）。

### 提交

- 见本轮汇报。

## 等你

1. **推送**：Pith `main`（`1.2.1` 已经合进 main；分支 `1.2.1` 留着是正式版 1.2.1 的出处，要不要推随你）。
2. **整屏控制**：引擎清单 v0.9.0 那条要在正式版的真窗口里点（勾知识库、点引用、看阅读器），Pith 的窗口后台截不到图、弹出层后台点不中，要你点一次「允许整屏控制」。
3. **钥匙串**：重装正式版以后第一次用密钥会问，输登录密码点「始终允许」。
4. `ROADMAP.md`「用户验收清单」里 1.2.0-7 那几条；1.1.0 留下的 Anthropic 密钥「换」、Vertex 开 API。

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

1. main 上接着 1.3.0：你说「进入下一期」开第 3 期（`0044`）。
