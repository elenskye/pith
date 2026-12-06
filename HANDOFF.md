# HANDOFF — 交接记录

> 规则：每轮开发结束必须更新本文件（`CLAUDE.md` 规则 1）。只写当前状态；做过什么看 `ROADMAP.md`「做完的」、`docs/decisions/` 和 git。

## 现在（2026-12-06）

- **2.0.2 做完了**（12-06，补丁号，agent-engine 的会话照规则 10 做）：改钉 agent-engine `v1.1.1`，代码没改（引擎「App 升级要改什么」：只换 tag；engine-excel 多了一个错误种类 `TableScope`，枚举是 `non_exhaustive`，Pith 不用跟着改）。`src-tauri/Cargo.toml`、`crates/concept-engine/Cargo.toml` 换 tag，`Cargo.lock` 只换了五个引擎包（别的依赖没动）；三处版本号 2.0.2；`THIRD_PARTY.md`、`docs/architecture.md`「引擎」、`ROADMAP.md` 跟着改。没有在做的版本，等站主定下一版。2.0.0（十八期）每期做了什么在 `ROADMAP.md`「2.0.0」的表和决策文件 `0063`–`0072`。
- **2.0.1**（上一笔补丁，留着行为上的变化）：
  - **表格取正文**交给 `engine_excel::Book::text`（`research/content.rs`，`web_fetch` 取回的 XLSX、XLS、CSV、TSV）：删了自己的 `sheet_text`、`csv_rows` 和 CSV 解码，`calamine` 不再是直接依赖。行为有变的：日期、百分比按显示的样子写（以前是序列号、小数）；每张表左边整列空的不再写成前导制表符；只用 `\r` 换行的 CSV 能读了、引号里的换行压成空格；引擎默认 50 MB 以上的表格拒读（以前读完再截 60 万字）；服务器写的编码名不认得时自己认（和以前一样）。
  - **状态行**（`harness/tools/run.rs` 的 `engine_step`）：出新文件的引擎工具不再写「看了 x」：改的写「改了 x」，没有 `file` 的写「建了 名字」，`excel_chart` 只给 `file` 写「看了 x 里的图表」，`check_only` 写「预览了对 x 的修改」。
  - 四个引擎插件的 `plugin.json` 说明改对（pdf、word、excel 不再写 Read-only）；`?mock` 的说明书（`dev/mockHandbook.ts`）项目那份和插件卡补上写的工具。
  - **测试**：`project/tests.rs` 加 `engine_excel_writes_land_in_the_project_and_can_be_undone`（真调装好的 `engine`：建、只预览不出文件、改格子加一行换掉原文件、撤销两回）；`harness/tools/run.rs` 加状态行的单测；`research/content.rs` 的 CSV 测试改成走 `extract`，加 `\r` 换行、`.tsv`、GBK 声明和不认得的编码名。
- **第 18 期**（12-06）：
  - **审核**（`0071`）：第 10–17 期七份只读审核、九轮补修、界面整理（规则 0、方案的类和变量）、四个大文件拆分、文档对齐；补了漏做的插件开关和技能墙「＋」新建。
  - **真实验收**（`0072`，只用 Anthropic，上限 $18，花了 **$7.03**）：无头驱动 `real_app_acceptance` 十三个场景全过（$6.41，走真的命令函数）；外面的 Agent 照交接单做完、Pith `/takeover` 接回；真窗口用调试版和测试数据走了一遍（$0.62），当场改了三处小毛病。
  - **提交**：`5758fc4`（审核补修、插件开关、新建技能、验收驱动）、`6995211`（状态行「收起 N 份」、验收场景）、`9eb3d53`（交接）、`f5ccec1`（无头验收记录、`pith --help`、`kb read` 的上下文）、加上收尾这一笔（真窗口验收、三处小修、文档）。
- **正式版**：2026-12-06 23:55 装了 2.0.2（`pnpm app:install`）：`/Applications/Pith.app`、`~/.local/bin/pith` 2.0.2。2.0.0 装完到现在还没打开过：第一次打开会把库升到 `0031`（先自动备份）、把旧的技能文件夹分类，这一步要站主看（`ROADMAP.md`「用户验收清单」`2.0.0-18`）；2.0.1、2.0.2 没加 migration，不影响这一步。
- **引擎**：钉 agent-engine 的 tag `v1.1.1`（已推）；装着的 `engine` 也是 1.1.1。模型用的工具跟着装好的 `engine` 走（`engines.rs`）：Excel 的五个写工具（`excel_edit`、`excel_create`、`excel_format`、`excel_sheet`、`excel_chart`）只在项目里的主对话给，交回的文件写进项目、能撤销；真模型在 Pith 里用它们还没跑过（只有单测真调了引擎）。
- **路径**：仓库在 `~/Documents/Forge/pith`；`~/Documents/Studio/` 是正式版项目的默认位置（开发、测试用 `<数据目录>/Studio`）；测试材料在 `~/Documents/Sandbox/`，API Key 在 `~/Documents/Sandbox/personal-api-key/`。
- **两张架构图**（云端，私有）：[agent-engine](https://claude.ai/artifact/XhuK2RpQ5fzCxeYzWjVtf5)、[Pith 2.0.0](https://claude.ai/artifact/1BZUoW5uBsLneZbti9Cbr5)；源文件 `docs/diagrams/`。

## 接手先读

- 做什么、为什么：`ROADMAP.md`、`0060`（定位、分水岭、研究的循环、证据账）、`0061`（第 10–18 期每期的范围、数据、测试、审核清单）。
- 现在怎么做的：`docs/architecture.md`「对话、角色、知识库」「项目」「项目工具」「编码角色、「工」和「审」」「后台命令、截本机网页、预览窗、提示词库」「命令行 `pith`」「技能和 ASK 卡」「引擎」「文献库撤销、整库导出的原件」「证据账、上下文压缩、重答」「任务清单、`@` 旧对话、一回之内收起旧结果」「Picky、请别的角色说一条、头像」「子代理五种、后台的活、浮出栏」「一句话整理库、工具权限」「Agent 说明书、预设怎么挑」「文献入库」「深度调研」；表在 `docs/schema.md`（到 `0031`）；站主能做什么在 `docs/requirements.md`；怎么测在 `docs/testing.md`。
- 审核改了什么、站主定了什么、没修什么：第 2–9 期 `0062`，第 10–17 期 `0071`。几处只写一份的入口：`project/git.rs`（跑 git 只走这里）、`project/secrets.rs`（「像不像密钥」）、`project/roots.rs` 的 `off_limits`（不能碰的地方，沙箱、入库都从它取）、`harness/perms.rs` 的 `Spend`（花钱门槛）、`chat/evidence.rs` 的 `delivered`（什么算读过）。
- 第 18 期拆开的大文件（只搬不改，`0071`「大文件拆分」）：`harness/tools/{mod,env,table,run}.rs`；`chat/changes/{mod,library,kb,preset,concept,report}.rs`；`chat/live.rs`（在答的状态、占位）、`chat/body.rs`（历史、消息体）从 `chat/run.rs` 拆出；`lib.rs` 的命令进了各模块的 `commands.rs`。挪了地方的：`Role` 在 `harness/role.rs`，挑模型、造模型在 `gateway::commands`（`pick`、`picks`、`build`）。插件开关在 `plugins.rs`（设置 `agent.plugins.off`）。
- 第 10 期新的入口：`chat/evidence.rs`（证据账）、`chat/compact.rs`（压缩）、`chat/store.rs` 的 `Tree`（一支对话）；测试在 `chat/tests_loop.rs`。
- 第 11 期新的入口：`harness/plan.rs`（清单）、`harness/clear.rs`（一回之内收起）、`chat/refs.rs`（`@` 旧对话）；前端 `chat/Composer.tsx` 的 `@` 单子和小标签、`chat/Status.tsx` 的 `Plan`；测试在 `chat/tests_plan.rs`。
- 第 12 期新的入口：`chat/guest.rs`（找角色、给被请的看的对话、存它那一条）、`harness/crew.rs` 的 `guest`（子循环）、`harness/prompt.rs` 的 `guest_system` / `roster`；前端 `shared/marks.tsx` 的 `Avatar` / `CrewAvatar`、`chat/Status.tsx` 的 `Who`（点头像追问）、设置里的 `.seal-pick`；测试在 `chat/tests_guest.rs`。
- 第 13 期新的入口：`harness/crew.rs`（五种子代理、`Scoped` 第二道关、`delegate`、`guest`）、`chat/env.rs`（`ChatEnv`）、`chat/tasks.rs`（后台的活：登记、线程、收尾、任务卡、自己接一回）、`chat/live.rs` 的 `Runs::claim` / `release` / `hand_over` 和 `chat/run.rs` 的 `launch`（「在回答」先占后用）、`web::search_approved`（花钱卡放行一次）；前端 `chat/SidePanel.tsx`、`chat/cards/BgTaskCard.tsx`、`chat/side.ts`、`chat/notify.ts` 的 `useTaskDone`；测试 `chat/tests_tasks.rs`、`src/chat/side.test.ts`。
- 第 14 期新的入口：`harness/perms.rs`（档、唯一的关 `call` / `execute` / `settle`）、`chat/changes/`（按领域一块一份：算计划、试写、做、撤）、`chat/perms.rs`（设置 `agent.permissions`、IPC）、`edit/commands.rs` 的 `undoable_kept` / `revert_step`、`edit/undo.rs` 的 `revert`；前端 `chat/ChangePanel.tsx`、`chat/change.ts`、`chat/cards/ChangeRow.tsx`、`settings/PermSettings.tsx`、`settings/perm.ts`；测试 `chat/tests_perms.rs`。
- 第 15 期新的入口：`gateway/presets.rs` 的 `choose`（挑预设只这一处）、`chat/run.rs` 的 `speaker` / `speaker_preset`、`chat/store.rs` 的 `set_preset` / `role_preset`、`chat/handbook.rs`（说明书、`LOOP` 七站、`skill_copy` / `skill_save`）、`project/skills.rs` 的 `write_in`；前端 `settings/Handbook.tsx`、`settings/handbookMap.ts`、`chat/preset.ts`（`presetShown`、`homePick`、`homePreset`）、`dev/mockHandbook.ts`；测试 `chat/tests_handbook.rs`、`src/chat/preset.test.ts`、`src/settings/handbookMap.test.ts`。
- 第 16 期新的入口：`report/`（`store` 两张表、`check` 核对、`refs` 编号、`render` 报告页 / Markdown / Word / 知识库、`legacy` 迁旧调查、`schema` 工具参数、`commands` IPC）、`harness/gate.rs`（先问三题的关）、`harness/bind.rs`（思考块绑前文）、`research/keys.rs`（旧调查只剩密钥和价格）、`defaults/plugins/research/`；前端 `src/report/`（`ReportPage.tsx`、`chart.ts`、`exportHtml.ts`、`text.ts`）、`chat/cards/ReportCard.tsx`、`dev/mockReport.ts`；测试 `chat/tests_report.rs`、`report/tests.rs`、`src/report/*.test.ts`；真跑 `chat/acceptance_survey.rs`（默认忽略）。
- 第 17 期新的入口：`import/intake/`（`mod` 队列和五步、`run` 后台线程 `pith-intake`、`card` 要你看的卡、`merge` 来源的先后）、`import/watch.rs`（盯文件夹）、`import/complete.rs`（补全的提议）、`import/commands.rs`（IPC）、`edit.rs` 的 `By` / `sources`（字段来源）；前端 `src/library/IntakeRows.tsx`、`intake.ts`、`settings/LibrarySettings.tsx`、`dev/mockIntake.ts`；测试 `import/intake/tests.rs`、`chat/tests_intake.rs`、`src/library/intake.test.ts`；真跑 `import/acceptance_intake.rs`（默认忽略）。

## 测试

- `pnpm check` 全过（2026-12-06，2.0.2）：Rust 全工作区 959 个过、44 个默认忽略（Pith 主包 783 个）；前端类型检查、93 个前端测试、Word 插件 29 个。
- `cargo clippy -p pith --all-targets -- -D warnings` 0 警告（2.0.1）。
- migration 到 `0031_task_origin.sql`（`chat_tasks.origin_id`），加之前冻了 `fixtures/library-v30.json`；表在 `docs/schema.md`，冻结和升级的测试在 `docs/testing.md`「升级流程」。
- **真跑和审核清单自查**：第 16 期见 `0069`「真跑」「审核」，第 17 期见 `0070`「真跑」「审核」，第 18 期见 `0072`（无头十三个场景、真窗口）；各驱动怎么跑在 `docs/testing.md`「手动跑的」。
- **真窗口**：走过的和结果在 `0072`「真窗口」（调试版 + 测试数据，不是正式版）。没走过、留给站主的在 `ROADMAP.md`「用户验收清单」：第一次打开新正式版的升级、拖放入库和 ⌘V、盯着的文件夹、系统通知、预览窗和留着的 dev server、退出确认框的两个按钮、三种导出各打开一次、可信度名单、旧调查在知识库里点开、窗口拉窄。
- **以后在真窗口里验**：调试包 `pnpm tauri build --debug --bundles app`，带 `PITH_DATA_DIR`、`PITH_API_KEY_FILE` 起（`docs/testing.md`）；WKWebView 在后台截不到图，要整屏控制，先等站主点头；整屏控制下键盘输入之后紧跟的第一下点击只算悬停（先移过去、再按下松开）；退出确认框看不到、点不了。

## 等你

1. **推送**：Pith `main` 上没推的（第 17 期一笔、第 18 期五笔、2.0.1 三笔、2.0.2 两笔）。钉的 agent-engine `v1.1.1` 已经推了。
2. **要你定的（2.0.1 没做）**：CSV / 表格种进知识库（加功能）；Excel 写工具让项目对话每次多约 1.4 万字的工具说明，要不要请引擎出短说明；规则 4「Word 改之前给你看」和引擎 `word_edit` 没有预览的冲突；排版换成 engine-word 放哪一版。
3. **钱**：第 18 期验收 $7.03（只用 Anthropic，上限 $18，账在 `local/acceptance-2.0.0-18/data/agent/usage.jsonl`）；第 16 期真跑 $6.50。
4. **验收清单**：`ROADMAP.md`「用户验收清单」里的都要你本人看；`2.0.0-18` 那一行是这次真窗口里没法替你看的。
5. **验收留下的数据**：`local/acceptance-2.0.0-18/`（107 MB，不进 Git：测试数据目录、十三个场景导出的对话、三个测试项目），看完不要就删。第 5–7 期留下的：`~/Documents/Sandbox/pith-acceptance/` 下的测试项目和正式版里对应的对话；知识库「暂存箱」里 `tiny` 的 `REPORT.md`，《国富论》里「扣针工场」「market-notes」和 `x` 的交接报告 001。
6. **新图标**：输入框上暂存箱的小标记先用 lucide 的 `Inbox` 顶着；要在 Atelier 的方案 `pith` 里画一个。
7. **废纸篓**看一眼再清空：`personal-engine-studio-2026-12-02`、`peck-cleanup-2026-12-02`、四个 Peck 残留文件夹、`personal-cli-studio-2026-12-03`（含 4 笔没推的提交）。钥匙串里的「Peck API」你自己删。
8. `~/.codex/config.toml` 里 26 处 Peck 项目的信任记录（没动）；GitHub 上的旧引擎仓库验收完你来删。

## 已知的、没做的

- **审核时没修的**：`0062`「没修的」、`0071`「没改、留着的」（下面各条只记一句）。第 2–9 期留着、都不挡用的四件：检查到写之间目录被换成软链接；`setsid` 双 fork 的进程逃出进程组；截本机网页不看取消（`project/page.rs` 的 `run_jxa`）；从程序坞「退出」、关机时不问。
- **第 18 期验收里看到、没改的**（`0072`「看到的、没改的」两节）：ASK 卡答完接着写的那几秒，停住的半条和正在写的各显示一份，写完并成一条；暂存箱的数字 5 秒刷新一次；CSV 种不进知识库；每条回答各自编号，模型在后一条里提前一条的编号会对不上；每次请求的工具说明约 2.9 万 token；Code 项目的脚手架（`.gitignore`、交接目录）模型不提交就留在工作区；`library_complete` 没有可补的时候不说查了哪几条；方案里没有的字号档（14–16、18–22 用得多）等 Atelier 定。
- **文献入库**（第 17 期，`0070`「没做的」）：网址不取网页，只从网址里认 DOI、arXiv 号；不读 XMP；补全默认 Auto 直接改（能撤），要每次出卡在设置 › Agent 调成「先问」；作者显示「姓 名」带空格（中文名也是）是文献库一向的写法；真窗口里的拖放、⌘V、盯文件夹没走过；Open Library 偶尔慢，ISBN 那次先用标识当题名入库、一分钟后回头补；用「先写新文件再替换」保存标注的软件，盯着的文件夹会再收一次；模型读第一页回的 DOI 可能是脚注里别人的（照模型来源写进条目，不会挂错条目）。
- **深度调研**（第 16 期，`0069`「没做的」）：短答偏长（真跑四份 380–530 字）、Picky 偶尔把「报告写好了」说两遍，技能没改；图四种、不能交互；三种导出只在 `?mock` 和单测里走过（报告页、导出菜单真窗口里看过）；迁过来的旧报告没有证据账，旧编号写成纯文字「〔F3〕」不出旁注；`chat_evidence` 里旧的「审」的记录分不出种类，靠「原文要查得到」兜；关着思考时这一问以前的思考块不发，开着时前文变了的由 API 丢（`drop_block`）。
- **压缩和重答**（第 10 期）：一回开答前压；一回里面只收起较早的工具结果（第 11 期），最近 3 次本身就过台阶的收不下去、照发；小环照最近一回存下的窗口估，换了预设要答过一回才准（真窗口里看到了）；真模型的压缩在 `0072`（`long`、`compact`）走过；跨支时「撤销这一回」只认这一支最近的一回；`?mock` 里的分支只模拟一层。
- **清单和 `@`**（第 11 期）：收起以后模型要原文得再调一次工具（读网页的会再取，本机快照有的不花钱）；`@` 只认对话和调查报告（概念研究、知识库材料用 `#` 和 `kb_search`）；读回来的最多 24000 字，长对话截尾；`conversation_read` 读到的「最后的回答」行首的编号、模型自己写进文件再 `read_file` 读回的行首编号仍算读过；清单只存最后一份，不进界面以外的地方。
- **Picky 和请别的角色**（第 12 期）：被请的看不到这一回请它之前读过的工具结果（要原文它自己再查）；被请的那条不能单独重答，重答站主那句一起重来；名单只在系统提示末尾；真模型会不会请得太勤只在 `0072` 走过一回；看板上「工」「审」的印章只看了代码和类型检查（`?mock` 里没有挂项目的对话入口）。
- **子代理和后台**（第 13 期）：重答比任务卡更早的那一句，新的一支看不到已经存在旧的一支上的卡（证据账照样在）；任务卡展开后 summary 和全文开头重复几句；右栏「让开」是旁注一开整栏让开，不看上下是否重叠；点系统通知靠「窗口重新获得焦点时打开最近做完的那段」，不是通知本身的点击；花钱卡放行的那一次真去 Tavily 没测（要联网）；自己接的一回不能再派只靠代码（要起 Tauri）；恢复备份那一刻正在跑的活会短暂显示「没做完」，做完改回；一件后台的活在 ASK 卡等着时做完、换支收卡以后不马上存卡，等下一句、下一回收尾或重开；压缩占着「在回答」的那几秒界面上没有停按钮。
- **说明书和预设**（第 15 期）：升级后旧设置里「对话」「编码」两格和项目记住的预设都不再用，内置角色一律从「日常」起（以前全局换过对话预设的，要到角色页重新挑）；第 14 期存下的旧 `chat_preset` 撤销行撤不了（报一句短错）；有角色在用的预设删不掉，所以「日常」一般删不掉；`@` 点名那一回触发的自动压缩用被点名角色的模型；说明书取了提示词库但界面上没画；图上点多了会挤、工具图标按名字前缀挑会有几个一样的。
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
- **小事**：在对话里删调查、概念研究的那一次，对话还指着它；⌘K 的搜索结果只在导入后刷新；`pith` 方案的 `DESIGN.md` 还写设置「八页」；网页文献页和本机 PDF 是同一篇、都没有 DOI 时文献库里是两条；文献库表格没虚拟滚动；`gcloud/`（Vertex 用，不进 Git）没登记 `THIRD_PARTY.md`。
- **结构**：反向依赖还留四处（`report` → `chat::evidence` 等，见 `0071`）；`zotero-import::reader` 的 `check_schema`、`read_from_connection` 仍是 `pub`；`kb::files` 的修改时间只记到整秒。
- **读文件和知识库**：本机 PDF 不存读到哪、原文件改了文献库里那份不换；块的第一段改了那一块换新编号；EPUB 只认 `<img>`、网上的图种的时候不下载；跨页选字遇到知网页眉页脚会带上夹在中间的几行；本机识别对差的扫描件错字多。
- **引擎下一版**：知网 ⑩ 以上的圈码脚注；`selectionBox().client` 交回最后一行的位置。

## 下一轮

1. **等站主定下一版**：做什么、哪种程度（规则 7）。候选在 `ROADMAP.md`「2.0.0 之后」。
2. **不用等的小件**：`ROADMAP.md`「2.0.0 留下的小件」里的几条（站主说一声就做）。
3. 站主走「用户验收清单」发现的问题：小的照补丁号修。
