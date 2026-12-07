# HANDOFF — 交接记录

> 规则：每轮开发结束必须更新本文件（`CLAUDE.md` 规则 1）。只写当前状态；做过什么看 `ROADMAP.md`「做完的」、`docs/decisions/` 和 git。

## 现在（2026-12-07）

- **2.0.3 做完了**（12-07，补丁号）：2.0.0 验收后留下的十二件小事、`research/` 搬家和删旧调查、死代码、文档各收了一遍。站主定的四件和每件怎么做的在 `docs/decisions/0073`。没有在做的版本，等站主定下一版。
- **这轮做了什么**（细节在 `0073` 和 `docs/architecture.md` 对应各节）：
  - **引用编号整段对话连着编**（`chat/numbers.rs`、`kb/cite.rs`）：一支对话一张「原文编号 → 号」的表；站主写 `[3]` 时把对应的原文编号附给模型；老对话第一次打开或第一次往里写之前重排一遍（核对逐字一致才改）。
  - **表格种进知识库**（`kb/tables.rs`）：`.csv`、`.tsv`、`.xlsx`、`.xlsm`、`.xls`，每块最多 40 行、带表头和物理行号。
  - **设置 › 插件**（`src/settings/Plugins.tsx`、`PluginFlow.tsx`）：卡片墙、小窗、流程图（`plugin.json` 的 `pith.flow`）、手画图标、「自己决定用」开关（`agent.skills.manual`）；说明书里的插件墙、技能墙拿掉。`/` 单子加了图标和「插件库…」。
  - **文献库表格窗口化**（`src/library/window.ts`）：只画看得见的行；`?mock&items=20000` 造大库。
  - **字号**：方案 `pith` 1.7.0 补了 `--text-item`、`--text-head` 两档；App 里 286 处写死的字号换成变量（CSS 用 `var(--text-*)`，tsx 用 `.t-tiny / .t-small / .t-ui / .t-item`），`src/styles/tokens.test.ts` 守着。
  - **对话的三处**：ASK 卡答完接着写时不再多显示一份半条；小环换了预设马上现估；暂存箱数字改动、撤销后马上刷新（图标换成方案的 `icons/inbox`）。
  - **深度调研**短答最多三句、两百字以内，不说「报告写好了」；**`library_complete`** 没有能补的时候列出查了哪几条；**交接单**加「拿不准的时候」一节、`REPORT.md` 加「我定的」；**工具说明**压了 Pith 自己最长的十二个（4207 → 3149 字）。
  - **删旧调查**：migration `0032` 删 `research_*` 九张表、`reports.legacy_run`；`src-tauri/src/research/` 没有了，搬到 `web/`、`gateway/`、`report/`、`concept/`、`fixtures/`（对照表在 `0073`）。
  - **死代码**：Rust 和前端一共 −379 行（`Fetch::text` 和五个实现、`Purpose::Plan/Conclude`、说明书的 `prompts`、用量的 `by_purpose`、`?perf=big` 等），八处重复的小函数并成一份。
  - **文档**：`docs/` 各篇、`README.md`、`THIRD_PARTY.md`（登记了 `gcloud/`）对齐到现在的代码；四份旧决策的状态行补了去向。
  - **审核**：做完后一个只读审核过了一遍新改动，会改坏数据的三条和行为上的几条都改了、各配测试（`0073`「审核」）。
- **这轮的提交**（都没推）：`e48083b`（`research/` 搬家、删旧调查的表；文献库窗口化和三处文字改动也混在这一笔里）、`9b384c8`（同步方案 1.7.0）、`8473926`（表格种进知识库）、`672f5c8`（插件页）、`30f1918`（连着编号、对话三处、工具说明）、`f75b50c`（死代码）、`63483a1`（文档）、`78ecde9`（审核发现的问题）、`9aefc74`（前端清理、`skill_icon`、跳到远处一条）、`d4c4b43`（字号换成方案的档、`/` 单子）、`1ea71ff`（验收驱动的 `cite` 场景、`0073`）、加上收尾这一笔（HANDOFF、ROADMAP）。
- **Atelier**：方案 `pith` 1.7.0（提交 `0b7a7d2`，tag `pith-v1.7.0`，没推）：字号九档、插件图标十个、技能符号十六个、暂存箱图标；同步进了 `src/vendor/pith/`。照你这次说的没等批，记的 `approved`；不满意的开新版重画。
- **正式版**：2026-12-07 14:51 装了 2.0.3（`pnpm app:install`）：`/Applications/Pith.app`、`~/.local/bin/pith` 2.0.3。装完没打开过：第一次打开会把库升到 `0032`（先自动备份；2.0.0 的 `0031` 和旧技能文件夹分类如果还没做过也在这一下），这一步要站主看（`ROADMAP.md`「用户验收清单」`2.0.3`）。
- **引擎**：没动，仍钉 agent-engine `v1.1.1`，装着的 `engine` 也是 1.1.1。引擎 1.2.0（另一个会话在做）出了短说明以后改钉，工具说明的大头才瘦得下来。
- **路径**：仓库在 `~/Documents/Forge/pith`；`~/Documents/Studio/` 是正式版项目的默认位置（开发、测试用 `<数据目录>/Studio`）；测试材料在 `~/Documents/Sandbox/`，API Key 在 `~/Documents/Sandbox/personal-api-key/`。
- **两张架构图**（云端，私有）：[agent-engine](https://claude.ai/artifact/XhuK2RpQ5fzCxeYzWjVtf5)、[Pith 2.0.0](https://claude.ai/artifact/1BZUoW5uBsLneZbti9Cbr5)；源文件 `docs/diagrams/`。

## 接手先读

- 做什么、为什么：`ROADMAP.md`、`0060`（定位、分水岭、研究的循环、证据账）、`0061`（第 10–18 期每期的范围、数据、测试、审核清单）。
- 现在怎么做的：`docs/architecture.md`「对话、角色、知识库」「项目」「项目工具」「编码角色、「工」和「审」」「后台命令、截本机网页、预览窗、提示词库」「命令行 `pith`」「技能和 ASK 卡」「引擎」「文献库撤销、整库导出的原件」「证据账、上下文压缩、重答」「任务清单、`@` 旧对话、一回之内收起旧结果」「Picky、请别的角色说一条、头像」「子代理五种、后台的活、浮出栏」「一句话整理库、工具权限」「Agent 说明书、预设怎么挑」「文献入库」「深度调研」；表在 `docs/schema.md`（到 `0032`）；站主能做什么在 `docs/requirements.md`；怎么测在 `docs/testing.md`。
- 审核改了什么、站主定了什么、没修什么：第 2–9 期 `0062`，第 10–17 期 `0071`。几处只写一份的入口：`project/git.rs`（跑 git 只走这里）、`project/secrets.rs`（「像不像密钥」）、`project/roots.rs` 的 `off_limits`（不能碰的地方，沙箱、入库都从它取）、`harness/perms.rs` 的 `Spend`（花钱门槛）、`chat/evidence.rs` 的 `delivered`（什么算读过）。
- 第 18 期拆开的大文件（只搬不改，`0071`「大文件拆分」）：`harness/tools/{mod,env,table,run}.rs`；`chat/changes/{mod,library,kb,preset,concept,report}.rs`；`chat/live.rs`（在答的状态、占位）、`chat/body.rs`（历史、消息体）从 `chat/run.rs` 拆出；`lib.rs` 的命令进了各模块的 `commands.rs`。挪了地方的：`Role` 在 `harness/role.rs`，挑模型、造模型在 `gateway::commands`（`pick`、`picks`、`build`）。插件开关在 `plugins.rs`（设置 `agent.plugins.off`）。
- 2.0.3 新的入口：`chat/numbers.rs`（编号表、别名、老对话补号）、`kb/tables.rs`（表格切块）、`plugins.rs` 的 `flow_problems` / `listed`、`handbook.rs` 的 `skill_icon` / `skill_delete`、`import/complete.rs` 的 `plan_checked` / `nothing_to_add`、`gateway/port.rs`（`port_for`、`PortModel`）、`web/`（下载、取正文、快照、Tavily、Claude 的搜索和抓取）、顶层 `fixtures/`；前端 `src/library/window.ts`、`src/settings/Plugins.tsx`、`src/chat/numbers.ts`、`src/styles/tokens.test.ts`；测试 `chat/tests_cite.rs`、`kb/tests_table.rs`。
- 第 10 期新的入口：`chat/evidence.rs`（证据账）、`chat/compact.rs`（压缩）、`chat/store.rs` 的 `Tree`（一支对话）；测试在 `chat/tests_loop.rs`。
- 第 11 期新的入口：`harness/plan.rs`（清单）、`harness/clear.rs`（一回之内收起）、`chat/refs.rs`（`@` 旧对话）；前端 `chat/Composer.tsx` 的 `@` 单子和小标签、`chat/Status.tsx` 的 `Plan`；测试在 `chat/tests_plan.rs`。
- 第 12 期新的入口：`chat/guest.rs`（找角色、给被请的看的对话、存它那一条）、`harness/crew.rs` 的 `guest`（子循环）、`harness/prompt.rs` 的 `guest_system` / `roster`；前端 `shared/marks.tsx` 的 `Avatar` / `CrewAvatar`、`chat/Status.tsx` 的 `Who`（点头像追问）、设置里的 `.seal-pick`；测试在 `chat/tests_guest.rs`。
- 第 13 期新的入口：`harness/crew.rs`（五种子代理、`Scoped` 第二道关、`delegate`、`guest`）、`chat/env.rs`（`ChatEnv`）、`chat/tasks.rs`（后台的活：登记、线程、收尾、任务卡、自己接一回）、`chat/live.rs` 的 `Runs::claim` / `release` / `hand_over` 和 `chat/run.rs` 的 `launch`（「在回答」先占后用）、`web::search_approved`（花钱卡放行一次）；前端 `chat/SidePanel.tsx`、`chat/cards/BgTaskCard.tsx`、`chat/side.ts`、`chat/notify.ts` 的 `useTaskDone`；测试 `chat/tests_tasks.rs`、`src/chat/side.test.ts`。
- 第 14 期新的入口：`harness/perms.rs`（档、唯一的关 `call` / `execute` / `settle`）、`chat/changes/`（按领域一块一份：算计划、试写、做、撤）、`chat/perms.rs`（设置 `agent.permissions`、IPC）、`edit/commands.rs` 的 `undoable_kept` / `revert_step`、`edit/undo.rs` 的 `revert`；前端 `chat/ChangePanel.tsx`、`chat/change.ts`、`chat/cards/ChangeRow.tsx`、`settings/PermSettings.tsx`、`settings/perm.ts`；测试 `chat/tests_perms.rs`。
- 第 15 期新的入口：`gateway/presets.rs` 的 `choose`（挑预设只这一处）、`chat/run.rs` 的 `speaker` / `speaker_preset`、`chat/store.rs` 的 `set_preset` / `role_preset`、`chat/handbook.rs`（说明书、`LOOP` 七站、`skill_copy` / `skill_save`）、`project/skills.rs` 的 `write_in`；前端 `settings/Handbook.tsx`、`settings/handbookMap.ts`、`chat/preset.ts`（`presetShown`、`homePick`、`homePreset`）、`dev/mockHandbook.ts`；测试 `chat/tests_handbook.rs`、`src/chat/preset.test.ts`、`src/settings/handbookMap.test.ts`。
- 第 16 期新的入口：`report/`（`store` 两张表、`check` 核对、`refs` 编号、`render` 报告页 / Markdown / Word / 知识库、`schema` 工具参数、`commands` IPC）、`harness/gate.rs`（先问三题的关）、`harness/bind.rs`（思考块绑前文）、`defaults/plugins/research/`；前端 `src/report/`（`ReportPage.tsx`、`chart.ts`、`exportHtml.ts`、`text.ts`）、`chat/cards/ReportCard.tsx`、`dev/mockReport.ts`；测试 `chat/tests_report.rs`、`report/tests.rs`、`src/report/*.test.ts`；真跑 `chat/acceptance_survey.rs`（默认忽略）。
- 第 17 期新的入口：`import/intake/`（`mod` 队列和五步、`run` 后台线程 `pith-intake`、`card` 要你看的卡、`merge` 来源的先后）、`import/watch.rs`（盯文件夹）、`import/complete.rs`（补全的提议）、`import/commands.rs`（IPC）、`edit.rs` 的 `By` / `sources`（字段来源）；前端 `src/library/IntakeRows.tsx`、`intake.ts`、`settings/LibrarySettings.tsx`、`dev/mockIntake.ts`；测试 `import/intake/tests.rs`、`chat/tests_intake.rs`、`src/library/intake.test.ts`；真跑 `import/acceptance_intake.rs`（默认忽略）。

## 测试

- `pnpm check` 全过（2026-12-07，2.0.3）：Rust 全工作区 966 个过、44 个默认忽略（Pith 主包 803 个）；前端类型检查、108 个前端测试、Word 插件 29 个。
- `cargo clippy --workspace --all-targets -- -D warnings` 0 警告（2.0.3）。
- migration 到 `0032_drop_research.sql`，加之前冻了 `fixtures/library-v31.json`；表在 `docs/schema.md`，冻结和升级的测试在 `docs/testing.md`「升级流程」。
- **真模型**（只用 Anthropic，这一版上限 $5，花了 $2.96，账在 `local/acceptance-2.0.3/data/agent/usage.jsonl`）：`real_app_acceptance` 的 `intake`、`cite`（新加的：连着编号）、`complete`、`work`（CSV 经 `/organize` 种进知识库）、`research`（交接单）、`survey`（短答 203 / 217 / 178 字，「报告写好了」0 次）。结果在 `0073`「真跑」。
- **无头浏览器看过的**（`?mock`）：2 万条的文献库（滚动、选中、键盘、从 ⌘K 跳到第 15000 条落在视口正中）、设置 › 插件和小窗、`/` 单子、用量页、对话的引用编号、知识库里的表格、换字号前后的首页、对话、知识库墙、报告页。
- **没看、没跑的**：真窗口这轮没走（WKWebView 里的滚动手感、触控板惯性、升级到 `0032` 的那一下）；换字号以后 PDF 阅读器（签名、表单、整理）、ASK 卡、改动面板、⌘K 只按规则换了值，没截图看；设置各页、概念研究、排版、窄屏和暗色截了图没逐张对；请来的角色、后台任务卡的连着编号只有单测。
- **以后在真窗口里验**：调试包 `pnpm tauri build --debug --bundles app`，带 `PITH_DATA_DIR`、`PITH_API_KEY_FILE` 起（`docs/testing.md`）；WKWebView 在后台截不到图，要整屏控制，先等站主点头；整屏控制下键盘输入之后紧跟的第一下点击只算悬停（先移过去、再按下松开）；退出确认框看不到、点不了。

## 等你

1. **推送**（先后不要紧，Atelier 的 tag 一起推）：Pith `main` 上 2.0.3 的十二笔（下面「这轮的提交」）；Atelier `main` 的 `0b7a7d2` 和 tag `pith-v1.7.0`。
2. **第一次打开新正式版**：库会升到 `0032`（先自动备份），旧事实调查的九张表删掉；老对话第一次打开时引用编号会重排成连着编的。看一眼对话、文献库、项目都在（`ROADMAP.md`「用户验收清单」`2.0.3`）。
3. **图标**：这批手画图标里我自己觉得勉强的是「调查」「联网」和「PDF」「文件」这一对（后两个太像）；设置 › 插件里看一眼，要重画说一声。
4. **还要你定的（2.0.1 留下的）**：规则 4「Word 改之前给你看」和引擎 `word_edit` 没有预览的冲突；排版换成 engine-word 放哪一版。
5. **钱**：这一版真跑 $2.96（上限 $5）。
6. **验收清单**：`ROADMAP.md`「用户验收清单」里的都要你本人看。
7. **留下的数据**：`local/acceptance-2.0.3/`（这次的测试数据目录、导出的对话、两个测试项目）、`local/acceptance-2.0.0-18/`（107 MB），都不进 Git，看完不要就删。第 5–7 期留下的：`~/Documents/Sandbox/pith-acceptance/` 下的测试项目和正式版里对应的对话；知识库「暂存箱」里 `tiny` 的 `REPORT.md`，《国富论》里「扣针工场」「market-notes」和 `x` 的交接报告 001。
8. **废纸篓**看一眼再清空：`personal-engine-studio-2026-12-02`、`peck-cleanup-2026-12-02`、四个 Peck 残留文件夹、`personal-cli-studio-2026-12-03`（含 4 笔没推的提交）。钥匙串里的「Peck API」你自己删。
9. `~/.codex/config.toml` 里 26 处 Peck 项目的信任记录（没动）；GitHub 上的旧引擎仓库验收完你来删。

## 已知的、没做的

- **审核时没修的**：`0062`「没修的」、`0071`「没改、留着的」（下面各条只记一句）。第 2–9 期留着、都不挡用的四件：检查到写之间目录被换成软链接；`setsid` 双 fork 的进程逃出进程组；截本机网页不看取消（`project/page.rs` 的 `run_jxa`）；从程序坞「退出」、关机时不问。
- **2.0.3 留下的**（`0073`「没做的」「审核」）：引擎工具的说明没瘦（每次请求的工具说明仍约 2.9 万 token，等引擎 1.2.0）；请来的角色边写边占号，写到一半停了的号空着；表格文件变了重种，旧回答里指着旧块的页边注显示「原文不在了」；表格超过 2 万行只种前面的；删站主的技能是永久删（先问），不进废纸篓；紧挨在英文字母、数字后面的光秃秃 `[3]`（`GDP[3]`）不当引用；Atelier 里插件库的样式说明和 Design System 组件（`.pl-card`、`.pl-flow`、`.tl-fx`、`.pl-pick`）没回补；提交 `e48083b` 里混了三件事（搬家、窗口化、几处文字），没改写历史。
- **第 18 期验收里看到、没改的**（`0072`）：Code 项目的脚手架（`.gitignore`、交接目录）模型不提交就留在工作区。
- **文献入库**（第 17 期，`0070`「没做的」）：网址不取网页，只从网址里认 DOI、arXiv 号；不读 XMP；补全默认 Auto 直接改（能撤），要每次出卡在设置 › Agent 调成「先问」；作者显示「姓 名」带空格（中文名也是）是文献库一向的写法；真窗口里的拖放、⌘V、盯文件夹没走过；Open Library 偶尔慢，ISBN 那次先用标识当题名入库、一分钟后回头补；用「先写新文件再替换」保存标注的软件，盯着的文件夹会再收一次；模型读第一页回的 DOI 可能是脚注里别人的（照模型来源写进条目，不会挂错条目）。
- **深度调研**（第 16 期，`0069`「没做的」）：图四种、不能交互；三种导出只在 `?mock` 和单测里走过（报告页、导出菜单真窗口里看过）；`chat_evidence` 里旧的「审」的记录分不出种类，靠「原文要查得到」兜；关着思考时这一问以前的思考块不发，开着时前文变了的由 API 丢（`drop_block`）。
- **压缩和重答**（第 10 期）：一回开答前压；一回里面只收起较早的工具结果（第 11 期），最近 3 次本身就过台阶的收不下去、照发；真模型的压缩在 `0072`（`long`、`compact`）走过；跨支时「撤销这一回」只认这一支最近的一回；`?mock` 里的分支只模拟一层。
- **清单和 `@`**（第 11 期）：收起以后模型要原文得再调一次工具（读网页的会再取，本机快照有的不花钱）；`@` 只认对话和调查报告（概念研究、知识库材料用 `#` 和 `kb_search`）；读回来的最多 24000 字，长对话截尾；`conversation_read` 读到的「最后的回答」行首的编号、模型自己写进文件再 `read_file` 读回的行首编号仍算读过；清单只存最后一份，不进界面以外的地方。
- **Picky 和请别的角色**（第 12 期）：被请的看不到这一回请它之前读过的工具结果（要原文它自己再查）；被请的那条不能单独重答，重答站主那句一起重来；名单只在系统提示末尾；真模型会不会请得太勤只在 `0072` 走过一回；看板上「工」「审」的印章只看了代码和类型检查（`?mock` 里没有挂项目的对话入口）。
- **子代理和后台**（第 13 期）：重答比任务卡更早的那一句，新的一支看不到已经存在旧的一支上的卡（证据账照样在）；任务卡展开后 summary 和全文开头重复几句；右栏「让开」是旁注一开整栏让开，不看上下是否重叠；点系统通知靠「窗口重新获得焦点时打开最近做完的那段」，不是通知本身的点击；花钱卡放行的那一次真去 Tavily 没测（要联网）；自己接的一回不能再派只靠代码（要起 Tauri）；恢复备份那一刻正在跑的活会短暂显示「没做完」，做完改回；一件后台的活在 ASK 卡等着时做完、换支收卡以后不马上存卡，等下一句、下一回收尾或重开；压缩占着「在回答」的那几秒界面上没有停按钮。
- **说明书和预设**（第 15 期）：升级后旧设置里「对话」「编码」两格和项目记住的预设都不再用，内置角色一律从「日常」起（以前全局换过对话预设的，要到角色页重新挑）；第 14 期存下的旧 `chat_preset` 撤销行撤不了（报一句短错）；有角色在用的预设删不掉，所以「日常」一般删不掉；`@` 点名那一回触发的自动压缩用被点名角色的模型；图上点多了会挤、工具图标按名字前缀挑会有几个一样的。
- **整理库和权限**（第 14 期）：`kb_add` 只认网址和项目里的文件（不认 `PDF-n`、`FILE-n`），网址照 `web_fetch` 的默认取（可能付费代取，靠引擎的门槛）；`kb_add` 文件的试写只解析、不在事务里试种（种的时候会落盘）；`concept_start` 只支持整章；知识库撤销以后材料的「家」（`kb_id`）可能和原来不同；`inbox_plant`、`takeover_read` 种进知识库那部分「撤销这一回」撤不了（权限表上如实标了）；在文献库 ⌘Z 撤了以后，对话里那一行要点一下才变灰。
- **30 天清理**（`project/sweep.rs`）：真到 30 天的那部分只有单测；清掉以后那一回撤销不了（交回一句话）；有对话正在改文件的项目这次跳过、下次再清；git 可能晚一次才把对象真删掉。
- **技能**：对话的在 `数据目录/skills/chat/`、概念研究的在 `skills/concept/`；旧文件夹启动时搬一次，目标已有同名的留在原处不动；学术研究、WonderLab 的类别到做的时候加。
- **撤销和快照**：超过 30 天的撤销不了；`.gitignore` 忽略着的文件不进快照，命令改了它们撤销不回来（删、清空之前会问，写工具会在结果里说）；嵌套的 Git 仓库不拍；项目的钩子（husky 这类）在 Pith 里提交时不跑。
- **沙箱**：只在 macOS；要写项目外的（`brew install`）会弹出沙箱的卡；要登录的私有仓库、私有包装不了、推送推不出去（凭据挡着，设计如此）；出沙箱的卡、高危卡、冲突卡、涂黑卡、花钱卡只在这一回里等，点停、退出当「不要」；Coding CLI 换个名字拷到别处拦不住。
- **文献库 ⌘Z**：只在文献库这一屏、这次打开期间；别处改过同一行（联网补全）那一步撤不回，并且这一摞清空；中间新加的行复用了被撤那行的 rowid（比如新建了标签）时仍报「之后又改过」。老对话里 1.x 的最后一张旧问题卡不能再点。
- **后台命令和预览**：输出在内存里留最近 256 KB，整份在日志里（封顶 64 MB），前端没有地方看日志；Pith 被强杀时留着的 dev server 没人收；正式版（`tauri://`）里 iframe 开 `http://localhost` 会不会被当成混合内容挡掉还没看。
- **「工」和「审」**：同一批重叠的直接拒、不排队；「审」不跑测试；前台的子代理取网页只走本机，要搜派「搜」；真模型上没派过（`0072` 的 `code` 场景主角色一次做成）。
- **整库导出不带的**：见 `docs/architecture.md`「文献库撤销、整库导出的原件」。站主的技能（两类都带）不在每天的备份里，只在整库导出里。
- **`pith`**：Pith 正在写的那一下读到的是写之前的；向量服务没开着只按词找；`lib cite --format text` 是简单的一行。
- **钱和账**：引擎账本坏行会被跳过；记账写不进时回答被丢掉；点停时连接要等下一行才断（按时长补估）；Tavily 的钱不进「这段对话花了多少」，月合计里有。
- **模型和接口**：Gemini 4 的 long decode 没接（`0048`）；Meta、阶跃、Kimi 没在真接口上跑过；Qwen4-Max 缓存读价、Kimi 最大输出、DeepSeek 闲时半价先按保守的填。
- **小事**：在对话里删调查、概念研究的那一次，对话还指着它；⌘K 的搜索结果只在导入后刷新；`pith` 方案的 `DESIGN.md` 还写设置「八页」；网页文献页和本机 PDF 是同一篇、都没有 DOI 时文献库里是两条。
- **结构**：反向依赖还留四处（`report` → `chat::evidence` 等，见 `0071`）；`zotero-import::reader` 的 `check_schema`、`read_from_connection` 仍是 `pub`；`kb::files` 的修改时间只记到整秒。
- **读文件和知识库**：本机 PDF 不存读到哪、原文件改了文献库里那份不换；块的第一段改了那一块换新编号；EPUB 只认 `<img>`、网上的图种的时候不下载；跨页选字遇到知网页眉页脚会带上夹在中间的几行；本机识别对差的扫描件错字多。
- **引擎下一版**：知网 ⑩ 以上的圈码脚注；`selectionBox().client` 交回最后一行的位置。

## 下一轮

1. **等站主定下一版**：做什么、哪种程度（规则 7）。候选在 `ROADMAP.md`「2.0.0 之后」。
2. **引擎 1.2.0 发了以后**：改钉、重装 `engine`，量一下每次请求的工具说明小了多少（现在约 2.9 万 token）；算补丁号。
3. 站主走「用户验收清单」发现的问题：小的照补丁号修。
