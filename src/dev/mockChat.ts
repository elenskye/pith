// 仅开发用：对话、角色、知识库的假后端（?mock）。内容照 Explore R1（visual-atelier canvases/pith-explore/src/content.mjs）：
// 四个知识库、十种记录、读《国富论》那段对话。规则在 Rust（src-tauri/src/chat/、src-tauri/src/kb/），这里只大致模仿：
// 一份材料能进几个库；《国富论》切成段落块（三章、带段落号和页码、中译对照）；回答在知识库里找、引用编号点开是那一段。
import { emit } from "@tauri-apps/api/event";
import { KINDS, createProject, inbox, onRemoved, projects, tasks } from "./mockProject";
import { DAILY, addProjectSkill, handbook, handbookHandlers, pluginsOff, setRolesSource, skillFiles } from "./mockHandbook";
import { hasPreset, presetWindow } from "./mockModel";
import { latestDoc, reportOfChat, reportV1, reportV2, reportV3, SAMPLE_REPORT, writeReport } from "./mockReport";
import { firstSentences, stripRefs } from "@/report/text";
import type { AskAnswer, AskCard, ChangeAnswer, ChangeItem, ChatChange, PermLevel, PermRow, BackgroundInfo, Prompt, Chat, ChatBgTask, ChatBoardItem, TaskView, ChatPlanItem, ChatRef, ChatBody, ChatCite, ChatContext, ChatLive, ChatMessage, ChatStep, ChatSummary, SourceGroup, KbFolder, KbFolderScan, KbImported, KbPassage, KbUnit, KnowledgeBase, Material, MaterialKind, Role } from "@/shared/ipc";

type Args = Record<string, unknown>;
const now = () => new Date().toISOString();
const ago = (days: number) => new Date(Date.now() - days * 86400000).toISOString();
let seq = 100;
const uid = (p: string) => `${p}${++seq}`;


const roles: Role[] = [
  { uid: "pith", name: "Picky", mark: "P", line: "挑剔、追出处 · 默认", prompt: "你是 Picky，站主的研究助手，挑剔、追出处。先给结论，再给依据：每个判断都要有出处编号，找不到出处就直说没找到，不编、不凑；站主说得不对、证据不够，直接指出来，不顺着说。该用哪个技能自己挑。", model: "daily", avatar: "picky", builtin: true, edited: false },
  { uid: "companion", name: "伴读", mark: "伴", line: "读一本书的时候", prompt: "你陪站主读书：讲清一个概念的来龙去脉，反过来问他，帮他整理摘抄、做概念卡。不急着替他下结论。", model: "kimi", avatar: "companion", builtin: true, edited: false },
  { uid: "reviewer", name: "审稿人", mark: "审", line: "专挑刺", prompt: "你是站主的审稿人。先找这个判断最弱的地方，再找反例和后世的批评；有出处就给编号。", model: "terra", avatar: "reviewer", builtin: true, edited: false },
  { uid: "editor", name: "编辑", mark: "编", line: "写论文的时候", prompt: "你是站主的编辑：守学校的规范和引文格式，润色时保留他的语气；改 Word 之前先把修订给他看。", model: "daily", avatar: "editor", builtin: true, edited: false },
  { uid: "coding", name: "编码", mark: "码", line: "写代码、脚本的时候", prompt: "你是站主的编码助手，在项目的文件夹里写代码、算法和脚本。先读项目的 CLAUDE.md 和要改的文件，再动手；改完自己跑检查和测试，跑过了才说做好了。活大就分给几个「工」，改完派一个「审」挑毛病，再照项目的规矩自己 git add、git commit。", model: "qwen", avatar: "coding", builtin: true, edited: false },
];
setRolesSource(() => roles);

const kbs: (Omit<KnowledgeBase, "count">)[] = [
  { uid: "kb-thesis", name: "毕业论文", note: "政治效能感：概念、量表、测量", createdAt: ago(40) },
  { uid: "kb-wn", name: "读《国富论》", note: "斯密 1776，中英对齐。全文、摘抄、笔记，和对话里长出来的东西", createdAt: ago(30) },
  { uid: "kb-gh", name: "读《全球通史》", note: "Stavrianos，在读第一编", createdAt: ago(20) },
  { uid: "kb-misc", name: "随手存", note: "网页和对话里的好回答", createdAt: ago(50) },
];

const m = (kb: string, kind: MaterialKind, title: string, sub: string, body: string, stage: number, days: number, src: Partial<Material> = {}): Material => ({
  uid: uid("m"), kb, kbs: kb ? [kb] : [], kind, title, sub, body, stage, sourceKind: null, sourceRef: null, conversation: null, createdAt: ago(days + 3), tendedAt: ago(days), passages: body ? 1 : 0, ...src,
});

const materials: Material[] = [
  m("kb-thesis", "full", "The Voter Decides", "Campbell 等 1954 · 第 11 章", "第 11 章把「政治效能感」定义成一种感觉：个人的政治行动对政治过程有影响，或者能有影响。", 2, 38),
  m("kb-thesis", "full", "Measuring Internal Political Efficacy", "Niemi, Craig & Mattei 1991 · APSR", "用 1988 年全国选举研究的数据，检验内在效能感的几道题。", 2, 36),
  m("kb-thesis", "excerpt", "量表的题目怎么分内外", "我的摘抄 · 12 条", "内在效能：觉得自己懂、能参与；外在效能：觉得政府会回应。", 1, 22),
  m("kb-thesis", "note", "第 2 章的结构", "我的笔记", "先讲概念的来历，再讲两种测量，最后讲中国的数据。", 0, 6),
  m("kb-wn", "full", "The Wealth of Nations", "Smith 1776 · 中英对齐，带段落号", "As it is the power of exchanging that gives occasion to the division of labour, so the extent of this division must always be limited by the extent of that power…", 2, 26, { sourceKind: "concept_text", sourceRef: "T-en" }),
  m("kb-wn", "full", "The Division of Labor is Limited by the Extent of the Market", "Stigler 1951 · JPE 59(3)", "把斯密的定理用到行业的一生：纵向一体化先降后升。", 2, 23),
  m("kb-wn", "excerpt", "Stigler 1951 的摘抄", "我的摘抄 · 8 条", "行业年轻时，企业什么都自己做；行业长大，专门的环节分出去；行业衰退，又收回来自己做。", 1, 21),
  m("kb-wn", "note", "分工、市场和城市", "我的笔记", "为什么搬运工只在大城市里有活干（I.iii.2）。小镇养不起只干一件事的人。", 0, 13),
  m("kb-wn", "web", "Adam Smith’s Moral and Political Philosophy", "plato.stanford.edu", "斯坦福哲学百科里讲斯密的那一条。", 1, 17),
  m("kb-wn", "concept", "看不见的手", "概念卡 · 2 处原文", "只在 IV.ii.9 出现过一次，后人讲得比斯密多。", 1, 10),
  // 1.3.0 第 3 期：种进来的本机文件（kb_files 1、2，块带引擎给的位置）
  m("kb-wn", "file", "读书报告：分工与市场", "Word · 读书报告：分工与市场.docx", "", 0, 7, { sourceKind: "file", sourceRef: "1" }),
  m("kb-wn", "file", "斯密与市场：一节公开课", "字幕 · smith-lecture.srt", "", 1, 5, { sourceKind: "file", sourceRef: "2" }),
  // 2.0.0 第 4 期：Claude Code 交回的报告（带段落编号，面板里点得开）
  m("kb-wn", "file", "REPORT：分工的三条证据", "Markdown · REPORT.md", "", 0, 1, { sourceKind: "file", sourceRef: "5" }),
  // 1.3.0 第 4 期：图片（卡片上是那张图，识别出的字成块）
  m("kb-wn", "image", "白板：分工的三个原因", "图片 · 白板.heic", "", 0, 3, { sourceKind: "file", sourceRef: "3", picture: 1 }),
  // 1.3.0 第 5 期：种进来的本机 PDF（只看，能导入文献库）、网页文献页（能导入文献库）
  m("kb-wn", "full", "Market Extent and the Division of Labor", "PDF · market-extent.pdf", "", 1, 2, { sourceKind: "file", sourceRef: "4", toLibrary: "pdf" }),
  // 2.0.3：种进来的表格（按表、按行切，块是带表头的 Markdown 表格）
  m("kb-wn", "file", "岗位与薪资", "表格 · 岗位与薪资.xlsx", "", 0, 1, { sourceKind: "file", sourceRef: "6" }),
  m("kb-wn", "web", "Trust and Turnout", "example.org · 取于 2026-11-28", "We show that trust in local government raises turnout among young voters.", 0, 2, { sourceKind: "web_page", sourceRef: "77", url: "https://example.org/trust", passages: 3, toLibrary: "paper" }),
  m("kb-wn", "scan", "第一卷扉页", "1776 年初版影印本 · 已识别文字", "AN INQUIRY INTO THE NATURE AND CAUSES OF THE WEALTH OF NATIONS. IN TWO VOLUMES. VOL. I.", 1, 16),
  m("kb-wn", "report", "斯密怎么评价东印度公司", "事实调查 · 3 条证据", "批评它的垄断：IV.vii 讲殖民地，V.i.e 讲股份公司。", 1, 14),
  m("kb-wn", "wonder", "别针工厂：分工让产量翻几倍", "能拖动的图解 · 三幕", "十个人分十八道工序，一天四万八千枚（I.i.3）。拖动人数，看产量怎么变。", 0, 9),
  m("kb-wn", "answer", "为什么搬运工只在大城市有活干", "伴读 · 2 处原文", "小村子里交换的机会太少，一个人没法只靠搬运过活（I.iii.2）。", 1, 12),
  m("kb-gh", "full", "A Global History", "Stavrianos · 中译本", "第一编：人类在史前的世界。", 1, 15),
  m("kb-gh", "excerpt", "四大古文明的地理条件", "我的摘抄 · 5 条", "大河流域，土地肥，也要治水。", 0, 9),
  m("kb-gh", "answer", "越丰裕越好吗", "伴读", "太丰裕的地方反而不急着组织起来。", 0, 8),
  m("kb-misc", "web", "What is a digital garden", "网页", "笔记不是写完就发，是一直照料着长。", 1, 24),
  m("kb-misc", "answer", "引文格式：APA 第 7 版", "编辑", "学校规范和 APA 第 7 版不一样的三处。", 2, 31),
  m("kb-misc", "web", "Zotero 的八种标注颜色", "网页", "黄、红、绿、蓝、紫、品红、橙、灰。", 0, 4),
  // 2.0.0 第 16 期：调查报告（没有对话的那份，点开是报告页；mockReport 的 SAMPLE_REPORT）
  m("kb-misc", "report", "青年失业率怎么算", "调查 · 第 3 版", "现在公布的 16–24 岁失业率不含在校生，和 2023 年 6 月以前的 21.3% 不是一个数。", 1, 5, { sourceKind: "report", sourceRef: SAMPLE_REPORT }),
];

const Q = "斯密为什么说分工受市场范围限制？";
const wnFull = materials.find((x) => x.title === "The Wealth of Nations")!;
const stigler = materials.find((x) => x.title === "Stigler 1951 的摘抄")!;
// 两份材料都在「读《国富论》」和「毕业论文」里（一份材料能进几个库）
stigler.kbs.push("kb-thesis");

// 《国富论》的段落块：三章、带段落号和页码；中译对照（合成的，大意）
let pid = 5000;
type Para = KbPassage & { zh: string };
const para = (unitKey: string, unitLabel: string, n: number, page: string, text: string, zh: string): Para => ({ id: ++pid, seq: pid - 5001, role: "body", key: `${unitKey}.${n}`, unitKey, unitLabel, page, text, zh, attachment: null, pdfPage: null, anchor: null, loc: "" });
const head = (unitKey: string, unitLabel: string): Para => ({ id: ++pid, seq: pid - 5001, role: "heading", key: "", unitKey, unitLabel, page: null, text: unitLabel, zh: "", attachment: null, pdfPage: null, anchor: null, loc: "" });
const book: Para[] = [
  head("I.i", "Of the Division of Labour"),
  para("I.i", "Of the Division of Labour", 1, "109", "The greatest improvement in the productive powers of labour, and the greater part of the skill, dexterity, and judgment with which it is any where directed, or applied, seem to have been the effects of the division of labour.", "劳动生产力最大的改进，以及劳动在任何地方运用时的技能、熟练和判断力的大部分，似乎都是分工的结果。"),
  para("I.i", "Of the Division of Labour", 3, "110", "To take an example, therefore, from a very trifling manufacture; but one in which the division of labour has been very often taken notice of, the trade of the pin-maker… ten persons, therefore, could make among them upwards of forty-eight thousand pins in a day.", "举一个很小的制造业做例子，而它的分工常常引人注意，那就是扣针制造业……十个人每天就能做四万八千多枚针。"),
  para("I.i", "Of the Division of Labour", 5, "112", "This great increase of the quantity of work which, in consequence of the division of labour, the same number of people are capable of performing, is owing to three different circumstances.", "由于分工，同样数量的人能完成的工作量大大增加，这归于三种不同的情况。"),
  head("I.ii", "Of the Principle which gives occasion to the Division of Labour"),
  para("I.ii", "Of the Principle which gives occasion to the Division of Labour", 1, "117", "This division of labour… is the necessary, though very slow and gradual consequence of a certain propensity in human nature… the propensity to truck, barter, and exchange one thing for another.", "这种分工……是人性中某种倾向的必然结果，虽然很缓慢、逐渐地发生……即互通有无、物物交换、以物易物的倾向。"),
  para("I.ii", "Of the Principle which gives occasion to the Division of Labour", 2, "118", "It is not from the benevolence of the butcher, the brewer, or the baker, that we expect our dinner, but from their regard to their own interest.", "我们期望的晚餐，不是来自屠户、酿酒师或面包师的恩惠，而是来自他们对自身利益的关注。"),
  head("I.iii", "That the Division of Labour is limited by the Extent of the Market"),
  para("I.iii", "That the Division of Labour is limited by the Extent of the Market", 1, "121", "As it is the power of exchanging that gives occasion to the division of labour, so the extent of this division must always be limited by the extent of that power, or, in other words, by the extent of the market.", "既然交换的能力引起分工，分工的程度就总要受交换能力大小的限制，换句话说，要受市场范围的限制。"),
  para("I.iii", "That the Division of Labour is limited by the Extent of the Market", 2, "121", "In the lone houses and very small villages which are scattered about in so desert a country as the Highlands of Scotland, every farmer must be butcher, baker and brewer for his own family.", "在苏格兰高地这样荒凉的地方，散居的孤零零的人家和很小的村落里，每个农夫都得为自己一家当屠夫、面包师和酿酒人。"),
  para("I.iii", "That the Division of Labour is limited by the Extent of the Market", 3, "122", "As by means of water-carriage a more extensive market is opened to every sort of industry than what land-carriage alone can afford it, so it is upon the sea-coast, and along the banks of navigable rivers, that industry of every kind naturally begins to subdivide and improve itself.", "水运为各种产业开辟的市场比陆运所能提供的更广，所以各种产业的分工和改良，自然最先出现在沿海和通航的河流两岸。"),
];
wnFull.passages = book.length;
wnFull.kbs.push("kb-thesis");
const byKey = (k: string) => book.find((p) => p.key === k)!;
// 1.3.0 第 3 期：本机文件的块（合成的）：Word 按小标题和段，字幕按时间点
const filePara = (id: number, seq: number, role: "body" | "heading", unitLabel: string, loc: string, text: string): KbPassage => ({ id, seq, role, key: "", unitKey: "", unitLabel, page: null, text, attachment: null, pdfPage: null, anchor: `a${id}`, loc });
const FILE_PASSAGES: Record<string, KbPassage[]> = {
  "1": [
    filePara(8001, 0, "heading", "一、分工从哪来", "〈一、分工从哪来〉", "一、分工从哪来"),
    filePara(8002, 1, "body", "一、分工从哪来", "〈一、分工从哪来〉第 1–2 段", "斯密把分工的起因放在人性里互通有无的倾向上，而不是谁的远见。这一点和后来讲分工的人很不一样。\n\n别针工厂的例子在第一章，十个人一天四万八千枚。"),
    filePara(8003, 2, "heading", "二、市场的范围", "〈二、市场的范围〉", "二、市场的范围"),
    filePara(8004, 3, "body", "二、市场的范围", "〈二、市场的范围〉第 1 段", "第三章说分工受市场范围限制：苏格兰高地的农夫只能什么都自己做；水运打开了更大的市场，所以分工先在沿海和河边出现。"),
  ],
  "3": [filePara(8201, 0, "body", "", "第 1–3 行", "分工的三个原因\n1. 熟练\n2. 省下换工的时间")],
  "6": [
    filePara(8401, 0, "heading", "岗位与薪资", "", "岗位与薪资"),
    filePara(8402, 1, "body", "岗位与薪资", "岗位与薪资 · 第 1 行", "| 行 | A |\n| --- | --- |\n| 1 | 示例招聘平台 2024 年第四季度岗位数据 |"),
    filePara(8403, 2, "body", "岗位与薪资", "岗位与薪资 · 第 3–6 行", "| 行 | A 城市 | B 季度 | C 新发布岗位数（个） | D 平均招聘月薪（元） |\n| --- | --- | --- | --- | --- |\n| 3 | 示例市 | 2024Q4 | 48200 | 8520 |\n| 4 | 示例市 | 2024Q3 | 45100 | 8390 |\n| 5（隐藏） | 样本市 | 2024Q4 | 61500 | 9140 |\n| 6 | 样本市 | 2024Q3 | 59800 | 9020 |"),
    filePara(8404, 3, "heading", "口径", "", "口径"),
    filePara(8405, 4, "body", "口径", "口径 · 第 2–3 行", "| 行 | A 字段 | B 说明 |\n| --- | --- | --- |\n| 2 | 新发布岗位数 | 当季首次发布、去重后的岗位 |\n| 3 | 平均招聘月薪 | 岗位标的月薪区间取中值后平均 |"),
  ],
  "5": [
    filePara(8301, 0, "heading", "分工的三条证据", "〈分工的三条证据〉", "分工的三条证据"),
    filePara(8302, 1, "body", "分工的三条证据", "〈分工的三条证据〉第 1 段", "扣针工场：十个人一天四万八千多枚 [P5003]。产量的增加归于三种情况 [P5004]。"),
    filePara(8303, 2, "body", "分工的三条证据", "〈分工的三条证据〉第 2 段", "分工受市场范围限制，苏格兰高地的农夫什么都得自己做 [P5009, P5010]。这一段在知识库里找不到：[P99999]。"),
  ],
  // 本机 PDF：块带物理页码（没有附件号），点页码在阅读器里只看
  "4": [
    { ...filePara(8401, 0, "body", "", "", "Political efficacy is the feeling that individual political action does have an impact."), page: "1", pdfPage: 2, anchor: null },
    { ...filePara(8402, 1, "body", "", "", "Scholars distinguish internal efficacy, the belief that one can understand politics, from external efficacy."), page: "2", pdfPage: 3, anchor: null },
  ],
  "2": [
    filePara(8101, 0, "body", "", "00:00:04–00:00:41", "今天我们讲斯密《国富论》的头三章。先说分工……为什么一个人一天做不了二十枚针，十个人分工却能做四万八千枚。"),
    filePara(8102, 1, "body", "", "00:00:42–00:01:30", "第三章是关键：分工受市场范围的限制。市场小，就养不起只干一件事的人。"),
  ],
};
const FILE_ROWS: Record<string, { name: string; format: string; path: string }> = {
  "1": { name: "读书报告：分工与市场.docx", format: "docx", path: "~/Documents/读书报告/读书报告：分工与市场.docx" },
  "2": { name: "smith-lecture.srt", format: "subtitles", path: "~/Movies/课程/smith-lecture.srt" },
  "3": { name: "白板.heic", format: "image", path: "~/Pictures/白板.heic" },
  "4": { name: "market-extent.pdf", format: "pdf", path: "/Users/mock/Documents/读书/market-extent.pdf" },
  "6": { name: "岗位与薪资.xlsx", format: "table", path: "/Users/mock/Documents/数据/岗位与薪资.xlsx" },
};
/** 种进来的文件里段落后面的图（模拟：读书报告第二节后面一张） */
const FILE_IMAGES: Record<string, Record<string, { kind: "kb" | "web"; id: number; caption: string }[]>> = { "1": { "8004": [{ kind: "kb", id: 2, caption: "图 1 水运和市场的范围（合成）" }] } };
for (const x of materials) if (x.sourceKind === "file" && x.sourceRef) x.passages = FILE_PASSAGES[x.sourceRef]?.filter((p) => p.role === "body").length ?? 0;
// 读书报告的原文件再导文件夹时不在了（卡片、面板上标出来）
materials.find((x) => x.sourceRef === "1" && x.sourceKind === "file")!.missing = "2026-11-29T09:00:00Z";
/** 导过的文件夹（模拟） */
const kbFolders: KbFolder[] = [{ path: "/Users/mock/Documents/读书报告", name: "读书报告", kb: "kb-wn", addedAt: "2026-11-20T10:00:00Z", plantedAt: "2026-11-29T09:00:00Z", files: 1, missing: 1, exists: true }];
let folderStop = false;
/** 合成的文件夹清单：几份要读、几份没改、跳过的 */
const folderScan = (folder: string): KbFolderScan => {
  const known = kbFolders.some((f) => f.path === folder);
  const todo = known
    ? [{ path: `${folder}/新写的读后感.md`, rel: "新写的读后感.md", format: "Markdown", bytes: 3_210, status: "new" as const }, { path: `${folder}/读书报告：分工与市场.docx`, rel: "读书报告：分工与市场.docx", format: "Word", bytes: 48_102, status: "changed" as const }]
    : [
        { path: `${folder}/分工的三个原因.md`, rel: "分工的三个原因.md", format: "Markdown", bytes: 4_120, status: "new" as const },
        { path: `${folder}/market-extent.pdf`, rel: "market-extent.pdf", format: "PDF", bytes: 812_400, status: "new" as const },
        { path: `${folder}/课程/lecture-02.srt`, rel: "课程/lecture-02.srt", format: "字幕", bytes: 22_018, status: "new" as const },
        { path: `${folder}/截图/白板 2.png`, rel: "截图/白板 2.png", format: "图片", bytes: 1_204_000, status: "new" as const },
        { path: `${folder}/国富论（节选）.epub`, rel: "国富论（节选）.epub", format: "EPUB", bytes: 2_400_000, status: "new" as const },
      ];
  const kinds = [...new Set(todo.map((t) => t.format))].map((label) => ({ label, count: todo.filter((t) => t.format === label).length + (known && label === "Word" ? 3 : 0) }));
  return {
    folder,
    name: folder.split("/").pop() ?? folder,
    todo,
    same: known ? 3 : 0,
    kinds,
    missing: known ? [{ rel: "旧稿/开题报告.docx", title: "开题报告" }] : [],
    skipped: [
      { rel: ".obsidian", why: "隐藏文件夹" },
      { rel: "node_modules", why: "程序的依赖（node_modules）" },
      { rel: "数据/问卷.xlsx", why: "不认得的格式（.xlsx）" },
      { rel: "录屏.mov", why: "不认得的格式（.mov）" },
    ],
    known,
    truncated: false,
  };
};
let fileSeq = 10;
const FILE_EXT = new Set(["txt", "text", "md", "markdown", "rtf", "srt", "vtt", "html", "htm", "xhtml", "docx", "doc", "epub", "png", "jpg", "jpeg", "heic", "gif", "webp", "csv", "tsv", "xlsx", "xls", "ods"]);
const FORMAT_OF: Record<string, [string, string]> = { txt: ["txt", "纯文本"], text: ["txt", "纯文本"], md: ["markdown", "Markdown"], markdown: ["markdown", "Markdown"], rtf: ["rtf", "RTF"], srt: ["subtitles", "字幕"], vtt: ["subtitles", "字幕"], html: ["html", "存下的网页"], htm: ["html", "存下的网页"], xhtml: ["html", "存下的网页"], docx: ["docx", "Word"], doc: ["doc", "Word"], epub: ["epub", "EPUB"], png: ["image", "图片"], jpg: ["image", "图片"], jpeg: ["image", "图片"], heic: ["image", "图片"], gif: ["image", "图片"], webp: ["image", "图片"], csv: ["table", "表格"], tsv: ["table", "表格"], xlsx: ["table", "表格"], xls: ["table", "表格"], ods: ["table", "表格"] };
// 1.2.0 第 3 期：种进来的文献库 PDF（附件 101，mockIpc 的合成三页 PDF）：每页切块，带物理页码和页标签
const PDF_LINES = [
  "Political efficacy is the feeling that individual political action does have an impact. Scholars distinguish internal efficacy, the belief that one can understand politics, from external efficacy, the belief that the government responds to citizens.",
  "This synthetic page exists only so the reader can be tried in the browser preview. Select a sentence, pick a colour, and the highlight appears in the sidebar list.",
];
const pdfMaterial = m("kb-thesis", "full", "示例：公民政治效能感的测量与比较", "张三 2021 · PDF · 3 页", "", 0, 1, { sourceKind: "attachment", sourceRef: "101" });
materials.push(pdfMaterial);
const pdfPassages: KbPassage[] = [1, 2, 3].flatMap((page, i) =>
  PDF_LINES.map((text, j) => ({ id: 7000 + i * 10 + j, seq: i * 2 + j, role: "body" as const, key: "", unitKey: "", unitLabel: "", page: ["i", "1", "2"][i], text, attachment: 101, pdfPage: page, anchor: null, loc: "" })),
);
pdfMaterial.passages = pdfPassages.length;
const pdfCite = (n: number): ChatCite => {
  const p = pdfPassages[2];
  return { n, kind: "原文", src: "《示例：公民政治效能感的测量与比较》 张三 2021", loc: `第 ${p.page} 页`, text: p.text, material: pdfMaterial.uid, kb: "kb-thesis", passage: p.id, item: 1, attachment: 101, pdfPage: p.pdfPage };
};
// 对话里取回的一页（合成的）
const webPage = { id: 701, site: "stats.example.gov", title: "示例市 2024 年国民经济和社会发展统计公报", url: "https://stats.example.gov/2024/bulletin.html", text: "全年城镇调查失业率平均为 5.1%，其中 16–24 岁青年为 15.7%（不含在校生），比上年下降 1.3 个百分点。" };
const webCite = (n: number): ChatCite => ({ n, kind: "网页", src: webPage.title, loc: `${webPage.site} · 〈客流〉第 3 段 · 取于 ${now().slice(0, 10)}`, text: webPage.text, url: webPage.url, webPage: webPage.id, images: [{ kind: "web", id: 1, caption: "图 1 示例市地铁日均客流（万人次）" }], material: materials.find((x) => x.sourceKind === "web_page" && x.sourceRef === String(webPage.id))?.uid ?? null });
// 种进来的本机文件（1.3.0）：Word 带小标题位置和图、字幕带时间点、截图带识别的行；都能「打开原文件」
const fileCites = (n: number): ChatCite[] => {
  const doc = materials.find((x) => x.sourceKind === "file" && x.sourceRef === "1")!;
  const srt = materials.find((x) => x.sourceKind === "file" && x.sourceRef === "2")!;
  const pic = materials.find((x) => x.sourceKind === "file" && x.sourceRef === "3")!;
  const [d, s, i] = [FILE_PASSAGES["1"][3], FILE_PASSAGES["2"][1], FILE_PASSAGES["3"][0]];
  return [
    { n, kind: "原文", src: `《${doc.title}》 Word`, loc: d.loc, text: d.text, material: doc.uid, kb: "kb-wn", passage: d.id, openFile: true, images: FILE_IMAGES["1"]["8004"] },
    { n: n + 1, kind: "原文", src: `《${srt.title}》 字幕`, loc: s.loc, text: s.text, material: srt.uid, kb: "kb-wn", passage: s.id, openFile: true },
    { n: n + 2, kind: "图片", src: `《${pic.title}》 图片`, loc: i.loc, text: i.text, material: pic.uid, kb: "kb-wn", passage: i.id, openFile: true, images: [{ kind: "kb", id: 1, caption: "" }] },
  ];
};
const bookCite = (n: number, p: Para): ChatCite => ({ n, kind: "原文", src: "《The Wealth of Nations》 Smith 1776", loc: `${p.key} · 第 ${p.page} 页`, text: p.text, translation: p.zh, translationLoc: `${p.key} · 杨敬年译本`, material: wnFull.uid, kb: "kb-wn", passage: p.id, item: 1 });
const firstReply: ChatBody = {
  steps: [
    { agent: "search", text: "在知识库里找「分工 市场范围」：6 段" },
    { agent: "read", text: "读了 P5009 的上下文" },
    { agent: "search", text: "在知识库里找「Stigler 行业生命周期」：2 段" },
  ],
  paragraphs: [
    "斯密的推理只有一步：分工是因为能交换才出现的，所以分工能有多细，就看能交换多少，也就是市场有多大[1]。",
    "市场太小，一个人就没法只干一件事。他举苏格兰高地的散村：农夫得给自家当屠夫、面包师和酿酒人[2]。所以他紧接着讲水运：水路把市场一下子扩大，分工和改良最先出现在沿海和通航的河边[3]。",
    "一百多年后，Stigler 把这句话用到了企业上：行业刚起步、市场还小，企业只好什么都自己做；行业长大了，专门的环节才分出去，成了独立的厂家[4]。",
  ],
  cites: [bookCite(1, byKey("I.iii.1")), bookCite(2, byKey("I.iii.2")), bookCite(3, byKey("I.iii.3")), { n: 4, kind: "摘抄", src: "《Stigler 1951 的摘抄》 我的摘抄 · 8 条", loc: "", text: stigler.body, material: stigler.uid, kb: "kb-wn", passage: 9001 }],
  ask: { question: "想一想：今天的网购，算不算又把「市场」扩大了一次？", options: ["算，市场变大了", "不算，交换没变", "说不清，想听你讲"] },
  delivery: { kind: "concept", title: "分工受市场范围限制", desc: "分工因交换而起，所以受市场范围限制；高地散村和水运两个例子；Stigler 用到行业的一生。", meta: "概念卡 • Claude Sonnet 5.5", kb: { uid: "kb-wn", name: "读《国富论》" } },
  model: "Claude Sonnet 5.5",
  costUsd: 0.0186,
  ending: "asked",
};

const chats: Chat[] = [
  { uid: "c-wn", title: Q, role: "companion", kbs: ["kb-wn"], skill: null, refUid: null, project: "pj-wn", stage: 0, createdAt: ago(2), updatedAt: ago(0.01), running: false, preset: null, presetEffective: "", messages: [
    { position: 1, author: "you", body: { text: Q, role: "companion" }, createdAt: ago(0.02) },
    { position: 2, author: "companion", body: firstReply, createdAt: ago(0.01) },
  ] },
  ...[
    { t: "Stigler 的生命周期论站得住吗", role: "reviewer", days: 2, stage: 1, kbs: ["kb-wn"] },
    { t: "四大古文明发源的地理条件", role: "companion", days: 5, stage: 0, kbs: ["kb-gh"] },
    { t: "第 2 章的引文格式", role: "editor", days: 8, stage: 2, kbs: ["kb-thesis"] },
    { t: "政治效能感最早怎么定义", role: "pith", days: 30, stage: 2, kbs: ["kb-thesis"] },
  ].map((c, i) => ({ uid: `c-old${i}`, title: c.t, role: c.role, kbs: c.kbs, skill: null, refUid: null, project: [null, null, "pj-thesis", null][i], stage: c.stage, createdAt: ago(c.days + 1), updatedAt: ago(c.days), running: false, preset: i === 0 ? "fable" : null, presetEffective: "", messages: [{ position: 1, author: "you", body: { text: c.t }, createdAt: ago(c.days) }, { position: 2, author: c.role, body: reply(c.t, c.kbs).body, createdAt: ago(c.days) }] })),
];

// ---------- 一回回答（1.1.0）：照 Agent 循环的样子，几秒里一格格出来、一个字一个字写；能停 ----------

/** guest：请来的角色说完的那一条（2.0.0 第 12 期），到点出现在这一回前面 */
/** change：这一刻做完的一次写（2.0.0 第 14 期，回答里的改动行） */
type Beat = { at: number; step?: ChatStep; text?: string; reset?: true; board?: ChatBoardItem; plan?: ChatPlanItem[]; guest?: { author: string; body: ChatBody }; change?: ChatChange };
type Turn = { beats: Beat[]; body: ChatBody; after?: () => void; ask?: Gate };
/** ASK 卡（2.0.0 第 5 期）：走到 at 停在闸门上等你；答了接着写 then 给的 */
/** 改库卡（kind = change）的回答是 { kind, checked }：那几张卡的 then 读 checked */
type Gate = { card: AskCard; at: number; then: (a: AskAnswer & Partial<ChangeAnswer>) => Turn };
/** into：接着写进哪一条（停住的卡答了以后） */
type Sim = { conv: string; author: string; run: string; started: number; beats: Beat[]; end: number; reply: ChatBody; after?: () => void; ask?: Gate; into?: number };
/** 点过停、还在等的卡：答了接着写进最后一条 */
const parked = new Map<string, Gate>();

// 项目删了：对话变成没有项目的
onRemoved.push((p) => chats.forEach((c) => c.project === p && (c.project = null)));

/** 照着写好的几格、几段出一回（/init 用） */
function scripted(steps: ChatStep[], paragraphs: string[], extra: Partial<ChatBody>): Turn {
  const beats: Beat[] = [{ at: 0, step: steps[0] }];
  let at = 300;
  for (const st of steps.slice(1, -1)) beats.push({ at: (at += 380), step: st });
  const full = paragraphs.join("\n\n");
  for (let i = 0; i < full.length; i += 3) beats.push({ at: (at += 40), text: full.slice(i, i + 3) });
  return { beats, body: { steps, paragraphs, cites: [], ask: null, delivery: null, model: "Claude Sonnet 5.5", costUsd: 0.006, ending: "done", note: null, ...extra } };
}

/** 只说一段话的一回 */
const plain = (...paragraphs: string[]) => scripted([{ agent: "think", text: "想了想" }, { agent: "write", text: "写好了" }], paragraphs, {});
/** 发卡前给它一个号（和 Rust 的 stamp 一样；答的时候带着，答给收起来的卡会被拒） */
const stamp = (g?: Gate) => {
  if (g && !g.card.id) g.card.id = uid("ask");
  return g;
};

const INIT_KINDS = KINDS.map((k) => [k.id, k.name] as const);

/** /init：先一张问题卡；答了在默认位置起项目，这段对话属于它（和开发版的模拟模型一样） */
function initReply(c: Chat, text: string, command: string | null): Turn | null {
  if (c.project) return null;
  if (command === "init") {
    const head = scripted([{ agent: "think", text: "想了想" }, { agent: "ask", text: "问你：类型" }], ["起项目之前先定几件事。"], {});
    const card: AskCard = {
      questions: [
        { question: "起一个什么样的项目？", header: "类型", multiSelect: false, options: INIT_KINDS.map(([, n], i) => ({ label: `${n} 项目「演示」${i === 0 ? "（推荐）" : ""}`, description: "放在默认位置，英文短名带上现在的时刻" })) },
        { question: "要不要先放一份 README？", header: "README", multiSelect: false, options: [{ label: "要（推荐）", description: "写一段说明", preview: "# 演示\n\n- 类型：**Code**\n- 位置：默认\n\n| 文件 | 写什么 |\n| --- | --- |\n| README.md | 一段说明 |" }, { label: "不要", description: "只摆骨架" }] },
      ],
    };
    const at = head.beats[head.beats.length - 1].at + 200;
    return { ...head, body: { ...head.body, ending: "asked" }, ask: { card, at, then: (a) => (a.skipped ? scripted([{ agent: "write", text: "写好了" }], ["好，你直接说要起什么样的项目。"], {}) : made(c, a.items[0]?.picked[0] ?? a.items[0]?.other ?? "")) } };
  }
  // 站主上一句（这一句已经记下了）带着 /init：这一句是回答（2.0.0 第 5 期以前的路子）
  const before = c.messages.slice(0, -1).filter((m) => m.author === "you").pop();
  if (before?.body.command !== "init") return null;
  return made(c, text);
}

/** 起好项目（/init 答了以后） */
function made(c: Chat, text: string): Turn {
  const kind = INIT_KINDS.find(([, n]) => text.includes(n))?.[0] ?? "work";
  const slug = `demo-${kind}-${projects.length + 1}`;
  const made = createProject(null, "演示", slug, kind);
  return {
    ...scripted(
      [{ agent: "think", text: "想了想" }, { agent: "save", text: "起了项目「演示」" }, { agent: "write", text: "写好了" }],
      [`起好了：${made.project.root.replace("/Users/mock", "~")} 里摆好了 CLAUDE.md、HANDOFF.md、ROADMAP.md 和几个文件夹${kind === "code" ? "，git init 了" : ""}。`, "以后在左栏这个项目的组里开新对话，就是在这个项目里问。"],
      {},
    ),
    after: () => (c.project = made.project.uid),
  };
}
/** /handoff、/takeover（2.0.0 第 3 期）：不在项目里说一声；交出去一张卡；接回最近一张、列交回的文件 */
function handoffReply(c: Chat, text: string, command: string | null): Turn | null {
  if (command !== "handoff" && command !== "takeover") return null;
  const p = projects.find((x) => x.uid === c.project);
  if (!p) return plain("这段对话不在项目里，交接要在项目里做。打 /init 起一个项目，或者把已有的文件夹挂成项目。");
  const list = (tasks[p.uid] ??= []);
  if (command === "handoff") {
    const number = Math.max(0, ...list.map((t) => t.number)) + 1;
    const title = text.trim() && text !== "交给外面的 Agent" ? text.trim().slice(0, 24) : "把首页做出来";
    const dir = `tasks/${String(number).padStart(3, "0")}-${number === 1 ? "home-page" : "task"}`;
    list.push({ number, title, dir, taken: false });
    return scripted(
      [{ agent: "think", text: "想了想" }, { agent: "read", text: "读了 HANDOFF.md" }, { agent: "write", text: `写了交接单 ${String(number).padStart(3, "0")}：${title}` }, { agent: "write", text: "写好了" }],
      [`交接单 ${String(number).padStart(3, "0")} 写好了，HANDOFF.md 也换好了。在 Claude Code 里打开项目的文件夹，让它照 ${dir}/TASK.md 做；做完回来打 /takeover。`],
      { task: { kind: "handoff", project: p.uid, number, title, dir, path: `${p.root}/${dir}` } },
    );
  }
  const t = [...list].reverse().find((x) => !x.taken);
  if (!t) return plain(list.length ? "没有还没接回的交接单。要再看一张就说它的编号。" : "这个项目还没有交出去过交接单，先打 /handoff。");
  t.taken = true;
  const no = String(t.number).padStart(3, "0");
  const kb = p.kbs[0] ?? "kb-inbox";
  const report = m(kb, "file", `REPORT：${t.title}`, "Markdown · REPORT.md", "", 0, 0, { sourceKind: "file", sourceRef: "5" });
  materials.push(report);
  return scripted(
    [{ agent: "think", text: "想了想" }, { agent: "read", text: `接回了交接单 ${no}` }, { agent: "write", text: "写好了" }],
    [`交接单 ${no}「${t.title}」接回来了，REPORT.md 种进了知识库。`, "1. 首页能打开 —— 做到了（报告第 1 条，提交 a1b2c3d 改了 src/home.tsx）\n2. 检查全过 —— 看不出（报告说跑过，改动里没有检查的输出）", "下一步：请站主自己跑一遍检查。"],
    { task: { kind: "takeover", project: p.uid, number: t.number, title: t.title, dir: t.dir, path: `${p.root}/${t.dir}`, report: { status: "new", kb: kbs.find((k) => k.uid === kb)?.name ?? "暂存箱", kbUid: kb, material: report.uid }, outputs: [{ name: `${t.dir}/首页截图.png`, path: `${p.root}/${t.dir}/首页截图.png` }, { name: `${t.dir}/改动说明.md`, path: `${p.root}/${t.dir}/改动说明.md` }] } },
  );
}

/** /organize（2.0.0 第 4 期）：列暂存箱、一份一份种（来源像文献的进项目引用的第一个库，别的进「暂存箱」），种完清空 */
function organizeReply(c: Chat, command: string | null): Turn | null {
  if (command !== "organize") return null;
  const p = projects.find((x) => x.uid === c.project);
  if (!p) return plain("暂存箱在项目文件夹里（inbox/），到项目的对话里再打 /organize。");
  const items = inbox[p.uid] ?? [];
  if (!items.length) return scripted([{ agent: "think", text: "想了想" }, { agent: "lib", text: "看了暂存箱" }, { agent: "write", text: "写好了" }], ["暂存箱是空的。"], {});
  const home = kbs.find((k) => k.uid === p.kbs[0]);
  const inboxKb = kbs.find((k) => k.name === "暂存箱") ?? (kbs.push({ uid: "kb-inbox", name: "暂存箱", note: "", createdAt: now() }), kbs[kbs.length - 1]);
  const went = items.map((f) => {
    const k = home && /https?:|知网|jstor/i.test(f.source) ? home : inboxKb;
    const ext = f.name.split(".").pop() ?? "";
    materials.push(m(k.uid, "file", f.name.replace(/\.[^.]+$/, ""), `${ext.toUpperCase()} · ${f.name}`, "", 0, 0, { sourceKind: "file", sourceRef: `inbox-${f.name}` }));
    return { f, k };
  });
  inbox[p.uid] = [];
  const day = now().slice(0, 10);
  return scripted(
    [{ agent: "think", text: "想了想" }, { agent: "lib", text: "看了暂存箱" }, ...went.map(({ f, k }) => ({ agent: "save" as const, text: `把 ${f.name} 种进「${k.name}」` })), { agent: "write", text: "写好了" }],
    [`整理完了，${went.length} 份：`, went.map(({ f, k }) => `- ${f.name} → 「${k.name}」（来源：${f.source}）`).join("\n"), `文件都挪到了 inbox/organized/${day}/。`],
    {},
  );
}

const sims = new Map<string, Sim>();

/** 技能（2.0.0 第 5 期）在 mockHandbook：说明书的卡片墙和输入框 / 单子是同一份；提议存了的也算 */

/** 项目里说「记成技能」：提议一份项目技能（卡上点「存」才写） */
function skillReply(c: Chat, text: string): Turn | null {
  if (!c.project || !/记成技能|写成技能|技能/.test(text)) return null;
  return scripted(
    [{ agent: "think", text: "想了想" }, { agent: "write", text: "提议写技能 merge-survey" }, { agent: "write", text: "写好了" }],
    ["把今天合表的做法记成一份技能，下面是提议。点「存」才写进项目。"],
    { skill: { name: "merge-survey", description: "合并两期问卷：按学号对齐，缺的标出来", body: "# 合并两期问卷\n\n1. 读两张表的表头，对上学号那一列\n2. 按学号合并，缺的一行标「缺」\n3. 数一遍：合并前后人数对得上", path: "skills/merge-survey/SKILL.md", replaces: false } },
  );
}

/** 项目的后台命令、提示词（2.0.0 第 8 期）：只在内存里 */
const background = new Map<string, BackgroundInfo[]>();
const prompts: Prompt[] = [];
const bgChanged = (project: string) => void emit("pith:background", project);

/** 项目里说「做个网页」（2.0.0 第 8 期）：写 index.html、留着起 dev server、截一张、预览的交付卡；说「停掉」：后台的都停 */
function pageReply(c: Chat, text: string): Turn | null {
  if (!c.project) return null;
  const project = c.project;
  if (/停掉/.test(text)) {
    const list = background.get(project) ?? [];
    const running = list.filter((b) => b.status === "running");
    return {
      ...scripted([{ agent: "think", text: "想了想" }, { agent: "compute", text: "看了后台命令" }, ...running.map((b) => ({ agent: "compute", text: `停了后台命令 ${b.id}` })), { agent: "write", text: "写好了" }], [`停了 ${running.length} 个后台命令。`], {}),
      after: () => {
        for (const b of running) b.status = "stopped";
        bgChanged(project);
      },
    };
  }
  if (!/网页/.test(text)) return null;
  const url = "http://localhost:5173/";
  return {
    ...scripted(
      [{ agent: "think", text: "想了想" }, { agent: "write", text: "写了 index.html" }, { agent: "compute", text: "在后台起了 npm run dev" }, { agent: "web", text: `截了 ${url}` }, { agent: "save", text: "做了一张交付卡：一个小网页" }, { agent: "write", text: "写好了" }],
      ["做了 index.html，dev server 留在 5173；截了一张看过，标题和按钮都在。点下面的卡在预览窗里看。"],
      { delivery: { kind: "page", title: "一个小网页", desc: "index.html，本机的 dev server 留着", meta: "网页 • 模拟", kb: null, url }, undo: { project, files: [{ path: "index.html", kind: "create" }] } },
    ),
    after: () => {
      const list = background.get(project) ?? [];
      list.unshift({ id: uid("srv"), name: "dev", command: "npm run dev", keep: true, status: "running", exitCode: null, url, port: 5173, startedAt: Date.now() });
      background.set(project, list);
      bgChanged(project);
    },
  };
}

/** 「请编辑看看」（2.0.0 第 12 期）：照话里的先后请一两个角色各说一条（一回最多 2 个），再接着答 */
function guestReply(text: string, me: string): Turn | null {
  if (!/请/.test(text)) return null;
  const rest = text.slice(text.indexOf("请"));
  const wanted = roles.filter((r) => r.uid !== me && rest.toLowerCase().includes(r.name.toLowerCase())).sort((a, b) => rest.toLowerCase().indexOf(a.name.toLowerCase()) - rest.toLowerCase().indexOf(b.name.toLowerCase()));
  if (!wanted.length) return null;
  const asked = wanted.slice(0, 2);
  const asker = roles.find((r) => r.uid === me)?.name ?? "Picky";
  const steps: ChatStep[] = [{ agent: "think", text: "想了想" }];
  const beats: Beat[] = [{ at: 0, step: steps[0] }];
  let at = 300;
  for (const r of asked) {
    const st: ChatStep = { agent: "bg", text: `请${r.name}说一条` };
    steps.push(st);
    beats.push({ at: (at += 400), step: st });
    const said = r.uid === "editor" ? "第二段的主语换了三次，读着累；「效能感」前后写法不一，统一成一种。别的先不动。" : `（模拟）我是${r.name}。看了这段：最要紧的一处先改，别的不急。`;
    beats.push({ at: (at += 900), guest: { author: r.uid, body: { guest: true, askedBy: me, steps: [{ agent: "think", text: "看了这段对话" }, { agent: "write", text: "写好了" }], paragraphs: [said], cites: [], model: "Claude Sonnet 5.5", ending: "done" } } });
  }
  const last: ChatStep = { agent: "write", text: "写好了" };
  steps.push(last);
  const full = wanted.length > 2 ? `${asked.map((r) => r.name).join("、")}说的我都看了；一回最多请两个，${wanted.slice(2).map((r) => r.name).join("、")}这回没请。照它们说的，先改最要紧的那一处。` : `${asked.map((r) => r.name).join("、")}说的我看了，照它说的先改最要紧的那一处；${asker}这边没别的要补。`;
  for (let i = 0; i < full.length; i += 3) beats.push({ at: (at += 40), text: full.slice(i, i + 3) });
  return { beats, body: { steps, paragraphs: [full], cites: [], ask: null, delivery: null, model: "Claude Sonnet 5.5", costUsd: 0.012, ending: "done", note: null } };
}

/** 项目里说「写个脚本……」（2.0.0 第 6 期）：看 data/、写 merge.sh、跑一遍，回答下面能撤销；说「撤销」：撤销上一回改的 */
/** 「清单」「分几步」（2.0.0 第 11 期）：列三项，一项项勾掉，最后写回答 */
function planReply(text: string): Turn | null {
  if (!/清单|分几步|五步|一步步/.test(text)) return null;
  const items = ["在知识库里找原文", "在文献库里找条目", "比较两种说法", "整理成一张交付卡"];
  const at = (doing: number): ChatPlanItem[] => items.map((content, i) => ({ content, status: i < doing ? "completed" : i === doing ? "in_progress" : "pending" }));
  const steps: ChatStep[] = [
    { agent: "think", text: "想了想" },
    { agent: "search", text: "在知识库里找「分工」：2 段" },
    { agent: "lib", text: "在文献库里找「分工」：3 条" },
    { agent: "think", text: "比了两种说法" },
    { agent: "save", text: "做了一张交付卡：分工的两种说法" },
    { agent: "write", text: "写好了" },
  ];
  const full = "四步都做完了：知识库里斯密讲市场范围的那一段[1]、别针厂的例子[2]，文献库里查到 Stigler 1951，比了两种说法，整理成下面的交付卡。";
  const beats: Beat[] = [{ at: 0, step: steps[0] }, { at: 300, plan: at(0) }, { at: 700, step: steps[1] }, { at: 1300, plan: at(1) }, { at: 1700, step: steps[2] }, { at: 2300, plan: at(2) }, { at: 2700, step: steps[3] }, { at: 3300, plan: at(3) }, { at: 3700, step: steps[4] }, { at: 4200, plan: at(4) }];
  let t = 4300;
  for (let i = 0; i < full.length; i += 3) beats.push({ at: (t += 40), text: full.slice(i, i + 3) });
  const cites = (firstReply.cites ?? []).slice(0, 2);
  return { beats, body: { steps, plan: at(4), paragraphs: [full], cites, ask: null, delivery: { kind: "note", title: "分工的两种说法", desc: "斯密和 Stigler", kb: null } as ChatBody["delivery"], model: "Claude Sonnet 5.5", costUsd: 0.018, ending: "done", note: null } };
}

/** @ 了以前的对话（2.0.0 第 11 期）：先读那一段，再接着说 */
function refReply(refs: ChatRef[]): Turn | null {
  const r = refs[0];
  if (!r) return null;
  const gone = r.kind === "chat" ? !chats.some((c) => c.uid === r.uid) : false;
  if (gone) return plain(`「${r.title}」那段对话已经删了，读不到。`);
  const old = chats.find((c) => c.uid === r.uid);
  const first = old?.messages.find((m) => m.author === "you")?.body.text ?? r.title;
  return scripted(
    [{ agent: "think", text: "想了想" }, { agent: "read", text: `读了以前的「${r.title.slice(0, 24)}」` }, { agent: "write", text: "写好了" }],
    [`读了那一段：你当时问的是「${first}」。那时引过的斯密讲市场范围的一段还在[1]，接着这个往下说。`],
    { cites: (firstReply.cites ?? []).slice(0, 1) },
  );
}

function workReply(c: Chat, text: string): Turn | null {
  if (!c.project) return null;
  if (/撤销/.test(text)) {
    const last = [...c.messages].reverse().find((m) => m.body.undo && !m.body.undo.undone);
    if (!last?.body.undo) return plain("这段对话里没有能撤销的改动。");
    const files = last.body.undo.files;
    return {
      ...scripted(
        [{ agent: "think", text: "想了想" }, { agent: "save", text: "撤销了上一回改的文件" }, { agent: "write", text: "写好了" }],
        [`撤销了那一回改的 ${files.length} 个文件：${files.map((f) => f.path).join("、")}。这次撤销也算在这一回里，还能再撤销。`],
        { undo: { project: c.project, files: files.map((f) => ({ path: f.path, kind: f.kind === "create" ? "delete" : f.kind === "delete" ? "create" : "modify" })) } },
      ),
      after: () => last.body.undo && (last.body.undo = { ...last.body.undo, undone: true }),
    };
  }
  if (/小工具|分头/.test(text)) return crewReply(c);
  if (/清掉|删掉/.test(text)) return riskReply();
  if (!/脚本/.test(text)) return null;
  // 同一个项目里另一段对话正改着文件：这一回排着，状态行写明在等谁
  const other = chats.find((x) => x.uid !== c.uid && x.project === c.project && sims.has(x.uid));
  return scripted(
    [{ agent: "think", text: "想了想" }, { agent: "lib", text: "看了 data 里有什么" }, ...(other ? [{ agent: "bg", text: `等「${other.title}」改完这个项目的文件` }] : []), { agent: "write", text: "写了 merge.sh" }, { agent: "compute", text: "跑了 sh merge.sh" }, { agent: "write", text: "写好了" }],
    ["写了 merge.sh，跑了一遍：合并了 3 张表，412 行。结果在 merged.csv，表头只留了第一张的。"],
    { undo: { project: c.project, files: [{ path: "merge.sh", kind: "create" }, { path: "merged.csv", kind: "create" }] } },
  );
}

/** Word 开着的那份（2.0.5，规则 4；项目里说「润色」「Word」）：先出逐段的改动卡；第一次点确认假装 Word 还开着，卡换成「先关 Word」，
 *  再点才写（回答下面「撤销这一回」）。全不勾 = 不要 */
function wordReply(c: Chat, text: string): Turn | null {
  if (!c.project || !/润色|word/i.test(text)) return null;
  const file = "论文终稿.docx";
  const changes: ChangeItem[] = [
    { id: "1", target: "第 12 段", field: "改", before: "斯密认为，分工受到市场范围的限制，市场越小、分工越不能充分展开，这一点在第三章里有更细的讨论。", after: "斯密认为，分工受市场范围的限制：市场越小，分工越难充分展开（第三章细谈）。" },
    { id: "2", target: "第 13 段", field: "删", before: "（这一段重复了上文，可以删去。）", after: null },
    { id: "3", target: "表格 1 第 2 行第 1 格（第 20 段）", field: "改", before: "交换能力", after: "交换的能力" },
  ];
  const card = (title: string): AskCard => ({ kind: "change", tool: "word_edit", title, questions: [], changes });
  const head = scripted([{ agent: "think", text: "想了想" }, { agent: "lib", text: `预览了对 ${file} 的修改` }, { agent: "ask", text: `问你：${file}` }], [], {});
  const no = () => scripted([{ agent: "write", text: "写好了" }], [`${file} 在 Word 里开着，你没要这次的修改，文件没改。（模拟）`], {});
  const done = (n: number) =>
    scripted([{ agent: "write", text: `改了 ${file}` }, { agent: "write", text: "写好了" }], [`${file} 改好了：${n} 段。（模拟）`], { undo: { project: c.project!, files: [{ path: file, kind: "modify" }] } });
  const gate = (title: string, then: (n: number) => Turn): Gate => ({ card: card(title), at: head.beats[head.beats.length - 1].at + 200, then: (a) => ((a.checked ?? []).length ? then((a.checked ?? []).length) : no()) });
  // 第一次确认：Word 还开着，卡换成「先关 Word」
  const closeFirst = (): Turn => {
    const t = scripted([{ agent: "ask", text: `问你：${file}` }], [], {});
    return { ...t, body: { ...t.body, ending: "asked" }, ask: { ...gate("先关 Word", done), at: t.beats[t.beats.length - 1].at + 200 } };
  };
  return { ...head, body: { ...head.body, ending: "asked" }, ask: gate(`${file} · ${changes.length} 段`, closeFirst) };
}

/** 高危命令的卡（项目里说「清掉 / 删掉……」）：只有给的两项，没有「其他」「跳过」，回车不放行 */
function riskReply(): Turn {
  const head = scripted([{ agent: "think", text: "想了想" }, { agent: "ask", text: "问你：删除" }], [], {});
  const card: AskCard = { kind: "confirm", questions: [{ question: "要跑 rm -rf build/：删了找不回（快照不拍 build/）。", header: "删除", multiSelect: false, options: [{ label: "允许", description: "照这条命令删" }, { label: "不要", description: "不跑这条命令" }] }] };
  return {
    ...head,
    body: { ...head.body, ending: "asked" },
    ask: {
      card,
      at: head.beats[head.beats.length - 1].at + 200,
      then: (a) => (a.items[0]?.picked[0] === "允许" ? scripted([{ agent: "compute", text: "跑了 rm -rf build/" }, { agent: "write", text: "写好了" }], ["build/ 清掉了。"], {}) : scripted([{ agent: "write", text: "写好了" }], ["没有跑那条命令，build/ 还在。"], {})),
    },
  };
}

/** 花钱的卡（说「公式」「Mathpix」）：允许 / 不要，默认哪一项都不选 */
function spendReply(text: string): Turn | null {
  if (!/公式|mathpix/i.test(text)) return null;
  const head = scripted([{ agent: "think", text: "想了想" }, { agent: "ask", text: "问你：花钱" }], [], {});
  const card: AskCard = { kind: "spend", questions: [{ question: "用 Mathpix 识别 示例.pdf 的 110 页，约 $0.600", header: "花钱", multiSelect: false, options: [{ label: "允许", description: "一次超过 $0.5" }, { label: "不要", description: "一个请求都不发" }] }] };
  return {
    ...head,
    body: { ...head.body, ending: "asked" },
    ask: {
      card,
      at: head.beats[head.beats.length - 1].at + 200,
      then: (a) => (a.items[0]?.picked[0] === "允许" ? scripted([{ agent: "compute", text: "识别了 110 页的公式" }, { agent: "write", text: "写好了" }], ["识别好了（模拟）：110 页，花了 $0.600。"], { costUsd: 0.6 }) : scripted([{ agent: "write", text: "写好了" }], ["没有识别，一个请求都没发。"], {})),
    },
  };
}

/** 编码角色做一个小工具（2.0.0 第 7 期）：两个「工」分头改、跑测试、一个「审」、提交；任务板跟着走 */
function crewReply(c: Chat): Turn {
  const w1: ChatBoardItem = { id: "s1", kind: "work", title: "解析 CSV", paths: ["src/parse.py"], status: "waiting" };
  const w2: ChatBoardItem = { id: "s2", kind: "work", title: "测试", paths: ["tests/"], status: "waiting" };
  const rv: ChatBoardItem = { id: "s3", kind: "review", title: "看一遍改动", status: "waiting" };
  const steps: ChatStep[] = [
    { agent: "think", text: "想了想" },
    { agent: "read", text: "读了 CLAUDE.md" },
    { agent: "bg", text: "请DeepSeek V4.1 Flash改：解析 CSV" },
    { agent: "write", text: "写了 src/parse.py", sub: "s1" },
    { agent: "bg", text: "请DeepSeek V4.1 Flash改：测试" },
    { agent: "write", text: "写了 tests/test_parse.py", sub: "s2" },
    { agent: "compute", text: "跑了 python -m pytest -q" },
    { agent: "bg", text: "请GPT-6.1 Terra审：看一遍改动" },
    { agent: "read", text: "读了 src/parse.py", sub: "s3" },
    { agent: "compute", text: "跑了 git add -A && git commit -m \"csv tool\"" },
    { agent: "write", text: "写好了" },
  ];
  const full = "做好了：`src/parse.py` 读 data/ 里的表，`tests/test_parse.py` 两个测试都过了。「审」挑出空表会报错，改掉了；提交了一笔「csv tool」。";
  const beats: Beat[] = [
    { at: 0, step: steps[0] },
    { at: 300, step: steps[1] },
    { at: 600, board: w1 },
    { at: 600, board: w2 },
    { at: 700, step: steps[2], board: { ...w1, status: "running" } },
    { at: 800, step: steps[4], board: { ...w2, status: "running" } },
    { at: 1400, step: steps[3] },
    { at: 1600, step: steps[5] },
    { at: 2000, board: { ...w1, status: "done" } },
    { at: 2100, board: { ...w2, status: "done" } },
    { at: 2400, step: steps[6] },
    { at: 2800, board: rv },
    { at: 2900, step: steps[7], board: { ...rv, status: "running" } },
    { at: 3400, step: steps[8] },
    { at: 4000, board: { ...rv, status: "done" } },
    { at: 4300, step: steps[9] },
  ];
  let at = 4500;
  for (let i = 0; i < full.length; i += 3) beats.push({ at: (at += 40), text: full.slice(i, i + 3) });
  const board = [w1, w2, rv].map((b) => ({ ...b, status: "done" as const }));
  return {
    beats,
    body: { steps, paragraphs: [full], cites: [], ask: null, delivery: null, model: "DeepSeek V4.1 Flash", costUsd: 0.012, ending: "done", note: null, board, undo: { project: c.project!, files: [{ path: "src/parse.py", kind: "create" }, { path: "tests/test_parse.py", kind: "create" }] } },
  };
}

// ---------- 深度调研：/research 或读进技能 research:survey 以后先出三题的 ASK 卡；
// 答了（或跳过）：任务清单三项 → 派「查」「搜」→ 算 → 写报告第 1 版 → 派「审」核报告 → 照审的意见改出第 2 版 → 回答一句，带报告卡。
// 这段对话有报告以后追问「和日本比呢」：读报告 → 搜一下 → 算 → 改出新的一版（加一节、一张对照图）。报告存在 mockReport，自动种进知识库 ----------

/** 报告种进知识库（这段对话勾的第一个库，没勾进暂存箱）；出新的一版换掉卡上的字 */
function plantReport(c: Chat, uid: string, version: number) {
  const doc = latestDoc(uid);
  if (!doc) return;
  const body = firstSentences(stripRefs(doc.short), 2);
  const had = materials.find((x) => x.sourceKind === "report" && x.sourceRef === uid);
  if (had) return void Object.assign(had, { title: doc.title, sub: `调查 · 第 ${version} 版`, body, tendedAt: now() });
  const kb = c.kbs[0] ?? (kbs.find((k) => k.name === "暂存箱") ?? (kbs.push({ uid: "kb-inbox", name: "暂存箱", note: "", createdAt: now() }), kbs[kbs.length - 1])).uid;
  materials.push(m(kb, "report", doc.title, `调查 · 第 ${version} 版`, body, 1, 0, { sourceKind: "report", sourceRef: uid, conversation: c.uid }));
}

/** 照几格、几段排出一回（每格隔 dt；text 一次三个字写出来） */
function beatsOf(items: (Omit<Beat, "at"> & { dt?: number })[], text: string, from = 0): Beat[] {
  const beats: Beat[] = [];
  let at = from;
  for (const { dt, ...b } of items) beats.push({ at: (at += dt ?? 380), ...b });
  for (let i = 0; i < text.length; i += 3) beats.push({ at: (at += 40), text: text.slice(i, i + 3) });
  return beats;
}

function researchReply(c: Chat, text: string, command: string | null): Turn | null {
  const had = reportOfChat(c.uid);
  if (had && /日本|比呢|对比/.test(text)) return japanReply(c, had.uid);
  if (command !== "research:survey" && !/^\s*\/(调查|深度调研)/.test(text)) return null;
  const head = scripted([{ agent: "think", text: "想了想" }, { agent: "skill", text: "读进技能：深度调研" }, { agent: "ask", text: "问你：范围、口径、用途" }], [], {});
  const card: AskCard = {
    questions: [
      { question: "看哪里的青年？", header: "范围", multiSelect: false, options: [{ label: "全国城镇（推荐）", description: "统计局按月发布的就是这一个" }, { label: "几个大城市", description: "要找地方统计" }, { label: "某一个省", description: "新口径的分省数可能没有" }] },
      { question: "哪段时间、什么口径？", header: "口径", multiSelect: false, options: [{ label: "2023 年至今，新旧口径都看（推荐）", description: "能看出换口径前后的落差" }, { label: "只看新口径", description: "2023 年 12 月起" }, { label: "连同各家的估算", description: "学者、媒体的另算" }] },
      { question: "拿来做什么？", header: "用途", multiSelect: false, options: [{ label: "写论文的一节", description: "要出处齐、口径写清" }, { label: "自己弄明白", description: "短一点" }, { label: "给别人讲", description: "要一张图" }] },
    ],
  };
  return {
    ...head,
    body: { ...head.body, ending: "asked" },
    ask: { card, at: head.beats[head.beats.length - 1].at + 200, then: () => surveyTurn(c) },
  };
}

function surveyTurn(c: Chat): Turn {
  const items = ["查口径怎么改的", "找各月的数", "写报告"];
  const plan = (doing: number): ChatPlanItem[] => items.map((content, i) => ({ content, status: i < doing ? "completed" : i === doing ? "in_progress" : "pending" }));
  const find: ChatBoardItem = { id: "f1", kind: "find", title: "知识库里的失业率定义", status: "waiting" };
  const search: ChatBoardItem = { id: "s1", kind: "search", title: "统计局的发布和停发说明", status: "waiting" };
  const review: ChatBoardItem = { id: "r1", kind: "review", title: "对着证据账核报告", status: "waiting" };
  const steps: ChatStep[] = [
    { agent: "bg", text: "请「查」：知识库里的失业率定义" },
    { agent: "search", text: "在知识库里找「失业率 分母 在校生」：1 段", sub: "f1" },
    { agent: "bg", text: "请「搜」：统计局的发布和停发说明" },
    { agent: "web", text: "在网上搜「16-24 岁 失业率 不含在校生」：6 条", sub: "s1" },
    { agent: "web", text: "取回了 stats.example.gov 的 3 页、ilostat.example.org 的 1 页", sub: "s1" },
    { agent: "compute", text: "算了 C1 = 14.9 − 21.3" },
    { agent: "compute", text: "算了 C2 = 18.8 − 14.9" },
    { agent: "write", text: "写了报告「青年失业率怎么算」· 第 1 版" },
    { agent: "bg", text: "请「审」：对着证据账核报告" },
    { agent: "read", text: "核了 8 个编号、1 张图：第二节把落差全算给口径，说过头了", sub: "r1" },
    { agent: "web", text: "取回了 news.example.com 的 1 页" },
    { agent: "write", text: "改了报告：第二节 · 第 2 版" },
    { agent: "write", text: "写好了" },
  ];
  const v1 = reportV1();
  const v2 = reportV2(v1);
  const uid = `rp-${c.uid}`;
  const reply = "报告写好了，「审」核过一遍，改了第二节：两个口径之间的落差里有口径的原因，也有季节的原因。点下面的卡看全文。";
  const beats = beatsOf(
    [
      { plan: plan(0), dt: 0 },
      { board: find },
      { board: search, dt: 60 },
      { step: steps[0], board: { ...find, status: "running" } },
      { step: steps[2], board: { ...search, status: "running" }, dt: 120 },
      { step: steps[1] },
      { step: steps[3] },
      { board: { ...find, status: "done" } },
      { step: steps[4] },
      { board: { ...search, status: "done" }, plan: plan(1) },
      { step: steps[5] },
      { step: steps[6] },
      { step: steps[7], plan: plan(2), dt: 500 },
      { board: review },
      { step: steps[8], board: { ...review, status: "running" } },
      { step: steps[9], dt: 700 },
      { board: { ...review, status: "done" } },
      { step: steps[10] },
      { step: steps[11], dt: 500 },
    ],
    reply,
  );
  const done = [find, search, review].map((b) => ({ ...b, status: "done" as const }));
  return {
    beats,
    body: { steps, plan: plan(3), board: done, paragraphs: [reply], cites: [], ask: null, delivery: null, model: "Claude Sonnet 5.5", costUsd: 0.214, ending: "done", note: null, report: { uid, version: 2, title: v2.title, short: v2.short } },
    after: () => {
      writeReport(uid, c.uid, v1);
      const { version } = writeReport(uid, c.uid, v2);
      plantReport(c, uid, version);
    },
  };
}

/** 追问「和日本比呢」：改这一份，不重跑整个调查 */
function japanReply(c: Chat, uid: string): Turn {
  const prev = latestDoc(uid)!;
  const next = reportV3(prev);
  const version = (reportOfChat(c.uid)?.versions.length ?? 0) + 1;
  const reply = "加了一节「和日本比」和一张对照：日本 2024 年平均 4.0%，口径比中国宽（在找工作的学生也算），差距不是口径造成的。";
  const r = scripted(
    [
      { agent: "think", text: "想了想" },
      { agent: "read", text: `读了报告「${prev.title}」· 第 ${version - 1} 版` },
      { agent: "web", text: "在网上搜「15～24 歳 完全失業率 2024 年平均」：4 条" },
      { agent: "compute", text: "算了 C3 = 16.1 − 4.0" },
      { agent: "write", text: `改了报告：加一节「和日本比」· 第 ${version} 版` },
      { agent: "write", text: "写好了" },
    ],
    [reply],
    { costUsd: 0.046, report: { uid, version, title: next.title, short: next.short } },
  );
  return { ...r, after: () => (writeReport(uid, c.uid, next), plantReport(c, uid, version)) };
}

/** 一条引用的身份（同一段只算一次）：知识库的块、网页、或者出处加原话 */
const citeKey = (c: ChatCite) => (typeof c.passage === "number" ? `p${c.passage}` : typeof c.webPage === "number" ? `w${c.webPage}` : `t${c.src}|${c.loc}|${c.text}`);

/** 按资料分组（chat_sources；正式的在 Rust）：资料名是 src，组和组里的条都照第一次出现的顺序，同一段只留一条 */
export function groupSources(cites: ChatCite[]): SourceGroup[] {
  const out: SourceGroup[] = [];
  const seen = new Set<string>();
  for (const c of cites) {
    const k = citeKey(c);
    if (seen.has(k)) continue;
    seen.add(k);
    const g = out.find((x) => x.source === c.src);
    if (g) g.cites.push(c);
    else out.push({ source: c.src, cites: [c] });
  }
  return out;
}

// ---------- 引用编号整段对话连着编（2.0.3，正式的在 Rust 的 chat::numbers）：同一段在这一支里同一个号，新的接着往下编 ----------

/** 一条引用是哪一段（和 Rust 的 handle 一样：P 知识库的块、W 网页） */
const handleOf = (c: ChatCite) => c.handle ?? (typeof c.passage === "number" ? `P${c.passage}` : typeof c.webPage === "number" ? `W${c.webPage}` : `T${c.src}|${c.loc}`);

/** 这一支的表（handle → 号）：从存下的 cites 拼；skip 那一条不算（接着写进的那条） */
function tableOf(c: Chat, skip?: number): Map<string, number> {
  const t = new Map<string, number>();
  const used = new Set<number>();
  for (const m of c.messages) {
    if (m.author === "you" || m.position === skip) continue;
    for (const x of m.body.cites ?? []) {
      const h = handleOf(x);
      if (!t.has(h) && !used.has(x.n)) t.set(h, x.n);
      used.add(x.n);
    }
  }
  return t;
}

/** 一条回答照表给号：cites 的 n 换成表里的（新的接着编，记进表），正文、任务卡报告里的 [旧号] 换成 [新号] */
function seqOf(t: Map<string, number>, body: ChatBody): ChatBody {
  if (!body.cites?.length) return body;
  let next = Math.max(0, ...t.values()) + 1;
  const map = new Map<number, number>();
  const cites = body.cites.map((x) => {
    const h = handleOf(x);
    const n = t.get(h) ?? next++;
    t.set(h, n);
    map.set(x.n, n);
    return { ...x, n, handle: h };
  });
  const re = (s: string) => s.replace(/\[(\d+)\]/g, (all, d) => (map.has(Number(d)) ? `[${map.get(Number(d))}]` : all));
  const bg = body.task as ChatBgTask | null | undefined;
  const task = bg && typeof bg.report === "string" ? { ...bg, report: re(bg.report) } : body.task;
  return { ...body, cites, paragraphs: body.paragraphs?.map(re), task };
}

/** 站主写了 [n]（界面上的号）：答一句「你说的 [n] 是……」，再引一段新的（接着往下编）；表里没有这个号的不管 */
function aliasReply(c: Chat, text: string): Turn | null {
  const m = /\[(\d+)\]/.exec(text);
  if (!m) return null;
  const n = Number(m[1]);
  const all = c.messages.flatMap((x) => (x.author === "you" ? [] : (x.body.cites ?? [])));
  const hit = all.find((x) => x.n === n);
  if (!hit) return null;
  const more = bookCite(9999, byKey("I.iii.3"));
  const steps: ChatStep[] = [{ agent: "think", text: "想了想" }, { agent: "read", text: `读了 [${n}] 的上下文` }, { agent: "write", text: "写好了" }];
  const t = scripted(steps, [`你说的 [${n}] 是${hit.src}那一段：「${hit.text.slice(0, 30)}……」`, `接着往下读，斯密紧接着讲水运把市场扩大[9999]。`], {});
  return { ...t, body: { ...t.body, cites: [hit, more] } };
}

// ---------- 后台的活（2.0.0 第 13 期）：说「去搜一下这三个问题、读完这五篇」派两个，这一回马上答完；几秒后一个个做完、出任务卡，
// 主角色空着时自己接一回（正在答就等它答完再接）。chat_tasks、chat_task_stop、chat_sources 照 phase13 的约定 ----------

type BgTask = { conv: string; view: TaskView; started: number; steps: { at: number; text: string }[]; end: number; report: string; summary: string; cites: ChatCite[]; cost: number };
const bgTasks: BgTask[] = [];
/** 做完时主角色正在答：等它答完再接一回 */
const autoNext = new Set<string>();
const BG_MAX = 4;

function bgTask(conv: string, kind: TaskView["kind"], title: string, steps: [number, string][], report: string, cites: ChatCite[], cost: number): BgTask {
  const started = Date.now() + 700;
  const t: BgTask = { conv, started, steps: steps.map(([at, text]) => ({ at, text })), end: steps[steps.length - 1][0] + 1400, report, summary: report.split(/\n{2,}/)[0].replace(/\s*\[\d+\]/g, ""), cites, cost, view: { uid: uid("task"), kind, title, status: "running", step: "" } };
  bgTasks.push(t);
  return t;
}

/** 「去搜一下……读完……」：派两个后台的活（一个搜、一个读），这一回说一句就结束 */
function bgReply(c: Chat, text: string): Turn | null {
  if (!/后台|去搜一下|读完这/.test(text)) return null;
  const running = bgTasks.filter((t) => t.conv === c.uid && t.view.status === "running").length;
  if (running + 2 > BG_MAX) return plain(`后台已经有 ${running} 个在跑了，一段对话最多 ${BG_MAX} 个。等它们做完再派。`);
  const [a, b, d] = [byKey("I.iii.1"), byKey("I.iii.2"), byKey("I.iii.3")];
  const pdf = pdfCite(4);
  const files = fileCites(6);
  const search = bgTask(
    c.uid,
    "search",
    "搜三个问题",
    [[0, "在网上搜「网购 市场范围 分工」：5 条"], [1600, `取回了 ${webPage.site} 的网页`], [3000, "在网上搜「Stigler 1951 vertical disintegration」：3 条"], [4400, "在知识库里找「市场范围」：2 段"], [5200, "写报告"]],
    `三个问题都有答案。网购确实把市场又扩大了一次：城市的统计公报里，网上零售额占社零的比重还在涨 [1]。\n\n斯密的原话是「分工受市场范围的限制」[2]；Stigler 1951 把它用在行业的一生上，网上搜到的二手介绍都指向同一篇。\n\n第三个问题（今天还成立吗）没有直接的实证，只有零散的讨论，没写进结论。`,
    [webCite(1), bookCite(2, a)],
    0.021,
  );
  const read = bgTask(
    c.uid,
    "read",
    "读完五篇",
    [[0, "读了《The Wealth of Nations》I.iii"], [2200, "读了 Stigler 1951 的摘抄"], [4400, "读了《示例：公民政治效能感的测量与比较》第 2 页"], [6600, "读了读书报告〈二、市场的范围〉"], [8400, "读了公开课字幕"], [9800, "写报告"]],
    `五篇里有四篇直接讲到市场范围。斯密先讲高地的散村 [1]，再讲水运把市场打开 [2]；读书报告把这两段串成了一条线 [3]，公开课在 42 秒处讲了同一句 [4]。\n\n效能感那篇和分工无关，只在第 2 页借了「范围」这个词 [5]，可以不看。\n\nStigler 的摘抄只有 8 条，没有原文，结论靠的是二手转述，要用的话最好补原文。`,
    [bookCite(1, b), bookCite(2, d), { ...files[0], n: 3 }, { ...files[1], n: 4 }, { ...pdf, n: 5 }],
    0.034,
  );
  const steps: ChatStep[] = [
    { agent: "think", text: "想了想" },
    { agent: "bg", text: `派到后台：${search.view.title}` },
    { agent: "bg", text: `派到后台：${read.view.title}` },
    { agent: "write", text: "写好了" },
  ];
  return scripted(steps, [`派了两个到后台：「${search.view.title}」「${read.view.title}」。做完会回到这段对话，你接着说别的就行。`], {});
}

/** 一个后台的活结束：存一条任务卡（作者是 task）；做完的主角色空着就接一回，正在答就等它答完 */
function closeBg(t: BgTask, status: ChatBgTask["status"]) {
  t.view = { ...t.view, status };
  const c = chats.find((x) => x.uid === t.conv);
  if (!c) return;
  const task: ChatBgTask = { uid: t.view.uid, kind: t.view.kind, title: t.view.title, status, summary: status === "done" ? t.summary : "", report: status === "done" ? t.report : "", costUsd: status === "done" ? t.cost : t.cost / 3 };
  c.messages.push({ position: nextPos(c), author: "task", body: seqOf(tableOf(c), { task, cites: status === "done" ? t.cites : [] }), createdAt: now() });
  c.updatedAt = now();
  if (status === "done") {
    if (sims.has(c.uid)) autoNext.add(c.uid);
    else autoTurn(c);
  }
  // 和 Rust 一样：任务卡存好、要接的那一回开好以后才发
  void emit("pith:task-done", { conversation: c.uid, task: t.view.uid });
}

/** 主角色自己接一回：只看历史，不加站主的话 */
function autoTurn(c: Chat) {
  const done = c.messages.flatMap((m) => (m.author === "task" && m.body.task && "status" in m.body.task && m.body.task.status === "done" ? [m.body.task] : []));
  const last = done[done.length - 1];
  if (!last) return;
  const left = bgTasks.filter((t) => t.conv === c.uid && t.view.status === "running").length;
  const { beats, body } = scripted(
    [{ agent: "think", text: "想了想" }, { agent: "read", text: `读了后台交回的「${last.title}」` }, { agent: "write", text: "写好了" }],
    [`「${last.title}」交回来了：${last.summary}${left ? `还有 ${left} 个在后台。` : ""}`],
    {},
  );
  sims.set(c.uid, { conv: c.uid, author: c.role, run: uid("run"), started: Date.now(), beats, end: beats[beats.length - 1].at + 300, reply: body });
  c.running = true;
}

/** 走一下所有在跑的后台的活：到哪一步、做完没 */
function tickBg() {
  const at = Date.now();
  for (const t of bgTasks) {
    if (t.view.status !== "running" || at < t.started) continue;
    const e = at - t.started;
    t.view.step = [...t.steps].reverse().find((s) => s.at <= e)?.text ?? "";
    if (e >= t.end) closeBg(t, "done");
  }
}

/** 这一问的回答：先查、再做交付卡、再写；问题里有「还是」就给一张问题卡 */
function reply(q: string, picked: string[]): Turn {
  const pool = materials.filter((x) => picked.length === 0 || picked.includes(x.kb));
  const hits = pool.filter((x) => [...q].some((ch) => ch.trim() && `${x.title}${x.body}`.includes(ch))).slice(0, 3);
  const name = kbs.find((k) => k.uid === picked[0])?.name;
  const query = q.replace(/[？?。，,！!]/g, "").slice(0, 16);
  // 知识库里找：《国富论》在范围里就挑两段讲分工和市场的
  const found = picked.length === 0 || wnFull.kbs.some((k) => picked.includes(k)) ? [byKey("I.iii.1"), byKey("I.i.3")] : [];
  const online = /网上|最新|联网|查一下|新闻/.test(q);
  const efficacy = /效能|PDF|pdf/.test(q);
  const files = /文件|字幕|白板|截图|读书报告/.test(q);
  const fileN = found.length + (online ? 1 : 0) + (efficacy ? 1 : 0) + 1;
  const steps: ChatStep[] = [
    { agent: "think", text: "想了想" },
    ...(online
      ? [
          { agent: "web", text: `在网上搜「${query}」：3 条` },
          { agent: "web", text: `取回了 ${webPage.site} 的网页` },
        ]
      : []),
    { agent: "search", text: `在知识库里找「${query}」：${found.length} 段` },
    { agent: "lib", text: `在文献库里找「${query}」：${hits.length} 条` },
  ];
  const either = q.split("还是");
  const sides = either.length === 2 ? [either[0].replace(/[，,、\s]+$/, "").split(/[，,]/).pop()!.trim() || "前一个", either[1].replace(/[？?]/g, "").trim() || "后一个"] : null;
  const ask: AskCard | null = sides
    ? {
        questions: [
          { question: "你想先从哪一边看？", header: "方向", multiSelect: false, options: sides.map((x, i) => ({ label: `${x}${i === 0 ? "（推荐）" : ""}`, description: i === 0 ? "知识库里这一边的段落多" : "要多查几处", preview: i === 0 ? `**${x}**\n\n- 斯密讲市场范围[1]\n- 别针厂的例子[2]` : undefined })) },
          { question: "在哪些地方找？", header: "范围", multiSelect: true, options: [{ label: "知识库", description: "读过的书、摘抄" }, { label: "文献库", description: "条目和 PDF" }, { label: "网上", description: "最新的、库里没有的" }] },
        ],
      }
    : null;
  if (!ask) steps.push({ agent: "save", text: `做了一张交付卡：${q.slice(0, 14)}` });
  else steps.push({ agent: "ask", text: "问你：方向" });
  steps.push({ agent: "write", text: "写好了" });
  const paragraphs = ask
    ? ["这个问题两头都能讲，先问你一句：你更想先看哪一边？选一个，我接着往下查。"]
    : [
        "这是 ?mock 里的模拟回答：照 Agent 循环的样子走一遍——想、查、做交付卡、写——问题本身没有被回答。",
        ...(online ? [`网上取回了 ${webPage.site} 的一页：${webPage.text.slice(0, 26)}……[${found.length + 1}]。页边注能打开网页、存进知识库。`] : []),
        found.length ? "知识库里最相关的是斯密讲市场范围的那一段[1]，和别针厂的例子[2]，点编号看原文和中译。" : "知识库里没有找到相关的段落。",
        ...(efficacy ? [`种进来的 PDF 里也有一段：内在效能和外在效能是分开的[${found.length + (online ? 2 : 1)}]。页边注点「在阅读器里打开」，跳到那一页、那一段亮着。`] : []),
        ...(files ? [`种进来的文件里：读书报告第二节讲水运和市场[${fileN}]，公开课在 42 秒处讲到同一句[${fileN + 1}]，白板上记了三个原因[${fileN + 2}]。`, `| 材料 | 位置 | 讲了什么 |\n| --- | --- | --- |\n| 读书报告 | 〈二、市场的范围〉第 1 段 | 水运打开了更大的市场[${fileN}] |\n| 公开课字幕 | 00:00:42 | 市场小，就养不起只干一件事的人[${fileN + 1}] |\n| 白板 | 第 1–3 行 | 熟练、省下换工的时间[${fileN + 2}] |`] : []),
        hits.length ? `文献库里沾边的有：${hits.map((h) => `**${h.title}**`).join("、")}。` : "文献库里没有找到沾边的条目。",
        "- 真的回答在正式版里（或开发版设 PITH_REAL_MODEL=1）\n- 下面的交付卡点「存进」，种子会飞进知识库",
      ];
  const body: ChatBody = {
    steps,
    paragraphs,
    cites: ask ? [] : [...found.map((p, i) => bookCite(i + 1, p)), ...(online ? [webCite(found.length + 1)] : []), ...(efficacy ? [pdfCite(found.length + (online ? 2 : 1))] : []), ...(files ? fileCites(fileN) : [])],
    ask: null,
    delivery: ask ? null : { kind: "answer", title: q.slice(0, 40), desc: "模拟回答：查了什么、找到了什么。", meta: "存下的回答 • Claude Sonnet 5.5", kb: name ? { uid: picked[0], name } : null, body: "" },
    model: "Claude Sonnet 5.5",
    costUsd: 0.0123,
    ending: ask ? "asked" : "done",
    note: null,
  };
  // 一格格出来（最后的「写好了」不在这里：写的时候界面自己补「在写」）
  const beats: Beat[] = [{ at: 0, step: steps[0] }, { at: 250, text: "我先找找。" }, { at: 900, reset: true }];
  let at = 950;
  for (const st of steps.slice(1, -1)) beats.push({ at: (at += 380), step: st });
  const full = paragraphs.join("\n\n");
  for (let i = 0; i < full.length; i += 3) beats.push({ at: (at += 40), text: full.slice(i, i + 3) });
  if (!ask) return { beats, body };
  // 问了：停在闸门上；答了同一回接着写
  return {
    beats,
    body: { ...body, steps: steps.slice(0, -1) },
    ask: {
      card: ask,
      at: at + 200,
      then: (a) => {
        if (a.skipped) return scripted([{ agent: "write", text: "写好了" }], ["好，你直接说。"], {});
        const side = (a.items[0]?.picked[0] ?? a.items[0]?.other ?? "").replace("（推荐）", "");
        const where = [...(a.items[1]?.picked ?? []), ...(a.items[1]?.other ? [a.items[1].other] : [])].join("、") || "知识库";
        return scripted([{ agent: "search", text: `在${where}里找「${side}」` }, { agent: "write", text: "写好了" }], [`照你选的，先从「${side}」看，在${where}里找（模拟）。`], {});
      },
    },
  };
}

// ---------- 一句话整理库（2.0.0 第 14 期）：权限表、写的工具、改库卡、回答里的改动行 ----------
// 规则在 Rust（harness 的权限一处查）；这里只照约定走：Never 模型看不到、Ask 出改库卡（勾了的才做）、Auto 直接做留一行。
// 改的是 mockIpc 里同一份假文献库（lib 由 mockIpc 接上），每次写都进文献库的 ⌘Z。

/** 文献库那边（mockIpc 接上）：条目、集合、跑一条文献库命令（不另记 ⌘Z）、记一步 ⌘Z、从 ⌘Z 里拿掉一步 */
export const lib = {
  firstItems: (_n: number): number[] => [],
  item: (_id: number): { title: string; tags: string[]; colls: string[] } => ({ title: "", tags: [], colls: [] }),
  /** 一条的字段（补全用）；不在、在回收站里的 gone */
  fields: (_id: number): { title: string; fields: Record<string, string>; gone: boolean } => ({ title: "", fields: {}, gone: true }),
  collectionId: (_name: string): number | null => null,
  run: (_cmd: string, _args: Args): unknown => undefined,
  step: (_label: string): object => ({}),
  drop: (_step: object): void => undefined,
  removeCollection: (_id: number): void => undefined,
};

/** 插件的中文名（照 defaults/plugins/<名>/.claude-plugin/plugin.json 的 pith.title） */
const PLUGIN_TITLE: Record<string, string> = { library: "文献库", kb: "知识库", basic: "基础", research: "调查", project: "项目" };
const perm = (tool: string, plugin: string, label: string, writes: PermRow["writes"], undo: PermRow["undo"], fixed = false, level?: PermLevel): PermRow => ({ tool, plugin, pluginTitle: PLUGIN_TITLE[plugin] ?? plugin, label, writes, undo, level: level ?? (undo === "none" ? "ask" : "auto"), fixed });
/** 站主 12-05：能撤的默认直接做，不能撤的默认先问 */
const perms: PermRow[] = [
  perm("library_update", "library", "改条目", "library", "library"),
  perm("library_tag", "library", "加减标签", "library", "library"),
  perm("library_collect", "library", "放进集合", "library", "library"),
  perm("library_merge", "library", "合并重复", "library", "library"),
  perm("library_trash", "library", "移进回收站", "library", "library"),
  // 2.0.0 第 17 期：Rust 默认照「能撤的 Auto」；?mock 先问，好看得到改库卡（设置 › Agent 的权限表里能改回 Auto）
  perm("library_complete", "library", "补全条目", "library", "library", false, "ask"),
  perm("kb_add", "kb", "种进知识库", "kb", "kb"),
  perm("kb_place", "kb", "放进另一个库", "kb", "kb"),
  perm("kb_stage", "kb", "改生长阶段", "kb", "kb"),
  perm("concept_start", "basic", "开概念研究", "research", "none"),
  perm("chat_preset", "basic", "换预设", "chat", "chat"),
  perm("report_write", "research", "报告进知识库", "kb", "kb"),
  perm("write_file", "project", "写文件", "project", "round", true, "auto"),
  perm("write_patch", "project", "改文件", "project", "round", true, "auto"),
  perm("bash_run", "project", "跑命令", "project", "round", true, "auto"),
];
const levelOf = (tool: string) => perms.find((p) => p.tool === tool)?.level ?? "ask";

/** 做过的写：撤销回答里那一行用 */
const changeLog = new Map<string, { conv: string; change: ChatChange; step: object; undo: () => void }>();
const itemTarget = (id: number) => ({ kind: "item" as const, id });

/** 写一次（一次调用算 ⌘Z 的一步）：tag 给这几条加标签；collect 放进集合（没有就新建） */
function libWrite(conv: string, tool: "library_tag" | "library_collect", ids: number[], name: string): ChatChange | null {
  if (tool === "library_tag") {
    const targets = ids.filter((id) => !lib.item(id).tags.includes(name));
    if (!targets.length) return null;
    const step = lib.step("加标签");
    lib.run("tags_add", { targets: targets.map(itemTarget), name });
    const change: ChatChange = { id: uid("chg"), tool, summary: `加减标签 · 改了 ${targets.length} 条`, undoable: true, undone: false };
    changeLog.set(change.id, { conv, change, step, undo: () => lib.run("tags_remove", { targets: targets.map(itemTarget), name }) });
    return change;
  }
  const had = lib.collectionId(name);
  const targets = ids.filter((id) => !lib.item(id).colls.includes(name));
  if (had !== null && !targets.length) return null;
  const step = lib.step(had === null ? "新建集合" : "放进集合");
  const coll = had ?? (lib.run("collections_create", { name, parentId: null }) as number);
  lib.run("collections_add", { id: coll, targets: targets.map(itemTarget) });
  const change: ChatChange = { id: uid("chg"), tool, summary: `放进集合 · 改了 ${targets.length} 条`, undoable: true, undone: false };
  changeLog.set(change.id, {
    conv,
    change,
    step,
    undo: () => {
      lib.run("collections_remove", { id: coll, targets: targets.map(itemTarget) });
      if (had === null) lib.removeCollection(coll);
    },
  });
  return change;
}

/** 改库卡的项：试写一遍（这里是照现在的样子算），已经是那样的不出 */
function cardItems(tool: "library_tag" | "library_collect", ids: number[], name: string): ChangeItem[] {
  return ids.flatMap((id) => {
    const it = lib.item(id);
    const now = tool === "library_tag" ? it.tags : it.colls;
    if (now.includes(name)) return [];
    return [{ id: `i${id}`, target: it.title, field: tool === "library_tag" ? "标签" : "集合", before: now.length ? now.join("、") : null, after: [...now, name].join("、") }];
  });
}

/** 「把这几篇打上『就业』放进新集合」：先 library_tag、再 library_collect，各照自己的档走 */
function libraryReply(c: Chat, text: string): Turn | null {
  if (!/打上|标签/.test(text) || !/集合/.test(text)) return null;
  const name = /[『「“"]([^』」”"]+)[』」”"]/.exec(text)?.[1] ?? "就业";
  const ids = lib.firstItems(3);
  const tools = ["library_tag", "library_collect"] as const;
  const LABEL = { library_tag: "加标签", library_collect: "放进集合" } as const;
  const said = (tool: (typeof tools)[number], ch: ChatChange | null, n: number) =>
    !ch ? (tool === "library_tag" ? `这几篇已经有「${name}」了。` : `这几篇已经在「${name}」里了。`) : tool === "library_tag" ? `这 ${n} 篇打上了「${name}」。` : `放进了集合「${name}」。`;
  const THINK: ChatStep[] = [{ agent: "think", text: "想了想" }];
  /** 从第 k 个工具接着走；steps、changes、notes 是到这里为止的；first：这一回的头一段（答了卡接着写的不再「想了想」） */
  const go = (k: number, steps: ChatStep[], changes: ChatChange[], notes: string[], first = true): Turn => {
    for (; k < tools.length; k++) {
      const tool = tools[k];
      const level = levelOf(tool);
      if (level === "never") {
        notes.push(tool === "library_tag" ? "加减标签关着，标签没动。" : "放进集合关着，没放进集合。");
        continue;
      }
      if (level === "auto") {
        const n = tool === "library_tag" ? ids.filter((id) => !lib.item(id).tags.includes(name)).length : ids.filter((id) => !lib.item(id).colls.includes(name)).length;
        const ch = libWrite(c.uid, tool, ids, name);
        if (ch) {
          changes.push(ch);
          steps.push({ agent: "lib", text: `${LABEL[tool]}：${n} 条` });
        }
        notes.push(said(tool, ch, n));
        continue;
      }
      const items = cardItems(tool, ids, name);
      if (!items.length) {
        notes.push(said(tool, null, 0));
        continue;
      }
      const head = scripted([...(first ? THINK : []), ...steps, { agent: "ask", text: `问你：${LABEL[tool]}` }], [], { changes: [...changes] });
      const beats = withChanges(head.beats, changes);
      const card: AskCard = { kind: "change", tool, title: `${LABEL[tool]} · ${items.length} 条`, questions: [], changes: items };
      const at = beats[beats.length - 1].at + 200;
      return {
        beats,
        body: { ...head.body, ending: "asked" },
        ask: {
          card,
          at,
          then: (a) => {
            const picked = items.filter((x) => (a.checked ?? []).includes(x.id)).map((x) => Number(x.id.slice(1)));
            const ch = picked.length ? libWrite(c.uid, tool, picked, name) : null;
            const rest: ChatStep[] = ch ? [{ agent: "lib", text: `${LABEL[tool]}：${picked.length} 条` }] : [];
            return go(k + 1, rest, ch ? [ch] : [], [...notes, picked.length ? said(tool, ch, picked.length) : tool === "library_tag" ? "标签没改，你没要。" : "没放进集合，你没要。"], false);
          },
        },
      };
    }
    const t = scripted([...(first ? THINK : []), ...steps, { agent: "write", text: "写好了" }], [`${notes.join("")}（模拟）`], { changes });
    return { ...t, beats: withChanges(t.beats, changes) };
  };
  return go(0, [{ agent: "lib", text: "查文献库：3 条" }], [], []);
}

// ---------- 补全条目（2.0.0 第 17 期，工具 library_complete）：查这批缺的核心字段，照档走（Auto 直接补、Ask 出改库卡） ----------
// 补哪几项是写死的几条合成数据（Rust 才真去查 Crossref、对 PDF 第一页、看作者写法）；已经有的字段不提。
const COMPLETE: { id: string; item: number; key: string; label: string; after: string }[] = [
  { id: "c5-volume", item: 5, key: "volume", label: "卷", after: "36" },
  { id: "c5-issue", item: 5, key: "issue", label: "期", after: "2" },
  { id: "c5-pages", item: 5, key: "pages", label: "页码", after: "45-70" },
  { id: "c3-pages", item: 3, key: "numPages", label: "页数", after: "212" },
];
const completeFixes = () =>
  COMPLETE.flatMap((f) => {
    const it = lib.fields(f.item);
    return it.gone || it.fields[f.key] ? [] : [{ ...f, title: it.title }];
  });

/** 补一次（一次调用算 ⌘Z 的一步） */
function completeWrite(conv: string, fixes: ReturnType<typeof completeFixes>): ChatChange {
  const step = lib.step("补全条目");
  const byItem = new Map<number, Record<string, string>>();
  for (const f of fixes) byItem.set(f.item, { ...(byItem.get(f.item) ?? {}), [f.key]: f.after });
  for (const [id, fields] of byItem) lib.run("items_update", { id, patch: { fields } });
  const change: ChatChange = { id: uid("chg"), tool: "library_complete", summary: `补全条目 · 改了 ${byItem.size} 条`, undoable: true, undone: false };
  changeLog.set(change.id, {
    conv,
    change,
    step,
    undo: () => {
      for (const [id, fields] of byItem) lib.run("items_update", { id, patch: { fields: Object.fromEntries(Object.keys(fields).map((k) => [k, ""])) } });
    },
  });
  return change;
}

/** 「把这批补全」：查缺项 → 照 library_complete 的档 */
function completeReply(c: Chat, text: string): Turn | null {
  if (!text.includes("补全")) return null;
  const fixes = completeFixes();
  const THINK: ChatStep[] = [{ agent: "think", text: "想了想" }];
  const WRITE: ChatStep = { agent: "write", text: "写好了" };
  const n = new Set(fixes.map((f) => f.item)).size;
  if (!fixes.length) return scripted([...THINK, { agent: "lib", text: "查这批的缺项：都齐了" }, WRITE], ["这批条目的核心字段都齐了。（模拟）"], {});
  const look: ChatStep = { agent: "lib", text: `查这批的缺项：${n} 条` };
  const level = levelOf("library_complete");
  if (level === "never") return scripted([...THINK, look, WRITE], ["补全条目关着，没改。（模拟）"], {});
  const done = (picked: typeof fixes, first: boolean): Turn => {
    const ch = picked.length ? completeWrite(c.uid, picked) : null;
    const steps: ChatStep[] = [...(first ? [...THINK, look] : []), ...(ch ? [{ agent: "lib" as const, text: `补全：${picked.length} 项` }] : []), WRITE];
    const t = scripted(steps, [ch ? `补上了 ${picked.length} 项（Crossref）。（模拟）` : "没改，你没要。（模拟）"], { changes: ch ? [ch] : [] });
    return ch ? { ...t, beats: withChanges(t.beats, [ch]) } : t;
  };
  if (level === "auto") return done(fixes, true);
  const items: ChangeItem[] = fixes.map((f) => ({ id: f.id, target: f.title, field: f.label, before: null, after: f.after }));
  const head = scripted([...THINK, look, { agent: "ask", text: "问你：补全条目" }], [], {});
  const card: AskCard = { kind: "change", tool: "library_complete", title: `补全条目 · ${items.length} 项`, questions: [], changes: items };
  return {
    beats: head.beats,
    body: { ...head.body, ending: "asked" },
    ask: { card, at: head.beats[head.beats.length - 1].at + 200, then: (a) => done(fixes.filter((f) => (a.checked ?? []).includes(f.id)), false) },
  };
}

/** 改动行在写完那一格出来：第 i 个改动挂在第 i+1 个「lib」格上（第一个「lib」是查） */
function withChanges(beats: Beat[], changes: ChatChange[]): Beat[] {
  const at = beats.filter((b) => b.step?.agent === "lib").map((b) => b.at);
  return [...beats, ...changes.map((change, i) => ({ at: (at[i + 1] ?? at[at.length - 1] ?? 0) + 120, change }))].sort((a, b) => a.at - b.at);
}

/** 走到哪了：停在闸门上时不往前走 */
const elapsed = (sim: Sim) => (sim.ask ? Math.min(Date.now() - sim.started, sim.ask.at) : Date.now() - sim.started);

function liveOf(sim: Sim, t: number): ChatLive {
  let text = "";
  let board: ChatBoardItem[] = [];
  let plan: ChatPlanItem[] = [];
  const steps: ChatStep[] = [];
  const guests: { author: string; body: ChatBody }[] = [];
  const changes: ChatChange[] = [];
  for (const b of sim.beats) {
    if (b.at > t) break;
    if (b.change) changes.push(b.change);
    if (b.guest) guests.push(b.guest);
    if (b.plan) plan = b.plan;
    if (b.step) steps.push(b.step);
    if (b.text) text += b.text;
    if (b.reset) text = "";
    if (b.board) board = board.some((x) => x.id === b.board!.id) ? board.map((x) => (x.id === b.board!.id ? b.board! : x)) : [...board, b.board];
  }
  const waiting = sim.ask && t >= sim.ask.at ? sim.ask.card : null;
  // 正在写的也照这一支的表换号（和存下的一样）
  const c = chats.find((x) => x.uid === sim.conv);
  if (c) {
    const table = tableOf(c, sim.into);
    guests.splice(0, guests.length, ...guests.map((g) => ({ ...g, body: seqOf(table, g.body) })));
    const numbered = seqOf(table, { cites: sim.reply.cites, paragraphs: [text] });
    text = numbered.paragraphs?.[0] ?? text;
  }
  // 接着写进停住的那一条：先把那一条的步骤和字摆上，界面上只画这一回（不各显示一份）
  const old = sim.into && c ? c.messages.find((m) => m.position === sim.into)?.body : undefined;
  if (old) return { run: sim.run, author: sim.author, steps: [...(old.steps ?? []), ...steps], text: [...(old.paragraphs ?? []), text].filter((x) => x.trim()).join("\n\n"), startedAt: new Date(sim.started).toISOString(), ask: waiting, board, plan, guests, changes: [...(old.changes ?? []), ...changes], into: sim.into };
  return { run: sim.run, author: sim.author, steps, text, startedAt: new Date(sim.started).toISOString(), ask: waiting, board, plan, guests, changes };
}

/** 答了：接着写的几格接在后面，这一回接着走 */
function goOn(sim: Sim, a: AskAnswer & Partial<ChangeAnswer>) {
  const g = sim.ask!;
  const next = g.then(a);
  const asked = { card: g.card, callId: uid("call"), answer: a };
  const shift = g.at;
  sim.beats = [...sim.beats.filter((b) => b.at <= shift), ...next.beats.map((b) => ({ ...b, at: b.at + shift + 100 }))];
  sim.end = sim.beats[sim.beats.length - 1].at + 300;
  const carried: Partial<ChatBody> = { ...(next.body.report ? { report: next.body.report } : {}), ...(next.body.board ? { board: next.body.board } : {}), ...(next.body.plan ? { plan: next.body.plan } : {}), ...(next.body.model ? { model: next.body.model, costUsd: next.body.costUsd } : {}) };
  sim.reply = { ...sim.reply, ...carried, steps: [...(sim.reply.steps ?? []), ...(next.body.steps ?? [])], paragraphs: [...(sim.reply.paragraphs ?? []), ...(next.body.paragraphs ?? [])], asks: [...(sim.reply.asks ?? []), asked], changes: [...(sim.reply.changes ?? []), ...(next.body.changes ?? [])], ending: "done", waiting: false };
  if (next.after) sim.after = next.after;
  sim.ask = stamp(next.ask);
}

/** 答完（或停了）：存成一条消息 */
function finish(sim: Sim, stopped = false) {
  sims.delete(sim.conv);
  const c = chats.find((x) => x.uid === sim.conv);
  if (!c) return;
  let body = sim.reply;
  const resumed = sim.into;
  if (stopped) {
    const l = liveOf(sim, elapsed(sim));
    body = { steps: l.steps, paragraphs: l.text.split(/\n{2,}/).filter((p) => p.trim()), cites: [], model: sim.reply.model, costUsd: 0.004, ending: "stopped", note: "已经写出来的留着。" };
    // 停在 ASK 卡上：卡片留着，答了接着写进这一条
    if (l.ask && sim.ask) {
      body = { ...body, asks: [...(sim.reply.asks ?? []), { card: sim.ask.card, callId: uid("call"), answer: null }], waiting: true, ending: "asked", note: null };
      parked.set(c.uid, sim.ask);
      c.pending = sim.ask.card;
    }
  }
  // 请来的角色说的：各存一条，排在这一回前面（停了只存已经说完的）
  const said = sim.beats.filter((b) => b.guest && (!stopped || b.at <= elapsed(sim))).map((b) => b.guest!);
  // 号照这一支的表接着编（2.0.3）：请来的先编，回答接在后面
  const table = tableOf(c, resumed);
  for (const g of said) c.messages.push({ position: nextPos(c), author: g.author, body: seqOf(table, g.body), createdAt: now() });
  body = seqOf(table, body);
  const last = c.messages[c.messages.length - 1];
  if (resumed && last?.position === resumed) {
    const old = last.body;
    last.body = { ...body, steps: [...(old.steps ?? []), ...(body.steps ?? [])], paragraphs: [...(old.paragraphs ?? []), ...(body.paragraphs ?? [])], asks: [...(old.asks ?? []).map((x, i, all) => (i === all.length - 1 && !x.answer ? { ...x, answer: body.asks?.[0]?.answer ?? null } : x)), ...(body.asks ?? []).slice(1)], changes: [...(old.changes ?? []), ...(body.changes ?? [])], waiting: body.waiting ?? false };
  } else c.messages.push({ position: nextPos(c), author: sim.author, body, createdAt: now() });
  if (!stopped) sim.after?.();
  c.running = false;
  c.updatedAt = now();
  // 后台做完时它正在答：答完接一回
  if (autoNext.delete(c.uid)) autoTurn(c);
}

function tick(conv: unknown) {
  const sim = sims.get(String(conv));
  if (sim && !sim.ask && Date.now() - sim.started > sim.end) finish(sim);
}

/** 站主直接发了新消息：等着的卡收掉（记成没回答） */
function retire(c: Chat) {
  const sim = sims.get(c.uid);
  if (sim?.ask && Date.now() - sim.started >= sim.ask.at) finish(sim, true);
  if (!c.pending) return;
  const last = c.messages[c.messages.length - 1];
  if (last?.body.asks?.length) last.body = { ...last.body, waiting: false, asks: last.body.asks.map((x, i, all) => (i === all.length - 1 && !x.answer ? { ...x, retired: true } : x)) };
  parked.delete(c.uid);
  c.pending = null;
}

// ---------- 重答留旧版本、上下文的小环和压缩（2.0.0 第 10 期） ----------

/** 重答过的地方：对话 → 第几条（站主那一句在这一支里的下标）→ 几版（每版是从那一句往后的一截）、看着第几版 */
const forks = new Map<string, Map<number, { versions: ChatMessage[][]; shown: number }>>();
const forksOf = (c: Chat) => forks.get(c.uid) ?? (forks.set(c.uid, new Map()), forks.get(c.uid)!);
/** 新消息的位置：看着的和收起来的几版里都没用过的 */
function nextPos(c: Chat) {
  const all = [...c.messages, ...[...forksOf(c).values()].flatMap((g) => g.versions.flat())].map((m) => m.position);
  return Math.max(0, ...all) + 1;
}
/** 站主那一句上标几版（往下更深的那几处收起来的版本不留：模拟的只记一层） */
function markVariants(c: Chat, at: number) {
  const fs = forksOf(c);
  for (const k of [...fs.keys()]) if (k > at) fs.delete(k);
  c.messages.forEach((m, i) => {
    const g = fs.get(i);
    m.variants = g && g.versions.length > 1 ? { index: g.shown + 1, positions: g.versions.map((v) => v[0].position) } : null;
  });
}
/** 模拟的估法：每回答一回算 6000（查到的、工具结果），加上字数。窗口照现在挑的预设（换了当下就变）；没对话（首页）只算系统和工具 */
function contextOf(c: Chat | null, preset: string): ChatContext {
  const last = c?.summaries?.[c.summaries.length - 1];
  const from = c && last ? c.messages.findIndex((m) => m.position === last.upto) + 1 : 0;
  const rest = c ? c.messages.slice(from) : [];
  const chat = rest.reduce((n, m) => n + (m.author === "you" ? 40 : 6000) + Math.round(JSON.stringify(m.body.paragraphs ?? m.body.text ?? "").length * 1.3), 0);
  const summary = last ? 900 + Math.round(last.text.length * 1.3) : 0;
  const system = 3400;
  const tools = 11_200;
  return { window: presetWindow(preset), system, tools, summary, chat, used: system + tools + summary + chat, threshold: 0.8, canCompact: rest.filter((m) => m.author === "you").length >= 2 };
}

const summary = (c: Chat): ChatSummary => ({ uid: c.uid, title: c.title, role: c.role, skill: c.skill, refUid: c.refUid, project: c.project ?? null, stage: c.stage, createdAt: c.createdAt, updatedAt: c.updatedAt });
/** 实际用的预设（2.0.0 第 15 期）：这段换过的，没换过跟着主角色的（角色的改了，没换过的对话跟着变） */
/** 覆盖的预设、角色的预设被删了：跟回角色的，再不在就用 Flash Max（和后端一样） */
const rolePreset = (r: string) => {
  const m = roles.find((x) => x.uid === r)?.model;
  return m && hasPreset(m) ? m : DAILY;
};
const effective = (c: Chat) => ((c.presetEffective = c.preset && hasPreset(c.preset) ? c.preset : rolePreset(c.role)), c);
const find = (u: unknown) => effective(chats.find((c) => c.uid === u) ?? (() => { throw "这段对话不存在了。"; })());
const say = (c: Chat, text: string, role: string, command: string | null = null, refs: ChatRef[] = []) => {
  if (sims.has(c.uid)) throw "上一句还在回答。等它答完，或者先点停。";
  c.messages.push({ position: nextPos(c), author: "you", body: { text, role, command: command || null, ...(refs.length ? { refs } : {}) }, createdAt: now() });
  autoNext.delete(c.uid);
  const { beats, body, after, ask }: Turn = researchReply(c, text, command) ?? bgReply(c, text) ?? refReply(refs) ?? aliasReply(c, text) ?? guestReply(text, role) ?? wordReply(c, text) ?? libraryReply(c, text) ?? completeReply(c, text) ?? planReply(text) ?? initReply(c, text, command) ?? handoffReply(c, text, command) ?? organizeReply(c, command) ?? skillReply(c, text) ?? pageReply(c, text) ?? workReply(c, text) ?? spendReply(text) ?? reply(text, c.kbs);
  sims.set(c.uid, { conv: c.uid, author: role, run: uid("run"), started: Date.now(), beats, end: beats[beats.length - 1].at + 300, reply: body, after, ask: stamp(ask) });
  c.running = true;
  c.updatedAt = now();
};

/** 模拟的后台读 PDF：28 份，第 9 份是扫描件（识别中） */
const pdfIx = { done: 6, page: 4, paused: false };
function pdfIndex() {
  const files = 28;
  if (!pdfIx.paused && pdfIx.done < files) {
    pdfIx.page += 3;
    if (pdfIx.page > 24) {
      pdfIx.done += 1;
      pdfIx.page = 1;
    }
  }
  const reading = !pdfIx.paused && pdfIx.done < files;
  const scan = pdfIx.done === 8;
  return {
    files, done: pdfIx.done, locked: 1, failed: 0, pages: pdfIx.done * 21, ocrPages: 37, paused: pdfIx.paused, warming: false, error: null,
    current: reading ? { title: scan ? "国富论（扫描本）" : "Political Efficacy and Participation", page: pdfIx.page, pages: 24, ocr: scan } : null,
  };
}

export const chatHandlers: Record<string, (a: Args) => unknown> = {
  chat_list: () => [...chats].sort((a, b) => b.updatedAt.localeCompare(a.updatedAt)).map(summary),
  chat_get: ({ uid: u }) => (tickBg(), tick(u), structuredClone(find(u))),
  chat_running: () => (tickBg(), [...sims.keys()]),
  chat_live: ({ uid: u }) => {
    tickBg();
    tick(u);
    const sim = sims.get(String(u));
    return sim ? liveOf(sim, elapsed(sim)) : null;
  },
  // card：这个回答冲着的那张卡的号（给了就得是正等着的那一张：连点两下、答给收起来的卡都拒）
  chat_answer: ({ uid: u, answer, card }) => {
    const c = find(u);
    const a = answer as AskAnswer & Partial<ChangeAnswer>;
    const sim = sims.get(c.uid);
    const gone = "这张卡已经收起来了。";
    if (sim?.ask && Date.now() - sim.started >= sim.ask.at) {
      if (card && sim.ask.card.id !== card) throw gone;
      goOn(sim, a);
    } else {
      const g = parked.get(c.uid);
      if (sim || !g || (card && g.card.id !== card)) throw gone;
      parked.delete(c.uid);
      c.pending = null;
      const next = g.then(a);
      const s2: Sim = { conv: c.uid, author: c.messages[c.messages.length - 1].author, run: uid("run"), started: Date.now(), beats: next.beats, end: next.beats[next.beats.length - 1].at + 300, reply: { ...next.body, asks: [{ card: g.card, callId: uid("call"), answer: a }] }, after: next.after, ask: stamp(next.ask), into: c.messages[c.messages.length - 1].position };
      sims.set(c.uid, s2);
      c.running = true;
    }
    return structuredClone(c);
  },
  // 2.0.0 第 14 期：权限表、撤销回答里那一行改动
  agent_permissions: () => structuredClone(perms.filter((p) => !pluginsOff.has(p.plugin))),
  // 2.0.0 第 15 期：说明书（角色是这里的同一份）、技能的复制和改
  agent_handbook: () => handbook(roles),
  ...handbookHandlers,
  agent_permission_set: ({ tool, level }) => {
    const p = perms.find((x) => x.tool === tool) ?? (() => { throw "没有这个工具。"; })();
    if (p.fixed) throw "这一行是项目的规矩，改不了。";
    if (level === "auto" && p.undo === "none") throw "撤不回的工具不能直接做。";
    p.level = level as PermLevel;
    return structuredClone(perms.filter((x) => !pluginsOff.has(x.plugin)));
  },
  chat_change_undo: ({ uid: u, change }) => {
    const c = find(u);
    if (sims.has(c.uid)) throw "这一回还在答，答完再撤。";
    const r = changeLog.get(String(change));
    if (!r || r.conv !== c.uid) throw "找不到这一行改动。";
    if (!r.change.undoable) throw "这一行撤不了。";
    if (r.change.undone) return structuredClone(c);
    r.undo();
    lib.drop(r.step);
    r.change.undone = true;
    for (const m of c.messages) if (m.body.changes?.some((x) => x.id === r.change.id)) m.body = { ...m.body, changes: m.body.changes.map((x) => (x.id === r.change.id ? { ...x, undone: true } : x)) };
    return structuredClone(c);
  },
  // 重答：站主那一句另起一版（改过的用 text），旧的那一截收起来
  chat_retry: ({ uid: u, position, text }) => {
    const c = find(u);
    retire(c);
    if (c.running) throw "上一句还在回答。等它答完，或者先点停。";
    const k = c.messages.findIndex((m) => m.position === position && m.author === "you");
    if (k < 0) throw "那一句不在看着的这一支上了。";
    const fs = forksOf(c);
    const g = fs.get(k) ?? { versions: [c.messages.slice(k)], shown: 0 };
    g.versions[g.shown] = c.messages.slice(k);
    const old = c.messages[k];
    c.messages = c.messages.slice(0, k);
    say(c, String(text ?? "").trim() || old.body.text || "", old.body.role ?? c.role, old.body.command ?? null);
    g.versions.push(c.messages.slice(k));
    g.shown = g.versions.length - 1;
    fs.set(k, g);
    // 回答写进来时同一截跟着长：换着看之前先存回去（chat_variant）
    markVariants(c, k);
    return structuredClone(c);
  },
  chat_variant: ({ uid: u, position }) => {
    const c = find(u);
    if (c.running) throw "正在回答，等它答完再换着看。";
    const fs = forksOf(c);
    for (const [k, g] of fs) {
      const to = g.versions.findIndex((v) => v[0]?.position === position);
      if (to < 0) continue;
      g.versions[g.shown] = c.messages.slice(k);
      c.messages = [...c.messages.slice(0, k), ...g.versions[to]];
      g.shown = to;
      markVariants(c, k);
      return structuredClone(c);
    }
    throw "那一版不在了。";
  },
  chat_context: ({ uid: u, preset, role }) => {
    const c = u ? find(u) : null;
    return contextOf(c, String(preset || (c ? c.presetEffective : rolePreset(String(role || "pith")))));
  },
  chat_compact: ({ uid: u }) => {
    const c = find(u);
    if (c.running) throw "正在回答，等它答完再压缩。";
    const before = contextOf(c, c.presetEffective);
    if (!before.canCompact) throw "没有可以压的回合。";
    const lastYou = c.messages.map((m) => m.author).lastIndexOf("you");
    const upto = c.messages[lastYou - 1].position;
    const text = `## 目标\n弄清站主问的那件事，接着往下做（模拟）。\n## 定了什么\n照站主的原话和问过他的回答。\n## 查到什么\n读过的几段，编号照旧能引用${[...tableOf(c).values()].slice(0, 2).map((n) => `[${n}]`).join("")}。\n## 还没做的\n接着最后一问。`;
    c.summaries = [...(c.summaries ?? []), { upto, text }];
    return structuredClone(c);
  },
  chat_skills: ({ project }) => skillFiles(project ? String(project) : null),
  project_background: ({ project }) => structuredClone(background.get(String(project)) ?? []),
  project_background_stop: ({ id }) => {
    for (const [p, list] of background) {
      const b = list.find((x) => x.id === id);
      if (b) {
        b.status = "stopped";
        bgChanged(p);
        return;
      }
    }
    throw "这个后台命令不在了。";
  },
  // 浏览器里没有预览窗：另开一页（只认本机地址）
  preview_open: ({ url }) => {
    if (!/^https?:\/\/(localhost|127\.0\.0\.1|\[::1\])[:/]/.test(String(url))) throw "只开本机的网页（http://localhost:端口/…）。";
    window.open(`${location.pathname}?mock&window=preview&u=${encodeURIComponent(String(url))}`, "pith-preview");
  },
  preview_browser: ({ url }) => void window.open(String(url), "_blank"),
  preview_guard: () => undefined,
  prompt_list: () => structuredClone([...prompts].sort((a, b) => b.updatedAt.localeCompare(a.updatedAt))),
  prompt_save: ({ name, body }) => {
    const text = String(body).trimEnd();
    if (!text.trim()) throw "提示词是空的。";
    const p: Prompt = { uid: uid("pr"), name: (String(name).trim() || text.trim().split("\n")[0]).slice(0, 40), body: text, updatedAt: now() };
    prompts.push(p);
    return structuredClone(p);
  },
  prompt_update: ({ uid: u, name, body }) => {
    const p = prompts.find((x) => x.uid === u);
    if (!p) throw "这条提示词不在了。";
    if (typeof body === "string") p.body = body.trimEnd();
    if (typeof name === "string") p.name = (name.trim() || p.body.trim().split("\n")[0]).slice(0, 40);
    p.updatedAt = now();
    return structuredClone(p);
  },
  prompt_delete: ({ uid: u }) => {
    const i = prompts.findIndex((x) => x.uid === u);
    if (i >= 0) prompts.splice(i, 1);
  },
  // 回答下面的「撤销」（2.0.0 第 6 期）：merged.csv 第一次点算「后来又改过」，带 force 才撤销
  project_undo: ({ conversation, position, force }) => {
    const c = find(String(conversation));
    if (c.running) throw "这段对话正在回答，等它停下再撤销。";
    const m = c.messages.find((x) => x.position === position);
    const u = m?.body.undo;
    if (!m || !u) throw "这一回没有改文件。";
    if (u.undone) throw "这一回已经撤销过了。";
    const changed = u.files.filter((f) => f.path === "merged.csv").map((f) => f.path);
    if (changed.length && !force) return { done: false, count: 0, changed };
    m.body = { ...m.body, undo: { ...u, undone: true } };
    return { done: true, count: u.files.length, changed: [] };
  },
  chat_skill_save: ({ uid: u, position }) => {
    const c = find(u);
    const m = c.messages.find((x) => x.position === position);
    const sk = m?.body.skill;
    if (!m || !sk) throw "那条消息里没有技能的提议。";
    m.body = { ...m.body, skill: { ...sk, saved: sk.path } };
    addProjectSkill(c.project ?? null, sk.name, sk.description, sk.body);
    return structuredClone(c);
  },
  chat_tasks: ({ uid: u }) => (tickBg(), bgTasks.filter((t) => t.conv === u).map((t) => structuredClone(t.view))),
  chat_task_stop: ({ task }) => {
    const t = bgTasks.find((x) => x.view.uid === task);
    if (!t) throw "这个后台的活不在了。";
    if (t.view.status === "running") closeBg(t, "stopped");
  },
  // 证据账里 cited 的：模拟的拿这段对话里出现过的编号（回答的、任务卡的），按资料分组
  chat_sources: ({ uid: u }) => (tickBg(), groupSources(find(u).messages.flatMap((m) => (m.author === "you" ? [] : (m.body.cites ?? []))))),
  chat_stop: ({ uid: u }) => {
    const sim = sims.get(String(u));
    if (sim) finish(sim, true);
  },
  chat_start: ({ text, role, kbs: picked, skill, project, command, refs, preset }) => {
    if (preset && !hasPreset(String(preset))) throw "没有这个预设。";
    const c: Chat = effective({ uid: uid("c"), title: String(text).slice(0, 40), role: String(role), kbs: picked as string[], skill: (skill as Chat["skill"]) ?? null, refUid: null, project: projects.some((p) => p.uid === project) ? String(project) : null, stage: 0, createdAt: now(), updatedAt: now(), running: false, preset: preset ? String(preset) : null, presetEffective: "", messages: [] });
    chats.push(c);
    if (skill) c.messages.push({ position: 1, author: "you", body: { text: String(text), role: String(role) }, createdAt: now() });
    else say(c, String(text), String(role), (command as string | null) ?? null, (refs as ChatRef[] | undefined) ?? []);
    return structuredClone(c);
  },
  chat_send: ({ uid: u, text, role, kbs, command, refs }) => {
    const c = find(u);
    // 和 Rust 一样：还在回答时不收（以前模拟的不拦，藏住了书页提问丢字的问题）
    retire(c);
    if (c.running) throw "上一句还在回答。等它答完，或者先点停。";
    if (Array.isArray(kbs)) c.kbs = kbs as string[];
    say(c, String(text), (role as string | null) ?? c.role, (command as string | null) ?? null, (refs as ChatRef[] | undefined) ?? []);
    return structuredClone(c);
  },
  // 输入框下面换预设（2.0.0 第 15 期）：只这段；null 跟回主角色
  chat_set_preset: ({ uid: u, preset }) => {
    const c = find(u);
    if (preset && !hasPreset(String(preset))) throw "没有这个预设。";
    c.preset = preset ? String(preset) : null;
    return structuredClone(effective(c));
  },
  chat_open_ref: ({ skill, refUid, title }) => {
    const had = chats.find((c) => c.skill === skill && c.refUid === refUid);
    if (had) return had.uid;
    const c: Chat = { uid: uid("c"), title: String(title), role: "pith", kbs: [], skill: skill as Chat["skill"], refUid: String(refUid), stage: 0, createdAt: now(), updatedAt: now(), running: false, preset: null, presetEffective: DAILY, messages: [] };
    chats.push(c);
    return c.uid;
  },
  chat_link: ({ uid: u, skill, refUid }) => {
    const c = find(u);
    c.skill = skill as Chat["skill"];
    c.refUid = String(refUid);
  },
  chat_rename: ({ uid: u, title }) => void (find(u).title = String(title)),
  chat_delete: ({ uid: u }) => void chats.splice(chats.indexOf(find(u)), 1),
  // 每个角色都有预设：没设的填 Flash Max；新建、改都得挑一个（2.0.0 第 15 期）
  role_list: () => roles.map((r) => ({ ...r, model: r.model || DAILY })),
  role_save: ({ role }) => {
    const r = role as Role;
    if (!r.model) throw "角色要挑一个预设。";
    if (!hasPreset(r.model)) throw "没有这个预设。";
    const i = roles.findIndex((x) => x.uid === r.uid);
    const saved = { ...r, uid: r.uid || uid("r"), mark: r.mark || r.name.slice(0, 1), edited: r.builtin };
    if (i >= 0) roles[i] = saved;
    else roles.push(saved);
    return saved;
  },
  role_delete: ({ uid: u }) => {
    const i = roles.findIndex((x) => x.uid === u);
    if (i >= 0 && !roles[i].builtin) roles.splice(i, 1);
    else if (i >= 0) roles[i] = { ...roles[i], edited: false };
  },
  kb_list: () => kbs.map((k) => ({ ...k, count: materials.filter((x) => x.kbs.includes(k.uid)).length })),
  kb_create: ({ name, note }) => {
    const k = { uid: uid("kb"), name: String(name), note: String(note ?? ""), createdAt: now() };
    kbs.push(k);
    return k.uid;
  },
  kb_update: ({ uid: u, name, note }) => Object.assign(kbs.find((k) => k.uid === u)!, { name, note }),
  kb_delete: ({ uid: u }) => {
    kbs.splice(kbs.findIndex((k) => k.uid === u), 1);
    for (let i = materials.length - 1; i >= 0; i--) {
      const x = materials[i];
      x.kbs = x.kbs.filter((k) => k !== u);
      if (x.kbs.length === 0) materials.splice(i, 1);
      else if (x.kb === u) x.kb = x.kbs[0];
    }
  },
  kb_materials: ({ kb }) =>
    materials
      .filter((x) => !kb || x.kbs.includes(String(kb)))
      .map((x) => ({ ...x, kb: kb ? String(kb) : x.kb }))
      .sort((a, b) => b.tendedAt.localeCompare(a.tendedAt)),
  kb_material_add: ({ material }) => {
    const x = material as Material;
    const kb = x.kb || kbs[0]?.uid;
    const had = materials.find((y) => x.sourceKind && y.sourceKind === x.sourceKind && y.sourceRef === x.sourceRef);
    if (had) {
      if (!had.kbs.includes(kb)) had.kbs.push(kb);
      had.tendedAt = now();
      return had;
    }
    const made: Material = { ...x, uid: uid("m"), kb, kbs: [kb], createdAt: now(), tendedAt: now(), passages: x.body?.trim() ? Math.max(1, x.body.split(/\n{2,}/).length) : 0 };
    materials.push(made);
    return made;
  },
  kb_material_update: ({ uid: u, title, body, stage }) => Object.assign(materials.find((x) => x.uid === u)!, { title, body, stage: Math.max(0, Math.min(2, Number(stage))), tendedAt: now() }),
  kb_material_delete: ({ uid: u, kb }) => {
    const i = materials.findIndex((x) => x.uid === u);
    if (i < 0) return;
    const x = materials[i];
    x.kbs = kb ? x.kbs.filter((k) => k !== kb) : [];
    if (x.kbs.length === 0) materials.splice(i, 1);
    else if (x.kb === kb) x.kb = x.kbs[0];
  },
  kb_material_link: ({ uid: u, kb }) => {
    const x = materials.find((y) => y.uid === u)!;
    if (!x.kbs.includes(String(kb))) x.kbs.push(String(kb));
    x.tendedAt = now();
    return x;
  },
  kb_passage_where: ({ passage }) => {
    const id = Number(passage);
    if (book.some((p) => p.id === id)) return { kb: wnFull.kb, material: wnFull.uid };
    const ref = Object.entries(FILE_PASSAGES).find(([, ps]) => ps.some((p) => p.id === id))?.[0];
    const x = ref ? materials.find((y) => y.sourceKind === "file" && y.sourceRef === ref) : undefined;
    return x ? { kb: x.kb, material: x.uid } : null;
  },
  kb_read: ({ material, unit, passage }) => {
    const x = materials.find((y) => y.uid === material);
    if (!x) throw "这份材料不存在了。";
    if (x.sourceKind === "attachment") {
      const ps = x === pdfMaterial ? pdfPassages : [];
      const focus = ps.find((p) => p.id === passage)?.id ?? null;
      return { units: [{ key: "", label: "", count: ps.length, chars: ps.reduce((a, p) => a + p.text.length, 0), first: ps[0]?.id ?? 0 }], unit: 0, passages: ps, focus, pairs: {}, pairTitle: null };
    }
    if (x.sourceKind === "file") {
      const ps = FILE_PASSAGES[x.sourceRef ?? ""] ?? [{ id: 9900, seq: 0, role: "body" as const, key: "", unitKey: "", unitLabel: "", page: null, text: "（模拟：种进来的文件，块是 Rust 用引擎切的。）", attachment: null, pdfPage: null, anchor: "a9900", loc: "第 1–3 行" }];
      const labels = [...new Set(ps.map((p) => p.unitLabel))];
      const units = labels.map((l) => ({ key: "", label: l, count: ps.filter((p) => p.unitLabel === l && p.role === "body").length, chars: 0, first: ps.find((p) => p.unitLabel === l)!.id }));
      const at = passage != null ? Math.max(0, labels.indexOf(ps.find((p) => p.id === passage)?.unitLabel ?? "")) : Math.min(Number(unit ?? 0), labels.length - 1);
      const picture = x.kind === "image" ? { kind: "kb" as const, id: x.picture ?? 1, caption: "" } : null;
      return { units, unit: at, passages: ps.filter((p) => p.unitLabel === labels[at]), focus: ps.find((p) => p.id === passage)?.id ?? null, pairs: {}, pairTitle: null, images: FILE_IMAGES[x.sourceRef ?? ""] ?? {}, picture };
    }
    if (x !== wnFull) {
      const ps: KbPassage[] = x.body.split(/\n{2,}/).filter((t) => t.trim()).map((text, i) => ({ id: 9000 + i, seq: i, role: "body", key: "", unitKey: "", unitLabel: "", page: null, text, attachment: null, pdfPage: null, anchor: null, loc: "" }));
      return { units: [{ key: "", label: "", count: ps.length, chars: x.body.length, first: 9000 }], unit: 0, passages: ps, focus: null, pairs: {}, pairTitle: null };
    }
    const keys = [...new Set(book.map((p) => p.unitKey))];
    const units: KbUnit[] = keys.map((k) => {
      const ps = book.filter((p) => p.unitKey === k);
      return { key: k, label: ps[0].unitLabel, count: ps.filter((p) => p.role === "body").length, chars: ps.reduce((a, p) => a + p.text.length, 0), first: ps[0].id };
    });
    const focus = book.find((p) => p.id === passage) ?? null;
    const at = focus ? keys.indexOf(focus.unitKey) : Math.min(Number(unit ?? 0), keys.length - 1);
    const ps = book.filter((p) => p.unitKey === keys[at]);
    return { units, unit: at, passages: ps.map(({ zh: _zh, ...p }) => p), focus: focus?.id ?? null, pairs: Object.fromEntries(ps.filter((p) => p.zh).map((p) => [String(p.id), p.zh])), pairTitle: "国富论（杨敬年译）" };
  },
  kb_save_web: ({ page, kb }) => {
    const k = String(kb ?? "") || kbs[0]?.uid;
    const had = materials.find((x) => x.sourceKind === "web_page" && x.sourceRef === String(page));
    if (had) {
      if (!had.kbs.includes(k)) had.kbs.push(k);
      return had;
    }
    const made = { ...m(k, "web", webPage.title, `${webPage.site} · 取于 ${now().slice(0, 10)}`, webPage.text, 0, 0), sourceKind: "web_page", sourceRef: String(page) };
    materials.push(made);
    return made;
  },
  // 1.3.0 第 3 期：种本机文件（模拟：认扩展名，.doc 演示「读不了」）、种一个网址、原文件、打开原文件
  kb_plant_files: ({ kb, paths }) => {
    const k = String(kb ?? "") || kbs[0]?.uid;
    return (paths as string[]).map((path) => {
      const name = path.split("/").pop() ?? path;
      const ext = (name.split(".").pop() ?? "").toLowerCase();
      if (!FILE_EXT.has(ext) || ext === "doc") return { name, status: "failed", material: null, error: `「${name}」${ext === "doc" ? "这份老的 Word（.doc）转不了（模拟）" : "不是认得的格式"}。` };
      const had = materials.find((x) => x.sourceKind === "file" && FILE_ROWS[x.sourceRef ?? ""]?.path === path);
      if (had) {
        if (!had.kbs.includes(k)) had.kbs.push(k);
        had.tendedAt = now();
        return { name, status: "updated", material: had, error: null };
      }
      const ref = String(++fileSeq);
      const [format, label] = FORMAT_OF[ext];
      FILE_ROWS[ref] = { name, format, path };
      const kind = format === "html" ? "web" : format === "epub" ? "full" : format === "image" ? "image" : "file";
      const made = m(k, kind, name.replace(/\.[^.]+$/, ""), format === "epub" ? "合成 · EPUB" : `${label} · ${name}`, "", format === "epub" ? 2 : 0, 0, { sourceKind: "file", sourceRef: ref, passages: 3, url: format === "html" ? "https://example.com/saved" : null, picture: format === "image" ? 1 : null });
      materials.push(made);
      return { name, status: "new", material: made, error: null };
    });
  },
  kb_plant_url: ({ kb, url }) => {
    const k = String(kb ?? "") || kbs[0]?.uid;
    const u = String(url);
    if (!/^https?:\/\//.test(u)) throw "只能取 http(s) 的网址。";
    const had = materials.find((x) => x.kind === "web" && x.url === u);
    if (had) {
      if (!had.kbs.includes(k)) had.kbs.push(k);
      had.tendedAt = now();
      return [had, true];
    }
    const site = u.replace(/^https?:\/\/(www\.)?/, "").split("/")[0];
    const made = m(k, "web", `${site} 的一页（模拟）`, `${site} · 取于 ${now().slice(0, 10)}`, "模拟取回的网页：开发版不联网。", 0, 0, { sourceKind: "web_page", sourceRef: String(900 + materials.length), url: u, passages: 4 });
    materials.push(made);
    return [made, false];
  },
  kb_file_info: ({ material }) => {
    const x = materials.find((y) => y.uid === material);
    const row = x?.sourceKind === "file" ? FILE_ROWS[x.sourceRef ?? ""] : undefined;
    return row ? { id: Number(x!.sourceRef), path: row.path, name: row.name, format: row.format, sha256: "0".repeat(64), ext: row.name.split(".").pop() ?? "", bytes: 24_576, modified: ago(9), meta: {}, missingAt: x!.missing ?? null, attachmentId: null } : null;
  },
  kb_open_file: () => undefined,
  // 1.3.0 第 5 期：文件夹（模拟：清单是合成的，种进来的是几份新材料，每份停 400 毫秒报一次进度）
  kb_folders: () => kbFolders,
  kb_folder_scan: ({ folder }) => folderScan(String(folder)),
  kb_folder_stop: () => void (folderStop = true),
  kb_folder_plant: async ({ kb, folder, paths }) => {
    const k = String(kb ?? "") || kbs[0]?.uid;
    const f = String(folder);
    const list = paths as string[];
    folderStop = false;
    const planted = [];
    for (const [i, path] of list.entries()) {
      if (folderStop) break;
      const name = path.split("/").pop() ?? path;
      void emit("kb-folder-progress", { folder: f, done: i, total: list.length, name });
      await new Promise((r) => setTimeout(r, 400));
      const ext = (name.split(".").pop() ?? "").toLowerCase();
      const had = materials.find((x) => x.sourceKind === "file" && FILE_ROWS[x.sourceRef ?? ""]?.name === name);
      if (had) {
        planted.push({ name, status: "updated", material: had, error: null });
        continue;
      }
      const ref = String(++fileSeq);
      FILE_ROWS[ref] = { name, format: ext === "pdf" ? "pdf" : (FORMAT_OF[ext]?.[0] ?? "txt"), path };
      const kind: MaterialKind = ext === "pdf" || ext === "epub" ? "full" : ["png", "jpg", "heic"].includes(ext) ? "image" : "file";
      const made = m(k, kind, name.replace(/\.[^.]+$/, ""), `${ext === "pdf" ? "PDF" : (FORMAT_OF[ext]?.[1] ?? "文件")} · ${name}`, "", 0, 0, { sourceKind: "file", sourceRef: ref, passages: ext === "pdf" ? 0 : 2, toLibrary: ext === "pdf" ? "pdf" : null, picture: kind === "image" ? 1 : null });
      materials.push(made);
      planted.push({ name, status: "new", material: made, error: null });
    }
    void emit("kb-folder-progress", { folder: f, done: planted.length, total: list.length, name: "" });
    const at = kbFolders.find((x) => x.path === f);
    if (at) Object.assign(at, { plantedAt: now(), kb: k });
    else kbFolders.unshift({ path: f, name: f.split("/").pop() ?? f, kb: k, addedAt: now(), plantedAt: now(), files: planted.length, missing: 0, exists: true });
    return { planted, stopped: planted.length < list.length, left: list.length - planted.length, missing: at ? 1 : 0 };
  },
  // 导入文献库（模拟：本机 PDF 让模型读第一页，文献页带 PDF）
  kb_to_library: async ({ materials: uids }) => {
    await new Promise((r) => setTimeout(r, 900));
    return (uids as string[]).map((u, i): KbImported => {
      const x = materials.find((y) => y.uid === u)!;
      const pdf = x.toLibrary === "pdf";
      x.toLibrary = null;
      x.item = 1;
      // 和 Rust 一样：本机 PDF 换成文献库的附件（块和编号不变）
      if (pdf) Object.assign(x, { sourceKind: "attachment", sourceRef: "101" });
      return { material: u, title: x.title, status: "new", item: 1, via: pdf ? "model" : "paper", pdf: !pdf && i === 0, note: null, costUsd: pdf ? 0.0012 : 0 };
    });
  },
  // 阅读器只看本机 PDF
  kb_file_reader: ({ file }) => ({ id: file, title: FILE_ROWS[String(file)]?.name ?? "PDF", parent: null, size: 812_400, readonly: "知识库里的本机 PDF 只能看；导入文献库以后能标注。", state: null }),
  kb_file_find: () => ({ hits: [], total: 0, truncated: false }),
  kb_file_pdf_annotations: () => [],
  kb_file_open: () => undefined,
  kb_index_status: () => ({ total: 11_420, done: 11_420, running: false, error: null, model: "模拟向量模型", issue: null, materials: materials.length }),
  // 1.2.0：文献库的 PDF 在后台读（模拟：每看一次多读几页）
  pdf_index_status: () => pdfIndex(),
  pdf_index_pause: ({ paused }) => {
    pdfIx.paused = !!paused;
    return pdfIndex();
  },
  kb_index_start: () => ({ total: 11_420, done: 11_420, running: false, error: null, model: "模拟向量模型", issue: null, materials: materials.length }),
  // 1.2.0 第 3 期：种文献库的 PDF（模拟：一种就有块；附件 103 种进来先「后台还在读」）
  kb_plant_pdfs: ({ kb, attachments, item, collection }) => {
    const k = String(kb ?? "") || kbs[0]?.uid;
    const ids = [...((attachments as number[] | null) ?? []), ...(item === 1 ? [101] : []), ...(collection === 3 ? [103] : [])];
    const out = { added: 0, joined: 0, waiting: 0, skipped: 0, material: null as Material | null };
    for (const a of ids) {
      const had = materials.find((x) => x.sourceKind === "attachment" && x.sourceRef === String(a));
      if (had) {
        if (!had.kbs.includes(k)) had.kbs.push(k);
        out.joined++;
        out.material = had;
        continue;
      }
      if (a !== 101 && a !== 103) {
        out.skipped++;
        continue;
      }
      const made = m(k, "full", a === 103 ? "独立的报告" : "示例：公民政治效能感的测量与比较", "PDF · 后台还在读", "", 0, 0, { sourceKind: "attachment", sourceRef: String(a), passages: 0 });
      materials.push(made);
      out.added++;
      out.waiting++;
      out.material = made;
    }
    if (out.added + out.joined !== 1) out.material = null;
    return out;
  },
  // 这一段在第几页的框（合成 PDF 的行：x 72，从 y 679 起每行 15pt）
  kb_passage_marks: ({ passage }) => {
    const local = FILE_PASSAGES["4"].find((x) => x.id === passage);
    if (local) return { attachment: 0, page: local.pdfPage, rects: [{ x: 70, y: 661, width: 440, height: 14 }, { x: 70, y: 646, width: 300, height: 14 }] };
    const p = pdfPassages.find((x) => x.id === passage);
    if (!p) throw "这一段不是从 PDF 来的。";
    const first = PDF_LINES.indexOf(p.text) === 0 ? 0 : 3;
    const n = first === 0 ? 3 : 2;
    return { attachment: 101, page: p.pdfPage, rects: Array.from({ length: n }, (_, i) => ({ x: 70, y: 676 - (first + i) * 15, width: 440, height: 14 })) };
  },
  kb_candidates: () => [
    { ...m("", "full", "独立的报告", "PDF · 3 页", "", 0, 0), sourceKind: "attachment", sourceRef: "103" },
    { ...m("", "full", "The Wealth of Nations (fixture)", "Smith · 英文 · 带段落号", "", 2, 0), sourceKind: "concept_text", sourceRef: "T-en" },
    { ...m("", "full", "国富论（合成）", "亚当·斯密 · 中文 · 带段落号", "", 2, 0), sourceKind: "concept_text", sourceRef: "T-zh" },
  ],
};
