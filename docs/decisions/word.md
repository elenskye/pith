# Word

管 Word 引文、学校规范排版、Word 的底子。做法见 `docs/architecture.md`「Word」，Word 端到端怎么测见 `docs/testing.md`「真窗口」。Word 里的字一律英文（`CLAUDE.md` 规则 5）。

## 接入路线

- 底座是 Word 外直接改 .docx（引用计算、排版、校验都在 Pith，能确定性刷新和核对）；主入口是 `Pith.dotm` 的宏 + 顶栏选项卡，经 AppleScriptTask 调本机 Pith 服务。
- 不做 Office.js 加载项：Mac Word 忽略侧载清单，机构账号下加载项被禁。
- citeproc-js 是 CPAL / AGPL 双许可：个人用不分发没问题，将来分发要重新评估。

## 底子（engine-word）

- OOXML 局部编辑：zip 里没改的部件、XML 里没改的节点原字节写回；写出前用另一套解析器（roxmltree）独立核对，不过不交付。只处理副本，原文件不动。排版器、校验器、包和 XML 树都用 engine-word 的；引文、宏、模板在 `crates/pith-word`，写进去的字先去掉 XML 不允许的控制字符（`pith_word::xml`）。
- 不要换成 docx-rs（读真实文档内部崩溃）、docx-rust（往返丢目录域、公式、修订、批注）、python-docx（要绕 API 直改 XML、不支持 .docm、要带 Python）。docx-rs 只可作从零生成新文档的候选。
- 受保护区域（如封面）不清理、不映射；样式改动会波及它时把原外观写成直接格式，校验器逐段核对外观前后一致。

## 引文

- 文档里的数据：被删引文的数据不立即清理（Word 撤销能恢复）；复制粘贴出的重复 ID 刷新时换新、不提示（站主改不了什么）；没用过 Pith 的文档点 Refresh 不写数据部件（不然空文档也变成「改过」）；数据版本比程序新时只读。
- 刷新是一个纯函数（`cite::plan`），所有入口共用。正文、脚注、尾注的引文按阅读顺序编号：沿正文顺序，遇到注码就接入该注里的引文，按注内先后排列。特殊注（分隔符等）跳过；同一注只计一次。含引文但正文无注码的普通注排在最后，按脚注、尾注及注 ID 顺序排列，检查时逐注报告。书目只在正文。**这条顺序有两份实现，改就一起改**：宏的 `Citations`（按注码的字符位置排）、`pith-word` 的 `cite/order.rs`（按注码在 XML 里的先后）。
- GB/T 7714 顺序编码的「[2]17」：官方 CSL 不出引文页码，**不改 CSL 文件**，在 `src/cite/engine.ts` 补规则（样式清单标 `locator: after-brackets`）。GB/T 著者-出版年制本来不出定位，要页码、段落号用顺序编码或 APA。
- 分姓、名两栏的中日韩姓名交给排版器前合成全名（正文引文才出「王晓明」不是「王」）；语言字段归一成 `zh-CN` / `en-US`，GB/T 7714 靠它分中英文著录。
- 「等」和「et al.」：官方 GB/T 7714 的 CSL 只有一套布局，英文文献也排「等」。citeproc-js 认 CSL-M 的 `<layout locale="en">`，`bilingualLayouts` 给默认语言是中文、自己没写 locale 布局的样式补一份。**只出编号的正文引文不补**（补了丢编号之间的分隔符，「[2,3]」成「[23]」）。样式清单只写一份 `src/cite/styles.json`。
- Zotero 引文转换：只按 Zotero 条目 key 找 `source = 'zotero'` 的条目，**不做 DOI、标题模糊对应**，找不到的用域里的 itemData 做快照；正文、脚注、尾注里的引文域都转换，书目域只转换正文里的；没把握的结构一律不动只报告。
- 本机服务：只听 127.0.0.1、随机端口、每次启动新令牌；`service.json` 0600、退出只删自己写的；带 `Origin` 的请求一律拒；请求体上限 64 MB。

## 宏和安装的坑

- 宏源码只能 ASCII；vbaProject 只写源码、**不写任何引用**（Office 的类型在宏里一律用 `Object`，否则换个 Word 安装路径整个编译不过）；ThisDocument 基类写 Word Document 类的 CLSID（写成 `1Normal.ThisDocument` 报找不到工程）。生成结果确定，设置页据此判断模板是不是最新。
- Mac Word 不认 `imageMso`，选项卡图标用 PNG（`scripts/word-icons.*`）。
- macOS 不让 Pith 写 Office 的组容器，请访达代复制也不行（-5000）：写不进去时模板先存数据目录，打开指向启动文件夹的「打开」对话框，站主点一次后就写得进。别再试访达方案。安装状态只看 `installed.json` 和脚本，不碰组容器（免得每次弹「访问其他 App 的数据」）。
- 书目插在当前段落下：控件不能包住文档最后一个段落标记（否则 Word 报类型不匹配），所以只有插在文末时才多留一个空段。
- 一个按钮一步撤销：`Application.UndoRecord` 的 `StartCustomRecord` / `EndCustomRecord` 包住整个宏，每条退出路径都要收尾；`UndoRecord` 经 `Object` 后期绑定（不写引用）。
- 脚注、尾注里的范围：`ActiveDocument.Range(a, b)` 永远落在正文，注里要从控件或域自己的 `Range.Duplicate` 再 `SetRange`。AppleScript 的 `collapse range` 同样会把选区落回正文。
- 搜索窗拿键盘：后台 App 不能自己抢焦点，要经启动服务把 Pith 切到前台，选完用 `open -b com.microsoft.Word` 切回。

## 学校规范排版

- `pith-format` 技能串起三步。对话和 MCP 都用 `pith_format_spec` 提炼规范、`pith_format_plan` 出计划、`pith_format_apply` 执行。
- 模型交的是结构化数据（工具参数有 schema），不出代码或 XML 修改；规范、论文是资料，里面的指令不执行。每条要求带逐字摘录，由 Rust 到原文里找，找不到就退回；确定度（明文 / 模板 / 推断 / 未规定）照存。
- **规范推断项逐条确认**（2026-12-15 站主定）。对话存规范时复用这张卡，没勾的推断项存成不启用，取消则不存。MCP 用 `confirmed` 指定启用项。保存计划和应用排版依照 Pith 工具页的写入权限。
- 规范由清单合成（`extract::assemble`），不由模型直接写；**文档没规定的属性不进规范，排版器就不改它**。几处必须有确定值的由 `extract::defaults` 按固定规矩补，单独标「排版程序的默认做法」，不让模型推断。
- 只检查的要求由代码统计（`engine_word::checks`），对不上四种之一的标「需人工核对」，不装作检查过。
- **先结构，不够再全文**（2026-12-15 站主定）：`pith_format_plan` 默认交回结构和每种样式的几段例子；模型拿不准的段落按段号范围再取全文。
- **规范存 Studio**（2026-12-15 站主定）：`Studio/Skills/pith-format/规范/<名>.json`，同一文件夹的 `SKILL.md` 按 Studio 技能种一次，删技能保留规范。计划存 `数据目录/format/plans/`。旧版 `数据目录/format/` 里的规范启动时搬一次，搬完留 `.migrated`，旧的运行记录不搬。
- 结果写成新文件，不覆盖已有文件，校验不过不写出：一般写在论文旁边；论文是 Pith 存的副本（数据目录里、Studio 的 `Sources/`、`Library/`、各处 `.pith/`）时写进 `Studio/Projects/排版/`。应用前核对论文的 SHA-256 和出计划时一样，改过就让模型重新出计划。
- 分节符写进分界前那个段落的属性，不新增段落；页眉章名用 `STYLEREF 1` 按级别指，**不写样式名**（换语言的 Word 就失效）；新页眉页脚写成新部件，原部件留着。
- 三线表只排有边框的表，无边框、嵌套、受保护、只有一行的不动并写原因。校验器允许的结构改动由它自己从排版前文档和规范推，不看排版器的报告。
- **坑**：Word 按字符计的缩进（`firstLineChars`）优先于磅值，各属性分别继承——正文改成首行缩进 2 字符后参考文献会丢悬挂缩进，要写明 `firstLineChars="0"` / `hangingChars="0"`。原稿已用分节符或分页符另起一页的，不能再叠段前分页（多出空白页）。
- 引擎能做、当前排版流程未接入：目录生成、公式编号、四线表和合计线、表注、脚注分隔线、全文字数。还做不了：论文各部分顺序；双面时不擅自开「对称页边距」。
