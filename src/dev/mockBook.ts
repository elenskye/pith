// 仅开发用：解析成文本、读书各命令在浏览器预览（?mock）里的模拟实现，由 mockIpc.ts 并进命令表。
// 两本手写的小书（英文和合成中文，第三章有两段原文对一段中译），给导图和书阅读器共用。
// 这里只是一个内存里的小模型，大致模仿 Rust（src-tauri/src/concept/commands.rs），不是规则的来源。
import type { ConceptPara, ConceptPreview, ConceptReparseResult, ConceptTextSettings, ConceptTextSummary, ConceptTextView, ConceptUnitInfo, ConceptUnitKind, ConceptUnitView, KbPassage, LocalStatus, PassageAt } from "@/shared/ipc";

type Args = Record<string, unknown>;
const fail = (msg: string): never => {
  throw msg;
};

type Para = { seq: number; unit: number; role: ConceptPara["role"]; key: string; text: string; page: string | null; breaks: { at: number; page: string }[]; attached: number | null };
type Unit = { index: number; key: string; label: string; depth: number; kind: ConceptUnitKind };
type MText = { title: string; language: string; format: string; numbering: string; pageSource: string; units: Unit[]; paragraphs: Para[] };

const p = (seq: number, unit: number, role: Para["role"], key: string, text: string, page: string | null = null, extra: Partial<Para> = {}): Para => ({ seq, unit, role, key, text, page, breaks: [], attached: null, ...extra });

const EN: MText = {
  title: "The Wealth of Nations (fixture)",
  language: "en",
  format: "epub",
  numbering: "glasgow",
  pageSource: "epub page-list",
  units: [
    { index: 0, key: "I.i", label: "Of the Division of Labour", depth: 1, kind: "chapter" },
    { index: 1, key: "I.ii", label: "Of the Principle which gives occasion to the Division of Labour", depth: 1, kind: "chapter" },
    { index: 2, key: "I.iii", label: "That the Division of Labour is limited by the Extent of the Market", depth: 1, kind: "chapter" },
  ],
  paragraphs: [
    p(0, 0, "heading", " I.i", "CHAPTER I.\nOF THE DIVISION OF LABOUR."),
    p(1, 0, "body", "I.i.1", "The greatest improvements in the productive powers of labour seem to have been the effects of the division of labour.", "13"),
    p(2, 0, "body", "I.i.3", "To take an example, the trade of a pin-maker; a workman not educated to this business could scarce make one pin in a day.", "14", { breaks: [{ at: 60, page: "15" }] }),
    p(3, 0, "sidenote", "I.i.3 旁注", "Example of pin-making.", "14", { attached: 2 }),
    p(4, 0, "body", "I.i.5", "This great increase of the quantity of work is owing to three different circumstances.", "16"),
    p(5, 1, "heading", " I.ii", "CHAPTER II.\nOF THE PRINCIPLE WHICH GIVES OCCASION TO THE DIVISION OF LABOUR."),
    p(6, 1, "body", "I.ii.1", "This division of labour is a consequence of the propensity to truck, barter, and exchange one thing for another.", "21"),
    p(7, 1, "body", "I.ii.2", "It is not from the benevolence of the butcher, the brewer, or the baker that we expect our dinner, but from their regard to their own interest.", "22"),
    p(8, 2, "heading", " I.iii", "CHAPTER III.\nTHAT THE DIVISION OF LABOUR IS LIMITED BY THE EXTENT OF THE MARKET."),
    p(9, 2, "body", "I.iii.1", "As it is the power of exchanging that gives occasion to the division of labour, so the extent of this division must always be limited by the extent of that power.", "31"),
    p(10, 2, "body", "I.iii.2", "There are some sorts of industry which can be carried on nowhere but in a great town.", "31"),
    p(11, 2, "body", "I.iii.3", "As by means of water-carriage a more extensive market is opened, so it is upon the sea-coast that industry begins to improve.", "32"),
    p(12, 2, "body", "I.iii.4", "A coastal vessel can carry a load that would take many wagons over land. A workshop that once served one town can take orders from the towns along its route. The market grows before the workshop changes the way it assigns its work.", "33"),
    p(13, 2, "body", "I.iii.5", "An inland town receives the same opportunity when it can trade along a navigable river. Goods travel downstream to the coast, and orders return from buyers who could not have reached those producers by road.", "34"),
    p(14, 2, "body", "I.iii.6", "Merchants first look at what can be carried regularly and at a price their buyers can pay. When a route becomes dependable, a producer can buy tools and train workers for orders that are no longer occasional.", "35"),
  ],
};

const ZH: MText = {
  title: "国富论（合成）",
  language: "zh",
  format: "epub",
  numbering: "glasgow",
  pageSource: "none",
  units: [
    { index: 0, key: "I.i", label: "论分工", depth: 1, kind: "chapter" },
    { index: 1, key: "I.iii", label: "论分工受市场范围的限制", depth: 1, kind: "chapter" },
  ],
  paragraphs: [
    p(0, 0, "heading", " I.i", "第一章 论分工"),
    p(1, 0, "body", "I.i.1", "劳动生产力最大的增进，似乎都是分工的结果。"),
    p(2, 0, "body", "I.i.3", "拿制针业来说，一个没受过这门训练的工人，一天恐怕连一枚针也做不出来。"),
    p(3, 1, "heading", " I.iii", "第三章 论分工受市场范围的限制"),
    p(4, 1, "body", "I.iii.1", "分工起因于交换的能力，所以分工的程度总要受交换能力大小的限制；有些行业只能在大城市里经营。"),
    p(5, 1, "body", "I.iii.2", "水运开拓了更大的市场，所以各种产业最先在沿海一带改良。"),
    p(6, 1, "body", "I.iii.3", "一艘沿海航船载的货，走陆路得用许多辆车。原先只为一座城镇供货的工场，现在能接沿途各镇的订单。市场先扩展，工场才重新分工。"),
    p(7, 1, "body", "I.iii.4", "内陆城镇也能借通航河流获得同样的机会。货物顺流而下运到海边，原先走陆路够不着的买家开始向这些生产者下单。"),
    p(8, 1, "body", "I.iii.5", "商人先看什么货能经常运、买家付不付得起。路线稳定以后，生产者才会为这些持续的订单添置工具、培训工人。"),
    p(9, 0, "sidenote", "I.i.3 旁注", "制针工场的例子。", null, { attached: 2 }),
  ],
};

/** 原著段 seq ↔ 中译段 seq */
const PAIRS: [number, number][] = [
  [1, 1],
  [2, 2],
  [9, 4],
  [10, 4],
  [11, 5],
  [12, 6],
  [13, 7],
  [14, 8],
];
const UNIT_ALIGN = [
  { unit: 0, otherUnit: 0, method: "exact" as const, confidence: 1, low: false, merged: 0 },
  { unit: 2, otherUnit: 1, method: "fitted" as const, confidence: 0.82, low: false, merged: 1 },
];

/** 模拟文献库里那两本书（mockIpc.ts 的条目 6、7，附件 104、105） */
const BOOKS = { en: { item: 6, attachment: 104 }, zh: { item: 7, attachment: 105 } };

type Stored = { summary: ConceptTextSummary; text: MText };
function summary(uid: string, t: MText, itemId: number | null, attachmentId: number | null, originalUid: string | null, translationUid: string | null): ConceptTextSummary {
  return { uid, title: t.title, language: t.language, format: t.format, itemId, itemTitle: t.title, attachmentId, numbering: t.numbering, pageSource: t.pageSource, hasPages: t.pageSource !== "none", originalUid, translationUid, converter: null, warnings: [] };
}
const texts: Stored[] = [
  { summary: summary("T-en", EN, BOOKS.en.item, BOOKS.en.attachment, null, "T-zh"), text: EN },
  { summary: summary("T-zh", ZH, BOOKS.zh.item, BOOKS.zh.attachment, "T-en", null), text: ZH },
];

export const mockBookSources = texts.map(({ summary: s, text }, index) => ({
  key: `item:U${s.itemId}`, material: `m-book-${s.uid}`, text: s.uid, title: s.title, item: s.itemId,
  passages: text.paragraphs.map((p): KbPassage => ({
    id: 9000 + index * 100 + p.seq, seq: p.seq, role: p.role, key: p.key,
    unitKey: text.units[p.unit].key, unitLabel: text.units[p.unit].label, text: p.text, page: p.page,
    attachment: null, pdfPage: null, anchor: null, loc: "",
  })),
}));

export const mockBookSummary = (uid: string | null | undefined) => texts.find((t) => t.summary.uid === uid)?.summary;

export function mockBookPosition(uid: string, key: string): PassageAt["book"] {
  const book = texts.find((t) => t.summary.uid === uid);
  const p = book?.text.paragraphs.find((p) => p.key === key);
  if (!book || !p) return null;
  const o = book.summary.originalUid && texts.find((t) => t.summary.uid === book.summary.originalUid);
  const otherSeq = book.text === ZH && o && o.text === EN
    ? PAIRS.find(([, seq]) => seq === p.seq)?.[0] ?? PAIRS.find(([, seq]) => seq === p.attached)?.[0] : undefined;
  const other = EN.paragraphs.find((p0) => p0.seq === otherSeq);
  return { text: uid, title: book.summary.title, unit: p.unit, seq: p.seq,
    original: other && o ? { text: o.summary.uid, unit: other.unit, seq: other.seq } : null };
}

let settings: ConceptTextSettings = { pdfPageLimit: 60, mathpixBase: null };
let nextTicket = 1;
const tickets = new Map<number, { attachmentId: number; preview: ConceptPreview; text: MText }>();

const textOf = (uid: string) => texts.find((t) => t.summary.uid === uid) ?? fail("找不到这份文本（可能已经删掉了）");
const partnerOf = (uid: string) => {
  const s = textOf(uid).summary;
  return s.translationUid ? (texts.find((t) => t.summary.uid === s.translationUid) ?? null) : null;
};
/** 对齐只有 EN ↔ ZH 这一对 */
const aligned = (uid: string) => textOf(uid).text === EN && partnerOf(uid)?.text === ZH;
const count = (t: MText, unit: number, role: Para["role"]) => t.paragraphs.filter((x) => x.unit === unit && x.role === role).length;

function unitInfos(uid: string): ConceptUnitInfo[] {
  const t = textOf(uid).text;
  const al = aligned(uid);
  return t.units.map((u) => {
    const a = al ? UNIT_ALIGN.find((x) => x.unit === u.index) : undefined;
    const pages = t.paragraphs.filter((x) => x.unit === u.index && x.page).map((x) => x.page!);
    return {
      index: u.index,
      key: u.key,
      label: u.label,
      body: count(t, u.index, "body"),
      sidenotes: count(t, u.index, "sidenote"),
      notes: count(t, u.index, "note"),
      pages: pages.length ? [pages[0], pages[pages.length - 1]] : null,
      aligned: a ? true : null,
      otherCount: a ? count(ZH, a.otherUnit, "body") : null,
      method: a ? a.method : null,
      confidence: a ? a.confidence : null,
      low: a ? a.low : null,
    };
  });
}

function preview(t: MText): ConceptPreview {
  const totals = (role: Para["role"]) => t.paragraphs.filter((x) => x.role === role).length;
  return {
    title: t.title,
    language: t.language,
    format: t.format,
    numbering: t.numbering as ConceptPreview["numbering"],
    pageSource: t.pageSource,
    hasPages: t.pageSource !== "none",
    totals: { body: totals("body"), heading: totals("heading"), sidenote: totals("sidenote"), note: totals("note"), guide: totals("guide"), matter: totals("matter") },
    paragraphs: t.paragraphs.length,
    chars: t.paragraphs.reduce((n, x) => n + x.text.length, 0),
    units: t.units.map((u) => ({
      index: u.index,
      key: u.key,
      label: u.label,
      kind: u.kind,
      depth: u.depth,
      counts: { body: count(t, u.index, "body"), heading: count(t, u.index, "heading"), sidenote: count(t, u.index, "sidenote"), note: count(t, u.index, "note"), guide: count(t, u.index, "guide"), matter: count(t, u.index, "matter") },
      pages: null,
      first: t.paragraphs.find((x) => x.unit === u.index && x.role === "body")?.text.slice(0, 40) ?? "",
    })),
    warnings: [],
  };
}

const existingOf = (attachmentId: number) => texts.find((t) => t.summary.attachmentId === attachmentId)?.summary.uid ?? null;
function textPreview(attachmentId: number, t: MText) {
  const ticket = nextTicket++;
  const pv = preview(t);
  tickets.set(ticket, { attachmentId, preview: pv, text: t });
  return { ticket, preview: pv, candidates: texts.filter((x) => x.summary.language !== t.language && !x.summary.originalUid).map((x) => x.summary), existing: existingOf(attachmentId), converter: null, mock: true };
}
const ticketOf = (ticket: unknown) => tickets.get(ticket as number) ?? fail("这次确认已经过期，请重新确认。");

const view = (x: Para, partners: number[]): ConceptPara => ({ seq: x.seq, key: x.key, role: x.role, text: x.text, page: x.page, breaks: x.breaks, attached: x.attached, partners });

export const bookHandlers: Record<string, (a: Args) => unknown> = {
  concept_text_settings: () => ({ settings, mathpixPageUsd: 0.005 }),
  concept_text_settings_set: ({ settings: s }) => {
    settings = s as ConceptTextSettings;
    return { settings, mathpixPageUsd: 0.005 };
  },
  concept_text_prepare: ({ attachmentId }) => {
    const id = attachmentId as number;
    if (id === BOOKS.en.attachment || id === BOOKS.zh.attachment) return { kind: "epub", ...textPreview(id, id === BOOKS.en.attachment ? EN : ZH) };
    const ticket = nextTicket++;
    tickets.set(ticket, { attachmentId: id, preview: preview(ZH), text: ZH });
    return { kind: "pdf", ticket, pages: 2, limit: settings.pdfPageLimit, overLimit: 2 > settings.pdfPageLimit, hasMathpix: true, costUsd: 0.01, budgetUsd: 30, monthSpentUsd: 0, mock: true, existing: existingOf(id) };
  },
  concept_pdf_convert: ({ ticket }) => {
    const t = ticketOf(ticket);
    return { ...textPreview(t.attachmentId, t.text), converter: "mathpix（模拟）" };
  },
  concept_text_renumber: ({ ticket, numbering }) => {
    const t = ticketOf(ticket);
    const out = textPreview(t.attachmentId, t.text);
    out.preview.numbering = numbering as ConceptPreview["numbering"];
    return out;
  },
  concept_text_save: ({ ticket, originalUid }) => {
    const t = ticketOf(ticket);
    if (existingOf(t.attachmentId)) fail("这个附件已经解析过了，请用「重新解析」。");
    const uid = `T-${nextTicket++}`;
    const s = summary(uid, t.text, null, t.attachmentId, (originalUid as string | null) ?? null, null);
    texts.push({ summary: s, text: t.text });
    if (s.originalUid) textOf(s.originalUid).summary.translationUid = uid;
    return s;
  },
  concept_text_reparse: ({ ticket }): ConceptReparseResult => {
    const t = ticketOf(ticket);
    const uid = existingOf(t.attachmentId) ?? fail("这个附件还没有解析过。");
    tickets.delete(ticket as number);
    const s = textOf(uid).summary;
    s.numbering = t.preview.numbering ?? s.numbering;
    return { summary: s, report: { uid, backup: "library-20261115-100000-before-import.db", paragraphs: textOf(uid).text.paragraphs.length } };
  },
  concept_text_link: ({ uid, originalUid }) => {
    const t = textOf(uid as string);
    t.summary.originalUid = (originalUid as string | null) ?? null;
    if (t.summary.originalUid) textOf(t.summary.originalUid).summary.translationUid = t.summary.uid;
    return t.summary;
  },
  concept_text_delete: ({ uid }) => {
    const i = texts.findIndex((t) => t.summary.uid === uid);
    if (i < 0) fail("找不到这份文本");
    texts.splice(i, 1);
    for (const t of texts) {
      if (t.summary.translationUid === uid) t.summary.translationUid = null;
      if (t.summary.originalUid === uid) t.summary.originalUid = null;
    }
  },
  concept_texts_list: () => texts.map((t) => t.summary),
  concept_attachment_text: ({ attachmentId }) => existingOf(attachmentId as number),
  concept_text_get: ({ uid }): ConceptTextView => {
    const t = textOf(uid as string);
    const al = aligned(uid as string);
    const tr = partnerOf(uid as string);
    return {
      summary: t.summary,
      units: unitInfos(uid as string),
      translation: tr?.summary ?? null,
      alignedUnits: al ? UNIT_ALIGN.length : 0,
      mismatchedUnits: [],
      fittedUnits: al ? UNIT_ALIGN.filter((u) => u.method === "fitted").length : 0,
      lowUnits: [],
    };
  },
  concept_unit_get: ({ uid, unit, translation: requested }): ConceptUnitView => {
    const t = textOf(uid as string);
    const al = aligned(uid as string);
    const info = unitInfos(uid as string).find((u) => u.index === unit) ?? fail("找不到这一章");
    const paragraphs = t.text.paragraphs.filter((x) => x.unit === unit).map((x) => view(x, al ? PAIRS.filter((q) => q[0] === x.seq).map((q) => q[1]) : []));
    const tr = requested ? textOf(String(requested)) : partnerOf(uid as string);
    const ua = al ? UNIT_ALIGN.find((u) => u.unit === unit) : undefined;
    const translation = tr && ua ? tr.text.paragraphs.filter((x) => x.unit === ua.otherUnit).map((x) => view(x, PAIRS.filter((q) => q[1] === x.seq).map((q) => q[0]))) : [];
    return {
      unit: info,
      paragraphs,
      translation,
      aligned: !!ua,
      merged: ua?.merged ?? 0,
      unmatched: 0,
    };
  },
  local_status: (): LocalStatus => ({ mode: "mock", dir: "~/Pith Dev/Studio/LLM", embedding: { key: "mock-embedding", id: "mock/embedding", name: "模拟向量模型", context: 8192, dimension: 256, query: null, task: null, candidates: null, documentTokens: null, queryTokens: null }, rerank: { key: "mock-rerank", id: "mock/rerank", name: "模拟重排模型", context: 8192, dimension: null, query: null, task: null, candidates: null, documentTokens: null, queryTokens: null }, embeddingRunning: true, rerankRunning: true, issue: null }),
};
