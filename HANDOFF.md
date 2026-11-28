# HANDOFF — 交接记录

> 规则：每轮开发结束必须更新本文件（`CLAUDE.md` 规则 1）。只写当前状态，历史看 git。

> 规则更新（2026-11-27）：`CLAUDE.md` 加了规则 10：Pith 用到的引擎（含间接用到的）可以直接改、照那边的规矩提交和打 tag（总仓库 `personal-engine-studio/docs/decisions/0009`）。规则 9：Pith 的会话对 visual-atelier 有全部权限，用到 Atelier 前先读它的 `CLAUDE.md`。

## 现在：1.2.0 计划定了（2026-11-29），等你说「进入下一期」开第 1 期

正式版还是 1.1.0。这一轮只定计划、修了两处界面，没改版本号（第 1 期开头改成 1.2.0）。

### 1.2.0 的计划（`docs/decisions/0042`，`ROADMAP.md` 有表）

PDF 交给 engine-pdf，七期：

1. 换底层
2. PDF 的字能搜
3. PDF 进知识库
4. 阅读器换成引擎的
5. 整理页面、表单、签名、密码
6. 界面排查和旧页面重画
7. 真实验收和正式版

真实验收上限 $5。engine-pdf 跟着补到 v0.9.0（第 4、5 期，第 5 期收尾打 tag）。

你在提问里定的：

- **标注**：留在库里（Zotero 格式），文献库加「导出带标注的 PDF」另存一份；PDF 原文件不动。
- **阅读器**：一定有看、查找、目录、缩略图、引用跳页亮段；另加全套标注、整理页面、表单签名密码。不做可搜索副本。
- **界面那一期**：放倒数第二期（第 6 期），连没重画的旧页面（技能、导入、设置旧块）一起照 R1 重画。
- **两处修复**：并进 1.2.0，第 7 期一起装。

我定的（理由在 `0042`）：

- 开 `pdfium`。
- 文献库**所有** PDF 后台取字、能搜（扫描页本机识别、不花钱），进知识库要你「种进」。
- 识别出的字按文件存在 `pdf-text.db`（不进备份、重建索引不用重识别）。
- 整理、填表、签名都存成同一条文献下的新附件。
- 给模型新开「PDF」一组工具（引擎的只读工具 + Mathpix）。
- Mathpix 由引擎记账，用量圈把引擎账本算进来。

### 两处界面修复（并进 1.2.0）

1. **选模型时列表来回抽搐**：
   - 原因：弹出层翻到按钮上面时，高矮跟着悬停的那一家变（Anthropic 6 个模型、DeepSeek 2 个），左边一列跟着上下挪，鼠标底下换了一家，又变高矮，来回循环。实测换一家时上沿挪 167px。
   - 修法：每家的清单叠在同一格、只显示一份，弹出层一直是最长那份的高度。另外，悬停换一家要「停一下」，鼠标斜着往右边去时扫过别家不换（菜单常见的做法）。键盘打开后焦点也落进弹出层了，以前没落进去。
2. **用量框被窗口截掉**：
   - 原因：首页的明细框固定往下开，窗口矮时底边出了窗口（880 高的窗口里底边到 915）。
   - 修法：改成放在 body 上、贴着小圈。首页先往下，放不下就翻上去；对话里先往上；还放不下就在框里滚。
3. 两处共用新的 `useAnchoredPop`（打开时量一次本来多高再定方向；第 6 期下拉、菜单都并到它）。

改的文件：

- 前端：`src/shared/controls.tsx`（`useAnchoredPop`、`offStage`）、`src/chat/ModelPicker.tsx`、`src/chat/Usage.tsx`、`src/styles/app.css`
- 文档：`docs/decisions/0042-v1.2.0-plan.md`（新）、`ROADMAP.md`、`docs/requirements.md`、`docs/decisions/README.md`、`docs/decisions/0034`（状态指到 0042）、本文件
- engine-pdf：`ROADMAP.md` 加「v0.9.0 接 Pith（Pith 1.2.0，计划）」一节，`HANDOFF.md`「下一步」

### 测试

- `pnpm check` 全过：Rust 568 个、前端 29 个、Word 加载项 23 个（这一轮只改了前端和文档，没加 Rust 测试）。
- `?mock` 里验过（1260×880、1260×1300、900×520、对话页 1260×820）：
  - 选模型：五家依次切换，弹出层上沿、高度都不变（133 / 403px）；真鼠标悬停换家正常。
  - 用量框：
    - 首页矮窗口翻到上面；高窗口往下开；900×520 时翻上去、在框里滚；
    - 对话页往上开；
    - 点框里面不收、点外面收。

提交：

- Pith：`v1.2.0: plan, fix model picker jitter and usage popover clipping`
- engine-pdf：`v0.9.0: plan for pith`（只改文档，没打 tag）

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
