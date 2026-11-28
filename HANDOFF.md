# HANDOFF — 交接记录

> 规则：每轮开发结束必须更新本文件（`CLAUDE.md` 规则 1）。只写当前状态，历史看 git。

> 规则更新（2026-11-27）：`CLAUDE.md` 加了规则 10：Pith 用到的引擎（含间接用到的）可以直接改、照那边的规矩提交和打 tag（总仓库 `personal-engine-studio/docs/decisions/0009`）。规则 9：Pith 的会话对 visual-atelier 有全部权限，用到 Atelier 前先读它的 `CLAUDE.md`。

## 现在：1.2.0 第 1 期（换底层）做完（2026-11-29），接着做第 2 期

你说先做第 1、2 期（2026-11-29）。计划在 `docs/decisions/0042`，表在 `ROADMAP.md`。正式版还是 1.1.0。

### 第 1 期做了什么

- **钉 engine-pdf `v0.8.0`，开 `pdfium`**：`scripts/pdfium.sh` 把 engine-pdf 的 PDFium 静态库 APFS 克隆到 `src-tauri/vendor/pdfium/`（不进 Git），`.cargo/config.toml` 指过去；`pnpm check`、`app:dev`、`app:build`、`app:install` 先跑它。版本号改成 1.2.0（三处）。
- **新模块 `src-tauri/src/pdf/`**：`pages`（先取每页文字层，再把没字的页在本机识别，有上限、能停）、`fetched_text`（下载、取回的 PDF，最多现场识别 40 页扫描页，页和页之间换页符）、`mathpix`（报价、上传、等、下载、删副本、记账都在引擎）。
- **事实调查、对话联网、概念研究「查文献库」的 PDF 取字**换成引擎：扫描件以前报「取文字失败」，现在有字了。
- **联网取回的 PDF 按页切块**：migration 0013 给 `web_blocks` 加 `page`；给模型看时换页说「（第 3 页）」，页边注写「第 3 页」，存进知识库时段落块带页码。
- **概念研究解析 PDF**：Mathpix 换成引擎的（模拟模式用引擎的假服务）；本机解析扫描页也在本机识别。删了 `concept/mathpix.rs` 和合成的 Mathpix 回复。
- **Mathpix 的钱**：引擎记进共用账本（App 名「Pith」，开发版、测试「Pith（测试）」）；`agent::usage::Ledger` 把 Pith 自己名字的那几行读进来（用途「PDF 识别」），用量圈、月上限照算，Pith 不另记。
- **删了 `pdf-extract`**，`THIRD_PARTY.md` 改了。

### 测试

- `pnpm check` 全过：Rust 573 个、前端 29 个、Word 加载项 23 个。
- 新的 `src-tauri/src/pdf/tests.rs`（engine-pdf 生成的样本）：每页的字不缺不乱（英、中）、页标签、扫描页按上限识别、读不了的说原因、Mathpix 模拟不记账、过月上限一个请求都不发、共用账本里只算 Pith 的、取回的 PDF 按页切块。
- 真实文件（手动，`cargo test -p pith -- --ignored real_copy_pdfs --nocapture`）：`~/ResearchLab-test` 里 28 份论文 PDF 每份都读得出（每份 0.3 秒以内，期刊的页标签都在，知网论文中文干净）；这份副本里没有扫描件。
- 事实调查的合成 PDF 夹具一行太长伸出了页面，PDFKit 只取页面里的字，改成折行（真实 PDF 不会这样）。

提交：`v1.2.0: phase 1, pdf text and mathpix through engine-pdf`

## 等你

1. 看一眼 `docs/decisions/0042`，没问题就说「进入下一期」，我开第 1 期。
2. **推送**：Pith `main`、engine-pdf `main`（都只是这一轮的提交，没有新 tag）。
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
  - 下拉、菜单、`/@#` 菜单还各用各的定位。
- 不在 1.2.0：
  - 文献库表格没虚拟滚动；
  - 输入框下面换的是默认模型，不能每段对话各选各的；
  - 子代理只有「读」一种。

## 下一轮（第 1 期 换底层）

1. 版本号改 1.2.0（三处）。
2. 钉 engine-pdf `v0.8.0`，开 `pdfium`。照 Pomelo 的 `scripts/pdfium.sh` 写克隆脚本，配好 `.cargo/config.toml`、打包和 `THIRD_PARTY`。
3. 换掉 `research/content.rs::pdf_text`、`concept/mathpix.rs`（含 `local_pages`）。
4. 用量和月上限把引擎账本里 Pith 的 Mathpix 算进来。
5. `web_blocks` 加 `page`。
6. 删 `pdf-extract`。
7. 拿 `research/fixtures.rs` 的夹具和引擎样本对比。

动之前读 engine-pdf 的 `CLAUDE.md`、`docs/toolkit.md`、design §4.2。
