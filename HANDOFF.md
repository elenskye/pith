# HANDOFF — 交接记录

> 每轮开发结束更新（`CLAUDE.md` 规则 1）。只写当前状态：做过什么看 `ROADMAP.md`「做完的」和 git，留下的规矩在 `docs/decisions/`，现在怎么做的在 `docs/architecture.md`。

## 现在（2026-12-16）

**3.4.0「联网和自己的 Agent」第 1、2、3 期做完、提交了，等你说进第 4 期「对峙和月预算」。** 正式版还是 3.3.0。Pith 用 `[patch]` 指本机的 agent-engine（`main` 上 1.5.0，没打 tag，第 8 期打），钉的 tag 还写着 `v1.4.0`。

3.3.0 的交接（第 5、6 期做了什么、真跑记录）在 git 里 `8bc277e` 那版 HANDOFF。**3.3.0 没经 Fable 最终审核**（12-15 你定：并到 3.4.0 第 8 期一起做，写在 `ROADMAP.md`「3.4.0」第 8 期那一行）。

### 第 1 期：联网

- **对话里的 `web_search`**（Pith 自己的，归「联网」插件）：`kind=web` 交引擎 `web_search`（`auto`：中文走 DeepSeek、别的走 Parallel，千帆是中文后备），`kind=academic` 交 `web_papers`（OpenAlex）。一次搜索存成一份快照（`web_pages.kind = 'search'`，Markdown 在 `Sources/Web/search/`，进原文层），每条结果一个 `[W..]`；结果网址之后 `web_fetch` 能取（重开、换对话复用同一份快照也认得）。核心在 `web/search.rs`，不依赖对话的类型（第 2 期挪成 `pith_web_search`）。
- **花钱**：只在真接口模式真调。调前按「这一次最多可能花多少」（交了密钥的后备那几家的单价都算进去，单价从引擎清单读）在月上限里占额、过 `perms::Spend` 门槛；同一回里并行的花钱确认卡串行；调后 `usage`、`extra_usage` 记进 Pith 用量账（用途 `chat_web`「联网」）和引擎共用账本。
- **`web_fetch`** 真接口下 `via: auto`（本机取不到换 Parallel Extract、DeepSeek Fetch）；因月上限或确认没过被挡时先退回本机免费取。
- **密钥**：「设置 › API 接口」「其他」加 Parallel、百度千帆、OpenAlex 三把（钥匙串条目 `parallel-api-key` 等，设置键 `web.key_saved.*`）；DeepSeek 的搜索用对话那把。不给引擎 Tavily 的密钥。
- **文献补全加 OpenAlex**：开了联网补全、填了 OpenAlex 密钥时，有 DOI 的条目查完 doi.org 再按 DOI 取 OpenAlex 单篇（免费），补空字段、不同的进「待确认」，存下 OpenAlex 编号和参考文献（新表 `item_openalex`，数据库第 39 版）。后台补旧：启动（钥匙串预热之后）、填了密钥、打开补全时把有 DOI 没记录的条目排队；后台只用内存里已有的密钥，从不弹钥匙串框。「按 DOI 新建」doi.org 查到就先建，OpenAlex 放后台。
- **脉上第四种线 `paper`「论文引用」**：库里条目 A 的参考文献里有库里条目 B 时画 A → B，算进 B 的大小；不为库外论文造点。线的样子和「原文编号」一样（没动 Atelier 方案）。
- **引擎**（agent-engine `main`，两笔，没打 tag）：`openalex::Work` 加 `referenced_works`（只给 Rust 调用方，不进工具结果）。
- 清旧：`web/mod.rs` 里为「没有搜索工具」改引擎提示的 `no_search` 删了；文档里「不能搜」的说法都改了。

### 第 1 期自己定了什么

- 搜索快照复用 `web_pages`/`web_blocks`（`kind = 'search'`，网址记成 `search://<家>/<种类>?q=…`，不对外露），没加新表；在原文层里整份算一章。
- `max_results` 默认 8、最多 10；学术搜索给了 `recency` 时换成 `year_from`。
- OpenAlex 补哪些字段：题名、年份、刊名（按类型放进对应容器字段）、卷、期、页、摘要、语言、作者、类型；不收被引数、开放获取网址这些。doi.org 和 OpenAlex 都有时 doi.org 优先。
- 论文间引用只按 OpenAlex 编号对（`referenced_works` 不给 DOI）。

### 第 1 期留给审核看的

- 全部只在模拟服务上测过（三家搜索接口、OpenAlex 的假回复是照引擎客户端认的样子造的）；真接口、真密钥第 8 期走（`PITH_REAL_MODEL=1`）。
- 复审（AGY Neon，只读）查出的必须修 4 条、建议 5 条、小毛病 3 条都修了、配了测试；没改的小毛病：`[P..]` 引到搜索快照时页边注写「网页」、没带结果网址；回滚旧库后 `Sources/Web/search/` 里残留的 `.md` 会被当本机文件收一次。
- 引擎 `extra_usage`：Pith 读了（记账、占额都算），引擎交接里那条可以划掉。

### 第 2 期：首页对话（对话和 MCP 同一套工具）

你 12-15 定的四条（ASK）：对话只留对话机制那几件；文献库写工具和联网三件进 MCP、外部默认关；去掉项目技能；`Projects/` 照旧不进索引。现在怎么做的写进了 `docs/architecture.md`「Pith 工具与 MCP」「Agent 循环和对话」，为什么写进了 `docs/decisions/agent.md`。

- **对话的工具箱** = 自留的对话机制工具（`calculate`、`ask_user`、`update_plan`、`conversation_read`、`chat_preset`、`project_init`、项目里读文件那五件、`undo_round`，第 3 期加 `delegate`）+ Pith 这一家开着的 `pith_*` + 引擎工具；`pith_*` 和 MCP 口给 Pith 这一家的是同一份（`chat/tests_pith.rs` 守着）。对话里只多做：页图给能看图的模型、写工具过 Never/Ask/Auto、花钱照门槛。
- **新的 Pith 工具**：`pith_web_search`、`pith_web_fetch`、`pith_web_find`、`pith_library_item`，改文献库的 `pith_library_update`、`_tag`、`_collect`、`_merge`、`_trash`、`_complete`。外部各家默认：取页、页内找、条目开；搜索（花钱）和六件写关。旧的 `kb_*`、`library_*`、`web_*`、`load_skill`、`propose_skill`、`format_*` 从对话里拿掉。
- **共享工具取更全的那份**：`pith_search` 搜原文走按意思 + 按词 + 重排，每行 `[P..]` 打头、带页码；`pith_library_search` 带 PDF 编号和命中页。外部 Agent 也拿到。
- **设置 › Pith 工具**：最前面加 Pith 一列（读工具是开关，写工具「不给 / 先问 / 直接」三档，不能撤的只有前两档）；原来的「权限」块并进来、删了。
- **设置 › 技能** 替掉插件页：一面技能卡片墙（Studio `Skills/` 的技能，新建、编辑、挑图标、删除、撤销、「自己用」）。插件、插件开关、`defaults/plugins/` 整个拿掉；三个排版步骤合进 Studio 的 `pith-format` 技能（已有的不覆盖）；项目技能、`propose_skill`、`/project:write-skill` 删了；斜杠命令是 `/技能名`。
- **写 Studio 的工具**（存笔记、导图、技能、报告稿件）在对话里也有权限档，「撤销这一回」能撤（走 Studio 日志）。内容没变的写入不出改动行。
- **程序填 `model`**：Pith 对话（和子代理）存笔记、写报告时，`model` 是这一回真用的模型官方编号，模型自己填的被覆盖；外部 MCP 照旧必填、按官方表核。
- **对话导出**（`Chats/Pith/`）：头部 `model` 写官方编号；`notes` 收这一回（含子代理）存的笔记编号，撤销掉的不收。
- 旧数据：旧权限名照新名认、存时写新名；旧对话里的旧工具名、旧斜杠命令、旧改库卡照常打开、续答、撤销。

### 第 3 期：子代理

你 12-16 定（ASK）：默认预设 worker →「日常 · Flash Max」、member →「研究主力 · Qwen4-Max」、auditor →「英文研究 · Neon」（三家各不相同）；**子代理只用 Auto 档的写工具**，要站主确认的写进交回的建议，由主模型来问。

- 主模型多一件 `delegate`（只在 Pith 自己的对话里，不进 MCP）：`role`、`task`、`title`。同一批里相邻的几个 `delegate` 并行（最多 4 个，空出位置接着领下一个）；一批调用照模型给的顺序分段，只有相邻同类的才并在一起跑。
- 子代理跑的就是同一个 `harness::run`：同一个环境、月上限、取消；模型和想多深来自「设置 › 模型预设」新加的三格「子代理 · 简单 / 重活 / 审查」，没设或模型没密钥时退回这段对话的预设（组头标「退回对话」）。
- 子代理的工具箱 = 主模型的去掉 `delegate`、`ask_user`、`chat_preset`、`project_init`、`update_plan`、`undo_round`，写工具只留 Auto 档的（`perms` 一处判断）。碰到要站主确认的（花钱过门槛、引擎「每次问」、Word 正开着的文件、撤销冲突）一律不做、交回一句「要站主确认，子代理做不了」。子代理里的 `calculate` 不编对话的 `[C..]` 号。
- 交回（工具结果，固定字段）：摘要（最后一条回复）、产出（程序从真写入的结果收：笔记编号、Studio 路径、报告章节、项目文件、改库那几行）、原文（子代理真读到的 `[P..]`/`[W..]`，每条带原话前 70 字，主模型引用后进证据账）、用量、结束原因。子代理出内部错误也照常收尾、带回已做的改动和已花的钱。
- 状态行：一个子代理一组（组头「角色 · 标题」，步骤跟在下面，结束一行「交回」）；图标沿用 `bg`、`cite`。
- 子代理的花费算进回答的花费和用量账（不按角色单独记）。

### 第 2、3 期自己定了什么（留给审核看）

- **本机 MCP 改的文献库不进 Pith 的 ⌘Z**（`pith-mcp` 是另一个进程）；**云端 MCP 在 Pith 进程里，能 ⌘Z**。工具结果、清单照两种情况照实说。要本机 MCP 也能撤，得把改动存进数据库、界面加入口（记进 `ROADMAP.md`「留给后面的」）。
- MCP 里取页只在本机（不走付费后备）；要站主确认的花钱，MCP 里不调，请站主到 Pith 里做。
- `pith_report_readback` 不算写工具（只更新内部留底），不出确认卡、Pith 列是开关。
- 对话每次请求带全部 Pith 工具的完整说明（约 2.4 万字，有缓存）；可以给对话用短说明（记进「留给后面的」）。
- 子代理只派一层；交回只给摘要、产出和真读到的原文，子代理的对话过程不进主对话。
- 状态行没新画图标，要专门的在 Atelier 出。
- 子代理的界面（状态行分组）只在测试和代码里核过，`?mock` 里没有子代理的示例对话，没目视；「模型预设」三格、「Pith 工具」Pith 列、技能页在 `?mock` 里看过。
- 复审：第 2 期（AGY Neon，只读）必须修 6、建议 6、小事 4，第 3 期必须修 3、建议 5、小事 4，都修了、配了测试（报告在 `local/tmp/3.4.0/review-p2.md`、`review-p3.md`，不进 Git）。

## 测试

2026-12-16 第 3 期复审修复后（每笔提交前都全过）：

- `ENGINE_BIN=../agent-engine/target/release/engine pnpm check`：全过（tsc；前端 172；Rust 主包 873 过、0 失败、30 忽略；pith-word 26 + 18 + 3；Word 插件 29）。
- `cargo clippy --workspace --all-targets -- -D warnings`：0 警告。
- agent-engine `./scripts/check.sh web`：全部通过（第 1 期）。
- 花费：0（全部模拟）。
- 子代理：第 1 期两路、复审、修复用 AGY Neon High；第 2 期前半 Claude Opus High（当时两家五小时额度都不到 10%）；第 2 期后半、第 3 期开发、第 2 期修复 Codex Sol High；第 2、3 期复审和第 3 期修复 AGY Neon High。

## 已知的、没做的

- 3.3.0 留下的：见 `8bc277e` 那版 HANDOFF「已知的、没做的」，没变。
- 3.2.0、3.1.0 审核里看到、没修的：见 `958242f` 那版 HANDOFF，没变。

## 等你

1. **推**：agent-engine `main`（`6097054`、`98ac0e2`），再推 Pith `main`（`7abf43d` 起这一串）。Pith 用 `[patch]` 指本机路径，推不推都能接着开发。
2. 第 8 期真验收要 Parallel、百度千帆、OpenAlex 三把密钥：到时候在测试数据目录的密钥文件里用，正式版里你自己在「设置 › API 接口」填。

## 下一轮

你说进第 4 期「对峙和月预算」后：先查两家额度，写设计和任务书（简报第九节第一、二、四条：主模型每次回复标是不是「结论」、标了没派过 auditor 的退回、反方意见单独一块、设置里的开关默认开、月预算到了就停；用量页的旧用途标签和 Tavily 旧账一起收拾），派开发、只读复审、修、`pnpm check`、提交、更新本文件。
