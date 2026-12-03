# HANDOFF — 交接记录

> 规则：每轮开发结束必须更新本文件（`CLAUDE.md` 规则 1）。只写当前状态；做过什么看 `ROADMAP.md`「做完的」、`docs/decisions/` 和 git。

## 现在（2026-12-03）

- **在做 2.0.0**：站主定的在 `docs/decisions/0053`，第 2–10 期的开发方案在 `0055`，分期表和验收清单在 `ROADMAP.md`。**第 7 期（编码角色）做完、提交了，装了正式版**；等你说「进入下一期」开第 8 期（原型和提示词库）。这一期你定了两件，写在 `docs/decisions/0057`：「审」单独一格、默认 Terra（那一家没密钥退回「编码」）；「工」也单独一格、默认「日常 · Flash Max」。
- **正式版**：2026-12-03 16:12 装了第 7 期这一版（`/Applications/Pith.app`、`~/.local/bin/pith` 2.0.0）。装的时候脚本把开着的旧版（第 4 期那一版）退掉了，没有替你重新打开；第一次打开时它自己先备份再升级数据。
- **引擎**：钉 agent-engine 的 tag **`v1.0.1`**（`src-tauri/Cargo.toml`、`crates/concept-engine/Cargo.toml`）；装着的 `engine` 是 1.0.1。Pomelo 钉同一个 tag，1.3.0 正式版已装。
- **路径**：仓库在 `~/Documents/Forge/pith`；`~/Documents/Studio/` 是正式版项目的默认位置（开发、测试不碰，用 `<数据目录>/Studio`）；测试材料在 `~/Documents/Sandbox/`（这次验收的项目在 `pith-acceptance/`），API Key 在 `~/Documents/Sandbox/personal-api-key/`。

## 2.0.0 已经有的（接手先读）

做法在 `docs/architecture.md`「项目」「项目工具」「命令行 `pith`」「技能和 ASK 卡」「引擎」，表在 `docs/schema.md`（0020–0023），站主能做什么在 `docs/requirements.md`。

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
- **项目工具**（第 6 期，`src-tauri/src/project/`，`0056`）：
  - `act.rs` 按名字调六个工具（`read_notebook`、`write_file`、`write_patch`、`apply_patch`、`bash_run`、`undo_round`），App 的 `ChatEnv::project` 和测试的 `ProjEnv` 都走它。
  - `write.rs`（写、改几处、引擎交回的文件 `place`）、`v4a.rs`（GPT 用的补丁格式，解析改写自 Peck）、`notebook.rs`。
  - `shell.rs`（`bash_run`：高危卡、出沙箱的三项卡、会话内允许）、`sandbox.rs`（`sandbox-exec` 的规则、进程组、环境）、`risk.rs`（拒和问的命令）、`spill.rs`（长输出存 `数据目录/runs/`、遮密钥）。
  - `undo.rs`：每个能改的文件夹一个影子 bare 仓库在 `数据目录/snapshots/<项目 uid>/`；`Recorder` 第一次改之前拍「之前」、结束拍「之后」，存回答 body 的 `undo`；`project_undo` 命令和 `undo_round` 工具两条路。
  - 引擎里出新文件的十个工具（`pdf_edit`、`word_edit`……）在项目的主对话里给，交回的文件默认换掉原文件；`pdf_redact` 先弹「允许 / 不要」。
  - 卡：Pith 自己要问的都用 `AskCard::confirm`（`kind = "confirm"`，前端和花钱的卡一个样子）。
  - 界面：回答下面 `Reply.tsx` 的 `UndoRow`（改了的文件、撤销、冲突时「照样撤销 / 不撤销」）；设置 › 项目里没有 git 时一行字。`?mock` 项目对话里说「写个脚本…」「撤销这一回」能走。
- **编码角色、「工」和「审」**（第 7 期，`0057`）：
  - 第五个角色 `coding`（Code 类项目的新对话默认用它，前端 `Composer` 的 `baseRole`）；预设多「编码」「工」「审」三格（`gateway/presets.rs` 的 `Picks`、`chat_pick_for`）；项目里换预设存到 `projects.preset`（`Usage.tsx`）。
  - `delegate` 的 `kind`：`work`（`paths` 划文件，同一批重叠的拒；`Env::project_scoped` + `Files::with_only` + 沙箱只放开那几块）、`review`（只读，任务后面接 `undo::Recorder::diff`）。工具箱 `Toolbox::worker` / `reviewer`，提示 `prompt::crew_system`。
  - 任务板 `Event::Board` → `body.board`，前端 `Reply.tsx` 的 `Board`。提醒在 `harness::run`（过半没改、快到上限）。
  - `project/workers.rs`：每个项目一支「笔」，第一次改文件时拿、拿不到状态行写在等谁；`ChatEnv::hold`。
  - `window.rs`：关主窗口只藏起来、程序坞图标拿回来、自己的「退出」菜单（⌘Q 有回答在跑先问）、退出前停掉在跑的回答最多等 4 秒；对话历史里在跑的有小点（`chat_running`）。
  - `?mock` 和模拟大脑：项目对话里说「小工具」「分头」走一遍两个「工」→ 跑测试 → 「审」→ 提交。
- **引擎**（第 1 期，`src-tauri/src/engines.rs`）：对话里的引擎工具运行时读 `engine tools`、调 `engine call`，重装 `engine` 不用改 Pith；程序自己调的（阅读器、入库、抓取）照旧编进来。阅读器套件是 Pith 自己的一份（`src/vendor/engine-pdf-web/`）。
- **两张架构图**（云端，私有）：[agent-engine](https://claude.ai/artifact/XhuK2RpQ5fzCxeYzWjVtf5)、[Pith 2.0.0 完全体](https://claude.ai/artifact/ViJ2Y5V68JRkYhrjoZiC5M)；源文件 `docs/diagrams/`。

### 第 7 期我定的（`0055` 没写死的地方，全在 `0057`）

- 同一批两个「工」划的重叠：后一个直接拒，不排队（Pith 的派是同步的，「工」和主对话不会同时改，只有同一批的「工」之间要挡）。
- 「审」不跑命令（只读五个项目工具加子代理那一份）；跑测试是主对话和「工」的事。
- 「工」「审」都拿不到 `web_search`（按次计费）。看「读」的子代理（以前就有的）还有 `web_search`，没动。
- 「工」被沙箱挡了不弹出沙箱的卡、不能提交，在报告里说。
- 项目的「笔」在第一次改文件时才拿，只读的一回不排队。
- 项目里换预设存到项目上，不再改全局的「对话」那一格。
- 提醒只在能改文件、轮数上限不少于 10 的一回。
- 新图标：没有（任务板用小圆点，在跑的对话也是小圆点）。新依赖：没有。

## 测试

- `pnpm check` 全过（2026-12-03 第 7 期收尾）：Pith 主包 Rust 513 个过、38 个默认忽略（第 6 期 504 个）；前端类型检查、32 + 29 个前端测试。
- 第 7 期新的测试（都在临时目录里建项目，不碰 `~/Documents/Studio/`）：
  - `project/tests.rs`：
    - `workers_only_change_their_own_areas`：「工」写文件、改几处、跑命令都出不了划给它的 `src/`，提交不了、撤销不了；「审」拿到的 diff 有改了的、没有没改的。
    - `overlapping_workers_in_one_batch_are_rejected`：一批里 `src` 和 `src/a.rs` 重叠，后一个被拒、前一个照做。
    - `a_coding_round_splits_reviews_and_commits_through_the_loop`：经模拟大脑走「两个工 → 跑测试 → 审 → 模型自己提交」，任务板三格、「审」说改了 2 个文件、`git log` 一笔；项目上存的预设决定挑哪个模型。
  - `harness/tests.rs`：「工」「审」没有问题卡、再派、交付、`web_search`，「审」没有写和命令；提醒过半一次、快到上限一次，只读的一回不提醒。
  - `project/workers.rs`：划的重叠怎么算；同一个项目第二段对话等第一段放下，别的项目不挡，等的时候状态行写在等谁、点停就不等了。
  - `gateway/presets.rs`：三格新预设的默认、「审」没密钥退回「编码」、升级上来的补上三格、项目 → 角色 → 格子。
  - `window.rs`：关主窗口是藏起来、别的窗口照常关；没在回答直接退、在回答先问。
- `?mock` 浏览器里走过：Code 项目里开新对话，角色「编码」、预设「日常 · Flash Max」；说「做个小工具，分头写」→ 任务板两格「工」在做 → 做完 → 「审」在做 → 做完，顺序不跳；换成「英文 · Terra」后再开这个项目的新对话还是 Terra；对话跑着时左栏标题前有小点。
- 没做的：关窗口以后回答照跑、存下来这一条没有自动测试（要真窗口），回答本来就不挂在窗口上（`Runs` 在后台线程），正式版里你看一次（验收清单有）；真模型没走过「工」「审」。
- **审核清单自查**（`0055` 第 7 期）：
  - 「工」之间、「工」和主对话之间不会同时改同一个文件：派是同步的，一批「工」跑完主对话才接着走；同一批重叠的程序拒（测试）；「工」的写和命令只出得了自己那几块（测试）；不同对话同一个项目靠「笔」排队（测试）。过。
  - 子代理没有问题卡、不能再派、不能用花钱的工具：「工」「审」的工具箱没有 `ask_user`、`delegate`、`web_search`，引擎工具只给不花钱的（测试）。「读」的子代理以前就有 `web_search`，这一期没动。过（「读」那一条见上）。
  - 程序里没有替模型提交的代码：搜过，`git commit` 只出现在提示词、沙箱放开的那一条和测试里；影子仓库只写自己的 bare 仓库。过。
  - 关窗口不丢正在跑的回答、退出时不留进程：关窗口只藏；退出前 `stop_all` 等最多 4 秒，命令按进程组结束。过（真窗口里的样子在验收清单）。

## 等你

1. **推送**：Pith `main` 这一轮的一笔（`8a9d8a5` `v2.0.0: phase 7, coding role, workers and reviewer, queues, keep running when closed`）和交接这一笔。agent-engine 这一轮没改。
2. **第 1–4 期验收多出来的数据**：知识库「暂存箱」里 `tiny` 的 `REPORT.md`，《国富论》里「扣针工场」「market-notes」和 `x` 的交接报告 001，对话历史里的验收对话，不要就删；`~/Documents/Sandbox/pith-acceptance/` 也可以删。
3. **新图标**：输入框上暂存箱的小标记先用 lucide 的 `Inbox` 顶着；要在 Atelier 的方案 `pith` 里画一个，画好我换上（待定）。
4. **废纸篓**看一眼再清空：`personal-engine-studio-2026-12-02`（11 GB）、`peck-cleanup-2026-12-02`（14 GB）、12-02 挪进去的四个 Peck 残留文件夹。
5. `~/.codex/config.toml` 里 26 处 Peck 项目的信任记录（没动，是 Codex 自己的配置）。
6. `ROADMAP.md`「用户验收清单」：正式版装好了，第 5–7 期的可以在正式版里看了（第 7 期五条：编码角色做小工具、项目记住预设、两个项目同时跑和排队、关窗口不退出、窗口藏着时的通知）。测试项目请建在新文件夹里，别用 `~/Documents/Studio/` 里真的项目。
7. GitHub 上的旧引擎仓库验收完你来删。

## 已知的、没做的

- **2.0.0 留到后面几期的**：`/organize` 不补题录（要调模型，留到有花钱卡的那一期）；`pdf/tools.rs` 里只剩测试在用的 `parse_file_id` 和 `library_pdf` 的负数分支、阅读器套件 `source/tests/` 没人跑（第 9 期收口）。
- **第 7 期**：
  - 从程序坞右键「退出」、关机、`osascript quit` 退出时不问（只有菜单的「退出 Pith」/ ⌘Q 问）；在跑的回答照样先停、存下来（`RunEvent::Exit` 里等最多 4 秒）。
  - 窗口藏着时点系统通知能不能叫回窗口，要看 macOS（验收清单里有一条）。
  - 「工」「审」都用同一个影子仓库的 diff：一回里挂了好几个能改的文件夹时，「审」拿到的分段写着是哪个文件夹。「审」不跑测试。
  - 同一批「工」重叠的直接拒，不排队；模型要换个划法再派。
  - 真模型没走过「工」「审」（第 10 期真实验收）。
- **第 6 期**：
  - 沙箱只在 macOS（`sandbox-exec`）；别的系统 `bash_run` 不跑、交回不支持。
  - 沙箱外的命令只要写到项目外就被挡，所以 `brew install` 这类要写 `/opt/homebrew` 的也会弹出沙箱的卡。
  - 要登录的私有仓库、私有包在项目里装不了（凭据挡着）。
  - 出沙箱的卡、高危卡、撤销冲突卡、涂黑卡都只在这一回里等，点停、退出当「不要」，不存进库。
  - `.gitignore` 忽略着的文件不进快照：命令改了它们撤销不回来（删之前会问）。
  - 一回里改了很多大文件，快照会占数据目录的地方；还没有清旧快照的办法。
- **第 5 期**：引擎花钱的确认卡不存，点停、退出就当「不要」；站主的技能不在每天的备份里（只在整库导出里）；技能名录变了，那一回的缓存断一次；接着写的那一回跑着时，存好的半条和正在写的会同时出现一下。
- **`pith`**：只读打开的库，Pith 正在写的那一下读到的是写之前的；向量服务没开着就只按词找（不替它启动）；`lib cite --format text` 是简单的一行，正经的格式要 App 里的排版器。
- **整库导出不含**知识库的本机文件和图（`数据目录/kb/files/`）、网页快照、调查和概念研究的来源文件：换电脑恢复以后「打开原文件」开原来的路径，`txt_*` 读不了、图不显示；`pith kb file` 也拿不到。
- **钱和账**：引擎账本坏行会被跳过（Tavily、Mathpix 的钱可能少算）；记账写不进时回答被丢掉；点停时连接要等下一行才断（按时长补估）；Tavily 的钱不进「这段对话花了多少」，月合计里有。
- **模型和接口**：Gemini 4 的 long decode 没接（`0048`）、挂着不回时要点停；Meta、阶跃、Kimi 没在真接口上跑过；Qwen4-Max 缓存读价先填 ¥0.5、Kimi 最大输出先填 256K、DeepSeek 闲时半价照高峰记、思考算在 `max_tokens` 里。
- **小事**：在对话里删调查、概念研究的那一次，对话还指着它；⌘K 的搜索结果只在导入后刷新；`pith` 方案的 `DESIGN.md` 还写设置「八页」（下次在 Atelier 改）；「出现过的网址」App 重开就忘；网页文献页和本机 PDF 是同一篇、都没有 DOI 时文献库里是两条（「可能重复」会列）；文献库表格没虚拟滚动。
- **读文件和知识库**：本机 PDF 不存读到哪、导入以后原文件改了文献库里那份不换；块的第一段改了那一块换新编号；EPUB 只认 `<img>`、网上的图种的时候不下载（整页最多 24 张）；跨页选字遇到知网页眉页脚高亮会带上夹在中间的几行；本机识别对差的扫描件错字多。
- **引擎下一版**：知网 ⑩ 以上的圈码脚注；`selectionBox().client` 交回最后一行的位置。

## 下一轮

1. **你说「进入下一期」**：2.0.0 第 8 期（原型和提示词库）。照 `0055` 第 8 期做，开工前把标 **ASK** 的问你。
