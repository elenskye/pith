# HANDOFF — 交接记录

> 每轮开发结束更新（`CLAUDE.md` 规则 1）。只写当前状态：做过什么看 `ROADMAP.md`「做完的」和 git，留下的规矩在 `docs/decisions/`，现在怎么做的在 `docs/architecture.md`。

## 现在（2026-12-16）

**3.4.0「联网和自己的 Agent」第 1 期「联网」做完、提交了；第 2 期「首页对话」做了前半（后端核心）、提交了，后半没开**（你 12-16 定：等 Codex、AGY 的五小时额度恢复、你说继续再开）。正式版还是 3.3.0。Pith 用 `[patch]` 指本机的 agent-engine（`main` 上 1.5.0，没打 tag，第 8 期打），钉的 tag 还写着 `v1.4.0`。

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

### 第 2 期前半：对话和 MCP 同一套工具（后端核心）

你 12-15 定的四条（ASK）：对话只留对话机制那 12 件；文献库写工具和联网三件进 MCP、外部默认关；去掉项目技能；`Projects/` 照旧不进索引。设计在 `local/tmp/3.4.0/design-p2.md`（不进 Git，后半做完并进 `docs/`）。

- **新的 Pith 工具**：`pith_web_search`、`pith_web_fetch`、`pith_web_find`、`pith_library_item`，写文献库的 `pith_library_update`、`_tag`、`_collect`、`_merge`、`_trash`、`_complete`（复用对话改库那套计划和做）。外部各家默认：取页、页内找、条目开；搜索（花钱）和六件写关。
- **对话的工具箱**：自留 12 件（`calculate`、`ask_user`、`update_plan`、`conversation_read`、`chat_preset`、`project_init`、项目里读文件那五件、`undo_round`）+ Pith 这一家开着的 `pith_*` + 引擎工具，和 MCP 口同一份（`chat/tests_pith.rs` 守着）。对话里只多做三件事：页图给能看图的模型、写工具过 `perms`（Never/Ask/Auto）、花钱照第 1 期的门槛。`kb_search`、`kb_read`、`library_*`、`web_*`、`load_skill`、`propose_skill`、`format_*` 从对话里拿掉，换成对应的 `pith_*`。
- **共享工具取更全的那份**：`pith_search` 搜原文改走按意思 + 按词 + 重排，每行 `[P..]` 打头、带页码；`pith_library_search` 带 PDF 编号和命中页。外部 Agent 也拿到这些。
- **权限**：存着的旧名字（`library_update` 等）读的时候认成新名字、存的时候写新名字。
- 教 `pith_*` 的自带技能（`pith-curate`、`pith-maps` 这些）在 Pith 对话里列回来了。

### 第 2 期前半自己定了什么（留给审核看）

- **从 MCP 改文献库不进 Pith 的撤销**：本机 MCP 是另一个进程，⌘Z 够不着它的撤销记录；输出和清单照实写「从这里改的不进 Pith 的撤销」。要真能撤，得把改动存进数据库、界面加入口，审核时定要不要。
- MCP 里取页只在本机（不走付费后备）；要站主确认的花钱，MCP 里不调，请站主到 Pith 里做。
- 对话的工具清单约 2.4 万字（34 件 Pith 工具的完整说明），每次请求都带；有缓存，但可以考虑给对话用短说明。
- 丢了的：自带插件技能（`format:*`、`project:write-skill`）现在只能 `/名字` 用、工具读不到（后半把 format 的并进 `pith-format`、删 write-skill）；对话里 `pith_format_spec` 的参数换成清单里通用的那份（校验仍在 Rust）。

### 第 2 期后半（没开）

任务书写好了：`local/tmp/3.4.0/brief-p2b.md`。「Pith 工具」页加 Pith 一列（写工具三档，`PermSettings` 并进来）；插件页改成技能页、插件概念拿掉；去掉项目技能（名录、模板、`propose_skill` 后端、`/project:write-skill`）；斜杠命令 `/技能名`；对话导出 `model` 写官方编号、`notes` 有值；前端工具名、文档。前半留下的接缝：插件概念还在（关插件会拿掉对应 `pith_*`）；写 Studio 的 `pith_save_note`、`pith_map_edit`、`pith_report_*` 在对话里还没有权限档（Pith 列做时一起管）；`search_library` 这些函数还在 `chat::env`。

## 测试

2026-12-16 第 2 期前半提交前（第 1 期提交前也全过，Rust 850 条）：

- `ENGINE_BIN=../agent-engine/target/release/engine pnpm check`：全过（tsc；前端 171；Rust 主包 854 过、0 失败、30 忽略；pith-word 26 + 18 + 3；Word 插件 29）。
- `cargo clippy --workspace --all-targets -- -D warnings`：0 警告。
- agent-engine `./scripts/check.sh web`：全部通过。
- 花费：0（全部模拟）。子代理：第 1 期两路、复审、修复用 AGY Neon High；第 2 期前半用 Claude Opus High（两家五小时额度当时都不到 10%）。

## 已知的、没做的

- 3.3.0 留下的：见 `8bc277e` 那版 HANDOFF「已知的、没做的」，没变。
- 3.2.0、3.1.0 审核里看到、没修的：见 `958242f` 那版 HANDOFF，没变。

## 等你

1. **推**：agent-engine `main`（`6097054`、`98ac0e2`），再推 Pith `main`（`7abf43d` 和第 2 期前半那笔）。Pith 现在用 `[patch]` 指本机路径，推不推都能接着开发。
2. 第 8 期真验收要 Parallel、百度千帆、OpenAlex 三把密钥：到时候在测试数据目录的密钥文件里用，正式版里你自己在「设置 › API 接口」填。

## 下一轮

你说继续后：先查两家额度，第 2 期后半照 `local/tmp/3.4.0/brief-p2b.md` 交 Codex Sol High（或 AGY Neon High），做完派一路只读复审看整个第 2 期，修完 `pnpm check`、提交、更新本文件和 `ROADMAP.md`「做完的标志」。第 2 期完了停下，等你说进第 3 期。
