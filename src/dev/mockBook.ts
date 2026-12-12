// 仅开发用：解析成文本、读书各命令在浏览器预览（?mock）里的模拟实现，由 mockIpc.ts 并进命令表。
// 两本手写的小书（英文夹具两章、合成中文两章，按段落对齐；第二章是三段对两段，算法对的），够打开书、翻章、看中英并排。
// 这里只是一个内存里的小模型，大致模仿 Rust（src-tauri/src/concept/commands.rs），不是规则的来源。
import type { ConceptPara, ConceptPreview, ConceptReparseResult, ConceptTextSettings, ConceptTextSummary, ConceptTextView, ConceptUnitInfo, ConceptUnitView, LocalStatus } from "@/shared/ipc";

type Args = Record<string, unknown>;
const fail = (msg: string): never => {
  throw msg;
};

type Para = { seq: number; unit: number; role: ConceptPara["role"]; key: string; text: string; page: string | null; breaks: { at: number; page: string }[]; attached: number | null };
type Unit = { index: number; key: string; label: string; depth: number; kind: ConceptUnitInfo["kind"] };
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
    { index: 1, key: "I.iii", label: "That the Division of Labour is limited by the Extent of the Market", depth: 1, kind: "chapter" },
  ],
  paragraphs: [
    p(0, 0, "heading", " I.i", "CHAPTER I.\nOF THE DIVISION OF LABOUR."),
    p(1, 0, "body", "I.i.1", "The greatest improvements in the productive powers of labour seem to have been the effects of the division of labour.", "13"),
    p(2, 0, "body", "I.i.2", "To take an example, the trade of a pin-maker; a workman not educated to this business could scarce make one pin in a day.", "14", { breaks: [{ at: 60, page: "15" }] }),
    p(3, 0, "sidenote", "I.i.2 旁注", "Example of pin-making.", "14", { attached: 2 }),
    p(4, 1, "heading", " I.iii", "CHAPTER III.\nTHAT THE DIVISION OF LABOUR IS LIMITED BY THE EXTENT OF THE MARKET."),
    p(5, 1, "body", "I.iii.1", "As it is the power of exchanging that gives occasion to the division of labour, so the extent of this division must always be limited by the extent of that power.", "31"),
    p(6, 1, "body", "I.iii.2", "There are some sorts of industry which can be carried on nowhere but in a great town.", "31"),
    p(7, 1, "body", "I.iii.3", "As by means of water-carriage a more extensive market is opened, so it is upon the sea-coast that industry begins to improve.", "32"),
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
    p(2, 0, "body", "I.i.2", "拿制针业来说，一个没受过这门训练的工人，一天恐怕连一枚针也做不出来。"),
    p(3, 1, "heading", " I.iii", "第三章 论分工受市场范围的限制"),
    p(4, 1, "body", "I.iii.1", "分工起因于交换的能力，所以分工的程度总要受交换能力大小的限制；有些行业只能在大城市里经营。"),
    p(5, 1, "body", "I.iii.2", "水运开拓了更大的市场，所以各种产业最先在沿海一带改良。"),
  ],
};

/** 原著段 seq ↔ 中译段 seq */
const PAIRS: [number, number][] = [
  [1, 1],
  [2, 2],
  [5, 4],
  [6, 4],
  [7, 5],
];
const UNIT_ALIGN = [
  { unit: 0, otherUnit: 0, method: "exact" as const, confidence: 1, low: false, merged: 0 },
  { unit: 1, otherUnit: 1, method: "fitted" as const, confidence: 0.82, low: false, merged: 1 },
];

/** 模拟文献库里那两本书（mockIpc.ts 的条目 6、7，附件 104、105） */
const BOOKS = { en: { item: 6, attachment: 104 }, zh: { item: 7, attachment: 105 } };

type Stored = { summary: ConceptTextSummary; text: MText };
function summary(uid: string, t: MText, itemId: number | null, attachmentId: number | null, originalUid: string | null, translationUid: string | null): ConceptTextSummary {
  return { uid, title: t.title, language: t.language, format: t.format, itemId, itemTitle: t.title, attachmentId, numbering: t.numbering, pageSource: t.pageSource, hasPages: t.pageSource !== "none", originalUid, translationUid, createdAt: "2026-11-13T09:00:00", converter: null, warnings: [] };
}
const texts: Stored[] = [
  { summary: summary("T-en", EN, BOOKS.en.item, BOOKS.en.attachment, null, "T-zh"), text: EN },
  { summary: summary("T-zh", ZH, BOOKS.zh.item, BOOKS.zh.attachment, "T-en", null), text: ZH },
];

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
      kind: u.kind,
      depth: u.depth,
      body: count(t, u.index, "body"),
      sidenotes: count(t, u.index, "sidenote"),
      notes: count(t, u.index, "note"),
      guide: count(t, u.index, "guide"),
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

const view = (x: Para, partners: number[]): ConceptPara => ({ seq: x.seq, key: x.key, role: x.role, number: null, text: x.text, page: x.page, breaks: x.breaks, attached: x.attached, marker: null, partners });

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
      original: t.summary.originalUid ? textOf(t.summary.originalUid).summary : null,
      alignedUnits: al ? UNIT_ALIGN.length : 0,
      mismatchedUnits: [],
      fittedUnits: al ? UNIT_ALIGN.filter((u) => u.method === "fitted").length : 0,
      lowUnits: [],
      alignmentSimilarity: null,
    };
  },
  concept_unit_get: ({ uid, unit }): ConceptUnitView => {
    const t = textOf(uid as string);
    const al = aligned(uid as string);
    const info = unitInfos(uid as string).find((u) => u.index === unit) ?? fail("找不到这一章");
    const paragraphs = t.text.paragraphs.filter((x) => x.unit === unit).map((x) => view(x, al ? PAIRS.filter((q) => q[0] === x.seq).map((q) => q[1]) : []));
    const tr = partnerOf(uid as string);
    const ua = al ? UNIT_ALIGN.find((u) => u.unit === unit) : undefined;
    const translation = tr && ua ? tr.text.paragraphs.filter((x) => x.unit === ua.otherUnit).map((x) => view(x, PAIRS.filter((q) => q[1] === x.seq).map((q) => q[0]))) : [];
    return {
      textUid: uid as string,
      unit: info,
      paragraphs,
      translationUid: tr?.summary.uid ?? null,
      translation,
      translationLabel: ua && tr ? tr.text.units[ua.otherUnit].label : null,
      aligned: !!ua,
      merged: ua?.merged ?? 0,
      unmatched: 0,
      language: t.text.language,
    };
  },
  local_status: (): LocalStatus => ({ mode: "mock", dir: "~/Pith Dev/Studio/LLM", embedding: { key: "mock-embedding", id: "mock/embedding", name: "模拟向量模型", context: 8192, dimension: 256, query: null, task: null, candidates: null, documentTokens: null, queryTokens: null }, rerank: { key: "mock-rerank", id: "mock/rerank", name: "模拟重排模型", context: 8192, dimension: null, query: null, task: null, candidates: null, documentTokens: null, queryTokens: null }, embeddingRunning: true, rerankRunning: true, issue: null }),
};
