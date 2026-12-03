# HANDOFF — 交接记录

> 规则：每轮开发结束必须更新本文件（`CLAUDE.md` 规则 1）。只写当前状态；做过什么看 `ROADMAP.md`「做完的」、`docs/decisions/` 和 git。

## 现在（2026-12-03）

- **在做 2.0.0**：站主定的在 `docs/decisions/0053`，第 2–10 期的开发方案在 `0055`，分期表和验收清单在 `ROADMAP.md`。**第 5 期（技能格式和 ASK 卡）做完、提交了**，没装正式版（下一次装是第 7 期）；等你说「进入下一期」开第 6 期（项目工具）。
- **验收**：这一轮开头替你在正式版、真实数据上走完了 2.0.0 第 1–4 期的验收（见「测试」），修的问题单独提交了。
- **引擎**：钉 agent-engine 的 tag **`v1.0.1`**（`src-tauri/Cargo.toml`、`crates/concept-engine/Cargo.toml`）；装着的 `engine` 是 1.0.1。Pomelo 钉同一个 tag，1.3.0 正式版已装。
- **路径**：仓库在 `~/Documents/Forge/pith`；`~/Documents/Studio/` 是正式版项目的默认位置（开发、测试不碰，用 `<数据目录>/Studio`）；测试材料在 `~/Documents/Sandbox/`（这次验收的项目在 `pith-acceptance/`），API Key 在 `~/Documents/Sandbox/personal-api-key/`。

## 2.0.0 已经有的（接手先读）

做法在 `docs/architecture.md`「项目」「命令行 `pith`」「技能和 ASK 卡」「引擎」，表在 `docs/schema.md`（0020–0023），站主能做什么在 `docs/requirements.md`。

- **项目**（第 2 期，`src-tauri/src/project/`）：`store`、`roots`（文件夹的规矩）、`init`（模板 → 骨架；空文件夹才写，有东西的只挂上）、`context`（项目层提示、环境、斜杠命令的指示）、`commands`（`project_*`）。模板在 `src-tauri/defaults/init/<类型>/`，加一种类型 = 加一个文件夹。界面：设置第二页「项目」、左栏按项目分组、输入框的项目小标签。
- **交接**（第 3 期）：
  - `read.rs`：项目里的对话有「项目」插件的 `list_directory`、`read_file`、`find_files`、`search_text`；路径先走到真身，走不出项目的文件夹（`..`、绝对路径、软链接都拒）。`Files` 记下这一回读过的文件（大小、SHA-256）。
  - `handoff.rs`：`handoff_write` 写 `tasks/<三位编号>-<短名>/TASK.md`（模板 `defaults/handoff/TASK.md`）、换 `HANDOFF.md`（这一回读过、没变才换）；`takeover_read` 读报告、Git、交接单，`REPORT.md` 种进知识库。
  - 八条规矩只有一份 `defaults/handoff/RULES.md`：三种模板的 `CLAUDE.md` 用 `{{rules}}`，挂上项目的交接单直接写进去。
  - 引擎工具的 `file` 在项目里能写项目内的路径；`FILE-n` 只认这段对话勾的库和项目引用的库（勾的是空 = 全部）。
  - 界面：`/` 单子「命令」里有 `/handoff 交出去`、`/takeover 接回来`（`/init` 只在项目外）；回答下面的交接单卡（`Reply.tsx` 的 `TaskCard`）；新命令 `project_reveal`。`?mock` 里两条都能走一遍。
- **知识库只读层和暂存箱**（第 4 期）：
  - `passages` 重建成 AUTOINCREMENT（migration `0022`），段落编号永不重用；`kb_images.passage_id` 先存再写回。
  - 命令行 `pith`（`src-tauri/src/cli/`，Cargo 里的 bin 叫 `pith-cli`）：只读打开库、只看项目引用的库、本机向量服务开着才按意思找。`kb list/find/read/file`、`lib cite`、`inbox add`、`skill`；`--json`。用法只有一份 `src-tauri/defaults/skills/pith/SKILL.md`：骨架里写 `skills/pith/SKILL.md`，以前起的项目下次 `/handoff` 补上，挂上的项目写进交接单。
  - 暂存箱 `project/inbox.rs`：`inbox_list`、`inbox_plant` 两个项目工具、`/organize`、输入框上的小标记（`project_inbox`）；种了的连来源挪到 `inbox/organized/<日期>/`。
  - 知识库面板里 `[P123]` 能点（`kb_passage_where`，`src/kb/refs.ts` 切字）。
  - 顺手修的第 3 期漏洞：`/takeover` 种 `REPORT.md` 时没存那一份（`kb file`、`FILE-n` 读不到），补上了。
- **技能和 ASK 卡**（第 5 期）：
  - 插件是文件夹 `src-tauri/defaults/plugins/<名字>/`（`.claude-plugin/plugin.json` 带 `pith` 一节、`skills/`），`plugins.rs` 编进来；`TOOLS` 的 `plugin` 用这些英文名。技能三处：自带插件的、`数据目录/skills/`、项目里的三处（`project/skills.rs`）；名录进提示，`load_skill` 读全文，`/名字` 用一份。`propose_skill` 只出卡，`chat_skill_save` 才写。
  - ASK 卡在 `harness/ask.rs`（参数照 Claude Code、闸门 `Env::ask`、一回最多 5 次），App 里的闸门是 `chat::run::ChatGate`（migration `0023` 存等着的卡；`chat_answer` 接着写同一条，`chat_send` 先收卡）。引擎花钱前也问（`AskCard::spend`）。
  - 界面 `src/chat/AskPanel.tsx`（替掉输入框）、`Reply.tsx` 的 `AskedLine`、`SkillCard`；`src/chat/notify.ts` 窗口不在前面时发通知；`/` 单子列技能文件（`chat_skills`）。`?mock` 里能走：带「还是」的问题出两题的卡，`/init` 出带预览的卡，项目对话里说「记成技能」出提议卡。
- **引擎**（第 1 期，`src-tauri/src/engines.rs`）：对话里的引擎工具运行时读 `engine tools`、调 `engine call`，重装 `engine` 不用改 Pith；程序自己调的（阅读器、入库、抓取）照旧编进来。阅读器套件是 Pith 自己的一份（`src/vendor/engine-pdf-web/`）。
- **两张架构图**（云端，私有）：[agent-engine](https://claude.ai/artifact/XhuK2RpQ5fzCxeYzWjVtf5)、[Pith 2.0.0 完全体](https://claude.ai/artifact/ViJ2Y5V68JRkYhrjoZiC5M)；源文件 `docs/diagrams/`。

### 第 5 期我定的（`0055`、`0047` 没写死的地方）

- 验收时你答的：在正式版和真实数据上验、花钱上限 $5、测试项目放 `~/Documents/Sandbox/pith-acceptance/`、「减少动效」不测（从清单删了）。
- 闸门放在一批工具的最后：先跑同一批里别的工具，再一张张问；前一张没答（点停、发新消息）后面的卡不给你看。
- 点停、退出时等着的卡留着，回答停在问的地方（`ending` 是「问了」）；答了从那一批的结果接着开一回、并进同一条消息。只有花钱的确认卡不存：点停就当「不要」。
- 通知两种：卡出来、跑了一分钟以上的回答写完，都只在窗口不在前面时发。
- 自带插件里只放一份技能 `project:write-skill`（写项目技能的做法）；站主的技能先只能放文件夹里、`/` 单子里用，没有界面（插件库的界面在 2.0.0 之后）。
- 新图标：没有新的；ASK 卡用现成的「问」图标。

## 测试

- `pnpm check` 全过（2026-12-03 第 5 期收尾）：Pith 主包 Rust 477 个过、38 个默认忽略（第 4 期 462 个）；前端类型检查、32 + 29 个前端测试。
- 第 5 期新的测试：`harness/tests.rs`（ASK：等着时不发请求、答了接着写且前面的请求原样、点停卡片留着、发新消息收卡、最多 5 次、子代理没有、新旧参数都认）；`chat/tests.rs`（存卡、重开后接着写进同一条、收卡、旧问题卡照旧）；`project/tests.rs`（三处技能、软链接、提议和存、`/名字`、名录进提示，`/init` 走 ASK）；`plugins.rs` 单元测试；`lib.rs` 站主的技能随整库导出恢复；`fixtures/library-v22.json`（0023 之前冻结）。
- `?mock` 里用键盘走过：两题的卡（数字键选、多选打勾、→ 到「核对」、↵ 提交）→ 接着写、留一行「问了你：…」；卡出来时点停 → 卡还在 → 答了并进同一条；`/init` 的卡（README 那题有预览）→「跳过，直接说」；项目对话里的技能提议卡「全文」「存」。走的时候修了：卡片比输入框高时挡住回答（正文底下让出卡片的高度、出来时滚到底）、`/` 单子里技能名折行、预览里第一个标题上面的空白。
- 没做的：没在 Tauri 窗口里点过 ASK 卡和通知（第 7 期装了正式版你再看，`ROADMAP.md` 写了怎么看）；真模型没调过新的 `ask_user` 参数。
- **审核清单自查**（`0055` 第 5 期）：
  - 等 ASK 时不发请求、不计费，回答作为工具结果回来，缓存前缀不变：闸门在发请求之前停住、每 80 毫秒只看库里的信号；`harness/tests.rs` 数请求次数、比对答之后那次请求的前面几条和答之前一字不差；过。
  - 旧的问题卡还能看：旧格式（`body.ask`）照旧画（`Reply.tsx` 的 `AskCard`），新卡存在 `body.asks`；`chat/tests.rs` 读一条旧消息；过。
  - 项目外的技能文件进不了名录：读之前取真实路径、不在主文件夹里的丢掉；测试里放一个指到外面的软链接，名录里没有它；存也不跟着软链接写；过。
  - 这一期不做插件库界面：没有加界面，只有 `/` 单子里列技能；过。
- **这一轮开头的验收**（正式版 + `~/Pith`，只经 App 的界面；真实花费约 $0.06，DeepSeek V4.1 Flash）：
  - 2.0.0-1：引擎一行 1.0.1 · 23 个工具、和 `engine list` 对得上；问带 .txt 的走 `txt_*`；Peck.app 没了、`which gcloud` 在 `pith/gcloud/` 下。
  - 2.0.0-2：`/init` 起了 Code、Work、Research 三个（骨架、`CLAUDE.md` 规矩都对）；挂上 `~/Documents/Forge/pith` 一个文件没加；挪走文件夹变虚、「换」回来；挂只读文件夹。
  - 2.0.0-3：`tiny`（沙盒里的小 Git 仓库）`/handoff` 只多 `tasks/`、交接单有八条规矩；我当外面的 Agent 照单做、写 `REPORT.md`、提交，`/takeover` 逐条对得上、报告只种一份；「提议交接」开着出卡、关了不出。
  - 2.0.0-4：`pith kb list/find/read/file/cite`、没勾的库找不到；`inbox add` 去重；`/organize` 种进《国富论》、挪进 `organized/<日期>/`、小标记消失；报告里的 `[P6109]` 点得开。
  - 修的（`59910a1`）：`pith kb find` 整句只按词时找不到 → 不够时按词放宽（中文二元组、西文词，`OR`）；回答里的代码块和行内代码露出反引号 → 认围栏和行内代码；回答写完知识库的数量不刷新 → 刷新。命令行重装了，App 没重装（第 7 期）。
  - 不是毛病的：菜单第一下点不中、`[P]` 点了没反应——都是整屏控制模拟点击的坐标问题，用无障碍元素点、在 Chromium 里都正常。
  - 真实数据里多了的：知识库「暂存箱」多一份 `tiny` 的 `REPORT.md`，《国富论》多「扣针工场」「market-notes」两份和 `x` 的交接报告 001；对话历史里多了几段验收的对话。验收的项目从 Pith 里移除了，文件夹留在 `~/Documents/Sandbox/pith-acceptance/`（`x`、`r`、`w-moved`、`tiny`、`found`）。

## 等你

1. **推送**：Pith `main`（`v2.0.0: phase 4, kb read-only cli and inbox`、`v2.0.0: phase 4, handoff`、`v2.0.0: acceptance fixes`、`v2.0.0: phase 5, skills format and ask card` 和这一轮的文档）。agent-engine 这一轮没改。
2. **验收多出来的数据**：知识库里那四份（见「测试」）、对话历史里的验收对话，不要就删；`~/Documents/Sandbox/pith-acceptance/` 也可以删。
3. **新图标**：输入框上暂存箱的小标记先用 lucide 的 `Inbox` 顶着；要在 Atelier 的方案 `pith` 里画一个，画好我换上（待定）。
4. **废纸篓**看一眼再清空：`personal-engine-studio-2026-12-02`（11 GB）、`peck-cleanup-2026-12-02`（14 GB）、12-02 挪进去的四个 Peck 残留文件夹。
5. `~/.codex/config.toml` 里 26 处 Peck 项目的信任记录（没动，是 Codex 自己的配置）。
6. `ROADMAP.md`「用户验收清单」：2.0.0 第 1–4 期的我验完删了，剩下的要密码、密钥、Word、你的口味或者等第 7 期装正式版。
7. GitHub 上的旧引擎仓库验收完你来删。

## 已知的、没做的

- **2.0.0 留到后面几期的**：项目的「预设」存着、界面没摆（第 7 期）；挂的文件夹「能改」只是记着、项目里还不能改文件（第 6 期）；`/organize` 不补题录（要调模型，留到有花钱卡的那一期）；`pdf/tools.rs` 里只剩测试在用的 `parse_file_id` 和 `library_pdf` 的负数分支、阅读器套件 `source/tests/` 没人跑（第 9 期收口）。
- **第 5 期**：引擎花钱的确认卡不存，点停、退出就当「不要」；站主的技能不在每天的备份里（只在整库导出里）；技能名录变了，那一回的缓存断一次；接着写的那一回跑着时，存好的半条和正在写的会同时出现一下。
- **`pith`**：只读打开的库，Pith 正在写的那一下读到的是写之前的；向量服务没开着就只按词找（不替它启动）；`lib cite --format text` 是简单的一行，正经的格式要 App 里的排版器。
- **整库导出不含**知识库的本机文件和图（`数据目录/kb/files/`）、网页快照、调查和概念研究的来源文件：换电脑恢复以后「打开原文件」开原来的路径，`txt_*` 读不了、图不显示；`pith kb file` 也拿不到。
- **钱和账**：引擎账本坏行会被跳过（Tavily、Mathpix 的钱可能少算）；记账写不进时回答被丢掉；点停时连接要等下一行才断（按时长补估）；Tavily 的钱不进「这段对话花了多少」，月合计里有。
- **模型和接口**：Gemini 4 的 long decode 没接（`0048`）、挂着不回时要点停；Meta、阶跃、Kimi 没在真接口上跑过；Qwen4-Max 缓存读价先填 ¥0.5、Kimi 最大输出先填 256K、DeepSeek 闲时半价照高峰记、思考算在 `max_tokens` 里。
- **小事**：在对话里删调查、概念研究的那一次，对话还指着它；⌘K 的搜索结果只在导入后刷新；`pith` 方案的 `DESIGN.md` 还写设置「八页」（下次在 Atelier 改）；「出现过的网址」App 重开就忘；网页文献页和本机 PDF 是同一篇、都没有 DOI 时文献库里是两条（「可能重复」会列）；文献库表格没虚拟滚动。
- **读文件和知识库**：本机 PDF 不存读到哪、导入以后原文件改了文献库里那份不换；块的第一段改了那一块换新编号；EPUB 只认 `<img>`、网上的图种的时候不下载（整页最多 24 张）；跨页选字遇到知网页眉页脚高亮会带上夹在中间的几行；本机识别对差的扫描件错字多。
- **引擎下一版**：知网 ⑩ 以上的圈码脚注；`selectionBox().client` 交回最后一行的位置。

## 下一轮

1. **你说「进入下一期」**：2.0.0 第 6 期（项目工具）。照 `0055` 第 6 期做，开工前把标 **ASK** 的问你。
