# HANDOFF — 交接记录

> 每轮开发结束更新（`CLAUDE.md` 规则 1）。只写当前状态：做过的看 `ROADMAP.md` 和 git，规矩在 `docs/`。要站主验收的在云端画布（`CLAUDE.md` 规则 3）。

## 3.8.0 云端分支（2026-12-28）

分支 `cloud/3.8.0-wonderlab`，只在云端做，不合 `main`。计划定了、还没动代码：范围、边界、设计、分期都在 `docs/brief-3.8.0.md`，进度在 `ROADMAP.md`「现在」的分期表。

- 定计划时在云端跑过：`pnpm install --frozen-lockfile`、`pnpm exec tsc --noEmit`、`pnpm test:web`（290 条，1 条跳过）、`pnpm build` 都过。cargo、clippy、原生检查器没跑（云端跑不了）。
- 量到的痛点在简报第四节。
- 下一轮：第 0 期。

## 本机的状态（3.7.2，2026-12-28）

**3.7.2 做完，正式版已装。** 照 ChatGPT 用 Pith MCP 的日志和站主的反馈改的，引擎钉 1.7.4（`engine` 命令也是）。

- 脉认网址和编号：笔记、报告里写的网址、DOI、PMID、arXiv 和 `[@key]` 都连到原文；同一篇的几份快照归成一个点，宁可分开（`address.rs`、`graph/sources.rs`）。存笔记时有对不上的网址会交回 `unlinked`。
- 搜索：笔记除了整句，还按词放宽、按意思找；`pith_read` 认别的工具交回的各种写法，找不到给最像的几份（`pith_tools/studio.rs`）。量命中率用 `pith_tools/eval_search.rs`（手动跑）。
- 文献库：能改作者组；能用核实过的题录加原件入库；误存的验证页、拒绝页启动时退出脉和搜索。
- 扫描页的表格认成 Markdown 表（`pdf/tables.rs`），以前读完的在后台补认。
- 模型：只接六家（Kimi、阶跃星辰、OpenRouter 拿掉了）；Ember 1.1、Helium 换上，DeepSeek Flash 能看图。存着的清单启动时换一次。
- 小实验技能 `pith-lab` 要求真实场景、说人话；写实验时程序会查规格。
- 审过三轮（检索、扫描表格、收尾），提的都修了。

## 测试

- `pnpm check` 全过（Rust 1883、前端 304、脚本 138），`cargo clippy -p pith --all-targets` 干净。
- 真接口：Helium、Qwen4-Max（阿里云）、DeepSeek Flash、Terra 能调工具、能看图。**没测到**：Ember 1.1（开发用的密钥里没有 Meta）、Claude 两个（账户没余额）。
- 命中率（正式库副本，真向量和重排）：改写的问法找笔记前 10 命中 99%，找原文 98%，最慢 4.3 秒。
- 扫描表格：真书 11 张认出 10 张，没有表格的页没有误认；合并格多、压着批注的行列会错。

## 已知的、没做的

- 工具预算快满的两处（`harness/snapshots.rs`）：项目对话 8892/9500，`pdf_read` 单件贴着 500。下次加工具、加长说明要先腾地方。

## 下一轮

照站主验收的结果优化。先读云端画布里勾了哪些、写了什么。

- 真报告样本在 `local/samples/real-dedu/`、`real-aigc/`，对应的论文在 `real-thesis/`：含站主真名和论文原文，不进 Git、不进测试夹具、不交给外部子代理。合成报告怎么造看 `src-tauri/tests/text_audit/test_rounds.py`。
