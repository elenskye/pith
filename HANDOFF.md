# HANDOFF — 交接记录

> 规则：每轮开发结束必须更新本文件（`CLAUDE.md` 规则 1）。只写当前状态；做过什么看 `ROADMAP.md`「做完的」、`docs/decisions/` 和 git。

## 现在（2026-12-03）

- **在做 2.0.0**：站主定的在 `docs/decisions/0053`，第 2–10 期的开发方案在 `0055`，分期表和验收清单在 `ROADMAP.md`。**第 8 期（原型和提示词库）做完、提交了**（`0058`）；等你说「进入下一期」。
- **正式版**：还是第 7 期那一版（2026-12-03 16:12 装的，`/Applications/Pith.app`、`~/.local/bin/pith` 2.0.0）。第 8 期没装（照计划第 10 期装）。
- **引擎**：钉 agent-engine 的 tag **`v1.0.1`**（`src-tauri/Cargo.toml`、`crates/concept-engine/Cargo.toml`）；装着的 `engine` 是 1.0.1。Pomelo 钉同一个 tag，1.3.0 正式版已装。
- **路径**：仓库在 `~/Documents/Forge/pith`；`~/Documents/Studio/` 是正式版项目的默认位置（开发、测试不碰，用 `<数据目录>/Studio`）；测试材料在 `~/Documents/Sandbox/`（这次验收的项目在 `pith-acceptance/`），API Key 在 `~/Documents/Sandbox/personal-api-key/`。

## 2.0.0 已经有的（接手先读）

做法在 `docs/architecture.md`「项目」「项目工具」「后台命令、截本机网页、预览窗、提示词库」「命令行 `pith`」「技能和 ASK 卡」「引擎」，表在 `docs/schema.md`（0020–0024），站主能做什么在 `docs/requirements.md`。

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
- **后台命令、截本机网页、预览窗、提示词库**（第 8 期，`0058`）：
  - `project/background.rs`（`bash_background`：start / read / stop / list；`sandbox::run_with` 边跑边收输出）；这一回结束 `stop_owned`，退出前 `window.rs` 的 `drain` 先 `stop_all`；前端 `chat/Background.tsx`。
  - `project/page.rs` + `page.js`（`page_screenshot`，osascript 开屏幕外 WKWebView，`page::RULES` 挡掉本机以外的一切）；`preview.rs` + `src/preview/Preview.tsx`（预览窗装同一份规则、装好才放 iframe；`capabilities/preview.json`）；交付卡 `kind = page`。
  - `prompts.rs`（migration `0024`）；前端 `Composer` 的 `/` 单子、`app/Palette.tsx` 的「提示词」和 `PromptEdit`。
  - `?mock` 和模拟大脑：项目对话里说「做个网页」→ 写 `index.html` → 留 dev server → 截图 → 交 `page` 卡；「把后台的都停掉」。
- **引擎**（第 1 期，`src-tauri/src/engines.rs`）：对话里的引擎工具运行时读 `engine tools`、调 `engine call`，重装 `engine` 不用改 Pith；程序自己调的（阅读器、入库、抓取）照旧编进来。阅读器套件是 Pith 自己的一份（`src/vendor/engine-pdf-web/`）。
- **两张架构图**（云端，私有）：[agent-engine](https://claude.ai/artifact/XhuK2RpQ5fzCxeYzWjVtf5)、[Pith 2.0.0 完全体](https://claude.ai/artifact/ViJ2Y5V68JRkYhrjoZiC5M)；源文件 `docs/diagrams/`。

### 第 8 期我定的（`0055` 没写死的地方，全在 `0058`）

- 推送、改历史、整片删的命令不让放后台（交回去让模型用 `bash_run`，那里有确认卡）；后台命令不弹出沙箱的卡。
- `bash_background` 算改文件的工具（拿项目的「笔」）；`page_screenshot` 只读、不拿。
- 截图和预览窗用同一份 WebKit 内容规则：先挡一切，再一种一条放开 localhost、127.0.0.1、[::1]、data、blob、about；预览窗另外放开 Pith 自己的页面。`file:` 不放开。
- ⌘K 里提示词的名字和正文都能搜；`⌘E` 打开改的那一格。
- 新图标：没有（小标记用圆点、端口和 ×）。新依赖：没有（`objc2-foundation`、`objc2-web-kit` 多开几项 feature）。

## 测试

- `pnpm check` 全过（2026-12-03 第 8 期收尾）：Rust 全工作区 731 个过、43 个默认忽略（Pith 主包 520 个，第 7 期 513 个）；前端类型检查、32 + 29 个前端测试。
- 第 8 期新的测试（都在临时目录里）：
  - `project/tests.rs` 的 `background_commands_stop_with_the_round_and_kept_servers_with_pith`：经模拟大脑「做个网页」：留着的 dev server 这一回结束后 HTTP 还取得到；没 keep 的 `sleep` 这一回结束就停；`git push` 不让放后台；第 5 个留着的被拒；「把后台的都停掉」都停；`stop_all` 后一个不剩。
  - `project/page.rs`：只认本机地址（`localhost.evil.com`、`*.localhost`、带 `@`、`file:` 都拒）；真截一张本机页面，页面里去连别的主机的请求被挡（去掉挡的规则这个测试会失败，试过）。
  - `preview.rs`：预览窗的规则先挡一切、放开 Pith 自己的、不放开 `file:`；「在浏览器里打开」不开本机以外的。
  - `prompts.rs`：从空的开始，存、改名、改正文、删，名字取第一行、太长截短。
  - 顺手修的：`project/tests.rs` 两个测试共用一个临时文件夹名（`proj-rules`），并行时偶尔互删（全量跑时撞上一次），改了名字。
- `?mock` 浏览器里走过：项目对话说「做个网页」→ 顶上 `:5173` 的小标记、`page` 卡「预览 →」开出预览窗（地址、刷新、在浏览器里打开）；`/` 单子「存成提示词」→ 列在「提示词」下、选了填进输入框；⌘K 找到（名字、正文都能搜）、「改」改名、`⌘E`、删。
- 没在真窗口里看的：预览窗。开发版 `pnpm app:dev` 的窗口不是 App 包，电脑操控点不了它；规则是否装上靠 `preview_guard` 的代码和截图那一份同样规则的真 WebKit 测试。第 10 期装正式版后看一次（见「下一轮」）。
- **审核清单自查**（`0055` 第 8 期）：
  - 退出 Pith 以后没有留下 dev server：退出前 `stop_all` 按进程组停、等最多 3 秒（测试里 `stop_all` 后 HTTP 连不上、表里一个不剩）。过。
  - 截图、预览窗都到不了外网和本机文件：两边只开本机地址（`local_url`），页面里的请求被 WebKit 内容规则挡（截图那边有真测试；预览窗同一份规则、装好才放 iframe，`file:` 不放开）。截图那边过；预览窗真窗口没看。
  - 提示词库是空的开始，没有导入 Peck 的：migration 只建表，测试查过一开始是空的；代码里没有读 Peck 的地方。过。

## 这次替你验收的（正式版、真模型，2026-12-03）

- 过了：2.0.0-7 编码角色做小工具、项目记住预设、两个项目同时跑和排队、关窗口不退出（⌘Q 先问，退出后没有留下进程）；2.0.0-6 写脚本合并 CSV、跑、撤销（文件回到原样），出沙箱的卡（点「允许」写到项目外），项目里的 Word 改一段（引擎读回来对）、PDF 涂黑先弹「允许 / 不要」、撤销；2.0.0-5 ASK 卡（模型自己问「涂哪段」，数字键选），记成技能（「存」以后 `skills/merge-csv-tables/SKILL.md` 在了）。
- 修了：撤销会删掉原来就有的空文件夹（只删这一回新长的）；撤销那一行在窄处挤成竖排；`bash_run` 说明里加了一句「`~` 不是站主的家目录，站主的文件写绝对路径」（验收时模型先用 `~` 写错了地方才改）。
- 花了：真模型约 $0.33（第 7 期验收约 $0.30，这次约 $0.03）。
- 验收留下的：`~/Documents/Sandbox/pith-acceptance/` 下 p6-csv、p7-a、p7-b 几个测试项目和它们的对话；正式版对话历史里这几段验收对话。不要就删。

## 等你

1. **推送**：Pith `main` 这一轮的两笔（`5bd6384` `v2.0.0: phase 8, background commands, local page screenshots, preview window, prompt library` 和交接这一笔）。agent-engine 这一轮没改。
2. **验收留下的数据**：上面「这次替你验收的」最后一条，加上第 1–4 期的（知识库「暂存箱」里 `tiny` 的 `REPORT.md`，《国富论》里「扣针工场」「market-notes」和 `x` 的交接报告 001），不要就删。
3. **新图标**：输入框上暂存箱的小标记先用 lucide 的 `Inbox` 顶着；要在 Atelier 的方案 `pith` 里画一个，画好我换上（待定）。
4. **废纸篓**看一眼再清空：`personal-engine-studio-2026-12-02`（11 GB）、`peck-cleanup-2026-12-02`（14 GB）、12-02 挪进去的四个 Peck 残留文件夹。
5. `~/.codex/config.toml` 里 26 处 Peck 项目的信任记录（没动，是 Codex 自己的配置）。
6. `ROADMAP.md`「用户验收清单」：精简成了短表，剩下的都要你本人看。
7. GitHub 上的旧引擎仓库验收完你来删。

## 已知的、没做的

- **2.0.0 留到后面几期的**：`/organize` 不补题录（要调模型，留到有花钱卡的那一期）；`pdf/tools.rs` 里只剩测试在用的 `parse_file_id` 和 `library_pdf` 的负数分支、阅读器套件 `source/tests/` 没人跑（第 9 期收口）。
- **第 8 期**：
  - 预览窗没在真窗口里看过（开发版窗口操控不了；第 10 期装正式版后看）；正式版的页面是 `tauri://`，iframe 开 `http://localhost` 会不会被当成混合内容挡掉也到那时看。
  - 后台命令的输出只在内存里留最近 256 KB；整份在日志里，但前端没有地方看日志。
  - 留着的 dev server 只在 Pith 退出时停，Pith 被强杀（不是正常退出）时会留下，进程组没人收。
  - 验收时 DeepSeek 回答里的两个代码块每行之间多一个空行：WebKit 里 `\r\n` 不会画成两行（试过），渲染代码按原样画，看样子是模型写出来就带空行；没读你的正式数据去核对。再看到就告诉我。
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

1. **你说「进入下一期」**：2.0.0 第 9 期（收口）。照 `0055` 第 9 期做，开工前把标 **ASK** 的问你（文献库撤销的范围、整库导出要不要补上本机文件）；清没人用的先列清单给你看。
2. 第 10 期装正式版以后先看预览窗：项目对话里让它做个小网页，点卡上「预览 →」看得到页面、顶上小标记点端口也能开、退出 Pith 后 `lsof -iTCP -sTCP:LISTEN` 里没有它起的 server。
