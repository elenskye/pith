# HANDOFF — 交接记录

> 规则：每轮开发结束必须更新本文件（`CLAUDE.md` 规则 1）。只写当前状态；做过什么看 `ROADMAP.md`「做完的」、`docs/decisions/` 和 git。

## 现在（2026-12-03）

- **在做 2.0.0**：站主定的在 `docs/decisions/0053`，第 2–10 期的开发方案在 `0055`，分期表和验收清单在 `ROADMAP.md`。**第 6 期（项目工具）做完、提交了**，没装正式版（下一次装是第 7 期）；等你说「进入下一期」开第 7 期（编码角色）。这一期你定了两件，写在 `docs/decisions/0056`：沙箱里挡掉凭据；命令能出沙箱，但要弹卡「不要 / 允许 / 本次会话允许」（改了 `0055` 的「没有出沙箱」）。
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
- **引擎**（第 1 期，`src-tauri/src/engines.rs`）：对话里的引擎工具运行时读 `engine tools`、调 `engine call`，重装 `engine` 不用改 Pith；程序自己调的（阅读器、入库、抓取）照旧编进来。阅读器套件是 Pith 自己的一份（`src/vendor/engine-pdf-web/`）。
- **两张架构图**（云端，私有）：[agent-engine](https://claude.ai/artifact/XhuK2RpQ5fzCxeYzWjVtf5)、[Pith 2.0.0 完全体](https://claude.ai/artifact/ViJ2Y5V68JRkYhrjoZiC5M)；源文件 `docs/diagrams/`。

### 第 6 期我定的（`0055` 没写死的地方，全在 `0056`）

- 命令的 HOME 换成 `$TMPDIR/pith-sandbox/<项目 uid>/home`（npm、pip、conda 的缓存落在那里），不再照 Peck 一个个放开缓存目录；`~/.cargo` 照旧能写，`git` 用你的 `~/.gitconfig`。
- 「本次会话允许」记在内存里，App 退出就忘；出了沙箱数据目录、`~/Pith`、`~/Pith Dev`、`~/Zotero`、`.git`、凭据、钥匙串照旧挡着。
- `node_modules`、`target`、`.venv` 这类能重新生成的目录删了不问；快照也不拍它们和 `materials/`、`inbox/`。
- 模型说「撤销这一回」时撤的是这段对话里最近一回还没撤销的改动；撤销本身也记成这一回的改动，还能再撤。
- 引擎交回的文件：原文件在项目能改的文件夹里、只出一份、后缀一样就换掉；别的存进主文件夹（重名加「 (2)」）；模型可以用 `save_as` 指定。项目外的原文件从不改。
- 新图标：没有新的。新依赖：没有。

## 测试

- `pnpm check` 全过（2026-12-03 第 6 期收尾）：Pith 主包 Rust 504 个过、38 个默认忽略（第 5 期 477 个）；前端类型检查、32 + 29 个前端测试。
- 第 6 期新的测试（都在临时目录里建项目，不碰 `~/Documents/Studio/`）：
  - `project/shell.rs`：命令能写项目、写不了别的项目和数据目录（出了沙箱也写不了数据目录）；假家目录里的 `Zotero` 和真家目录别处、出了沙箱也读写不了 `Zotero`；只做 `add`、`commit` 的能提交，写 `.git/hooks`、`git config` 被挡；环境里没有像密钥的变量；`push`、改历史的拒，删项目先问；到时杀掉整个进程组；会话内允许只认那一段对话。
  - `project/write.rs`、`v4a.rs`、`notebook.rs`、`undo.rs`、`risk.rs`、`sandbox.rs`、`spill.rs` 的单元测试：能改 / 只读 / `.git` / 软链接出去的、没读过不能换、一批中途失败全换回、找不到时交回最像的几行、V4A 的增删改挪、快照排除和冲突。
  - `project/tests.rs`：经模拟大脑走「写脚本 → 跑 → 撤销」整个循环（快照在 `数据目录/snapshots/<uid>`，项目里没有）；真引擎 1.0.1 `word_create` 再 `word_edit`，换掉原文件、能撤销；项目工具只在项目里、GPT 拿到 `apply_patch`。
- `?mock` 浏览器里走过：项目对话里「写个脚本…」→ 回答下面一行「+ merge.sh + merged.csv」→ 撤销 → 冲突「merged.csv 后来改过 · 照样撤销 / 不撤销」→ 已撤销。
- 没做的：没在 Tauri 窗口里点过（第 7 期装了正式版你再看，`ROADMAP.md` 写了怎么看）；真模型没调过这六个工具。
- **审核清单自查**（`0055` 第 6 期）：
  - 数据目录、`~/Zotero`、家目录别处、别的项目各有一条测试，沙箱里外都写不进（`shell.rs` 前两条测试）；过。
  - 密钥不进命令的环境（`sandbox::command_env` 去掉像密钥的，测试列环境）、不进存盘的输出（`spill::redact`，单元测试）；过。
  - 撤销完整：改的、新建的、删的都回去，别的文件不动；后来又改过的先问；快照在数据目录里、项目里没有，不进备份和整库导出（导出只抄 `attachments`、`skills`）；过。
  - 项目外的文件不问不改：写只认能改的文件夹，引擎交回的文件项目外的一律另存进主文件夹；出沙箱要你点；过。
  - 推送和改历史：命令解析直接拒，沙箱里 `.git` 写不了（只放开 `add`、`commit`），凭据和 ssh-agent 读不到；过。
  - 和 `0055` 不一样的：出沙箱（你改的，弹三项的卡）；缓存目录的做法（换 HOME，见上）。

## 等你

1. **推送**：Pith `main` 这一轮的一笔（`b050093` `v2.0.0: phase 6, project tools: write, patch, sandboxed run, snapshots and undo`）和交接这一笔。agent-engine 这一轮没改。
2. **第 1–4 期验收多出来的数据**：知识库「暂存箱」里 `tiny` 的 `REPORT.md`，《国富论》里「扣针工场」「market-notes」和 `x` 的交接报告 001，对话历史里的验收对话，不要就删；`~/Documents/Sandbox/pith-acceptance/` 也可以删。
3. **新图标**：输入框上暂存箱的小标记先用 lucide 的 `Inbox` 顶着；要在 Atelier 的方案 `pith` 里画一个，画好我换上（待定）。
4. **废纸篓**看一眼再清空：`personal-engine-studio-2026-12-02`（11 GB）、`peck-cleanup-2026-12-02`（14 GB）、12-02 挪进去的四个 Peck 残留文件夹。
5. `~/.codex/config.toml` 里 26 处 Peck 项目的信任记录（没动，是 Codex 自己的配置）。
6. `ROADMAP.md`「用户验收清单」：2.0.0 第 1–4 期的我验完删了，剩下的要密码、密钥、Word、你的口味或者等第 7 期装正式版。
7. GitHub 上的旧引擎仓库验收完你来删。

## 已知的、没做的

- **2.0.0 留到后面几期的**：项目的「预设」存着、界面没摆（第 7 期）；`/organize` 不补题录（要调模型，留到有花钱卡的那一期）；`pdf/tools.rs` 里只剩测试在用的 `parse_file_id` 和 `library_pdf` 的负数分支、阅读器套件 `source/tests/` 没人跑（第 9 期收口）。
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

1. **你说「进入下一期」**：2.0.0 第 7 期（编码角色，做完装正式版）。照 `0055` 第 7 期做，开工前把标 **ASK** 的问你。
