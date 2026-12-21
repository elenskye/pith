# HANDOFF — 交接记录

> 每轮开发结束更新（`CLAUDE.md` 规则 1）。只写当前状态：做过什么看 `ROADMAP.md`「做完的」和 git，留下的规矩在 `docs/decisions/`，现在怎么做的在 `docs/architecture.md`。

## 现在（2026-12-21）

发着的是 **3.5.1**（补丁版：修已知问题、整理代码和文档；正式版已装，钉引擎 `v1.6.0`）。没有在做的版本。引擎 1.7.0（图片、音频）在 agent-engine 另一个会话做，Pith 这边没动。

## 3.5.1 做了什么

- **Word 引文在真 Word 里测了两轮**（测试数据目录、改了包标识的调试版），修了测出来的坑（`src-tauri/word/Pith.bas`、`src-tauri/src/word/bridge.rs`、`src/cite/engine.ts`、`crates/pith-word/src/cite/`）：
  - 一个按钮一步撤销（原来插一条引文要按好几次 ⌘Z）。
  - 脚注、尾注里的引文和正文一起按阅读顺序编号；Zotero 转换也收注里的。Word 外直改 .docx 一侧同样（`cite/order.rs`）。
  - GB/T 7714 下英文文献排「et al.」，中文排「等」（`bilingualLayouts`，不改 CSL 文件）。
  - 书目插在文中不再多一个空段；复制粘贴出的重复引文换新编号不再弹提示；没用过 Pith 的文档点 Refresh 不再变成「改过」。
  - 删了 `poc/word-addin/` 和宏、Rust 里概念验证时期旧名的兼容（`rl:cite:`、`urn:research-lab:citations:v1`）。
- **英文报告**：第三套原生模板「英文报告」（`Skills/pith-survey/英文报告.dotx`，`PithLang=en`）：目录 Contents、参考文献 References、图表题注英文。另两套模板生成的字节没变。
- **并进来的已知问题**：
  - 本机 PDF（`Sources/` 等没入库的）记住读到哪：migration `0041`，按文件 SHA-256 记，留最近 1000 份。
  - BibTeX `file` / RIS `L1` 指着的本机文件跟着题录导入成附件；`~/Zotero`、Pith 数据目录里的不收（和拖入同一个 `forbidden`）。
  - 技能只有一条撤销记录：设置页改的和 Agent 存的都记 Studio 日志，设置页的「撤销」撤日志里最近一回技能改动。旧的 `snapshots/studio/rounds.json` 不再读。
  - 设置里换 Studio 位置当场生效：内置技能、模板当场种，本机向量、重排服务换到新位置的 `LLM/`。
  - 顶层单个 `Maps/<名>.json` 激活给的导图名能直接读（只读，文件夹正本优先）。
  - Office 锁文件名不分合成（NFC）、拆开（NFD）的写法。
- **代码整理**：六处写了几遍的小函数合成一处（哈希、截断、扩展名、公历日期、前端时间和标签截断）。没人调用的公开项扫过一遍，没有。
- **文档**：全部文档对照代码审了一遍、压了一遍；已处理的已知问题从各处删掉。

## 测试

TESTS_PLACEHOLDER

## 自己定了什么

- 英文模板放 `Skills/pith-survey/英文报告.dotx`（和中文那套平铺），不另开 `templates/` 文件夹。
- 同一处相邻的脚注、尾注注码照它们在正文里的先后排（宏按字符位置、Rust 按 XML 顺序，两边一致）；没有注码的注排最后。
- 顺序编码（只出编号）的正文引文不补英文布局：补了 citeproc 会丢编号之间的分隔符。
- 文献库撤销的 rowid 误报**不改**：标签删掉后新标签复用 rowid，和「撤回来又改名」留下的数据一模一样，分不开，宁可不撤（`docs/decisions/library.md`，有测试守着）。
- 技能的旧撤销记录不并进 Studio 日志（两边有重叠，并不准）；升级后设置页的「撤销」从新的改动算起。
- 换 Studio 位置时只停这次 Pith 自己起的本机服务，柚儿园起的不动。
- 引擎排版写死的几处中文（图片对象名、空目录占位）英文报告里由 Pith 排完再换；引擎收语言参数记在 `ROADMAP.md`「留给后面的」。

## 已知的、没做的

- Word：尾注里的引文没在真 Word 里测过（AppleScript 建不出尾注；Rust 一侧和宏的逻辑有测试、和脚注同一段代码）。没有引文时书目的占位字「（暂无引文）」是中文。
- 本机 PDF 的阅读位置、题录附件、换 Studio 位置后的本机服务没在真窗口里走，列在用户验收清单。
- 上一版留下的照旧：云端 MCP 没经真域名改过稿；换主题全篇跟着变、PowerPoint 里拖框改字号后的读回没在真窗口里做。

## 子代理

SUBAGENTS_PLACEHOLDER

## 等你

1. **推** Pith 的 `main`（这一版 COMMITS_PLACEHOLDER 笔）。
2. **正式版里重装一次 Word 模板**：设置 › 文献库 › Word 与引文点「更新」（宏变了；弹出打开面板时点「打开」）。然后照 `ROADMAP.md`「用户验收清单」3.5.1 那三行走。
3. 上一轮留下的照旧：正式库里误入的那一条（Ioannidis 2005）你说自己处理；Atelier 里待批的（`stage-grow`、palette-lake 1.2.0、1.1.0 起的控件、两层选框 `Pick`）；Parallel、百度千帆、OpenAlex 三把密钥没填；「模型预设 › 用在哪」的「导图」「阅读」两格空着。

## 下一轮

等你定下一个版本做什么（`ROADMAP.md`「接下来」）。引擎 1.7.0 发了以后改钉、接图片和音频的工具。
