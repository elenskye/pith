# HANDOFF — 交接记录

> 每轮开发结束更新（`CLAUDE.md` 规则 1）。只写当前状态：做过的看 `ROADMAP.md` 和 git，规矩在 `docs/`。要站主验收的在云端画布（`CLAUDE.md` 规则 3）。

## 3.8.0 云端分支（2026-12-28，第 0 期做完）

分支 `cloud/3.8.0-wonderlab`，只在云端做，不合 `main`。范围、边界、设计、分期在 `docs/brief-3.8.0.md`，进度在 `ROADMAP.md`「现在」。

**第 0 期搭了地基，外壳和样例没动**：`pnpm lab:e2e`（浏览器回归）、`pnpm lab:check`（样例预检，加 `--jsc` 多一层），用法和坑在 `docs/testing.md`「小实验的回归和预检」。

**测试**（云端）

- `pnpm install --frozen-lockfile`、`bash scripts/engine-web.sh`、`pnpm exec tsc --noEmit`、`pnpm build` 都过；`pnpm test:web` 300 条，299 过、1 跳过（开工时 290 条，多的 10 条是预检的）。
- `pnpm lab:check --jsc` 三份样例都过，只是候选。
- `pnpm lab:e2e`（Chromium 和 WebKit 26.6）：过 263，不过 108，都在基线里；没跑成 0。故意弄坏外壳试过，会报出来。
- **没跑**：`cargo test`、clippy、原生检查器、沙箱探针、WKWebView、真机。WebKit 的触摸没测（Playwright 没有这个口子）。

**基线里不过的**（两家都有，触摸只有 Chromium；明细在 `scripts/lab-e2e.baseline.json`）

- 触摸：图上的拖柄一拖就断，从头拖到尾只走到 0.2 → 0.3；偏开 20px 抓不到。约 38° 斜着拖也断，但没带着页面滚（简报第四节说会滚，这个角度没复现）。
- 命中区（手机）：拖柄 9–19px，滑块高 22，图标钮 32，预设高 27–28。
- 图里的字：390 宽 7.5–8px；768 × 1024 也只有 9px 左右（只记数，没算不过）。
- 调滑块时看不见图：750 × 340 几乎全看不到；390 × 664（Safari 的栏都在时）最差 50%；390 × 844 看得全。
- 横屏 750 × 340 图高 479，出屏；844 × 390 是两栏，图不出屏。
- 拖柄用键盘聚焦不到。
- 只记数：数据写坏的导出件是一片空白（没有执行、没有外部请求）。

已经过的：两种开法（HTTP、`file://`）都能调、没有外部请求；白名单、CSP、死循环停下和重置、Worker 起不来放静态图、减弱动效、Tab 走遍控件。

**自己定了什么**

- 多量两种屏：390 × 664 和 750 × 340，浏览器自己的栏占掉一截以后才看得出问题。触摸在 390 × 664 上测，页面滚得动。
- 「看得见图」的线定在 90%。桌面版面按几块的位置和基线比，差 1px 以上算变。
- 预检连声明的核对也照 `spec.rs` 移植了，代码放在子进程里跑。测试里的小 XML 读法挪到 `src/dev/xml.ts` 共用，补严了几处。
- 截图和预览用的导出件都是 `?mock` 导的；辛普森那份的英文「依据」是 `mockIpc.ts` 塞的假出处，不是样例里的。

**手机预览**：导出件原样放得进 Claude Artifact，Worker 起得来、能跑能调，不用改 CSP。[重复囚徒困境](https://claude.ai/artifact/Toz4PYXdUyGAfpY3e8LRAk)（站主私有，slug `d91cfb69-d8cf-4b22-93b5-720f4096631d`）。站主在手机上看过，能开、能调。提的三处（字偏小、两根轴没标志、两排格子看不懂）记进简报第四、五、七节，第 2 期做。我们的 CSP 会挡掉查看页自己的几段脚本（评论这类），页面本身不受影响。

**第二层核对**：`pnpm lab:check --jsc` 用仓库里的 Rust 检查器在 GTK 版 JavaScriptCore 上再查一遍，站主同意长期用；仓库里的 Rust 没动。三份样例两层都过，故意弄坏的几份（错的不变量、NaN、写死的颜色、死循环）两层都拦下。

**下一轮**：第 1 期，触控和手机版面（简报第五节 1、2、3），从 `src/lab/shell/stage.ts` 的拖动开始。先装 WebKit 和 GTK 版 JavaScriptCore（命令在 `docs/testing.md`）、跑一遍 `pnpm lab:e2e` 确认和基线一样。抽屉做好后，脚本里量滑块的几处（`measureShown`、`measureTargets`、`slide`）要先打开抽屉再量。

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
