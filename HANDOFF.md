# HANDOFF — 交接记录

> 每轮开发结束更新（`CLAUDE.md` 规则 1）。只写当前状态：做过什么看 `ROADMAP.md`「做完的」和 git，留下的规矩在 `docs/decisions/`，现在怎么做的在 `docs/architecture.md`。

## 现在（2026-12-18）

**3.4.3（补丁版）做完了。** 导图库、五件联网工具、一轮界面修整，外加 Atelier 文档里留着的三处 Pith 的事。agent-engine 没动（钉 `v1.5.1`）；Atelier 的方案 `pith` 发了 1.14.0 并同步进来。

## 这一版做了什么

**导图库**（`src/tmap/MapLibrary.tsx`、`library.ts`、`source.ts`、`MapScreen.tsx`、`src-tauri/src/maps/mod.rs`）

- 点顶栏的思维导图先到导图库（上次开着哪张就直接回那张）：一行一张，图名、改动时间；几张画布的图下面列出各画布。悬停一行出三个图标：左边留白里的把手拖着换顺序（Alt+↑↓ 也行），铅笔改名（F2；回车、失焦存，Esc 取消），废纸篓删掉（进废纸篓，不问）。右上「新建」「导入 .xmind」；一张都没有时页中间是八种结构。
- 导图页左上角：返回（存好再回库）、AI、挂的原文书签、挂原文的「+」。下拉框、双击改名、空白处右键里的新建、导入、改名都拿掉了。右上只留格式栏按钮。
- 顺序是你定的「手动拖动」：存在设置表 `maps.order`（新命令 `maps_order_set`）；没拖过时按改动时间，新建、导入、别家 Agent 建的排最前。

**五件联网工具给 Pith**（`src-tauri/src/web/papers.rs`、`site.rs`、`pith_tools/web.rs`、五份 `specs/pith_web_*.json`）

- 原因：引擎的 `web_paper`、`web_citations`、`web_paper_pdf` 是计费工具，原来和 Mathpix 以外的付费工具一起被锁成「付费不给」，是漏接；`web_crawl`、`web_map` 顺着「Pith 不用 Tavily」锁着，Pith 自己没有对应的工具。
- 现在都包成 Pith 自己的：`pith_web_paper`（取论文信息）、`pith_web_citations`（查引用关系）、`pith_web_paper_pdf`（取论文全文，PDF 原件进 `Sources/Web/`、按页给 `[W..]`）、`pith_web_crawl`（爬网站，每页存快照、给编号）、`pith_web_map`（列网址）。和 `pith_web_search` 同一套：引擎报价、过月上限和花钱门槛（一次超 $3 或近 24 小时超 $20 才问）、记进用量的「联网」。
- **Tavily**（你定的）：只有爬网站、列网址用，密钥在 设置 › 模型 › API 接口 最下面一组；`web_tavily` 搜索照旧不给 Pith。价钱按引擎报的：爬 10 页约 $0.024，列 50 个网址约 $0.04。
- 引擎工具页这五件的 Pith 列画小箭头（让给 Pith 工具）；Pith 工具页「联网」组现在 8 件，外部各家对六件计费的默认关。导图小窗、阅读器侧栏的工具没加。

**界面修整**（你截图里的五处，连同排查出来的同类）

- 图标外框：脉的调节栏按钮、导图页的按钮去掉底和描边，和旁边的标题、分段切换对到同一条中线。别处没有再带框的图标按钮。
- 「PDF 上限」的小 i 和字对齐（`.info-tip` 所在的标签改成行内 flex 居中）。
- 设置 › Agent：每回轮数一直是输入框；「怎么做事」标题和「改」去掉，提示词是一个跟着内容长高的大输入框，停手 0.8 秒自己存，离开、退出前也存。
- 同类的「显示值 + 改」一并改成一直是输入框：设置 › 用量的月上限、模型预设的汇率。
- 空白导图的「初始化」按钮跟着中心主题走（原来钉在画布中间，放大、挪动后会压在主题上；真窗口里看到的）。
- 导图改字：编辑时不再显示主题的选中框和调宽把手；字发糊是编辑层整个用 `transform: scale` 放大（WebKit 按 1 倍画好再拉大），改成只给文字用 `zoom`、框的大小照比例算（`src/vendor/simple-mind-map/src/plugins/RichText.js`，记在它的 `PITH.md`）。

**Atelier 文档里记着的三处**（你在 ASK 里勾的）

- 待批清单：Pith 已不用的 Tile、Effect、GlyphPick、Flow 四个组件（原设置 › 插件页的）退回并从方案拿掉；还在用的（`stage-grow`、palette-lake、1.1.0 起的控件、两层选框 `Pick`）照旧待批。
- `DESIGN.md`「待确认」四条照 Pith 现在的做法定了写进正文，这一节删掉：中文不打包用系统字体；App 图标两套配色共用一个；顶栏悬停每次都演、不记冷却；不设危险色，删除和报错借第二色。「在 Pith 里怎么接」变成第 8 节，`CLAUDE.md` 规则 9 等引用跟着改了。
- 方案没同步：发了 `pith-v1.14.0` 并同步进 `src/vendor/pith/`（原来停在 1.13.1）。
- 顺带的一处看得见的变化：Tile 带的小卡 `.pith-chip` 原来盖住了输入框里同名的小记号（技能、@ 的对话），拿掉后输入框的记号回到方案里 Composer 的样子（小一号的胶囊）。

**文档**：`requirements.md`、`architecture.md`、`decisions/map.md`（导图库的顺序）、`engine.md`、`kb-chat.md`、`agent.md`（联网八件、Tavily）、`product.md`（一直是输入框、图标按钮不带框）、`ROADMAP.md`（现在、验收清单两行）。

## 自己定了什么

- 导图库的行不显示根主题、不画缩略图，只有图名和时间；把手挂在左边留白里，图名和页标题左缘对齐。
- 删导图不问：是进废纸篓，找得回（规则 0）。
- 导入 .xmind 后留在库里（原来自动打开第一张），新图排最前。
- 导图页不再显示当前图名（你说去掉下拉框）；要看名字回库。
- 论文三件、爬站、列网址不逐次确认，照 Pith 现有的花钱门槛；外部各家默认关。
- 爬站存的是 Tavily 交回的 Markdown（可能截短，标题后标「截取」），要完整页让模型用 `pith_web_fetch` 重取。
- 右下角「看全 − +」的描边没动：它们是带字的按钮组，不是浮着的图标。
- 模型预设每行的「改」（展开一整块编辑区）、API 接口密钥行的「换」没动：不是「一个值 + 改」。
- 两处测试的阈值跟着工具清单变长放宽了（`tests_delegate` 的月上限、`tests_plan` 的清理次数），行为没变。
- Atelier 方案版本取 1.14.0（拿掉组件算小版本）；顶栏悬停「不记冷却」是照 Pith 现在的实现定的，你觉得该有冷却再说。

## 测试

2026-12-18，提交前跑的：

- `ENGINE_BIN=$HOME/.local/bin/engine pnpm check`：通过。tsc 0 错；前端测试 207 过；Rust 主包 1052 过、0 败、30 条 ignore；pith-word 26 + 18 过；Word 加载项 29 过。
- `cargo clippy --workspace --all-targets -- -D warnings`：0 警告。
- 新加的测试：`web::tests_search`（论文信息、引用、PDF、爬站、列网址各走一遍模拟服务，记账、编号、快照）、`pith_tools::tests`（五件工具的清单和外部默认关）、`engines`（`PITH_OWNED` 九件）、`maps::tests`（顺序的存取、改名跟着改、删掉的清掉）、`src/tmap/library.test.ts`（合并顺序、挪动）、`mockHandbook.test.ts`（联网八件）。
- **真窗口**（调试版 `.app` + 测试数据目录，WebKit）：导图库空库的八种结构 → 新建 → 中心主题直接进改字、能打字、回车提交 → 放大到约 2.6 倍后双击改字：字清晰、位置不动、没有选中框。测完调试版删了。
- `?mock` 预览（亮、暗）：导图库（悬停三个图标、改名、拖动排序、返回）、导图页左上角四个按钮、脉的调节栏按钮、设置 › 文献库的小 i、设置 › Agent 的轮数和提示词输入框（停手自己存）、用量的月上限、模型预设的汇率、API 接口的 Tavily 行、Pith 工具页联网八件、引擎工具页的小箭头；同步方案后看了输入框的技能、@ 小记号。
- Atelier：`VA_BROWSER_CHANNEL=chrome npm run all` 全过（通过 1925、失败 0；画布和生成器一致）；`dw check pith-explore` 六张板通过。
- **没做的**：五件联网工具没用真密钥真跑（Tavily 密钥你还没填；模拟服务照引擎的真实返回格式写的）；真窗口里没试拖动排序和导入 .xmind（`?mock` 里试过）。这两条在 `ROADMAP.md`「用户验收清单」的「3.4.3 导图库」「3.4.3 联网」两行。

## 已知的、没做的

照旧写在各主题决策文档「没做的、已知的」里。这一版新留下的：

- 导图小窗、阅读器侧栏没有这五件联网工具（它们的工具单子是各自挑的）。
- 爬网站交回的页是 Tavily 抽好的正文，长页会截短；`pith_web_fetch` 用块编号只能读到存下的那部分，要全文得按网址重取。
- 导图库只在导图页里；顶栏、⌘K 没有「按名字直接开某张导图」的入口。

## 子代理和花费

- **Codex Sol High（`gpt-6.2-sol`，`model_reasoning_effort=high`）**两包，并行：五件联网工具（后端、清单、设置页、文档）、导图库（前后端、文档）。用的是 Codex 订阅额度，没有按量花费；AGY、Claude 子代理没用。
  - 效果：两包都照简报做完、没越界、没 commit。Codex 的沙箱跑不了 `tsc` 和要绑本机端口的测试，这两样我在外面补跑：改出两处跟着工具清单变长的测试阈值、一处模拟数据的工具数断言。导图库的行对齐（图名对齐页标题、把手挂到留白里）是我截图后重排的。
- 界面修整、导图改字发糊、真窗口验收、Atelier 的三处我自己做。Astra / Carbon 没用（没有要先问的那一档活）。
- 真实验收花费：$0（没有真调模型和付费接口）。

## 等你

1. **推**（先 Atelier，再 Pith）：
   - Atelier `main` 一笔 `198119e v1.0.7: pith 1.14.0 drops plugin page components, settles open items`，和 tag `pith-v1.14.0`。
   - Pith `main` 这一轮的两笔（见下）。
2. **打开一次正式版**（3.4.3 已装）：第一次读密钥要你输登录密码点「始终允许」。照 `ROADMAP.md`「用户验收清单」的「3.4.3 导图库」「3.4.3 联网」两行看。
3. **Tavily 密钥**：要用爬网站、列网址就在 设置 › 模型 › API 接口 最下面填；不填这两件会说缺密钥，别的不受影响。
4. Atelier 里还待批的（bench `http://127.0.0.1:4321/#/ds/pith`）：`stage-grow`、palette-lake 1.2.0、1.1.0 起的控件、两层选框 `Pick`。
5. 上一轮留下的照旧：Parallel、百度千帆、OpenAlex 三把密钥没填；「模型预设 › 用在哪」的「导图」「阅读」两格空着；Pomelo 要跟着引擎 1.5.1 改。

这一轮的提交（Pith）：

- `v3.4.3: map library, five more web tools for Pith, icon and field cleanup, scheme 1.14.0`
- `v3.4.3: handoff`

## 下一轮

`ROADMAP.md`「接下来」排着 WonderLab、学术研究、「写作」，做哪个、先做哪个等你定；开工前照规则 2 先问这次是哪种程度。
