// 仅开发用：对话、提示词和原文层的假后端（?mock）。
import { KINDS, createProject, onRemoved, projects } from "./mockProject";
import { addProjectSkill, handbook, handbookHandlers, pluginsOff, skillFiles } from "./mockHandbook";
import { chatPreset, hasPreset, presetWindow } from "./mockModel";
import type { AskAnswer, AskCard, ChangeAnswer, ChangeItem, ChatChange, PermLevel, PermRow, Prompt, Chat, ChatPlanItem, ChatRef, ChatBody, ChatCite, ChatContext, ChatLive, ChatMessage, ChatStep, ChatSummary, SourceGroup, KbPassage, KbUnit, Material, MaterialKind } from "@/shared/ipc";

type Args = Record<string, unknown>;
const now = () => new Date().toISOString();
const ago = (days: number) => new Date(Date.now() - days * 86400000).toISOString();
let seq = 100;
const uid = (p: string) => `${p}${++seq}`;


const DEFAULT_PROMPT = "你是站主的研究助手，挑剔、追出处。先给结论，再给依据：每个判断都要有出处编号，找不到出处就直说没找到，不编、不凑；站主说得不对、证据不够，直接指出来，不顺着说。该用哪个技能自己挑。";
let chatPrompt = DEFAULT_PROMPT;

const m = (kind: MaterialKind, title: string, sub: string, body: string, days: number, src: Partial<Material> = {}): Material => ({
  uid: uid("m"), kind, title, sub, body, sourceKind: null, sourceRef: null, createdAt: ago(days + 3), tendedAt: ago(days), passages: body ? 1 : 0, ...src,
});

const wnFull = m("full", "The Wealth of Nations", "Smith 1776 · 中英对照", "", 26, { sourceKind: "concept_text", sourceRef: "T-en", item: 1 });

const materials: Material[] = [
  wnFull,
  m("file", "读书报告：分工与市场", "Word · 读书报告：分工与市场.docx", "", 7, { sourceKind: "file", sourceRef: "1" }),
  m("file", "斯密与市场：一节公开课", "字幕 · smith-lecture.srt", "", 5, { sourceKind: "file", sourceRef: "2" }),
  m("image", "白板：分工的三个原因", "图片 · 白板.heic", "", 3, { sourceKind: "file", sourceRef: "3", picture: 1 }),
  m("full", "政治效能感（本机副本）", "PDF · efficacy.pdf", "", 2, { sourceKind: "file", sourceRef: "4" }),
  m("file", "岗位与薪资", "表格 · 岗位与薪资.xlsx", "", 1, { sourceKind: "file", sourceRef: "6" }),
];
const Q = "斯密为什么说分工受市场范围限制？";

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
const byKey = (k: string) => book.find((p) => p.key === k)!;
// 1.3.0 第 3 期：本机文件的块（合成的）：Word 按小标题和段，字幕按时间点
const filePara = (id: number, seq: number, role: "body" | "heading", unitLabel: string, loc: string, text: string): KbPassage => ({ id, seq, role, key: "", unitKey: "", unitLabel, page: null, text, attachment: null, pdfPage: null, anchor: `a${id}`, loc });
const FILE_PASSAGES: Record<string, KbPassage[]> = {
  "1": [
    filePara(8001, 0, "heading", "一、分工从哪来", "〈一、分工从哪来〉", "一、分工从哪来"),
    filePara(8002, 1, "body", "一、分工从哪来", "〈一、分工从哪来〉第 1–2 段", "斯密把分工的起因放在人性里互通有无的倾向上，而不是谁的远见。这一点和后来讲分工的人很不一样。\n\n别针工厂的例子在第一章，十个人一天四万八千枚。"),
    filePara(8003, 2, "heading", "二、市场的范围", "〈二、市场的范围〉", "二、市场的范围"),
    filePara(8004, 3, "body", "二、市场的范围", "〈二、市场的范围〉第 1 段", "第三章说分工受市场范围限制：苏格兰高地的农夫只能什么都自己做；水运打开了更大的市场，所以分工先在沿海和河边出现 [P5009, P5010]。"),
  ],
  "3": [filePara(8201, 0, "body", "", "第 1–3 行", "分工的三个原因\n1. 熟练\n2. 省下换工的时间")],
  "6": [
    filePara(8401, 0, "heading", "岗位与薪资", "", "岗位与薪资"),
    filePara(8402, 1, "body", "岗位与薪资", "岗位与薪资 · 第 1 行", "| 行 | A |\n| --- | --- |\n| 1 | 示例招聘平台 2024 年第四季度岗位数据 |"),
    filePara(8403, 2, "body", "岗位与薪资", "岗位与薪资 · 第 3–6 行", "| 行 | A 城市 | B 季度 | C 新发布岗位数（个） | D 平均招聘月薪（元） |\n| --- | --- | --- | --- | --- |\n| 3 | 示例市 | 2024Q4 | 48200 | 8520 |\n| 4 | 示例市 | 2024Q3 | 45100 | 8390 |\n| 5（隐藏） | 样本市 | 2024Q4 | 61500 | 9140 |\n| 6 | 样本市 | 2024Q3 | 59800 | 9020 |"),
    filePara(8404, 3, "heading", "口径", "", "口径"),
    filePara(8405, 4, "body", "口径", "口径 · 第 2–3 行", "| 行 | A 字段 | B 说明 |\n| --- | --- | --- |\n| 2 | 新发布岗位数 | 当季首次发布、去重后的岗位 |\n| 3 | 平均招聘月薪 | 岗位标的月薪区间取中值后平均 |"),
  ],
  // 本机 PDF：块带物理页码（没有附件号），点页码在阅读器里只看
  "4": [
    { ...filePara(8501, 0, "body", "", "", "Political efficacy is the feeling that individual political action does have an impact."), page: "1", pdfPage: 2, anchor: null },
    { ...filePara(8502, 1, "body", "", "", "Scholars distinguish internal efficacy, the belief that one can understand politics, from external efficacy."), page: "2", pdfPage: 3, anchor: null },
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
  "4": { name: "efficacy.pdf", format: "pdf", path: "/Users/mock/Documents/读书/efficacy.pdf" },
  "6": { name: "岗位与薪资.xlsx", format: "table", path: "/Users/mock/Documents/数据/岗位与薪资.xlsx" },
};
/** 文件原文里段落后面的图（模拟：读书报告第二节后面一张） */
const FILE_IMAGES: Record<string, Record<string, { kind: "kb" | "web"; id: number; caption: string }[]>> = { "1": { "8004": [{ kind: "kb", id: 2, caption: "图 1 水运和市场的范围（合成）" }] } };
for (const x of materials) if (x.sourceKind === "file" && x.sourceRef) x.passages = FILE_PASSAGES[x.sourceRef]?.filter((p) => p.role === "body").length ?? 0;
// 文献库 PDF（附件 101，mockIpc 的合成三页 PDF）：带物理页码和页标签。
const PDF_LINES = [
  "Political efficacy is the feeling that individual political action does have an impact. Scholars distinguish internal efficacy, the belief that one can understand politics, from external efficacy, the belief that the government responds to citizens.",
  "This synthetic page exists only so the reader can be tried in the browser preview. Select a sentence, pick a colour, and the highlight appears in the sidebar list.",
];
const pdfMaterial = m("full", "示例：公民政治效能感的测量与比较", "张三 2021 · PDF · 3 页", "", 1, { sourceKind: "attachment", sourceRef: "101", item: 1 });
materials.push(pdfMaterial);
const pdfPassages: KbPassage[] = [1, 2, 3].flatMap((page, i) =>
  PDF_LINES.map((text, j) => ({ id: 7000 + i * 10 + j, seq: i * 2 + j, role: "body" as const, key: "", unitKey: "", unitLabel: "", page: ["i", "1", "2"][i], text, attachment: 101, pdfPage: page, anchor: null, loc: "" })),
);
pdfMaterial.passages = pdfPassages.length;
const pdfCite = (n: number): ChatCite => {
  const p = pdfPassages[2];
  return { n, kind: "原文", src: "《示例：公民政治效能感的测量与比较》 张三 2021", loc: `第 ${p.page} 页`, text: p.text, material: pdfMaterial.uid, passage: p.id, item: 1, attachment: 101, pdfPage: p.pdfPage };
};
// 对话里取回的一页（合成的）
const webPage = { id: 701, site: "stats.example.gov", title: "示例市 2024 年国民经济和社会发展统计公报", url: "https://stats.example.gov/2024/bulletin.html", text: "全年城镇调查失业率平均为 5.1%，其中 16–24 岁青年为 15.7%（不含在校生），比上年下降 1.3 个百分点。" };
const webMaterial = m("web", webPage.title, webPage.site, webPage.text, 0, { sourceKind: "web_page", sourceRef: String(webPage.id), url: webPage.url });
const webPassage = filePara(8601, 0, "body", "", "第 3 段", webPage.text);
const webImages = [{ kind: "web" as const, id: 1, caption: "图 1 示例市地铁日均客流（万人次）" }];
materials.push(webMaterial);
const webCite = (n: number): ChatCite => ({ n, kind: "网页", src: webPage.title, loc: `${webPage.site} · ${webPassage.loc}`, text: webPage.text, url: webPage.url, webPage: webPage.id, images: webImages, material: webMaterial.uid, passage: webPassage.id });

// Studio Sources/ 里的文件引用。
const fileCites = (n: number): ChatCite[] => {
  const doc = materials.find((x) => x.sourceKind === "file" && x.sourceRef === "1")!;
  const srt = materials.find((x) => x.sourceKind === "file" && x.sourceRef === "2")!;
  const pic = materials.find((x) => x.sourceKind === "file" && x.sourceRef === "3")!;
  const pdf = materials.find((x) => x.sourceKind === "file" && x.sourceRef === "4")!;
  const table = materials.find((x) => x.sourceKind === "file" && x.sourceRef === "6")!;
  const [d, s, i, p, t] = [FILE_PASSAGES["1"][3], FILE_PASSAGES["2"][1], FILE_PASSAGES["3"][0], FILE_PASSAGES["4"][0], FILE_PASSAGES["6"][2]];
  return [
    { n, kind: "原文", src: `《${doc.title}》 Word`, loc: d.loc, text: d.text, material: doc.uid, passage: d.id, openFile: true, images: FILE_IMAGES["1"]["8004"] },
    { n: n + 1, kind: "原文", src: `《${srt.title}》 字幕`, loc: s.loc, text: s.text, material: srt.uid, passage: s.id, openFile: true },
    { n: n + 2, kind: "图片", src: `《${pic.title}》 图片`, loc: i.loc, text: i.text, material: pic.uid, passage: i.id, openFile: true, images: [{ kind: "kb", id: 1, caption: "" }] },
    { n: n + 3, kind: "原文", src: pdf.title, loc: `第 ${p.page} 页`, text: p.text, material: pdf.uid, passage: p.id, file: 4, pdfPage: p.pdfPage, openFile: true },
    { n: n + 4, kind: "原文", src: table.title, loc: t.loc, text: t.text, material: table.uid, passage: t.id, openFile: true },
  ];
};
const bookCite = (n: number, p: Para): ChatCite => ({ n, kind: "原文", src: "《The Wealth of Nations》 Smith 1776", loc: `${p.key} · 第 ${p.page} 页`, text: p.text, translation: p.zh, translationLoc: `${p.key} · 杨敬年译本`, material: wnFull.uid, passage: p.id, item: 1 });
const firstReply: ChatBody = {
  steps: [
    { agent: "search", text: "检索原文「分工 市场范围」：6 段" },
    { agent: "read", text: "读了 P5009 的上下文" },
    { agent: "search", text: "检索原文「别针厂」：2 段" },
  ],
  paragraphs: [
    "斯密的推理只有一步：分工是因为能交换才出现的，所以分工能有多细，就看能交换多少，也就是市场有多大[1]。",
    "市场太小，一个人就没法只干一件事。他举苏格兰高地的散村：农夫得给自家当屠夫、面包师和酿酒人[2]。所以他紧接着讲水运：水路把市场一下子扩大，分工和改良最先出现在沿海和通航的河边[3]。",
    "别针厂展现了分工能带来的产量变化：十个人各做一部分，一天能做出四万八千多枚[4]。",
  ],
  cites: [bookCite(1, byKey("I.iii.1")), bookCite(2, byKey("I.iii.2")), bookCite(3, byKey("I.iii.3")), bookCite(4, byKey("I.i.3"))],
  asks: [{
    card: { questions: [{
      question: "想一想：今天的网购，算不算又把「市场」扩大了一次？",
      header: "",
      multiSelect: false,
      options: [{ label: "算，市场变大了" }, { label: "不算，交换没变" }, { label: "说不清，想听你讲" }],
    }] },
    callId: "mock-market-ask",
    answer: { skipped: false, items: [{ picked: ["算，市场变大了"], other: "", note: "" }] },
  }],
  delivery: { kind: "note", title: "分工受市场范围限制", desc: "分工因交换而起，受市场范围限制。", meta: "笔记 • Claude Sonnet 5.5", body: "苏格兰高地的散村和通航的水路，说明了市场大小如何影响分工。" },
  model: "Claude Sonnet 5.5",
  costUsd: 0.0186,
  ending: "asked",
};

const chats: Chat[] = [
  { uid: "c-wn", title: Q, skill: null, refUid: null, project: "pj-wn", stage: 0, createdAt: ago(2), updatedAt: ago(0.01), running: false, preset: null, presetEffective: "", messages: [
    { position: 1, author: "you", body: { text: Q }, createdAt: ago(0.02) },
    { position: 2, author: "pith", body: firstReply, createdAt: ago(0.01) },
  ] },
  ...[
    { t: "Stigler 的生命周期论站得住吗", days: 2, stage: 1 },
    { t: "四大古文明发源的地理条件", days: 5, stage: 0 },
    { t: "第 2 章的引文格式", days: 8, stage: 2 },
    { t: "政治效能感最早怎么定义", days: 30, stage: 2 },
  ].map((c, i) => ({ uid: `c-old${i}`, title: c.t, skill: null, refUid: null, project: [null, null, "pj-thesis", null][i], stage: c.stage, createdAt: ago(c.days + 1), updatedAt: ago(c.days), running: false, preset: i === 0 ? "fable" : null, presetEffective: "", messages: [{ position: 1, author: "you", body: { text: c.t }, createdAt: ago(c.days) }, { position: 2, author: "pith", body: reply(c.t).body, createdAt: ago(c.days) }] })),
];

// ---------- 一回回答（1.1.0）：照 Agent 循环的样子，几秒里一格格出来、一个字一个字写；能停 ----------

/** change：这一刻做完的一次写（2.0.0 第 14 期，回答里的改动行） */
type Beat = { at: number; step?: ChatStep; text?: string; reset?: true; plan?: ChatPlanItem[]; change?: ChatChange };
type Turn = { beats: Beat[]; body: ChatBody; after?: () => void; ask?: Gate };
/** ASK 卡（2.0.0 第 5 期）：走到 at 停在闸门上等你；答了接着写 then 给的 */
/** 改库卡（kind = change）的回答是 { kind, checked }：那几张卡的 then 读 checked */
type Gate = { card: AskCard; at: number; then: (a: AskAnswer & Partial<ChangeAnswer>) => Turn };
/** into：接着写进哪一条（停住的卡答了以后） */
type Sim = { conv: string; run: string; started: number; beats: Beat[]; end: number; reply: ChatBody; after?: () => void; ask?: Gate; into?: number };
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
  return { beats, body: { steps, paragraphs, cites: [], model: "Claude Sonnet 5.5", costUsd: 0.006, ending: "done", note: null, ...extra } };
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
        { question: "起一个什么样的项目？", header: "类型", multiSelect: false, options: INIT_KINDS.map(([, n], i) => ({
          label: `${n} 项目「演示」${i === 0 ? "（推荐）" : ""}`,
          description: "放在默认位置，英文短名带上现在的时刻",
          preview: `# CLAUDE.md — 演示\n\n演示是一个 ${n} 项目。`,
        })) },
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
      [`起好了：${made.project.root.replace("/Users/mock", "~")} 里摆好了 ${made.wrote.join("、")}。`, "以后在左栏这个项目的组里开新对话，就是在这个项目里问。"],
      {},
    ),
    after: () => (c.project = made.project.uid),
  };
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

/** 提示词（2.0.0 第 8 期）：只在内存里 */
const prompts: Prompt[] = [];

/** 「清单」「分几步」（2.0.0 第 11 期）：列三项，一项项勾掉，最后写回答 */
function planReply(text: string): Turn | null {
  if (!/清单|分几步|五步|一步步/.test(text)) return null;
  const items = ["检索原文", "在文献库里找条目", "比较两段原文", "归纳结论"];
  const at = (doing: number): ChatPlanItem[] => items.map((content, i) => ({ content, status: i < doing ? "completed" : i === doing ? "in_progress" : "pending" }));
  const steps: ChatStep[] = [
    { agent: "think", text: "想了想" },
    { agent: "search", text: "检索原文「分工」：2 段" },
    { agent: "lib", text: "在文献库里找「分工」：3 条" },
    { agent: "think", text: "比了两种说法" },
    { agent: "write", text: "归纳结论" },
    { agent: "write", text: "写好了" },
  ];
  const full = "斯密以市场范围解释能有多细的分工[1]，再用别针厂说明分工怎样增加产量[2]。";
  const beats: Beat[] = [{ at: 0, step: steps[0] }, { at: 300, plan: at(0) }, { at: 700, step: steps[1] }, { at: 1300, plan: at(1) }, { at: 1700, step: steps[2] }, { at: 2300, plan: at(2) }, { at: 2700, step: steps[3] }, { at: 3300, plan: at(3) }, { at: 3700, step: steps[4] }, { at: 4200, plan: at(4) }];
  let t = 4300;
  for (let i = 0; i < full.length; i += 3) beats.push({ at: (t += 40), text: full.slice(i, i + 3) });
  const cites = [bookCite(1, byKey("I.iii.1")), bookCite(2, byKey("I.i.3"))];
  return { beats, body: { steps, plan: at(4), paragraphs: [full], cites, model: "Claude Sonnet 5.5", costUsd: 0.018, ending: "done", note: null } };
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
  if (!/合并|表格/.test(text)) return null;
  // 同一个项目里另一段对话正改着文件：这一回排着，状态行写明在等谁
  const other = chats.find((x) => x.uid !== c.uid && x.project === c.project && sims.has(x.uid));
  return scripted(
    [{ agent: "think", text: "想了想" }, { agent: "lib", text: "看了 data 里有什么" }, ...(other ? [{ agent: "bg", text: `等「${other.title}」改完这个项目的文件` }] : []), { agent: "write", text: "建了 merged.xlsx" }, { agent: "write", text: "写好了" }],
    ["把 data/ 里的 3 张表合进了 merged.xlsx，412 行，表头只留了第一张的。"],
    { undo: { project: c.project, files: [{ path: "merged.xlsx", kind: "create" }] } },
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

/** 一条引用的身份（同一段只算一次）：原文的块、网页、或者出处加原话 */
const citeKey = (c: ChatCite) => (typeof c.passage === "number" ? `p${c.passage}` : typeof c.webPage === "number" ? `w${c.webPage}` : `t${c.src}|${c.loc}|${c.text}`);

/** 按资料分组（chat_sources；正式的在 Rust）：资料名是 src，组和组里的条都照第一次出现的顺序，同一段只留一条 */
function groupSources(cites: ChatCite[]): SourceGroup[] {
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

/** 一条引用是哪一段（和 Rust 的 handle 一样：P 原文的块、W 网页） */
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

/** 一条回答照表给号：cites 的 n 换成表里的（新的接着编，记进表），正文里的 [旧号] 换成 [新号] */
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
  return { ...body, cites, paragraphs: body.paragraphs?.map(re) };
}

/** 按对话编号 [n] 或书的段落编号 [P123] 接着读。 */
function aliasReply(c: Chat, text: string): Turn | null {
  const m = /\[(P?)(\d+)\]/.exec(text);
  if (!m) return null;
  const n = Number(m[2]);
  const all = c.messages.flatMap((x) => (x.author === "you" ? [] : (x.body.cites ?? [])));
  const p = m[1] ? book.find((p) => p.id === n) : undefined;
  const hit = p ? bookCite(9998, p) : all.find((x) => m[1] ? x.passage === n : x.n === n);
  if (!hit) return null;
  const more = bookCite(9999, byKey("I.iii.3"));
  const steps: ChatStep[] = [{ agent: "think", text: "想了想" }, { agent: "read", text: `读了 ${m[0]} 的上下文` }, { agent: "write", text: "写好了" }];
  const t = scripted(steps, [`你说的 [${hit.n}] 是${hit.src}那一段：「${hit.text.slice(0, 30)}……」`, `接着往下读，斯密紧接着讲水运把市场扩大[9999]。`], {});
  return { ...t, body: { ...t.body, cites: [hit, more] } };
}

/** 这一问的回答：先查原文，再写；问题里有「还是」就给一张问题卡。 */
function reply(q: string): Turn {
  const query = q.replace(/[？?。，,！!]/g, "").slice(0, 16);
  const found = [byKey("I.iii.1"), byKey("I.i.3")];
  const hits = materials.filter((x) => x.item != null && [...q].some((ch) => ch.trim() && x.title.includes(ch)));
  // 问题里有网址：取回那一页
  const online = /https?:\/\//.test(q);
  const efficacy = /效能|PDF|pdf/.test(q);
  const files = /文件|字幕|白板|截图|读书报告|本机|表格/.test(q);
  const fileN = found.length + (online ? 1 : 0) + (efficacy ? 1 : 0) + 1;
  const steps: ChatStep[] = [
    { agent: "think", text: "想了想" },
    ...(online ? [{ agent: "web", text: `取回了 ${webPage.site} 的网页` }] : []),
    { agent: "search", text: `检索原文「${query}」：${found.length} 段` },
    { agent: "lib", text: `在文献库里找「${query}」：${hits.length} 条` },
  ];
  const either = q.split("还是");
  const sides = either.length === 2 ? [either[0].replace(/[，,、\s]+$/, "").split(/[，,]/).pop()!.trim() || "前一个", either[1].replace(/[？?]/g, "").trim() || "后一个"] : null;
  const ask: AskCard | null = sides
    ? {
        questions: [
          { question: "你想先从哪一边看？", header: "方向", multiSelect: false, options: sides.map((x, i) => ({ label: `${x}${i === 0 ? "（推荐）" : ""}`, description: i === 0 ? "这一边的出处较多" : "要多查几处", preview: i === 0 ? `**${x}**\n\n- 斯密讲市场范围[1]\n- 别针厂的例子[2]` : undefined })) },
          { question: "在哪些地方找？", header: "范围", multiSelect: true, options: [{ label: "书和文件" }, { label: "文献库", description: "条目和 PDF" }] },
        ],
      }
    : null;
  if (ask) steps.push({ agent: "ask", text: "问你：方向" });
  steps.push({ agent: "write", text: "写好了" });
  const paragraphs = ask
    ? ["这个问题两头都能讲，先问你一句：你更想先看哪一边？选一个，我接着往下查。"]
    : [
        ...(online ? [`取回了 ${webPage.site} 的一页：${webPage.text.slice(0, 26)}……[${found.length + 1}]。`] : []),
        "斯密用市场范围说明分工的限度[1]，又用别针厂说明分工怎样增加产量[2]。",
        ...(efficacy ? [`文献库 PDF 区分了内在效能和外在效能[${found.length + (online ? 2 : 1)}]。`] : []),
        ...(files ? [`本机文件中，读书报告第二节讲水运和市场[${fileN}]，公开课在 42 秒处讲到同一句[${fileN + 1}]，白板上记了三个原因[${fileN + 2}]。`, `另有一份本机 PDF[${fileN + 3}] 和一张表格[${fileN + 4}]。`, `| 材料 | 位置 | 讲了什么 |\n| --- | --- | --- |\n| 读书报告 | 〈二、市场的范围〉第 1 段 | 水运打开了更大的市场[${fileN}] |\n| 公开课字幕 | 00:00:42 | 市场小，就养不起只干一件事的人[${fileN + 1}] |\n| 白板 | 第 1–3 行 | 熟练、省下换工的时间[${fileN + 2}] |`] : []),
        hits.length ? `文献库里沾边的有：${hits.map((h) => `**${h.title}**`).join("、")}。` : "文献库里没有找到沾边的条目。",
      ];
  const body: ChatBody = {
    steps,
    paragraphs,
    cites: ask ? [] : [...found.map((p, i) => bookCite(i + 1, p)), ...(online ? [webCite(found.length + 1)] : []), ...(efficacy ? [pdfCite(found.length + (online ? 2 : 1))] : []), ...(files ? fileCites(fileN) : [])],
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
        const where = [...(a.items[1]?.picked ?? []), ...(a.items[1]?.other ? [a.items[1].other] : [])].join("、") || "原文";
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
const PLUGIN_TITLE: Record<string, string> = { library: "文献库", basic: "基础", project: "项目", format: "排版" };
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
  perm("chat_preset", "basic", "换预设", "chat", "chat"),
  perm("propose_skill", "project", "提议技能", "project", "none", true, "ask"),
  perm("undo_round", "project", "撤销这一回", "project", "round", true, "auto"),
  perm("format_spec", "format", "排版规范", "project", "none", true, "ask"),
  perm("format_plan", "format", "排版计划", "project", "none", true, "auto"),
  perm("format_apply", "format", "应用排版", "project", "none", true, "auto"),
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
  let plan: ChatPlanItem[] = [];
  const steps: ChatStep[] = [];
  const changes: ChatChange[] = [];
  for (const b of sim.beats) {
    if (b.at > t) break;
    if (b.change) changes.push(b.change);
    if (b.plan) plan = b.plan;
    if (b.step) steps.push(b.step);
    if (b.text) text += b.text;
    if (b.reset) text = "";
  }
  const waiting = sim.ask && t >= sim.ask.at ? sim.ask.card : null;
  // 正在写的也照这一支的表换号（和存下的一样）
  const c = chats.find((x) => x.uid === sim.conv);
  if (c) {
    const table = tableOf(c, sim.into);
    const numbered = seqOf(table, { cites: sim.reply.cites, paragraphs: [text] });
    text = numbered.paragraphs?.[0] ?? text;
  }
  // 接着写进停住的那一条：先把那一条的步骤和字摆上，界面上只画这一回（不各显示一份）
  const old = sim.into && c ? c.messages.find((m) => m.position === sim.into)?.body : undefined;
  if (old) return { run: sim.run, steps: [...(old.steps ?? []), ...steps], text: [...(old.paragraphs ?? []), text].filter((x) => x.trim()).join("\n\n"), startedAt: new Date(sim.started).toISOString(), ask: waiting, plan, changes: [...(old.changes ?? []), ...changes], into: sim.into };
  return { run: sim.run, steps, text, startedAt: new Date(sim.started).toISOString(), ask: waiting, plan, changes };
}

/** 答了：接着写的几格接在后面，这一回接着走 */
function goOn(sim: Sim, a: AskAnswer & Partial<ChangeAnswer>) {
  const g = sim.ask!;
  const next = g.then(a);
  const asked = { card: g.card, callId: uid("call"), answer: a };
  const shift = g.at;
  sim.beats = [...sim.beats.filter((b) => b.at <= shift), ...next.beats.map((b) => ({ ...b, at: b.at + shift + 100 }))];
  sim.end = sim.beats[sim.beats.length - 1].at + 300;
  const carried: Partial<ChatBody> = { ...(next.body.plan ? { plan: next.body.plan } : {}), ...(next.body.model ? { model: next.body.model, costUsd: next.body.costUsd } : {}) };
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
  // 号照这一支的表接着编（2.0.3）
  body = seqOf(tableOf(c, resumed), body);
  const last = c.messages[c.messages.length - 1];
  if (resumed && last?.position === resumed) {
    const old = last.body;
    last.body = { ...body, steps: [...(old.steps ?? []), ...(body.steps ?? [])], paragraphs: [...(old.paragraphs ?? []), ...(body.paragraphs ?? [])], asks: [...(old.asks ?? []).map((x, i, all) => (i === all.length - 1 && !x.answer ? { ...x, answer: body.asks?.[0]?.answer ?? null } : x)), ...(body.asks ?? []).slice(1)], changes: [...(old.changes ?? []), ...(body.changes ?? [])], waiting: body.waiting ?? false };
  } else c.messages.push({ position: nextPos(c), author: "pith", body, createdAt: now() });
  if (!stopped) sim.after?.();
  c.running = false;
  c.updatedAt = now();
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
  const system = 3400 + Math.round((chatPrompt.length - DEFAULT_PROMPT.length) * 1.3);
  const tools = 11_200;
  return { window: presetWindow(preset), system, tools, summary, chat, used: system + tools + summary + chat, threshold: 0.8, canCompact: rest.filter((m) => m.author === "you").length >= 2 };
}

const summary = (c: Chat): ChatSummary => ({ uid: c.uid, title: c.title, skill: c.skill, refUid: c.refUid, project: c.project ?? null, stage: c.stage, createdAt: c.createdAt, updatedAt: c.updatedAt });
/** 实际用的预设：这段换过的还在就用它，否则跟着对话默认预设。 */
const effective = (c: Chat) => ((c.presetEffective = c.preset && hasPreset(c.preset) ? c.preset : chatPreset()), c);
const find = (u: unknown) => effective(chats.find((c) => c.uid === u) ?? (() => { throw "这段对话不存在了。"; })());
const say = (c: Chat, text: string, command: string | null = null, refs: ChatRef[] = []) => {
  if (sims.has(c.uid)) throw "上一句还在回答。等它答完，或者先点停。";
  c.messages.push({ position: nextPos(c), author: "you", body: { text, command: command || null, ...(refs.length ? { refs } : {}) }, createdAt: now() });
  const { beats, body, after, ask }: Turn = refReply(refs) ?? aliasReply(c, text) ?? wordReply(c, text) ?? libraryReply(c, text) ?? completeReply(c, text) ?? planReply(text) ?? initReply(c, text, command) ?? skillReply(c, text) ?? workReply(c, text) ?? spendReply(text) ?? reply(text);
  sims.set(c.uid, { conv: c.uid, run: uid("run"), started: Date.now(), beats, end: beats[beats.length - 1].at + 300, reply: body, after, ask: stamp(ask) });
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
  chat_get: ({ uid: u }) => (tick(u), structuredClone(find(u))),
  chat_running: () => [...sims.keys()],
  chat_live: ({ uid: u }) => {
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
      const s2: Sim = { conv: c.uid, run: uid("run"), started: Date.now(), beats: next.beats, end: next.beats[next.beats.length - 1].at + 300, reply: { ...next.body, asks: [{ card: g.card, callId: uid("call"), answer: a }] }, after: next.after, ask: stamp(next.ask), into: c.messages[c.messages.length - 1].position };
      sims.set(c.uid, s2);
      c.running = true;
    }
    return structuredClone(c);
  },
  // 2.0.0 第 14 期：权限表、撤销回答里那一行改动
  agent_permissions: () => structuredClone(perms.filter((p) => !pluginsOff.has(p.plugin))),
  // 2.0.0 第 15 期：说明书、技能的复制和改
  agent_handbook: () => handbook(),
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
    say(c, String(text ?? "").trim() || old.body.text || "", old.body.command ?? null);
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
  chat_context: ({ uid: u, preset }) => {
    const c = u ? find(u) : null;
    return contextOf(c, String(preset || (c ? c.presetEffective : chatPreset())));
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
  // 证据账里 cited 的：模拟的拿这段对话里出现过的编号，按资料分组
  chat_sources: ({ uid: u }) => (groupSources(find(u).messages.flatMap((m) => (m.author === "you" ? [] : (m.body.cites ?? []))))),
  chat_stop: ({ uid: u }) => {
    const sim = sims.get(String(u));
    if (sim) finish(sim, true);
  },
  chat_start: ({ text, skill, project, command, refs, preset }) => {
    if (preset && !hasPreset(String(preset))) throw "没有这个预设。";
    const c: Chat = effective({ uid: uid("c"), title: String(text).slice(0, 40), skill: (skill as Chat["skill"]) ?? null, refUid: null, project: projects.some((p) => p.uid === project) ? String(project) : null, stage: 0, createdAt: now(), updatedAt: now(), running: false, preset: preset && preset !== chatPreset() ? String(preset) : null, presetEffective: "", messages: [] });
    chats.push(c);
    if (skill) c.messages.push({ position: 1, author: "you", body: { text: String(text) }, createdAt: now() });
    else say(c, String(text), (command as string | null) ?? null, (refs as ChatRef[] | undefined) ?? []);
    return structuredClone(c);
  },
  chat_send: ({ uid: u, text, command, refs }) => {
    const c = find(u);
    // 和 Rust 一样：还在回答时不收（以前模拟的不拦，藏住了书页提问丢字的问题）
    retire(c);
    if (c.running) throw "上一句还在回答。等它答完，或者先点停。";
    say(c, String(text), (command as string | null) ?? null, (refs as ChatRef[] | undefined) ?? []);
    return structuredClone(c);
  },
  // 输入框下面换预设（2.0.0 第 15 期）：只这段；null 跟回默认
  chat_set_preset: ({ uid: u, preset }) => {
    const c = find(u);
    if (preset && !hasPreset(String(preset))) throw "没有这个预设。";
    c.preset = preset && preset !== chatPreset() ? String(preset) : null;
    return structuredClone(effective(c));
  },
  chat_link: ({ uid: u, skill, refUid }) => {
    const c = find(u);
    c.skill = skill as Chat["skill"];
    c.refUid = String(refUid);
  },
  chat_rename: ({ uid: u, title }) => void (find(u).title = String(title)),
  chat_delete: ({ uid: u }) => void chats.splice(chats.indexOf(find(u)), 1),
  chat_prompt_get: () => chatPrompt,
  chat_prompt_set: ({ prompt }) => (chatPrompt = String(prompt ?? "").trim() || DEFAULT_PROMPT),
  kb_material: ({ uid }) => {
    const x = materials.find((m) => m.uid === uid);
    if (!x) throw "这份原文不可用";
    return x;
  },
  kb_passage_where: ({ passage }) => {
    const id = Number(passage);
    if (book.some((p) => p.id === id)) return { material: wnFull.uid };
    if (pdfPassages.some((p) => p.id === id)) return { material: pdfMaterial.uid };
    if (webPassage.id === id) return { material: webMaterial.uid };
    const ref = Object.keys(FILE_PASSAGES).find((key) => FILE_PASSAGES[key].some((p) => p.id === id));
    const x = ref ? materials.find((m) => m.sourceKind === "file" && m.sourceRef === ref) : undefined;
    return x ? { material: x.uid } : null;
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
      const ps = FILE_PASSAGES[x.sourceRef ?? ""];
      const labels = [...new Set(ps.map((p) => p.unitLabel))];
      const units = labels.map((l) => ({ key: "", label: l, count: ps.filter((p) => p.unitLabel === l && p.role === "body").length, chars: 0, first: ps.find((p) => p.unitLabel === l)!.id }));
      const at = passage != null ? Math.max(0, labels.indexOf(ps.find((p) => p.id === passage)?.unitLabel ?? "")) : Math.min(Number(unit ?? 0), labels.length - 1);
      const picture = x.kind === "image" ? { kind: "kb" as const, id: x.picture ?? 1, caption: "" } : null;
      return { units, unit: at, passages: ps.filter((p) => p.unitLabel === labels[at]), focus: ps.find((p) => p.id === passage)?.id ?? null, pairs: {}, pairTitle: null, images: FILE_IMAGES[x.sourceRef ?? ""] ?? {}, picture };
    }
    if (x === webMaterial) {
      const units = [{ key: "", label: "", count: 1, chars: x.body.length, first: webPassage.id }];
      return { units, unit: 0, passages: [webPassage], focus: webPassage.id === passage ? webPassage.id : null, pairs: {}, pairTitle: null, images: { [webPassage.id]: webImages } };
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
  kb_file_info: ({ material }) => {
    const x = materials.find((y) => y.uid === material);
    const row = x?.sourceKind === "file" ? FILE_ROWS[x.sourceRef ?? ""] : undefined;
    return row ? { id: Number(x!.sourceRef), path: row.path, name: row.name, format: row.format, sha256: "0".repeat(64), ext: row.name.split(".").pop() ?? "", bytes: 24_576, modified: ago(9), meta: {}, missingAt: x!.missing ?? null, attachmentId: null } : null;
  },
  kb_open_file: () => undefined,
  // 阅读器只看本机 PDF
  kb_file_reader: ({ file }) => ({ id: file, title: FILE_ROWS[String(file)]?.name ?? "PDF", parent: null, size: 812_400, readonly: "本机 PDF · 只读", state: null }),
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
};
