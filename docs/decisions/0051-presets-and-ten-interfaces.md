# 0051 · 预设制：所有调用模型的地方只选预设；十个接口；推荐的模型（1.3.4）

- 日期：2026-12-01
- 状态：现行。**取代 `0041`**（每家一份模型清单、刷新、每个模型各定思考、两层选框）和 `0036` 里「默认模型」「三档」的说法；`0048` 的输出上限照旧（上限改成模型里填的）
- 来源：站主 2026-12-01 的八条（推翻以前的决定、改成预设制；「API 接口」「模型预设」分两页；模型手填、Pith 先填好推荐的；九个接口；查 engine-core；联网查推荐的模型）和对话里的四轮提问；中途补一条「中国的模型统一人民币计价、走中国站」

## 站主定的

| 问的 | 定的 |
| --- | --- |
| 开发程度 | 1.3.4，一轮做完，做完装正式版；路线不动（1.4.0 还是 ASK 卡和插件库） |
| 旧流程（事实调查、概念研究、Word 排版） | 这次一起改成选预设 |
| 推荐的模型 | 站主点名的 7 个 + Claude Fable 5.2 + Flash 级的 Claude Haiku 5.5 + 进阶级的 Kimi K3.1 Pro（**走 Kimi 自己的接口，不走阿里云**） |
| Step-5 | 保留，说明照数据改（AA 幻觉率 36%，不是「低幻觉」） |
| 新接口的自带搜索 | 一起接：每个接口先用自己的原生搜索 |
| 各处默认 | 都用「日常 · Flash Max」，子代理和联网搜索用「轻快 · Ember」 |
| 计价 | 中国的模型（DeepSeek、阿里云、阶跃、Kimi）一律人民币、走中国站 |

## 做法

### 模型、预设、用在哪（`gateway/catalog.rs`、`gateway/presets.rs`）

- **模型**是站主填的（设置 `model.defs`）：接口、接口里的名字、显示名、最大输入、最大输出（思考算在里面）、思考（一直想 / 能关 / 不想）和认的强度、默认强度、能不能看图、币种和价（入 / 出 / 缓存读；可以再填一档「超过多少 token 整条换价」）。缓存写不用填：Anthropic、OpenAI 按输入 1.25 倍，别家和输入一样。
- **预设**（`model.presets`）= 名字 + 一个模型 + 想不想、想多深 + 一句说明。别处只认预设：选的时候看得见模型、强度、价和说明。
- **用在哪**（`model.slots`）：对话、子代理、联网搜索、导入文献库、事实调查 · 计划和结论、事实调查 · 读网页摘证据、概念研究、Word 排版。角色可以指定自己的预设（`roles.model` 存预设 id，空着跟「对话」）；输入框下面换的是「对话」那一格。某一格的接口没填密钥：子代理、联网搜索、旧流程退回对话的预设；对话自己的没填就照实说去「API 接口」填。
- 人民币按 `model.cny_per_usd`（默认 7.1，「模型预设」里改）折成美元记账，月上限照旧是美元。
- 第一次读（升级上来、新装）填好推荐的模型、预设和默认，存下；以后站主怎么改都照存的。以前的 `model.prefs`、`model.thinking`、`model.discovered` 不再读；1.3.3 以前自带清单里的模型（Opus、Sonnet、Astra、Sol、Luna、V4 Pro、Carbon、Argon、3.8 Flash、Flash Lite）不再预置，要用自己加。删一个模型要先没有预设在用它；删预设要先没有哪一格在用它。
- 「刷新从接口拿模型」（`discover`）拿掉了：模型手填为主。

### 十个接口（`gateway/`）

| 接口 | 协议 | 地址 | 思考 | 要注意的 |
| --- | --- | --- | --- | --- |
| Anthropic | Messages | api.anthropic.com | adaptive + effort | 结构化输出要每个对象写 `additionalProperties: false`（真实验收时 Haiku 报的，网关补上） |
| OpenAI | Responses | api.openai.com | `reasoning.effort`，能关的写 `none` | |
| Gemini、Vertex AI | generateContent | 同 1.1.0 | `thinkingLevel` | |
| **Meta** | Responses | api.meta.ai/v1/responses | 关不掉，`minimal`…`max` | `tool_choice` 只认 `auto`（收尾那一轮不带工具）；调工具前的话标 `phase: commentary` |
| **阿里云百炼** | Chat Completions | dashscope.aliyuncs.com（北京） | `enable_thinking` + `reasoning_effort` | `max_completion_tokens`；qwen4-max 必须放回 `reasoning_content`；密钥要北京地域的 |
| **阶跃星辰** | Chat Completions | api.stepfun.com（中国站） | `reasoning_effort`，关不掉 | `reasoning_format: deepseek-style`；`tool_choice` 只认 `auto` |
| **Kimi** | Chat Completions | api.moonshot.cn（中国站） | 关不掉、不收 `thinking`，`low / high / max` | `max_completion_tokens`；函数写 `strict: false`；必须放回 `reasoning_content` |
| DeepSeek | Chat Completions | api.deepseek.com | `thinking: {type}` + `reasoning_effort` | |
| **OpenRouter** | Chat Completions | openrouter.ai/api/v1 | `reasoning: {effort}`，能关的写 `none` | `reasoning_details` 原样放回；照它在 `usage.cost` 报的钱记账 |

密钥：新加 Meta、阿里云、阶跃、Kimi、OpenRouter 五把（钥匙串，`gateway::keys`）；阿里云的新格式里有点号，形状检查放开了。

### 联网搜索（`web/mod.rs`、`web/native.rs`）

对话的模型所在的接口有自带搜索就用它，发搜索的是这个接口上**最便宜的预设**；没有的（DeepSeek）用「联网搜索」那一格的预设的；再不行 Tavily；都没有借别的接口的。新加的四家：Meta、阿里云用 Responses 的 `web_search`（Meta $2.5 / 千次、阿里云北京约 ¥4 / 千次），阶跃用 `POST /v1/search`（¥0.04 / 次），Kimi 用 `POST /v1/tools/search_pro`（¥0.015 / 次，有结果才收；以前的 `$web_search` 已下线），OpenRouter 用 web 插件（照 `usage.cost` 记）。事实调查、概念研究的检索照同一个规矩。Claude 网页抓取（下载失败的后备）用 Anthropic 上最便宜的预设，没有就不用。

### 旧流程（`gateway/port.rs`）

事实调查、概念研究、Word 排版以前各带一个写死的客户端，现在都经网关发预设：要 JSON 的，Anthropic、OpenAI、Meta、Gemini 照 JSON Schema 约束，Chat Completions 几家靠系统提示里的要求；读回来先抠出 JSON，再交给原来的解析和核对。输出上限照模型的最大。计划时让模型自己上网摸底（以前只有 Claude 会）不做了。旧流程设置里的「单价覆盖」不再管模型的价（只在「模型预设」填），搜索的单价照旧。拿掉了排版的 Claude 客户端、事实调查的 OpenAI 兼容客户端。

### 设置（`src/settings/`）

「模型与费用」分成三页：**API 接口**（只管密钥）、**模型预设**（模型 → 预设 → 用在哪，每一行只露「改」、原地展开）、**用量与费用**（月上限、一回最多几轮、最近几笔）。技能页里事实调查、概念研究、排版的模型那一行改成「用的预设 · 去「模型预设」换」。输入框下面的两层选框换成一层的预设下拉（方案 `pith` 的 Select，每一项下面写模型、想多深、价和说明）。设置从八页变十页（方案 `pith` 的 `DESIGN.md` 还写八页，下次在 Atelier 改）。

## 推荐的模型和预设（2026-12-01 对着官方文档查，出处在下面）

| 预设 | 模型（接口里的名字） | 接口 | 最大入 / 出 | 价（每百万：入 / 出 / 缓存读） | 思考 |
| --- | --- | --- | --- | --- | --- |
| 日常 · Flash Max | DeepSeek V4.1 Flash（`deepseek-flash`，现在是 V4.1-Flash-1017） | DeepSeek | 1M / 384K | ¥2 / ¥8 / ¥0.04（高峰；闲时半价，照高峰记） | 能关，max |
| 轻快 · Ember | Muse Ember（`muse-ember-1.0`） | Meta | 1M / 512K | $0.10 / $0.50 / $0.004；超过 20 万 $0.30 / $1.50 | 关不掉，low |
| 英文 · Terra | GPT-6.1 Terra | OpenAI | 922K / 128K | $1 / $5 / $0.05；超过 27.2 万 $2 / $7.5 | 能关，medium |
| 研究主力 · Qwen4-Max | Qwen4-Max（`qwen4-max`） | 阿里云（北京） | 984K / 128K | ¥10 / ¥30 / ¥0.5（缓存读的价官网只在控制台，按国际站「九成五折扣」估的） | 能关，high |
| 长文阅读 · Step-5 | Step-5（`step-5`） | 阶跃 | 1M / 64K | ¥7 / ¥20 / ¥0.7 | 关不掉，medium |
| 长文献比对 · Hydrogen | Gemini 4 Hydrogen | Gemini | 1M / 64K | $1.5 / $7.5 / $0.075，没有长文加价 | 关不掉，high |
| 英文研究 · Neon | Gemini 4 Neon | Gemini | 1M / 64K | $3 / $15 / $0.15（没有免费层） | 关不掉，high |
| 深查 · Fable | Claude Fable 5.2 | Anthropic | 1M / 128K | $8 / $40 / $0.20 | 关不掉，high |
| 快读 · Haiku | Claude Haiku 5.5 | Anthropic | 1M / 128K | $0.10 / $0.50 / $0.01；超过 10 万五倍 | 能关，high |
| 长书 · Kimi | Kimi K3.1 Pro（`kimi-k3.1-pro`） | Kimi（中国站） | 1M / 256K（官方能到 1M，先填 256K，免得最坏情况估太大） | ¥13 / ¥68 / ¥1.3 | 关不掉，high |

联网查到、和站主说法对照的（AA = Artificial Analysis，Intelligence Index v5、AA-Omniscience 的幻觉率）：Hydrogen AA 54、幻觉率 8.5%（七个里最低）属实；Qwen4-Max 缓存读 $0.075 对 $1.50（国际站）就是九成五折扣，属实；Step-5 幻觉率 36.1%、高于 Qwen4-Max 的 28.4%，「低幻觉」不成立（说明照数据写了）；Neon AA 62，比「Qwen 的英文平替」强；DeepSeek Flash 闭卷幻觉率 64%，有出处时没问题。

出处：各家官方文档（dev.meta.ai/docs、developers.openai.com/api/docs/models/gpt-6.1-terra、api-docs.deepseek.com/zh-cn/quick_start/pricing、help.aliyun.com/zh/model-studio/qwen4-max、platform.stepfun.com/docs/zh/guides/pricing/details、aistudio.google.com/docs/pricing、platform.claude.com/docs/en/about-claude/pricing、platform.kimi.com/docs/pricing/chat）；artificialanalysis.ai 的 leaderboards / omniscience 页。调研时没进候选的：GPT-6.2 Sol、Claude Sonnet 5.5、Inkling 2 Small、Qwen3.8-Flash、GLM-5.3-Flash（站主没选）；Gemini 4 Carbon、Argon 12-01 起翻倍、被 Hydrogen、Neon 盖过。

## engine-core

engine-core 最新是 v0.5.1（本机和 GitHub 一样），1.3.3 已经经 engine-pdf v1.0.3、engine-web v0.6.1、engine-txt v0.4.1 钉上，`Cargo.lock` 里只有这一版；v0.5.1 只修了 find，接口没变，Pith 不用改。

## 真实验收（`gateway::tests::live_presets`、`web::native::tests::live_native_search`，默认忽略）

见 `HANDOFF.md`「1.3.4」：每个有密钥的接口走一回工具调用来回（调 add、交回结果、再答 42）和一次 JSON。

## 没做的

- Meta、阶跃、Kimi 没有密钥，只有本机假服务的测试，没在真接口上跑过（`HANDOFF.md`「等你」）。
- Gemini 的长输出（long decode）照旧没接；Neon 没有免费层，站主的 Google 项目没开计费就用不了。
- 阿里云显式缓存没用（只靠隐式缓存）；DeepSeek 闲时半价照高峰记。
