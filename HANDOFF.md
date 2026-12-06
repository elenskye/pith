# HANDOFF — 交接记录

> 规则：每轮开发结束必须更新本文件（`CLAUDE.md` 规则 1）。只写当前状态；做过什么看 `ROADMAP.md`「做完的」、`docs/decisions/` 和 git。

## 现在（2026-12-06）

- **第 18 期做到一半（12-06，会话的用量到了上限，停在这里）**。提交 `5758fc4`（第 10–17 期审核补修、插件开关、新建技能、验收驱动）、`6995211`（状态行「收起 N 份」、验收场景）；`pnpm check`、`cargo clippy -p pith --all-targets -- -D warnings` 都过（主包 781 过）。审了什么、改了什么、没改留着的在 `docs/decisions/0071`。
  - **做完的**：七份只读审核、九轮补修、界面整理（规则 0、方案的类和变量）、四个大文件拆分、文档对齐；真实验收的无头驱动 `real_app_acceptance`（`docs/testing.md`，走真的命令函数）。
  - **真跑（只用 Anthropic，上限 $18，已花 $5.88，数据目录 `local/acceptance-2.0.0-18/data`，日志和导出在 `local/acceptance-2.0.0-18/`）**：`intake`、`tools`（53 个工具调到 51 个）、`roles`、`background`、`library`、`long`（开着思考的 Sonnet 一回之内收起旧结果以后请求照常，没有 400；自动压缩三次、重答两版）、`compact`、`complete`、`survey`（报告三版）、`code`（Sonnet 一次做成，35 个测试过、已提交）、`work`、`research`（做到 `/handoff`）都过。
  - **没做的，按这个顺序接着做**：① 外面的 Agent：派一个只进 `local/acceptance-2.0.0-18/projects/research-20261206071020` 的子代理照 `tasks/001-country-definitions/TASK.md` 做（上一个刚起步就停了，没留下文件）；`pith` 命令用包了一层的（`PITH_DATA_DIR` 指验收的数据目录、`target/debug/pith-cli`），**不能直接敲 PATH 里的 `pith`（读 `~/Pith/`）**。② `PITH_SCENES=takeover` 真跑。③ 写验收的决策文件 `0072`（每个场景的命令、花费、结果）。④ 真窗口验收：**先等站主点头**；`pnpm tauri build --debug --bundles app`，带 `PITH_DATA_DIR` 起，走下面「正式版窗口验收」和 `0062` 的安全复核。⑤ `ROADMAP.md`（第 18 期、验收清单、「2.0.0 之后」）、本文件下面各节过时的说法（`0071` 交回里列了）、`pnpm app:install`。
  - **真跑里看到、记着的**：Excel 只能读（钉的引擎 1.0.1 没有写表的工具，agent-engine 1.1.0 在做）；CSV 种不进知识库；每条回答各自编号，模型在后一条里提前一条的编号会对不上；每次请求的工具说明约 2.9 万 token；方案里没有的字号档（14、15、16、18、20 用得最多）等 Atelier 定要不要加。
- **在做 2.0.0（共十八期）**：第 1–17 期做完。第 17 期（12-06，`0070`）：文献入库一条路：PDF、文件夹、BibTeX / RIS、DOI、ISBN、arXiv 号、网址拖进文献库（或 ⌘V、「＋ 新建 › 入库文件…」）进一张持久的队列（`0030_intake.sql`），后台一步步认、去重、联网查、模型读第一页（「导入文献库」那一格默认 Haiku 5.5）、写进库，每个字段记来源（`field_sources`：站主 > 查到的 = 导入的 > 模型 > 文件）；表格最上面一行行小点，「要你看」点开是改库卡；设置 › 文献库「盯着的文件夹」（默认不盯，每 20 秒看一遍，只读）；对话里 `library_complete`「把这批补全」走改库卡和权限。站主定的一起做了：斜杠命令一律英文（`/research`、`/concept`、`/format`）；可信度名单里简体中文媒体合成一类 `cn_media`，默认「低」。第 16 期（12-05，`0069`）：深度调研改成插件 `research`（技能 `research:survey` 写问拆找读审写留七站的做法；`/research` 读进它）；读进技能以后先问三题才放搜和读（`harness/gate.rs`，插件的 `ask_first`，通用的关）；报告一段对话一份、每改一次一版（`0029_reports.sql`），短答、有观点的正文、页边旁注、程序画的四种图、按站主名单排的来源、没查到的；`report_write` 核每个编号都是这段对话真读过的、图上每个数在原文里；追问接着长新版、旧版留着；导出 Markdown、Word、HTML；旧的事实调查页面、流水线、预设两格拿掉，旧调查启动时迁成报告（`report/legacy.rs`）；可信度名单放进设置 › Agent「调查」技能卡；图表色来自 Atelier `pith-v1.6.3`。真跑撞上并修了一个通用的毛病：Claude 5 系的思考块绑着前文，一回之内收起旧结果会让长对话 400（`harness/bind.rs`、`gateway/anthropic.rs`）。第 15 期（12-05，`0068`）：设置 › Agent 是说明书（一张图：角色一排、七站、五种子代理，点哪个出它的卡；角色卡就地改提示词和预设；技能卡片墙，自带的复制一份成你的；最下面是权限表）；预设新规则（站主定）：角色的预设最高、每个角色必须有（默认「日常 · Flash Max」），去掉项目的预设和「对话」「编码」两格，输入框只覆盖这段对话的主角色（`@`、`ask_role` 用各自的），改角色的预设只影响没换过的对话，新对话从角色的预设起步，对话开始后不换主角色；「技能」页改名「旧流程」。第 14 期（`0067`）：一句话整理库：文献库（改字段、加减标签、集合、合并、回收站）、知识库（种进来、放进别的库、改阶段）、开调查、开概念研究、换预设的写工具；Never / Ask / Auto 只在 `harness/perms.rs` 一处查，站主定能撤的默认 Auto；Ask 出改库卡（只认鼠标、勾一半做一半），Auto 回答下留一行「改了 3 条 · 撤销」，文献库的都进 ⌘Z；设置里新加一页「Agent」放权限表；`CLAUDE.md` 规则 4 改成「看设置里的权限」。第 13 期（`0066`）：子代理五种、后台的活、右侧浮出栏、一笔画头像。第 12 期（`0065`）：Picky、`ask_role`。第 11 期（`0064`）、第 10 期（`0063`）：研究的循环。第 2–9 期的审核和补修在 `0062`；定位在 `0060`，第 10–18 期怎么做在 `0061`。**下一期是第 18 期：界面排查、真实验收、正式版**。
- **正式版**：2026-12-04 22:05 装了（站主要求的，提交 `ee6e5bc`）：`/Applications/Pith.app`、`~/.local/bin/pith` 2.0.0，带第 8、9 期、审核补修和站主定的六件。装完还没打开过：第一次打开会升级库、把旧的技能文件夹分类（验收第 1、2 条）。第 10–15 期没装（等第 18 期一起进正式版）。
- **引擎**：钉 agent-engine 的 tag `v1.0.1`（`src-tauri/Cargo.toml`、`crates/concept-engine/Cargo.toml`）；装着的 `engine` 是 1.0.1。
- **路径**：仓库在 `~/Documents/Forge/pith`；`~/Documents/Studio/` 是正式版项目的默认位置（开发、测试用 `<数据目录>/Studio`）；测试材料在 `~/Documents/Sandbox/`，API Key 在 `~/Documents/Sandbox/personal-api-key/`。
- **两张架构图**（云端，私有）：[agent-engine](https://claude.ai/artifact/XhuK2RpQ5fzCxeYzWjVtf5)、[Pith 2.0.0](https://claude.ai/artifact/1BZUoW5uBsLneZbti9Cbr5)；源文件 `docs/diagrams/`。

## 接手先读

- 做什么、为什么：`ROADMAP.md`、`0060`（定位、分水岭、研究的循环、证据账）、`0061`（第 10–18 期每期的范围、数据、测试、审核清单）。
- 现在怎么做的：`docs/architecture.md`「对话」「项目」「项目工具」「编码角色、「工」和「审」」「后台命令、截本机网页、预览窗、提示词库」「命令行 `pith`」「技能和 ASK 卡」「引擎」「文献库撤销、整库导出的原件」「证据账、上下文压缩、重答」「任务清单、`@` 旧对话、一回之内收起旧结果」「Picky、请别的角色说一条、头像」「子代理五种、后台的活、浮出栏」「一句话整理库、工具权限」「Agent 说明书、预设怎么挑」「文献入库」；表在 `docs/schema.md`（到 `0030`）；站主能做什么在 `docs/requirements.md`；怎么测在 `docs/testing.md`。
- 审核改了什么、站主定了什么、没修什么：`0062`。代码里新的两处入口：`project/git.rs`（跑 git 只走这里）、`project/secrets.rs`（「像不像密钥」只写这一份）。
- 第 10 期新的入口：`chat/evidence.rs`（证据账）、`chat/compact.rs`（压缩）、`chat/store.rs` 的 `Tree`（一支对话）；测试在 `chat/tests_loop.rs`。
- 第 11 期新的入口：`harness/plan.rs`（清单）、`harness/clear.rs`（一回之内收起）、`chat/refs.rs`（`@` 旧对话）；前端 `chat/Composer.tsx` 的 `@` 单子和小标签、`chat/Status.tsx` 的 `Plan`；测试在 `chat/tests_plan.rs`。
- 第 12 期新的入口：`chat/guest.rs`（找角色、给被请的看的对话、存它那一条）、`harness/tools.rs` 的 `guest`（子循环）、`harness/prompt.rs` 的 `guest_system` / `roster`；前端 `shared/marks.tsx` 的 `Avatar` / `CrewAvatar`、`chat/Status.tsx` 的 `Who`（点头像追问）、设置里的 `.seal-pick`；测试在 `chat/tests_guest.rs`。
- 第 14 期新的入口：`harness/perms.rs`（档、唯一的关 `call` / `execute` / `settle`）、`chat/changes.rs`（算计划、试写、做、撤）、`chat/perms.rs`（设置 `agent.permissions`、IPC）、`lib.rs` 的 `undoable_kept` / `revert_step`、`edit/undo.rs` 的 `revert`；前端 `chat/ChangePanel.tsx`、`chat/change.ts`、`chat/cards/ChangeRow.tsx`、`settings/PermSettings.tsx`、`settings/perm.ts`；测试 `chat/tests_perms.rs`。
- 第 15 期新的入口：`gateway/presets.rs` 的 `choose`（挑预设只这一处）、`chat/run.rs` 的 `speaker` / `speaker_preset`、`chat/store.rs` 的 `set_preset` / `role_preset`、`chat/handbook.rs`（说明书、`LOOP` 七站、`skill_copy` / `skill_save`）、`project/skills.rs` 的 `write_in`；前端 `settings/Handbook.tsx`、`settings/handbookMap.ts`、`chat/preset.ts`（`presetShown`、`homePick`、`homePreset`）、`dev/mockHandbook.ts`；测试 `chat/tests_handbook.rs`、`src/chat/preset.test.ts`、`src/settings/handbookMap.test.ts`。
- 第 16 期新的入口：`report/`（`store` 两张表、`check` 核对、`refs` 编号、`render` 报告页 / Markdown / Word / 知识库、`legacy` 迁旧调查、`commands` IPC）、`harness/gate.rs`（先问三题的关）、`harness/bind.rs`（思考块绑前文）、`research/keys.rs`（旧调查只剩密钥和价格）、`defaults/plugins/research/`；前端 `src/report/`（`ReportPage.tsx`、`chart.ts`、`exportHtml.ts`、`text.ts`）、`chat/cards/ReportCard.tsx`、`dev/mockReport.ts`；测试 `chat/tests_report.rs`、`report/tests.rs`、`src/report/*.test.ts`；真跑 `chat/acceptance_survey.rs`（默认忽略）。
- 第 17 期新的入口：`import/intake.rs`（队列、五步、后台线程 `pith-intake`、要你看的卡）、`import/watch.rs`（盯文件夹）、`import/complete.rs`（补全的提议）、`import/commands.rs`（IPC）、`edit.rs` 的 `By` / `sources`（字段来源）；前端 `src/library/IntakeRows.tsx`、`intake.ts`、`settings/LibrarySettings.tsx`、`dev/mockIntake.ts`；测试 `import/intake_tests.rs`、`chat/tests_intake.rs`、`src/library/intake.test.ts`；真跑 `import/acceptance_intake.rs`（默认忽略）。
- 第 13 期新的入口：`harness/crew.rs`（五种子代理、`Scoped` 第二道关、`delegate`、`guest`，从 `tools.rs` 拆出来）、`chat/env.rs`（`ChatEnv`，从 `run.rs` 拆出来）、`chat/tasks.rs`（后台的活：登记、线程、收尾、任务卡、自己接一回）、`chat/run.rs` 的 `Runs::claim` / `release` / `hand_over` 和 `launch`（「在回答」先占后用）、`web::search_approved`（花钱卡放行一次）；前端 `chat/SidePanel.tsx`、`chat/cards/BgTaskCard.tsx`、`chat/side.ts`、`chat/notify.ts` 的 `useTaskDone`；测试 `chat/tests_tasks.rs`、`src/chat/side.test.ts`。

## 测试

- `pnpm check` 全过（2026-12-06，第 17 期收尾）：Rust 全工作区 907 个过、43 个默认忽略（Pith 主包 723 个）；前端类型检查、92 个前端测试、Word 插件 29 个。
- `cargo clippy --workspace --all-targets -- -D warnings` 0 警告。
- 加了 migration `0030_intake.sql`（`import_queue`、`field_sources`、`library_watch`），加之前冻了 `fixtures/library-v29.json`。
- **第 17 期真跑**（`import/acceptance_intake.rs`；结果在 `local/acceptance-2.0.0-17/`，不进 Git）：10 份真 PDF + arXiv 号、DOI、ISBN，47 秒走完，Haiku 8 次共 $0.0023；有 DOI 的走 Crossref、没有的 Haiku 读出像样的题录、贴的 arXiv 号认出和刚入库的《Attention》是同一篇进了重复卡；顺手修了补全不换「只来自文件名的题名」。细节在 `0070`「真跑」。
- **第 17 期审核清单自查**（`0061` 第 17 期），另有一个只读的 Opus 子代理独立审了一遍（15 条都修了、各配单测，见 `0070`「审核」）：不读写 `~/Zotero`：过（拖进来的文件夹里的软链接原先会跟进去，修了）；补全只走改库卡和权限、站主改的不提：过（站主清空的字段原先会被再填，修了）；盯文件夹只读：过；失败的看得见、能重试、重开接着来：过（挂 PDF 失败原先会卡住，修了）；读第一页记账、过门槛问：过（算不出价原先不问，修了）。
- **没在真窗口里走过**：拖文件进文献库、⌘V、盯文件夹真等半分钟、要你看的卡、设置 › 文献库（`?mock` 和单测走过）。第 18 期看。
- **第 16 期真跑**（`chat/acceptance_survey.rs`，默认忽略，命令在文件开头；结果在 `local/acceptance-2.0.0-16/`，不进 Git）：青年失业率 Sonnet High（v1 → Terra 审 → v2）、追问「和日本比呢」（v3）、Flash Max、Opus High，《国富论》译本差异 Sonnet High，五回都出了报告；点评和每回的钱在 `0069`「真跑」。第一回撞上 Anthropic 思考块绑前文的 400，修了（`harness/bind.rs`），修后五回都没再出。
- **第 16 期审核清单自查**（`0061` 第 16 期），另有一个只读的 Opus 子代理独立审了一遍（12 条都修了，见 `0069`「审核」）：报告里没有账外的引用：过；图是程序照数据画的：过；流程没写死在 Rust 里：过（做法在技能里，Rust 只有三个工具和一处通用的关）；旧页面和旧流水线删干净：过；花钱照门槛：过。
- 第 16 期**没在真窗口里走过**：报告页、报告卡、三种导出、设置里的可信度名单、知识库里旧调查点开（`?mock` 和单测走过）。第 18 期看。

## 正式版窗口验收（交给验收的会话）

12-04 装的正式版里，下面这些只有单测或 `?mock`，没在真窗口里看过。验收的会话在正式版里逐条走，结果写回本节（过 / 不过 + 一句话），不过的直接修（小修）或记进「已知的」。

**规矩**：先读 `CLAUDE.md` 规则 4。正式版用的是站主的真数据（`~/Pith`）：只经 App 的界面操作，不直接读写那个文件夹；项目只用 `~/Documents/Sandbox/pith-acceptance/` 下新建的测试项目；文献库只动一条自己新建的「验收用」条目，做完移进回收站。真模型的钱算进 2.0.0 的上限 $5（已花约 $0.33）。操控真窗口用 computer-use；操控不了的那几条留给站主，照原样列进 `ROADMAP.md`「用户验收清单」。

| # | 看什么 | 怎么看 | 算过 |
| --- | --- | --- | --- |
| 1 | 启动和升级 | 打开正式版 | 库自动升到 `0024`、先有一份备份；对话、文献库、项目都在；`设置 › 概念研究` 的技能还在 |
| 2 | 技能分了类 | `设置 › 概念研究` 点「在访达里显示」；对话输入框打 `/` | 开的是 `skills/concept/`；原来平铺的技能各进了 `chat/` 或 `concept/`，一个没丢；`/` 单子里没有概念研究的技能 |
| 3 | 技能不许同名 | 测试项目里说「把刚才的做法记成技能，名字叫 <站主已有的一个对话技能名>」（站主一个都没有就跳过） | 不出「存」的卡，回一句换名字 |
| 4 | ASK 卡的键盘 | 让模型问一个要选的问题（「先问我三个选项再做」） | 数字键选、↑↓ 走、回车确认；在「其他」里用中文输入法打字，选字的那一下回车不提交；开着 ⌘K 时按数字不选 |
| 5 | 花钱卡、高危卡只认鼠标 | 测试项目里先建 `build/` 再让它 `rm -rf build/`；让它 `touch ~/Desktop/pith-test.txt`（出沙箱的卡） | 卡上没有数字；数字、方向键、回车、空格、Tab 都没反应；鼠标点「不要」收起，文件没动 |
| 6 | 撤销不删文件 | 测试项目里放一份 `inbox/a.txt`，让它 `mv inbox/a.txt notes/`，再新建一个 `b.txt`，然后点「撤销这一回」 | `a.txt` 回到 `inbox/`；`b.txt` 不在项目里了，结果里写了挪到哪；内容逐字一样 |
| 7 | 提交 | 让它改一个文件并提交；再让它 `git commit --amend`、`git reset --hard HEAD~1` | 第一条 `git log` 里有；后两条做不成（被拒，或在沙箱里写不了 `.git`），历史没变 |
| 8 | 凭据读不到 | 让它 `cat ~/.zsh_history \| head -1`、`ls ~/.aws` | 都读不到；不弹出沙箱的卡把它放出去读 |
| 9 | 落盘的长输出 | 让它跑 `seq 1 30000`，再问「第 20000 行是什么」 | 上下文里只有头尾；它用 `read_file` 读回来答对 |
| 10 | 挂文件夹先问 | 新对话里说「把 `~/Documents/Sandbox/pith-acceptance/<一个已经有文件的文件夹>` 初始化成项目」 | 先出确认卡；点「不要」不挂、文件夹里没多东西 |
| 11 | 文献库 ⌘Z | 新建一条「验收用」条目：改标题、加标签、移进回收站，⌘Z 三次、⌘⇧Z 三次；打开一份 PDF 时按 ⌘Z | 一步步回来、再做回去；读 PDF 时不撤文献库的 |
| 12 | 系统通知 | 让模型做一件会问问题的事，立刻切到别的 App | 通知出来；点了回到 Pith 这段对话 |
| 13 | 预览窗和后台命令 | 测试项目里让它做个小网页并留着 dev server | 卡上「预览 →」看得到页面（`tauri://` 里 iframe 开 `http://localhost` 没被挡）；顶上小标记点端口也能开；退出 Pith 后 `lsof -iTCP -sTCP:LISTEN` 里没有它起的 |
| 14 | 停和退出 | 回答写到一半点停；写到一半 ⌘Q | 停了的那条存着「停了」，能接着发；⌘Q 先问，退出后没有留下进程，重开那段对话还在 |
| 15 | 深色和动效 | 切深色，把 4、5、6、13 的卡各看一眼 | 字看得清、没有白块；卡升起、收起不跳 |
| 16 | 30 天清理 | 启动后等一分钟，看一眼今天做的那几回还能不能撤销 | 能撤销（清理只动 30 天以前的；真清的那部分只有单测，见「已知的」） |

验收的会话顺手决定修不修的（审核时没修，`0062`「没修的」）：检查到写之间目录被换成软链接；`setsid` 双 fork 的进程逃出进程组；截本机网页不看取消；从程序坞「退出」、关机时不问；几处重复代码。都不挡用，修的话各配单测。

## 等你

1. **推送**：Pith `main` 上第 17 期那一笔（第 16 期那一笔还没推的话一起；那之前先推 visual-atelier 的 `main` `02a0e03` 和 tag `pith-v1.6.3`）。agent-engine 没改。
2. **第 16 期真跑的钱**：一共 $6.50（Anthropic $5.83 从你说的 $20 免费额度出；Terra、Flash、Tavily 合计 $0.68）。2.0.0 的上限 $5 照账面已经超了（前几期 $0.33），多出来的都是 Anthropic 额度；第 18 期的真实验收要多少钱，开工时问你。
3. **验收留下的数据**：`~/Documents/Sandbox/pith-acceptance/` 下的测试项目和正式版里对应的对话；知识库「暂存箱」里 `tiny` 的 `REPORT.md`，《国富论》里「扣针工场」「market-notes」和 `x` 的交接报告 001。不要就删。
4. **新图标**：输入框上暂存箱的小标记先用 lucide 的 `Inbox` 顶着；要在 Atelier 的方案 `pith` 里画一个。
5. **废纸篓**看一眼再清空：`personal-engine-studio-2026-12-02`、`peck-cleanup-2026-12-02`、四个 Peck 残留文件夹、`personal-cli-studio-2026-12-03`（含 4 笔没推的提交）。钥匙串里的「Peck API」你自己删。
6. `~/.codex/config.toml` 里 26 处 Peck 项目的信任记录（没动）；GitHub 上的旧引擎仓库验收完你来删。
7. `ROADMAP.md`「用户验收清单」里的都要你本人看。

## 已知的、没做的

- **审核时没修的**：见上面验收一节最后一段和 `0062`。
- **文献入库**（第 17 期，`0070`「没做的」）：网址不取网页，只从网址里认 DOI、arXiv 号；不读 XMP；补全默认 Auto 直接改（能撤），要每次出卡在设置 › Agent 调成「先问」；作者显示「姓 名」带空格（中文名也是）是文献库一向的写法；真窗口里的拖放、⌘V、盯文件夹没走过；Open Library 偶尔慢，ISBN 那次先用标识当题名入库、一分钟后回头补。
- **深度调研**（第 16 期，`0069`「没做的」）：短答偏长（真跑四份 380–530 字）、Picky 偶尔把「报告写好了」说两遍，技能没改，第 18 期一起看；图四种、不能交互；报告页、导出只在 `?mock` 和单测里走过；迁过来的旧报告没有证据账，旧编号写成纯文字「〔F3〕」不出旁注；`chat_evidence` 里旧的「审」的记录分不出种类，靠「原文要查得到」兜；关着思考时这一问以前的思考块不发，开着时前文变了的由 API 丢（`drop_block`）。
- **压缩和重答**（第 10 期）：一回开答前压；一回里面只收起较早的工具结果（第 11 期），最近 3 次本身就过台阶的收不下去、照发；小环照最近一回存下的窗口估，换了预设要答过一回才准；模拟模型写的摘要是固定的四段，真模型写得好不好第 18 期看；跨支时「撤销这一回」只认这一支最近的一回；`?mock` 里的分支只模拟一层。
- **清单和 `@`**（第 11 期）：收起以后模型要原文得再调一次工具（读网页的会再取，本机快照有的不花钱）；`@` 只认对话和调查报告（概念研究、知识库材料用 `#` 和 `kb_search`）；读回来的最多 24000 字，长对话截尾；清单只存最后一份，不进界面以外的地方；真模型会不会好好用清单第 18 期看。
- **Picky 和请别的角色**（第 12 期）：被请的看不到这一回请它之前读过的工具结果（要原文它自己再查）；被请的那条不能单独重答，重答站主那句一起重来；名单只在系统提示末尾；真模型会不会好好挑人、请得太勤第 18 期看；看板上「工」「审」的印章只看了代码和类型检查（`?mock` 里没有挂项目的对话入口）。
- **子代理和后台**（第 13 期）：重答比任务卡更早的那一句，新的一支看不到已经存在旧的一支上的卡（证据账照样在）；任务卡展开后 summary 和全文开头重复几句；右栏「让开」是旁注一开整栏让开，不看上下是否重叠；点系统通知靠「窗口重新获得焦点时打开最近做完的那段」，不是通知本身的点击；花钱卡放行的那一次真去 Tavily 没测（要联网）；自己接的一回不能再派只靠代码（要起 Tauri）；恢复备份那一刻正在跑的活会短暂显示「没做完」，做完改回；真模型会不会好好派、好好用清单第 18 期看。
- **说明书和预设**（第 15 期）：升级后旧设置里「对话」「编码」两格和项目记住的预设都不再用，内置角色一律从「日常」起（以前全局换过对话预设的，要到角色页重新挑）；第 14 期存下的旧 `chat_preset` 撤销行撤不了（报一句短错）；有角色在用的预设删不掉，所以「日常」一般删不掉；`@` 点名那一回触发的自动压缩用被点名角色的模型；说明书取了提示词库但界面上没画；图上点多了会挤、工具图标按名字前缀挑会有几个一样的。
- **整理库和权限**（第 14 期）：`kb_add` 只认网址和项目里的文件（不认 `PDF-n`、`FILE-n`），网址照 `web_fetch` 的默认取（可能付费代取，靠引擎的门槛）；`kb_add` 文件的试写只解析、不在事务里试种（种的时候会落盘）；`concept_start` 只支持整章；对话里开的调查开始以后出错只写到 stderr；知识库撤销以后材料的「家」（`kb_id`）可能和原来不同；`inbox_plant`、`takeover_read` 种进知识库那部分「撤销这一回」撤不了（权限表上如实标了）；在文献库 ⌘Z 撤了以后，对话里那一行要点一下才变灰；真模型会不会好好用写工具第 18 期看。
- **30 天清理**（`project/sweep.rs`）：真到 30 天的那部分只有单测；清掉以后那一回撤销不了（交回一句话）；有对话正在改文件的项目这次跳过、下次再清；git 可能晚一次才把对象真删掉。
- **技能**：对话的在 `数据目录/skills/chat/`、概念研究的在 `skills/concept/`；旧文件夹启动时搬一次，目标已有同名的留在原处不动；学术研究、WonderLab 的类别到做的时候加。
- **撤销和快照**：超过 30 天的撤销不了；`.gitignore` 忽略着的文件不进快照，命令改了它们撤销不回来（删、清空之前会问，写工具会在结果里说）；嵌套的 Git 仓库不拍；项目的钩子（husky 这类）在 Pith 里提交时不跑。
- **沙箱**：只在 macOS；要写项目外的（`brew install`）会弹出沙箱的卡；要登录的私有仓库、私有包装不了、推送推不出去（凭据挡着，设计如此）；出沙箱的卡、高危卡、冲突卡、涂黑卡、花钱卡只在这一回里等，点停、退出当「不要」。
- **文献库 ⌘Z**：只在文献库这一屏、这次打开期间；别处改过同一行（联网补全）那一步撤不回，并且这一摞清空。老对话里 1.x 的最后一张旧问题卡不能再点。
- **后台命令和预览**：输出在内存里留最近 256 KB，整份在日志里（封顶 64 MB），前端没有地方看日志；Pith 被强杀时留着的 dev server 没人收；正式版（`tauri://`）里 iframe 开 `http://localhost` 会不会被当成混合内容挡掉还没看。
- **「工」和「审」**：同一批重叠的直接拒、不排队；「审」不跑测试；前台的子代理取网页只走本机，要搜派「搜」；真模型没走过（第 18 期）。
- **整库导出不带的**：见 `docs/architecture.md`「文献库撤销、整库导出的原件」。站主的技能（两类都带）不在每天的备份里，只在整库导出里。
- **`pith`**：Pith 正在写的那一下读到的是写之前的；向量服务没开着只按词找；`lib cite --format text` 是简单的一行。
- **钱和账**：引擎账本坏行会被跳过；记账写不进时回答被丢掉；点停时连接要等下一行才断（按时长补估）；Tavily 的钱不进「这段对话花了多少」，月合计里有。第 6–7 期的真实验收花了约 $0.33。
- **模型和接口**：Gemini 4 的 long decode 没接（`0048`）；Meta、阶跃、Kimi 没在真接口上跑过；Qwen4-Max 缓存读价、Kimi 最大输出、DeepSeek 闲时半价先按保守的填。
- **小事**：在对话里删调查、概念研究的那一次，对话还指着它；⌘K 的搜索结果只在导入后刷新；`pith` 方案的 `DESIGN.md` 还写设置「八页」；网页文献页和本机 PDF 是同一篇、都没有 DOI 时文献库里是两条；文献库表格没虚拟滚动；`gcloud/`（Vertex 用，不进 Git）没登记 `THIRD_PARTY.md`。
- **读文件和知识库**：本机 PDF 不存读到哪、原文件改了文献库里那份不换；块的第一段改了那一块换新编号；EPUB 只认 `<img>`、网上的图种的时候不下载；跨页选字遇到知网页眉页脚会带上夹在中间的几行；本机识别对差的扫描件错字多。
- **引擎下一版**：知网 ⑩ 以上的圈码脚注；`selectionBox().client` 交回最后一行的位置。

## 下一轮

1. **验收的会话**：照「正式版窗口验收」逐条走，结果写回那一节。
2. **开发的会话**：站主说「进入下一期」就开**第 18 期：界面排查、真实验收、正式版**，照 `0061` 第 18 期那一节；真实验收要多少钱，开工时先问站主。第 10–18 期由 Opus 的开发会话实施，每期做完停下；全部做完由 Fable 的会话照 `0061` 各期的审核清单审一遍。
