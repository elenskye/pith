# HANDOFF — 交接记录

> 每轮开发结束更新（`CLAUDE.md` 规则 1）。只写当前状态：做过什么看 `ROADMAP.md`「做完的」和 git，留下的规矩在 `docs/decisions/`，现在怎么做的在 `docs/architecture.md`。

## 现在（2026-12-16）

**3.4.0「联网和自己的 Agent」第 1 期「联网」做完、提交了**；第 2 期「首页对话」接着在同一个会话做（你 12-15 让第 1、2 期一起开）。正式版还是 3.3.0。Pith 用 `[patch]` 指本机的 agent-engine（`main` 上 1.5.0，没打 tag，第 8 期打），钉的 tag 还写着 `v1.4.0`。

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

## 测试

2026-12-16 第 1 期提交前：

- `ENGINE_BIN=../agent-engine/target/release/engine pnpm check`：全过（tsc；前端 171；Rust 主包 850 过、0 失败、30 忽略；pith-word 26 + 18 + 3；Word 插件 29）。
- `cargo clippy --workspace --all-targets -- -D warnings`：0 警告。
- agent-engine `./scripts/check.sh web`：全部通过。
- 花费：0（全部模拟）。子代理用的是 AGY 的额度。

## 已知的、没做的

- 3.3.0 留下的：见 `8bc277e` 那版 HANDOFF「已知的、没做的」，没变。
- 3.2.0、3.1.0 审核里看到、没修的：见 `958242f` 那版 HANDOFF，没变。

## 等你

1. **推**：agent-engine `main`（`6097054`、`98ac0e2`），再推 Pith `main`。Pith 现在用 `[patch]` 指本机路径，推不推都能接着开发。
2. 第 8 期真验收要 Parallel、百度千帆、OpenAlex 三把密钥：到时候在测试数据目录的密钥文件里用，正式版里你自己在「设置 › API 接口」填。

## 下一轮

第 2 期「首页对话」：设计在 `local/tmp/3.4.0/design-p2.md`（不进 Git；做完并进 `docs/`）。
