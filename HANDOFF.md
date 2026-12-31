# HANDOFF — 交接记录

> 每轮开发结束更新（`CLAUDE.md` 规则 1）。只写当前状态：做过的看 `ROADMAP.md` 和 git，规矩在 `docs/`。要站主验收的在云端画布（`CLAUDE.md` 规则 3）。

## 3.8.0 云端分支（2026-12-30，第 2 期做完）

分支 `cloud/3.8.0-wonderlab`，只在云端做，不合 `main`。范围、边界、设计、分期在 `docs/brief-3.8.0.md`，进度在 `ROADMAP.md`「现在」。

**第 2 期：画法、动效、读法**，重画了贝叶斯、囚徒。规矩记在 `docs/decisions/lab.md`「动效」「画法」。

**测试**（云端）

- `pnpm exec tsc --noEmit`、`pnpm build` 都过；`pnpm test:web` 318 条，317 过、1 跳过；`pnpm lab:check --jsc` 三份样例都过，只是候选。
- `pnpm lab:e2e`（Chromium 和 WebKit 26.6）：过 559，不过 4，都在基线里（辛普森手机上的字）。基线里别的 8 项修好拿掉了，桌面版面的数照新题目重写了。
- **没跑**：`cargo test`、clippy、原生检查器、沙箱探针、WKWebView、真机。WebKit 的触摸没测。App 里带动效的开场只有单元测试，`lab:e2e` 里 App 那段用减弱动效跑。

**回 Mac 会挂的**：`src-tauri/src/lab/tests.rs:88`、`:413` 写死了「贝叶斯逐步更新」「重复囚徒困境」，题目换了，要改成从样例取。

**自己定了什么**

- 贝叶斯换成流感试纸：原来的场景说「一千个人里只有几个得」，默认却是 20%。换了场景，默认的数、`compute`、不变量的数都没动。图是 100 格，一格一个人；三个量都能在图上拖。
- 囚徒换成两家店标价：1 分写成 100 元。`init`、`step` 多带一份两家的做法（`plan`）给画面写名字、点着换，计算不读它。
- 没写单位、0 到 1 的参数在参数区写成百分数，旧实验也会这样。
- 手机上场景、目标、这一步的话连成一篇，字大一号。
- 顺手修了第 1 期留下的：WebKit 里鼠标拉开抽屉会选中字，之后收不回来。
- 派 Opus 子代理审过一遍，要改的都改了。没改的一条：点预设后约半秒内点相机，存的是换之前那组（走档时不往外说，停稳才说）。

**已知的**

- `simpson-paradox` 的文件不动，手机上图里的字只有 7.5px，是 `lab:e2e` 基线里仅剩的 4 项；第 5 期换成 `berkeley-1973`。
- 整张图铺满 `data-set` 时双击放不大，放大后也只能按「重置」回来。第 4 期 `schelling` 要是每格都能点会碰上。
- `?mock` 导出的辛普森带着 `mockIpc.ts` 塞的假出处，发预览前要去掉。

**手机预览**（站主私有）：[辛普森悖论](https://claude.ai/artifact/SYuZZbvaQQapcLriFCU53G)（slug `cee8ea5d-c001-4372-b6ac-17fa9edc2d7b`）、[囚徒](https://claude.ai/artifact/Toz4PYXdUyGAfpY3e8LRAk)（slug `d91cfb69-d8cf-4b22-93b5-720f4096631d`）、[流感试纸](https://claude.ai/artifact/PBp4UVENgCsZZ9wGkx4Uvn)（slug `b3ab7d6a-c634-4801-a3d1-d816b57b2a83`）。第 1、2 期要站主看的在验收画布「3.8.0 云端 · 第 1、2 期」。

**下一轮**：第 3 期改成样板期（站主 2026-12-31 定）。三份实验的手感过得去，内容和讲解没过；照 `docs/brief-3.8.0.md`「一之二、内容先行」只做 `berkeley-1973` 一个，六个新样例先停。先读验收画布里站主勾了什么、说了什么；先装 WebKit 和 GTK 版 JavaScriptCore（命令在 `docs/testing.md`）。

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
