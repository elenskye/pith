// 仅开发用：浏览器里不启动 Rust 也能看界面（`pnpm dev` → http://localhost:1430/?mock）。
// 一个很小的内存模型，大致模仿 Rust 命令，不是规则的来源（规则与测试在 Rust）。数据全部是合成的。新增命令时同步这里。
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { emit } from "@tauri-apps/api/event";
import { bookHandlers, mockBookSources } from "./mockBook";
import { studioLogHandlers } from "./mockStudioLog";
import { labHandlers, mockLabId, mockLabName, mockLabOpened, BERKELEY } from "./mockLab";
import { addMockSnapshot, mockNoteFill, mockNoteRead } from "./mockNotes";
import { pithToolFamilies, pithToolsMatrix, setConfront, setPithTool } from "./mockHandbook";
import { chatHandlers, lib, mockMapMaterials, mockReaderMaterial, mockReaderPassage } from "./mockChat";
import { projectHandlers } from "./mockProject";
import { modelHandlers } from "./mockModel";
import { mediaOf } from "@/chat/attachments";
import { intakeHandlers, intakeLib } from "./mockIntake";
import { sampleImage, sampleImagePath, sampleSheet } from "@/tmap/sample";
import { newId, newSheet, type XmindSheet } from "@/tmap/xmind";
import { mergeOrder } from "@/tmap/library";
import type {
  AddReport,
  Annotation,
  AnnotationPatch,
  AppInfo,
  Chat,
  ChatSummary,
  AttachmentDetail,
  BackupInfo,
  Check,
  CollectionNode,
  LibraryCounts,
  RestoreReport,
  Creator,
  CreatorInput,
  EngineToolsMatrix,
  FilePreview,
  Graph,
  GraphEdge,
  GraphKind,
  GraphNode,
  LabDoc,
  LabSnapshot,
  LabSpot,
  LabValues,
  NoteSaved,
  PassageAt,
  LocalGraph,
  ItemDetail,
  ItemPatch,
  Fill,
  ListQuery,
  ListRow,
  PdfHit,
  McpRemoteAsk,
  McpRemoteView,
  LookupChange,
  LookupProgress,
  LookupView,
  MetadataSettings,
  MetadataSettingsPatch,
  NewAnnotation,
  NoteDetail,
  StudioHit,
  ReadingState,
  CopyRequest,
  SavedSignature,
  SignatureKind,
  RunDetail,
  Target,
  ZoteroPreview,
  PdfText,
  ImportRow,
  MapHit,
  MapSource,
  MapAiView,
  ChatStep,
  ReaderAiSource,
  ReaderAiSpot,
} from "@/shared/ipc";

type Args = Record<string, unknown>;

const mockMapSources: (MapSource & { passages: Omit<MapHit, "source">[] })[] = [
  ...mockMapMaterials,
  ...mockBookSources.map(({ key, title, passages }) => ({
    key, title, group: "library" as const,
    passages: passages.filter((p) => p.role === "body" || p.role === "sidenote").map((p) => ({ passage: `P${p.id}`, at: p.key, text: p.text })),
  })),
];
const mockMapHits = mockMapSources.flatMap(({ key, passages }) => passages.map((hit) => ({ ...hit, source: key })));
const mockSampleSheet = structuredClone(sampleSheet);
mockSampleSheet.pith!.sources = ["item:wealth", "source:workshop"];
const [mockDivision, mockPrices] = mockSampleSheet.rootTopic.children!.attached!;
mockDivision.children!.attached![0].pith = { refs: ["P12", "W1"] };
mockPrices.children!.attached![1].pith = { refs: ["P14", "W7"] };

const readingSheet = newSheet("right");
readingSheet.title = readingSheet.rootTopic.title = "国富论 · 读书示例";
readingSheet.pith = { sources: mockBookSources.map((source) => source.key) };
readingSheet.rootTopic.children = { attached: [
  { title: "制针工场", refs: ["P9002"] },
  { title: "市场的范围", refs: ["P9010", "P9009"] },
  { title: "水运", refs: ["P9011"] },
  { title: "中译", refs: ["P9104"] },
  { title: "中译旁注", refs: ["P9109"] },
  { title: "PDF", refs: ["P7010"] },
].map(({ title, refs }) => ({ id: newId(), class: "topic", title, pith: { refs } })) };

const mockMaps = new Map([
  [readingSheet.title, { content: JSON.stringify([readingSheet]), stamp: "1", modified: new Date().toISOString() }],
  [sampleSheet.title, { content: JSON.stringify([mockSampleSheet]), stamp: "1", modified: new Date(Date.now() - 60000).toISOString() }],
  ["空白导图", { content: JSON.stringify([newSheet("right")]), stamp: "1", modified: new Date(Date.now() - 120000).toISOString() }],
]);
let mockMapOrder: string[] = [];
// 导图小窗的对话：导图名 + 画布 id 一段，只在内存里
// 导图小窗、阅读器侧栏同时只开一间（reader 是侧栏开在哪一份原文）
const mockAiRooms = new Map<string, MapAiView & { map: string; sheetId: string; reader?: string }>();
// 导图里的图按「导图名/资源地址」找
const mockMapImages = new Map([[`${sampleSheet.title}/${sampleImagePath}`, sampleImage]]);
function createMockMap(base: string, content: string) {
  let name = base;
  for (let n = 2; mockMaps.has(name); n++) name = `${base} ${n}`;
  const doc = { content, stamp: "1", modified: new Date().toISOString() };
  mockMaps.set(name, doc);
  return { name, content, stamp: doc.stamp };
}
const t = (d: string) => `${d}T08:00:00.000Z`;
const now = () => new Date().toISOString();

type MItem = { id: number; uid: string; itemType: string; fields: Record<string, string>; creators: Creator[]; tags: string[]; collectionIds: number[]; source: string; createdAt: string; updatedAt: string; deletedAt: string | null };
type MAtt = { id: number; itemId: number | null; kind: string; title: string; originalName: string; contentType: string; status: string; size: number | null; tags: string[]; collectionIds: number[]; createdAt: string; deletedAt: string | null };
type MNote = { id: number; itemId: number | null; title: string; text: string; tags: string[]; collectionIds: number[]; imageCount: number; createdAt: string; updatedAt: string; deletedAt: string | null };
type MColl = { id: number; parentId: number | null; name: string; createdAt: string; deletedAt: string | null };

const person = (family: string, given: string, role = "author"): Creator => ({ role, name: `${family} ${given}`, family, given, literal: null });
const single = (name: string, role = "author"): Creator => ({ role, name, family: null, given: null, literal: name });

let nextId = 2000;
const items: MItem[] = [
  { id: 1, uid: "U1", itemType: "journalArticle", fields: { title: "示例：公民政治效能感的测量与比较", date: "2021-03", publicationTitle: "示例社会科学学报", DOI: "10.0000/example.2021.001", language: "zh", abstractNote: "这是一段合成的摘要，用来预览详情栏的排版。", volume: "36", issue: "2", pages: "45-70" }, creators: [single("张明"), single("李华")], tags: ["政治心理", "测量"], collectionIds: [1], source: "zotero", createdAt: t("2026-11-01"), updatedAt: t("2026-11-01"), deletedAt: null },
  { id: 2, uid: "U2", itemType: "book", fields: { title: "An Example Book on Survey Methods", date: "2015", ISBN: "9780000000002", language: "en", publisher: "Synthetic Press", place: "London" }, creators: [person("Doe", "Jane"), person("Roe", "Richard", "editor")], tags: ["方法"], collectionIds: [3], source: "manual", createdAt: t("2026-11-02"), updatedAt: t("2026-11-02"), deletedAt: null },
  { id: 3, uid: "U3", itemType: "thesis", fields: { title: "示例学位论文：城市就业结构的变化", date: "2019-06", university: "合成大学" }, creators: [single("王芳")], tags: [], collectionIds: [], source: "manual", createdAt: t("2026-11-03"), updatedAt: t("2026-11-03"), deletedAt: null },
  { id: 4, uid: "U4", itemType: "webpage", fields: { title: "已删除的示例网页" }, creators: [], tags: [], collectionIds: [], source: "manual", createdAt: t("2026-11-04"), updatedAt: t("2026-11-05"), deletedAt: t("2026-11-05") },
  { id: 5, uid: "U5", itemType: "journalArticle", fields: { title: "公民政治效能感的测量与比较", date: "2021", DOI: "10.0000/EXAMPLE.2021.001", publicationTitle: "示例社会科学学报" }, creators: [single("张明")], tags: [], collectionIds: [], source: "bibtex", createdAt: t("2026-11-06"), updatedAt: t("2026-11-06"), deletedAt: null },
  // 两本解析过的书（mockBook.ts）：英文夹具、合成中文，各带一个 EPUB 附件
  { id: 6, uid: "U6", itemType: "book", fields: { title: "The Wealth of Nations (fixture)", date: "1776", language: "en", publisher: "Project Gutenberg #3300（公有领域，测试夹具）" }, creators: [person("Smith", "Adam")], tags: ["国富论"], collectionIds: [], source: "manual", createdAt: t("2026-11-13"), updatedAt: t("2026-11-13"), deletedAt: null },
  { id: 7, uid: "U7", itemType: "book", fields: { title: "国富论（合成）", date: "2011", language: "zh" }, creators: [single("亚当·斯密")], tags: ["国富论"], collectionIds: [], source: "manual", createdAt: t("2026-11-13"), updatedAt: t("2026-11-13"), deletedAt: null },
];
const atts: MAtt[] = [
  { id: 101, itemId: 1, kind: "stored", title: "Full Text PDF", originalName: "Zhang - 2021 - 示例.pdf", contentType: "application/pdf", status: "ok", size: 482113, tags: [], collectionIds: [], createdAt: t("2026-11-01"), deletedAt: null },
  { id: 102, itemId: 2, kind: "stored", title: "Full Text PDF", originalName: "missing.pdf", contentType: "application/pdf", status: "missing", size: null, tags: [], collectionIds: [], createdAt: t("2026-11-02"), deletedAt: null },
  { id: 103, itemId: null, kind: "stored", title: "独立的报告.pdf", originalName: "独立的报告.pdf", contentType: "application/pdf", status: "ok", size: 120344, tags: ["待读"], collectionIds: [3], createdAt: t("2026-11-06"), deletedAt: null },
  { id: 104, itemId: 6, kind: "stored", title: "wealth-of-nations.epub", originalName: "wealth-of-nations.epub", contentType: "application/epub+zip", status: "ok", size: 61234, tags: [], collectionIds: [], createdAt: t("2026-11-13"), deletedAt: null },
  { id: 105, itemId: 7, kind: "stored", title: "国富论-合成.epub", originalName: "国富论-合成.epub", contentType: "application/epub+zip", status: "ok", size: 12034, tags: [], collectionIds: [], createdAt: t("2026-11-13"), deletedAt: null },
];
const notes: MNote[] = [
  { id: 201, itemId: 1, title: "读书笔记", text: "读书笔记\n内部效能感与外部效能感的区别……\n第二段。", tags: ["笔记"], collectionIds: [], imageCount: 0, createdAt: t("2026-11-01"), updatedAt: t("2026-11-01"), deletedAt: null },
  { id: 202, itemId: null, title: "独立笔记：开题思路", text: "独立笔记：开题思路\n先读综述，再定变量。", tags: [], collectionIds: [1], imageCount: 1, createdAt: t("2026-11-07"), updatedAt: t("2026-11-07"), deletedAt: null },
];
const colls: MColl[] = [
  { id: 1, parentId: null, name: "毕业论文", createdAt: t("2026-10-01"), deletedAt: null },
  { id: 2, parentId: 1, name: "文献综述", createdAt: t("2026-10-01"), deletedAt: null },
  { id: 4, parentId: 1, name: "理论框架", createdAt: t("2026-10-01"), deletedAt: null },
  { id: 3, parentId: null, name: "方法论", createdAt: t("2026-10-01"), deletedAt: null },
  { id: 9, parentId: null, name: "已删除的集合", createdAt: t("2026-10-01"), deletedAt: t("2026-11-05") },
];
const dismissed = new Set<string>();

// 量大库用：?mock&items=20000 再合成这么多条（默认不加）。每 40 条带一份 PDF 和摘要（搜「合成摘要」出命中 PDF 的行），其中每 10 份文件缺失
{
  const n = Math.min(200_000, Math.max(0, Number(new URLSearchParams(location.search).get("items")) || 0));
  const types = ["journalArticle", "book", "bookSection", "thesis", "report", "conferencePaper", "webpage"];
  const fam = ["陈", "林", "周", "Smith", "Garcia", "Müller", "Tanaka", "Okafor"];
  const base = Date.parse("2020-01-01T00:00:00Z");
  for (let k = 0; k < n; k++) {
    const id = 100_000 + k;
    const at = new Date(base + k * 60_000).toISOString();
    const pdf = k % 40 === 0;
    items.push({
      id, uid: `B${k}`, itemType: types[k % types.length],
      fields: { title: k % 2 ? `合成文献 ${k}：制度变迁与地方治理` : `Synthetic study ${k} on survey measurement`, date: String(1950 + (k % 75)), ...(pdf ? { abstractNote: `合成摘要 ${k}：用来测命中 PDF 的行。` } : {}) },
      creators: [k % 3 ? single(`${fam[k % fam.length]}${k % 100}`) : person(fam[k % fam.length], `A${k % 50}`), ...(k % 5 ? [] : [single("合作者")])],
      tags: k % 13 ? [] : ["大库"], collectionIds: k % 7 ? [] : [1], source: "manual", createdAt: at, updatedAt: at, deletedAt: null,
    });
    if (pdf) atts.push({ id: 500_000 + k, itemId: id, kind: "stored", title: "Full Text PDF", originalName: `big-${k}.pdf`, contentType: "application/pdf", status: (k / 40) % 10 ? "ok" : "missing", size: 100_000, tags: [], collectionIds: [], createdAt: at, deletedAt: null });
  }
}

// ---- 阅读：合成 PDF 与标注 ----
/** 1.2.0 第 7 期：后台读字读到哪（模拟：第一份读完、别的在读） */
function mockPdfText(a: MAtt): PdfText | null {
  if (!readable(a)) return null;
  return a.id % 2 ? { status: "done", done: 12, pages: 12 } : { status: "reading", done: 3, pages: 9 };
}

const readable = (a: MAtt) => a.status === "ok" && a.contentType === "application/pdf";
const annCount = (id: number) => anns.filter((x) => x.attachmentId === id && !x.deletedAt).length;
type MAnn = Annotation & { attachmentId: number; deletedAt: string | null };
const ann = (id: number, attachmentId: number, kind: string, pageIndex: number, rects: number[][], text: string | null, color: string, extra: Partial<MAnn> = {}): MAnn => ({
  id, uid: `AN${id}`, attachmentId, kind, pageIndex, pageLabel: pageIndex === 0 ? "i" : String(pageIndex), position: { pageIndex, rects }, sortKey: `${String(pageIndex).padStart(5, "0")}|000000|${String(Math.floor(792 - Math.max(...rects.map((r) => r[3])))).padStart(5, "0")}`,
  text, comment: null, color, tags: [], authorName: null, isExternal: false, editable: true, createdAt: t("2026-11-02"), updatedAt: t("2026-11-02"), deletedAt: null, ...extra,
});
// 103（独立报告）带两条「从 Zotero 导入」的标注：一条 PDF 自带（只读）、一条便签
const anns: MAnn[] = [
  ann(301, 103, "highlight", 1, [[72, 661, 519, 673]], "Political efficacy is the feeling that individual political action does have an impact.", "#5fb236", { tags: ["定义"], comment: "经典定义，综述里引用", isExternal: true, editable: false, authorName: "示例作者" }),
  ann(302, 103, "note", 2, [[480, 700, 502, 722]], null, "#ffd400", { comment: "这一页的测量量表可以借用" }),
];
const readerStates = new Map<number, ReadingState>();
const signatures: SavedSignature[] = [];
const samplePdfUrls = new Map<number, string>();

/** 浏览器预览用的合成 PDF：三页英文段落（Helvetica，可选字），页码标签 i、1、2，第一页有一个外部链接，第三页一个能填的文本框（1.2.0 第 5 期）。 */
function samplePdf(title: string): Uint8Array<ArrayBuffer> {
  const para = [
    "Political efficacy is the feeling that individual political action does have an impact.",
    "Scholars distinguish internal efficacy, the belief that one can understand politics,",
    "from external efficacy, the belief that the government responds to citizens.",
    "This synthetic page exists only so the reader can be tried in the browser preview.",
    "Select a sentence, pick a colour, and the highlight appears in the sidebar list.",
  ];
  const esc = (x: string) => x.replace(/[\\()]/g, (m) => "\\" + m);
  const objs: string[] = [];
  const pageIds: number[] = [];
  const pageCount = 3;
  const fieldId = 4;
  let next = 5;
  const pageObjs: [number, string][] = [];
  for (let p = 0; p < pageCount; p++) {
    const pid = next++;
    const cid = next++;
    pageIds.push(pid);
    const lines = [p === 0 ? title : `Section ${p}`, "", ...para, "", ...para.slice().reverse()];
    const body = `BT /F1 ${p === 0 ? 16 : 14} Tf 72 720 Td (${esc(lines[0])}) Tj /F1 11 Tf 0 -26 Td 15 TL ${lines.slice(1).map((l) => `(${esc(l)}) '`).join(" ")} ET` +
      (p === 0 ? " BT /F1 11 Tf 72 104 Td (https://example.org/) Tj ET" : "") +
      (p === 2 ? " BT /F1 11 Tf 72 152 Td (Name for the form test:) Tj ET" : "");
    const annots =
      p === 0 ? " /Annots [<< /Type /Annot /Subtype /Link /Rect [70 100 190 116] /Border [0 0 0] /A << /S /URI /URI (https://example.org/) >> >>]" : p === 2 ? ` /Annots [${fieldId} 0 R]` : "";
    pageObjs.push([pid, `<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R >> >> /Contents ${cid} 0 R${annots} >>`]);
    pageObjs.push([cid, `<< /Length ${body.length} >>\nstream\n${body}\nendstream`]);
  }
  objs[1] = `<< /Type /Catalog /Pages 2 0 R /PageLabels << /Nums [0 << /S /r >> 1 << /S /D >>] >> /AcroForm << /Fields [${fieldId} 0 R] /NeedAppearances true /DA (/F1 12 Tf 0 g) /DR << /Font << /F1 3 0 R >> >> >> >>`;
  objs[fieldId] = `<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /Rect [72 116 300 142] /F 4 /DA (/F1 12 Tf 0 g) /MK << /BC [0.6 0.6 0.6] >> /P ${pageIds[2]} 0 R >>`;
  objs[2] = `<< /Type /Pages /Kids [${pageIds.map((i) => `${i} 0 R`).join(" ")}] /Count ${pageCount} >>`;
  objs[3] = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>";
  for (const [id, o] of pageObjs) objs[id] = o;
  let out = "%PDF-1.4\n";
  const offsets: number[] = [];
  for (let i = 1; i < objs.length; i++) {
    offsets[i] = out.length;
    out += `${i} 0 obj\n${objs[i]}\nendobj\n`;
  }
  const xref = out.length;
  out += `xref\n0 ${objs.length}\n0000000000 65535 f \n${offsets.slice(1).map((o) => `${String(o).padStart(10, "0")} 00000 n \n`).join("")}`;
  out += `trailer\n<< /Size ${objs.length} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`;
  return new TextEncoder().encode(out);
}
const tagIds = new Map<string, number>();
const tagId = (name: string) => {
  if (!tagIds.has(name)) tagIds.set(name, tagIds.size + 1);
  return tagIds.get(name)!;
};
const backups: BackupInfo[] = [{ fileName: "library-20261108-090000-daily.db", label: "daily", createdAt: "2026-11-08 09:00:00", size: 286720 }];
const info: AppInfo = { appVersion: "0.3.0", isDev: true, dataDir: "/Users/mock/Documents/Sandbox/Pith Dev", studioDir: "/Users/mock/Documents/Sandbox/Pith Dev/Studio", schemaVersion: 7, latestSchema: 7, startupError: null };

// ---- 联网补全（模拟：不联网，按条目编一份「查到的记录」；规则的来源是 Rust） ----
const mSettings: MetadataSettings = { enabled: null, auto: true, email: null };
const lookups = new Map<number, LookupView>(); // 每条文献最近一次
let lookupSeq = 5000;
const progress: LookupProgress = { running: false, run: 0, total: 0, done: 0, filledItems: 0, filledFields: 0, conflictItems: 0, notFound: 0, failed: 0, skipped: 0, stopped: null, finishedAt: null };
let lookupQueue: [number, string][] = [];
let lookupCancel = false;
const identifierOf = (i: MItem) => (i.fields.DOI ? `doi:${i.fields.DOI.toLowerCase()}` : i.fields.ISBN ? `isbn:${i.fields.ISBN.replace(/-/g, "")}` : null);
const reviewIds = () => [...lookups.values()].filter((l) => l.changes.some((c) => c.state === "pending")).map((l) => l.itemId);
const CONFLICT = ["title", "date", "publicationTitle", "bookTitle", "volume", "issue", "pages", "publisher"];
function fakeFound(i: MItem): { source: string; fields: Record<string, string> } | null {
  if (i.fields.DOI?.includes("missing")) return null;
  if (i.fields.DOI) return { source: "crossref", fields: { title: i.fields.title ?? "Synthetic found title", date: i.fields.date ?? "2021-03", publicationTitle: i.fields.publicationTitle ?? "示例社会科学学报", volume: "36", issue: "3", pages: "45-70", ISSN: "0000-0001" } };
  if (i.fields.ISBN) return { source: "openlibrary", fields: { title: i.fields.title ?? "Found book", publisher: "Synthetic Academic Press", place: "London", date: i.fields.date ?? "2015", numPages: "320" } };
  return null;
}
function mockLookup(i: MItem, trigger: string): "skipped" | "found" | "not_found" {
  const key = identifierOf(i);
  if (!key || i.deletedAt) return "skipped";
  if (trigger === "import" && lookups.get(i.id)?.identifier === key) return "skipped";
  const f = fakeFound(i);
  const base = { id: lookupSeq++, itemId: i.id, identifier: key, trigger, createdAt: now(), updatedAt: now() };
  if (!f) {
    lookups.set(i.id, { ...base, status: "not_found", source: null, message: "doi.org 上没有这个 DOI（可能写错了）", changes: [] });
    return "not_found";
  }
  const changes: LookupChange[] = [];
  for (const [k, v] of Object.entries(f.fields)) {
    const cur = i.fields[k];
    if (!cur) {
      changes.push({ field: k, current: null, found: v, kind: "fill", state: "applied" });
      i.fields[k] = v;
    } else if (CONFLICT.includes(k) && norm(cur) !== norm(v) && !(k === "date" && cur.slice(0, 4) === v.slice(0, 4))) {
      changes.push({ field: k, current: cur, found: v, kind: "conflict", state: "pending" });
    }
  }
  lookups.set(i.id, { ...base, status: "found", source: f.source, message: null, changes });
  return "found";
}
function startLookups(ids: number[], trigger: string) {
  const fresh = !progress.running;
  for (const id of ids) if (!lookupQueue.some(([x]) => x === id)) lookupQueue.push([id, trigger]);
  if (!fresh) {
    progress.total = progress.done + lookupQueue.length;
    return;
  }
  Object.assign(progress, { running: true, run: progress.run + 1, total: lookupQueue.length, done: 0, filledItems: 0, filledFields: 0, conflictItems: 0, notFound: 0, failed: 0, skipped: 0, stopped: null, finishedAt: null });
  lookupCancel = false;
  const tick = setInterval(() => {
    const job = lookupQueue.shift();
    if (lookupCancel || !job) {
      if (lookupCancel) {
        progress.stopped = "已停止";
        progress.total = progress.done;
        lookupQueue = [];
      }
      Object.assign(progress, { running: false, finishedAt: now() });
      clearInterval(tick);
      return;
    }
    const i = items.find((x) => x.id === job[0]);
    const r = i ? mockLookup(i, job[1]) : "skipped";
    progress.done++;
    if (r === "skipped") progress.skipped++;
    if (r === "not_found") progress.notFound++;
    if (r === "found" && i) {
      const ch = lookups.get(i.id)!.changes;
      const filled = ch.filter((c) => c.state === "applied").length;
      progress.filledFields += filled;
      progress.filledItems += filled ? 1 : 0;
      progress.conflictItems += ch.some((c) => c.state === "pending") ? 1 : 0;
    }
  }, 700);
}
const requireEnabled = () => {
  if (mSettings.enabled === false) fail("联网补全已关闭，可以在「设置」里打开");
  if (mSettings.enabled === null) fail("还没有打开联网补全：第一次使用前请先确认联网范围");
};
const withIdentifier = () => items.filter((i) => !i.deletedAt && identifierOf(i)).map((i) => i.id);
function findLookup(id: unknown): LookupView {
  return [...lookups.values()].find((l) => l.id === id) ?? fail("找不到这次联网补全的记录");
}

const CONTAINER: Record<string, string> = { journalArticle: "publicationTitle", bookSection: "bookTitle", conferencePaper: "proceedingsTitle", webpage: "websiteTitle" };
const containerField = (i: MItem) => ["publicationTitle", "bookTitle", "proceedingsTitle", "websiteTitle"].find((f) => i.fields[f]) ?? CONTAINER[i.itemType] ?? null;
const year = (i: MItem) => Number(/\d{4}/.exec(i.fields.date ?? "")?.[0]) || null;
const norm = (s: string) => s.toLowerCase().replace(/[\p{P}\s]+/gu, "");
const live = (c: MColl): boolean => !c.deletedAt && (c.parentId === null || live(colls.find((p) => p.id === c.parentId)!));
const liveColls = () => colls.filter(live);
const named = (ids: number[]) => liveColls().filter((c) => ids.includes(c.id)).map((c) => ({ id: c.id, name: c.name }));
const fail = (msg: string): never => {
  throw msg;
};
// 按 id 找：记下标（items 只往后加，撤销时整份换掉，对不上就重建）；大库（?items=）下不用一条条扫
let itemAt = new Map<unknown, number>();
const findItem = (id: unknown): MItem => {
  let k = itemAt.get(id);
  if (k === undefined || items[k]?.id !== id) {
    itemAt = new Map(items.map((x, i) => [x.id, i]));
    k = itemAt.get(id);
  }
  return (k !== undefined ? items[k] : undefined) ?? fail("找不到这条文献，可能已被删除");
};

function dupGroups(): { ids: number[]; reason: string }[] {
  const alive = items.filter((i) => !i.deletedAt);
  const groups: { ids: number[]; reason: string }[] = [];
  const used = new Set<number>();
  // 先按 DOI、题名 + 年份分桶，只在同桶里比（结果和两两比一样；大库下不卡）
  const doiKey = (i: MItem) => (i.fields.DOI ? `d:${i.fields.DOI.toLowerCase()}` : null);
  const tyKey = (i: MItem) => `t:${norm(i.fields.title ?? "")}|${year(i)}`;
  const bucket = new Map<string, MItem[]>();
  for (const i of alive) for (const k of [doiKey(i), tyKey(i)]) if (k) bucket.set(k, [...(bucket.get(k) ?? []), i]);
  const order = new Map(alive.map((x, n) => [x, n]));
  for (const a of alive) {
    if (used.has(a.id)) continue;
    const near = [...new Set([...(bucket.get(doiKey(a) ?? "") ?? []), ...(bucket.get(tyKey(a)) ?? [])])].sort((x, y) => order.get(x)! - order.get(y)!);
    const g = near.filter((b) => b.id !== a.id && !dismissed.has([a.id, b.id].sort().join("-")) && ((a.fields.DOI && a.fields.DOI.toLowerCase() === b.fields.DOI?.toLowerCase()) || (norm(a.fields.title ?? "") === norm(b.fields.title ?? "") && year(a) === year(b))));
    if (g.length) {
      const ids = [a.id, ...g.map((b) => b.id)];
      ids.forEach((i) => used.add(i));
      groups.push({ ids, reason: g.some((b) => b.fields.DOI && b.fields.DOI.toLowerCase() === a.fields.DOI?.toLowerCase()) ? "DOI 相同" : "标题与年份相同" });
    }
  }
  return groups;
}

const itemRow = (i: MItem): ListRow => {
  const kids = atts.filter((a) => a.itemId === i.id && !a.deletedAt);
  return {
    kind: "item", id: i.id, uid: i.uid, itemType: i.itemType, title: i.fields.title ?? null, firstCreator: i.creators[0]?.name ?? null, creatorCount: i.creators.length,
    year: year(i), containerTitle: i.fields[containerField(i) ?? ""] ?? null, createdAt: i.createdAt, deletedAt: i.deletedAt,
    attachments: kids.length, notes: notes.filter((n) => n.itemId === i.id && !n.deletedAt).length, missingFiles: kids.filter((a) => a.status === "missing").length,
  };
};
const blankRow = { firstCreator: null, creatorCount: 0, year: null, containerTitle: null, attachments: 0, notes: 0, missingFiles: 0 };

function list(q: ListQuery): ListRow[] {
  const s = q.scope;
  const inColl = (ids: number[]) => {
    if (s.kind !== "collection") return true;
    const want = new Set([s.id]);
    if (s.includeChildren) for (let grew = true; grew; ) { grew = false; for (const c of liveColls()) if (c.parentId !== null && want.has(c.parentId) && !want.has(c.id)) { want.add(c.id); grew = true; } }
    return ids.some((x) => want.has(x));
  };
  const unfiled = (ids: number[]) => s.kind !== "unfiled" || named(ids).length === 0;
  const groups = dupGroups();
  const groupOf = (id: number) => groups.findIndex((g) => g.ids.includes(id));
  const trash = s.kind === "trash";
  let rows: ListRow[] = items
    .filter((i) => (trash ? i.deletedAt : !i.deletedAt) && inColl(i.collectionIds) && unfiled(i.collectionIds))
    .filter((i) => s.kind !== "missing" || itemRow(i).missingFiles > 0)
    .filter((i) => s.kind !== "duplicates" || groupOf(i.id) >= 0)
    .filter((i) => s.kind !== "review" || reviewIds().includes(i.id))
    .map((i) => ({ ...itemRow(i), ...(s.kind === "duplicates" ? { group: groupOf(i.id), groupReason: groups[groupOf(i.id)].reason } : {}) }));
  if (s.kind !== "duplicates" && s.kind !== "review") {
    rows.push(...atts.filter((a) => (trash ? a.deletedAt : !a.deletedAt && a.itemId === null) && inColl(a.collectionIds) && unfiled(a.collectionIds) && (s.kind !== "missing" || a.status === "missing")).map((a): ListRow => ({ ...blankRow, kind: "attachment", id: a.id, uid: `A${a.id}`, itemType: a.contentType, title: a.title, createdAt: a.createdAt, deletedAt: a.deletedAt, missingFiles: a.status === "missing" ? 1 : 0 })));
    if (s.kind !== "missing") rows.push(...notes.filter((n) => (trash ? n.deletedAt : !n.deletedAt && n.itemId === null) && inColl(n.collectionIds) && unfiled(n.collectionIds)).map((n): ListRow => ({ ...blankRow, kind: "note", id: n.id, uid: `N${n.id}`, itemType: null, title: n.title, createdAt: n.createdAt, deletedAt: n.deletedAt })));
  }
  if (trash) rows.push(...colls.filter((c) => c.deletedAt).map((c): ListRow => ({ ...blankRow, kind: "collection", id: c.id, uid: `C${c.id}`, itemType: null, title: c.name, createdAt: c.createdAt, deletedAt: c.deletedAt })));
  if (q.itemType) rows = rows.filter((r) => (q.itemType === "attachment" || q.itemType === "note" ? r.kind === q.itemType : r.kind === "item" && r.itemType === q.itemType));
  if (q.tags?.length) rows = rows.filter((r) => { const tg = r.kind === "item" ? findItem(r.id).tags : r.kind === "attachment" ? atts.find((a) => a.id === r.id)!.tags : r.kind === "note" ? notes.find((n) => n.id === r.id)!.tags : []; return q.tags!.every((x) => tg.includes(x)); });
  const needle = (q.q ?? "").trim().toLowerCase();
  // 1.2.0：模拟的「PDF 里的字」——能读的 PDF 第 3 页（印刷页 47）是这条文献的摘要
  const pdfHits = new Map<number, PdfHit>();
  const pdfHit = (r: ListRow): PdfHit | null => {
    if (r.kind !== "item") return null;
    const i = findItem(r.id);
    const a = atts.find((x) => x.itemId === i.id && !x.deletedAt && readable(x));
    const text = i.fields.abstractNote ?? "";
    const words = needle.split(/\s+/);
    if (!a || !text || !words.every((w) => text.toLowerCase().includes(w))) return null;
    const at = text.toLowerCase().indexOf(words[0]);
    const snippet = `${at > 40 ? "…" : ""}${text.slice(Math.max(0, at - 40), at + words[0].length + 40)}${at + words[0].length + 40 < text.length ? "…" : ""}`;
    return { attachmentId: a.id, page: 3, label: "47", snippet, pages: 2 };
  };
  if (needle) rows = rows.filter((r) => {
    const hay = r.kind === "item" ? (() => { const i = findItem(r.id); return [Object.values(i.fields).join(" "), i.creators.map((c) => c.name).join(" "), i.tags.join(" "), notes.filter((n) => n.itemId === i.id).map((n) => n.text).join(" ")].join(" "); })() : r.kind === "note" ? notes.find((n) => n.id === r.id)!.text : (r.title ?? "");
    const hit = pdfHit(r);
    if (hit) pdfHits.set(r.id, hit);
    return !!hit || needle.split(/\s+/).every((w) => hay.toLowerCase().includes(w));
  });
  rows = rows.map((r) => (pdfHits.has(r.id) && r.kind === "item" ? { ...r, pdfHit: pdfHits.get(r.id) } : r));
  const key = q.sort ?? (needle ? "relevance" : "added");
  const desc = q.sort ? !!q.desc : key === "added";
  const val = (r: ListRow): string | number | null => ({ title: r.title?.toLowerCase() ?? null, creator: r.firstCreator?.toLowerCase() ?? null, year: r.year, type: r.itemType, relevance: 0, added: trash ? r.deletedAt : r.createdAt } as Record<string, string | number | null>)[key] ?? null;
  return rows.sort((a, b) => {
    if (s.kind === "duplicates") return (a.group ?? 0) - (b.group ?? 0);
    const [x, y] = [val(a), val(b)];
    if (x === null || y === null) return x === y ? 0 : x === null ? 1 : -1;
    return (x < y ? -1 : x > y ? 1 : 0) * (desc ? -1 : 1);
  });
}

function itemDetail(i: MItem): ItemDetail {
  const cf = containerField(i);
  const shown = ["title", "date", cf, "DOI", "ISBN", "language", "abstractNote", "extra"];
  return {
    id: i.id, uid: i.uid, itemType: i.itemType, title: i.fields.title ?? null, creators: i.creators, date: i.fields.date ?? null, year: year(i),
    containerTitle: cf ? (i.fields[cf] ?? null) : null, containerField: cf, doi: i.fields.DOI ?? null, isbn: i.fields.ISBN ?? null, language: i.fields.language ?? null,
    abstract: i.fields.abstractNote ?? null, extra: i.fields.extra ?? null,
    otherFields: Object.entries(i.fields).filter(([k]) => !shown.includes(k)).map(([name, value]) => ({ name, value })).sort((a, b) => a.name.localeCompare(b.name)),
    tags: [...i.tags].sort(), collections: named(i.collectionIds),
    attachments: atts.filter((a) => a.itemId === i.id && !a.deletedAt).map((a) => ({ id: a.id, title: a.title, kind: a.kind, contentType: a.contentType, status: a.status, size: a.size, url: null, readable: readable(a), annotationCount: annCount(a.id), pdfText: mockPdfText(a) })),
    notes: notes.filter((n) => n.itemId === i.id && !n.deletedAt).map((n) => ({ id: n.id, title: n.title, preview: n.text.split("\n").slice(1).join(" ") })),
    source: i.source, createdAt: i.createdAt, updatedAt: i.updatedAt, deletedAt: i.deletedAt,
  };
}

const toCreator = (c: CreatorInput): Creator | null => {
  const lit = c.literal?.trim();
  if (lit) return single(lit, c.role);
  const [f, g] = [c.family?.trim() ?? "", c.given?.trim() ?? ""];
  return f || g ? { role: c.role, name: `${f} ${g}`.trim(), family: f || null, given: g || null, literal: null } : null;
};

function applyPatch(i: MItem, p: ItemPatch) {
  if (p.itemType && p.itemType !== i.itemType) {
    const old = containerField(i);
    const next = CONTAINER[p.itemType];
    if (old && next && old !== next && i.fields[old] && !i.fields[next]) {
      i.fields[next] = i.fields[old];
      delete i.fields[old];
    }
    i.itemType = p.itemType;
  }
  for (const [k0, v] of Object.entries(p.fields ?? {})) {
    const k = k0 === "container" ? (containerField(i) ?? fail("这种类型没有「期刊 / 书名」")) : k0;
    if (v.trim()) i.fields[k] = v.trim();
    else delete i.fields[k];
  }
  if (p.creators) i.creators = p.creators.map(toCreator).filter((c): c is Creator => c !== null);
  i.updatedAt = now();
}

type Tagged = { tags: string[] };
const tagHolder = (tg: Target): Tagged =>
  tg.kind === "item" ? findItem(tg.id) : tg.kind === "attachment" ? atts.find((a) => a.id === tg.id)! : tg.kind === "note" ? notes.find((n) => n.id === tg.id)! : fail("集合不能加标签");
const rowOf = (tg: Target): { deletedAt: string | null; collectionIds?: number[]; itemId?: number | null } =>
  tg.kind === "item" ? findItem(tg.id) : tg.kind === "attachment" ? atts.find((a) => a.id === tg.id)! : tg.kind === "note" ? notes.find((n) => n.id === tg.id)! : colls.find((c) => c.id === tg.id)!;
const allTagged = (): Tagged[] => [...items, ...atts, ...notes];

const checks = (labels: [string, number][]) => labels.map(([label, n], i) => ({ category: `c${i}`, label, source: n, stored: n, ok: true }));
const runs: RunDetail[] = [];
let nextRun = 1;
const zoteroPreview = (dir: string, baseDir: string | null): ZoteroPreview => ({
  dir, clientVersion: "9.0.3", userdataVersion: 125, versionTested: true, items: 21, attachments: 13, notes: 4, annotations: 4, collections: 8, tags: 9,
  trashItems: 3, trashCollections: 1, groupLibraries: 1, files: baseDir ? 10 : 9, bytes: 6_400_000,
  missingFiles: [
    { key: "ATT00008", title: "Full Text PDF", parentTitle: "Measuring External Efficacy", reason: "Zotero 的 storage 里没有这个文件（可能只在 Zotero 云端，需要先在 Zotero 里下载）", inTrash: false },
    ...(baseDir ? [] : [{ key: "ATT00007", title: null, parentTitle: "Efficacy Online", reason: "使用相对路径，需要提供 Zotero 的「链接附件根目录」", inTrash: false }]),
  ],
  baseRelative: 1, alreadyImported: runs.some((r) => r.source === "zotero") ? 21 : 0, zoteroRunning: false,
  warnings: ["有 1 个群组库：其中的条目会并入本库（Pith 没有群组）。"],
  blocked: runs.some((r) => r.source === "zotero") ? "这个 Zotero 库已经导入过（21 条记录已在库里）。要重新导入，请先恢复导入前的备份。" : null,
});
const filePreview = (path: string): FilePreview => ({
  path, fileName: path.split("/").pop() ?? path, format: path.endsWith(".ris") ? "ris" : path.endsWith(".json") ? "csl-json" : "bibtex",
  records: 3, byType: [{ itemType: "journalArticle", count: 2 }, { itemType: "book", count: 1 }],
  duplicates: [{ index: 3, title: "示例：公民政治效能感的测量与比较", reason: "DOI 相同（10.0000/example.2021.001）" }],
  samples: ["A Synthetic Panel Study", "国民财富的性质和原因的研究", "示例：公民政治效能感的测量与比较"], notes: 1,
  warnings: ["第 2 条「国民财富的性质和原因的研究」：作者列表里的 others 已忽略"],
});
function finishRun(source: string, path: string, added: number, extra: Partial<RunDetail["stats"]> = {}): RunDetail {
  const fresh: number[] = [];
  for (let k = 0; k < added; k++) fresh.push(nextId), items.push({ id: nextId++, uid: `M${nextId}`, itemType: "journalArticle", fields: { title: `导入的示例文献 ${nextId}`, date: "2019", publicationTitle: "Journal of Synthetic Politics", DOI: `10.5555/mock.${nextId}` }, creators: [person("Smith", "Alice")], tags: [], collectionIds: [], source, createdAt: now(), updatedAt: now(), deletedAt: null });
  const run: RunDetail = {
    id: nextRun++, source, sourcePath: path, backupFile: "library-20261108-101500-before-import.db", startedAt: now(), finishedAt: now(),
    stats: { items: added, attachments: 0, notes: 0, annotations: 0, collections: 0, newTags: 0, filesCopied: 0, filesReused: 0, bytesCopied: 0, missingFiles: 0, skippedAttachments: 0, trash: 0, skipped: 0, ...extra },
    report: {
      checks: checks(source === "zotero" ? [["条目（全部类型）", 42], ["字段值", 318], ["作者 / 编者", 61], ["附件文件", 11], ["笔记", 4]] : [["文献条目", added], ["字段值", added * 6], ["作者 / 编者", added * 2]]),
      sourceChecks: source === "zotero" ? checks([["条目（全部类型）", 42], ["字段值", 318], ["附件记录", 13]]) : [],
      missingFiles: source === "zotero" ? zoteroPreview(path, null).missingFiles : [], fileWarnings: [],
      notMigrated: source === "zotero" ? [{ label: "Zotero 全文索引（可从 PDF 重建）", count: 2 }] : [],
      skipped: extra.skipped ? ["第 3 条「示例：公民政治效能感的测量与比较」可能重复（DOI 相同），没有导入"] : [], warnings: [],
    },
  };
  runs.unshift(run);
  // 打开了自动补全：这次导入的排进队列（与 Rust 一致）
  if (mSettings.enabled && mSettings.auto) startLookups(fresh, "import");
  return run;
}

// ---- 备份与整库导出（模拟：不真的换库，只返回结果） ----
const pad = (n: number) => String(n).padStart(2, "0");
const stampOf = (d: Date) => `${d.getFullYear()}${pad(d.getMonth() + 1)}${pad(d.getDate())}-${pad(d.getHours())}${pad(d.getMinutes())}${pad(d.getSeconds())}`;
function addBackup(label: string): BackupInfo {
  const stamp = stampOf(new Date());
  const b: BackupInfo = { fileName: `library-${stamp}-${label}.db`, label, createdAt: `${stamp.slice(0, 4)}-${stamp.slice(4, 6)}-${stamp.slice(6, 8)} ${stamp.slice(9, 11)}:${stamp.slice(11, 13)}:${stamp.slice(13, 15)}`, size: 286720 };
  backups.unshift(b);
  return b;
}
const counts = (): LibraryCounts => ({
  items: items.length,
  attachments: atts.length,
  notes: notes.length,
  annotations: anns.length,
  collections: colls.length,
  tags: new Set([...items, ...atts, ...notes].flatMap((r) => r.tags)).size,
  files: atts.filter((a) => a.status === "ok").length,
  bytes: atts.reduce((n, a) => n + (a.size ?? 0), 0),
});
const tableChecks = (): Check[] =>
  (
    [
      ["items", "文献", items.length],
      ["item_fields", "文献字段", items.reduce((n, i) => n + Object.keys(i.fields).length, 0)],
      ["creators", "作者", items.reduce((n, i) => n + i.creators.length, 0)],
      ["collections", "集合", colls.length],
      ["attachments", "附件", atts.length],
      ["notes", "笔记", notes.length],
      ["annotations", "标注", anns.length],
      ["settings", "设置", 3],
    ] as const
  ).map(([category, label, n]) => ({ category, label, source: n, stored: n, ok: true }));

let autostart = false;

const mcpRemote: McpRemoteView = {
  on: true, host: "mcp-pith.elenskye.com", url: "https://mcp-pith.elenskye.com/mcp",
  state: "on", error: null, pair: null,
  grants: [{ id: "mock-claude", name: "Claude", family: "claude", used: Math.floor(Date.now() / 1000) }],
};
let mcpAsk: McpRemoteAsk | null = null;
let mcpAskUntil = 0;

const engineCallers: EngineToolsMatrix["callers"] = [
  { id: "pith", name: "Pith", kind: "app" },
  { id: "pomelo", name: "Pomelo", kind: "app" },
  ...pithToolFamilies.filter(({ slug }) => slug !== "pith").map(({ slug, label }) => ({ id: slug, name: label, kind: "agent" as const })),
];
const engineGroups: EngineToolsMatrix["groups"] = ([
  ["pdf", "PDF", [
    ["pdf_read", "读 PDF", 52], ["pdf_find", "找 PDF 里的字", 17],
    ["pdf_split", "拆分 PDF", 3], ["pdf_mathpix", "用 Mathpix 识别 PDF", 2],
  ]],
  ["txt", "文件", [["txt_read", "读文字文件", 36], ["txt_find", "找文字", 8], ["txt_edit", "改文字文件", 4]]],
  ["word", "Word", [["word_read", "读 Word", 12], ["word_edit", "改 Word", 1]]],
  ["excel", "表格", [["excel_read", "读表格", 9], ["excel_edit", "改表格", 0]]],
  ["ppt", "PPT", [["ppt_read", "读文稿", 3], ["ppt_pages", "看页图", 1], ["ppt_create", "建文稿", 0], ["ppt_readback", "读回站主改过的文稿", 0]]],
  ["image", "图片", [["image_info", "读图片信息", 7], ["image_crop", "查看图片局部", 3], ["image_ocr", "识别图片文字", 5], ["image_find", "在图片里找字", 1], ["image_prep", "整理图片", 2], ["image_render_svg", "渲染 SVG", 0]]],
  ["audio", "音频", [["audio_info", "读录音信息", 4], ["audio_read", "读录音逐字稿", 6], ["audio_find", "在录音逐字稿里找字", 2], ["audio_transcribe", "本机转写录音", 3], ["audio_transcribe_cloud", "云端转写录音", 1], ["audio_prep", "裁切和转换录音", 0]]],
  ["web", "联网", [["web_search", "搜网页", 6], ["web_papers", "搜论文", 2], ["web_extract", "读网页", 24], ["web_fetch", "取网页", 11], ["web_find", "在网页找字", 3], ["web_paper", "取论文信息", 0], ["web_citations", "查引用关系", 0], ["web_paper_pdf", "取论文全文", 0], ["web_crawl", "爬网站", 0], ["web_map", "列网址", 0], ["web_tavily", "Tavily 搜索", 0]]],
] as const).map<EngineToolsMatrix["groups"][number]>(([engine, title, tools]) => ({
  engine, title,
  tools: tools.map(([name, title, calls]) => {
    const owned = ["web_fetch", "web_find", "web_search", "web_papers", "web_paper", "web_citations", "web_paper_pdf", "web_crawl", "web_map"].includes(name);
    const paid = name === "pdf_mathpix" || name === "audio_transcribe_cloud" || name === "web_tavily" || (owned && name !== "web_fetch" && name !== "web_find");
    return {
      name, title, paid,
      cells: engineCallers.map(({ id }, i) => {
        const lock: "pith" | "paid" | null = id === "pith" && owned
          ? "pith"
          : id !== "pomelo" && paid && (id !== "pith" || name === "web_tavily") ? "paid" : null;
        const locked = lock !== null;
        const on = !locked && (id === "pith" ? engine !== "web" : name !== "pdf_mathpix");
        return { caller: id, on, locked, lock, calls: Math.floor(calls / (i + 1)) };
      }),
    };
  }),
}));
const engineToolsMatrix = (): EngineToolsMatrix => ({
  callers: engineCallers,
  groups: structuredClone(engineGroups),
  services: [
    { title: "Mathpix", engine: "pdf", service: "mathpix", spent: 0.38, limit: 20 },
    { title: "阿里云百炼", engine: "audio", service: "bailian", spent: 0.04, limit: 20 },
    { title: "OpenAI", engine: "audio", service: "openai", spent: 0, limit: 20 },
    { title: "百度千帆", engine: "web", service: "qianfan", spent: 0.12, limit: 20 },
  ],
  warning: null, problem: null,
});

const studioHits: StudioHit[] = [
  ...["搬家清单", "首页怎么排"].map((title): StudioHit => ({ kind: "form", key: `Notes/${title}.md`, path: `Notes/${title}.md`, tool: "pith_read", title, snippet: title })),
  { kind: "note", key: "Notes/三十四个女生报好进的就打平.md", path: "Notes/三十四个女生报好进的就打平.md", tool: "pith_read", title: "三十四个女生报好进的就打平", snippet: "三十四个女生报好进的就打平" },
  { kind: "deck", key: "Decks/研究汇报", path: "Decks/研究汇报/研究汇报-v1.pptx", tool: "ppt_read", title: "研究汇报", snippet: "研究汇报" },
  { kind: "report", key: "Reports/分工与市场", path: "Reports/分工与市场/引言.md", tool: "pith_read", title: "分工与市场", snippet: "分工受市场范围限制。" },
  { kind: "note", path: "Notes/抽样误差的估计.md", key: "Notes/抽样误差的估计.md", tool: "pith_read", title: "抽样误差的估计", snippet: "抽样分布的标准差可以估计抽样误差。" },
  { kind: "chat", path: "Chats/Claude/抽样设计讨论.md", key: "Chats/Claude/抽样设计讨论.md", tool: "pith_read", title: "抽样设计讨论", snippet: "怎样比较分层抽样和简单随机抽样？" },
  { kind: "skill", path: "Skills/抽样分析/SKILL.md", key: "Skills/抽样分析/SKILL.md", tool: "pith_read", title: "抽样分析", snippet: "先核对样本覆盖率，再算置信区间。" },
  { kind: "lab", path: "WonderLab/Berkeley 1973/spec.json", key: "WonderLab/Berkeley 1973", tool: "pith_read", title: "伯克利招研究生，偏心男生吗？", snippet: "合起来女生录取得少，可是看不出哪个系偏心男生。" },
];

// 实验的快照和出处。mockLab 的样例没有出处，这里给不导出来看的那份（Runaway）添三条：PDF 的一段、笔记、不在了的
type MockSpec = { title: string; kind: string; params: { id: string; label: string; default: number | boolean | string }[]; rounds?: { default: number }; anchor?: unknown[] };
const labAnchors = [
  { ref: "P7010", quote: "Political efficacy is the feeling that individual political action does have an impact." },
  { ref: "[[抽样误差的估计]]" },
  { attachment: 102, page: 3 },
];
function mockLabDoc(name: unknown): LabDoc {
  const doc = labHandlers.lab_read({ name });
  if (doc.title !== "调到 7 就停不下来" || !doc.spec) return doc;
  return { ...doc, spec: JSON.stringify({ ...JSON.parse(doc.spec), anchor: labAnchors }) };
}
function mockLabSpec(name: unknown): MockSpec {
  const { spec } = mockLabDoc(name);
  if (!spec) throw "这个实验没过检查，修好再来。";
  return JSON.parse(spec);
}
const labNotes: (LabSnapshot & { lab: string })[] = [
  { lab: BERKELEY, note: "n-20261220-0001", path: "Notes/三十四个女生报好进的就打平.md", claim: "三十四个女生报好进的就打平", values: { easy: 34, guess: "none" }, step: 7, round: null, created: "2026-12-20T21:10+08:00" },
];
for (const n of labNotes) addMockSnapshot(n.path, n.note, n.claim, "伯克利招研究生，偏心男生吗？", { id: n.lab, values: n.values }, mockLabName);

// 合成有团、有孤点的全图，?mock&graph=3000 可量大图。
const graphSize = Math.max(24, Math.min(20_000, Math.floor(Number(new URLSearchParams(location.search).get("graph")) || 111)));
const graphKinds: GraphKind[] = ["note", "source", "report", "chat", "map", "deck", "lab"];
const graphLabels = { note: "笔记", source: "原文", report: "报告", chat: "对话", map: "导图", deck: "演示", lab: "实验" };
let mockGraph: Graph | undefined;

function buildMockGraph(): Graph {
  const day = Date.parse("2024-01-01T00:00:00Z");
  let seed = 20261214;
  const random = () => {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    return seed / 2 ** 32;
  };
  const create = (key: string, kind: GraphKind, title: string, i: number): GraphNode => ({
    key, kind, title, edits: kind === "source" ? 0 : 1 + Math.floor(random() * 10),
    cited: 0, weight: 0, created: new Date(day + (i + random() * 12) * 86_400_000).toISOString(),
  });
  const chats = chatHandlers.chat_list({}) as ChatSummary[];
  const conversation = chatHandlers.chat_get({ uid: "c-wn" }) as Chat;
  const cite = conversation.messages.flatMap((m) => m.body.cites ?? []).find((c) => c.material);
  const notes = ["分工受市场范围限制", "别针工厂：分工让产量翻几倍", "为什么搬运工只在大城市有活干", "分工、市场和城市", "看不见的手", "四大古文明的地理条件"];
  const nodes: GraphNode[] = [
    ...notes.map((title, i) => create(`Notes/${title}.md`, "note", title, i + 8)),
    { ...create("source:mock-wn", "source", "《国富论》", 0), material: cite?.material ?? undefined, item: cite?.item ?? undefined },
    { ...create("item:mock-2", "source", "文献库条目", 3), item: 2 },
    { ...create("item:mock-3", "source", "分工与市场规模的经验检验", 5), item: 3 },
    { ...create("item:mock-4", "source", "现代产业组织引论", 7), item: 4 },
    create("Reports/分工与市场", "report", "分工与市场", 18),
    create("Maps/读《国富论》", "map", "读《国富论》", 23),
    create("Decks/研究汇报", "deck", "研究汇报", 24),
    ...chats.slice(0, 5).map((c) => ({ ...create(`chat:${c.uid}`, "chat", c.title, 20), created: c.createdAt })),
    create("WonderLab/Berkeley 1973", "lab", "伯克利招研究生，偏心男生吗？", 26),
    create("WonderLab/Repeated Prisoner", "lab", "隔壁店偷偷降价，我跟不跟？", 27),
    create(labNotes[0].path, "note", labNotes[0].claim, 28),
  ];
  for (let i = nodes.length; i < graphSize; i++) {
    const kind = random() < .55 ? "note" : graphKinds[Math.floor(random() * graphKinds.length)];
    const title = `${graphLabels[kind]} ${i + 1}`;
    const key = kind === "note" ? `Notes/${title}.md` : kind === "chat" ? `Chats/Claude/${title}.md`
      : kind === "report" ? `Reports/${title}` : kind === "map" ? `Maps/${title}` : kind === "deck" ? `Decks/${title}` : kind === "lab" ? `WonderLab/Lab ${i + 1}` : `source:mock-${i + 1}`;
    nodes.push(create(key, kind, title, i));
  }
  const edges: GraphEdge[] = [];
  const pairs = new Set<string>();
  const link = (i: number, j: number, kind?: GraphEdge["kind"]) => {
    if (i === j || pairs.has(`${i},${j}`) || pairs.has(`${j},${i}`)) return;
    if (nodes[i].kind === "source" && nodes[j].kind !== "source") [i, j] = [j, i];
    pairs.add(`${i},${j}`);
    edges.push({ from: nodes[i].key, to: nodes[j].key, kind: kind ?? (nodes[j].kind === "source" ? "cite" : "link") });
    nodes[j].cited++;
  };
  const wn = nodes.findIndex((n) => n.key === "chat:c-wn");
  if (wn >= 0) {
    link(wn, 6, "cite");
    link(wn, 0, "wrote");
  }
  link(0, 6);
  link(1, 6);
  link(2, 6);
  link(3, 0);
  const at = (key: string) => nodes.findIndex((n) => n.key === key);
  link(at("WonderLab/Berkeley 1973"), at("item:mock-3"), "cite");
  link(at(labNotes[0].path), at("WonderLab/Berkeley 1973"));
  link(8, 7, "paper");
  link(9, 8, "paper");
  const connected = nodes.length - Math.max(3, Math.round(nodes.length * .05));
  const cluster = nodes.length <= 150 ? Math.ceil(connected / 3) : 36;
  for (let i = 0; i < connected; i++) {
    const start = Math.floor(i / cluster) * cluster;
    const size = Math.min(cluster, connected - start);
    link(i, start + ((i - start + 1) % size));
    link(i, start + ((i - start + 2 + Math.floor(random() * Math.max(1, size - 2))) % size));
    if (i % 4 === 0) link(i, random() < .15 ? Math.floor(random() * connected) : start + Math.floor(random() * size));
  }
  for (const n of nodes) n.weight = n.edits + n.cited;
  return { nodes, edges };
}

function mockLocal(uid: string): LocalGraph {
  const graph = mockGraph ??= buildMockGraph();
  const chat = chatHandlers.chat_get({ uid }) as Chat;
  const center = `chat:${uid}`;
  const me = graph.nodes.find((n) => n.key === center) ?? {
    key: center, kind: "chat", title: chat.title, edits: 1, cited: 0, weight: 1, created: chat.createdAt,
  } satisfies GraphNode;
  const lit = new Set<string>();
  const sources = new Map<string, GraphNode>();
  const edges = graph.edges.filter((e) => e.from === center && e.kind !== "link");
  for (const e of edges) lit.add(e.to);
  for (const cite of chat.messages.flatMap((m) => m.body.cites ?? [])) {
    if (!cite.material) continue;
    const node = graph.nodes.find((n) => n.material === cite.material) ?? {
      key: `source:${cite.material}`, kind: "source", title: cite.src, material: cite.material,
      item: cite.item ?? undefined, edits: 0, cited: 1, weight: 1, created: chat.createdAt,
    } satisfies GraphNode;
    sources.set(node.key, node);
    if (lit.has(node.key)) continue;
    lit.add(node.key);
    edges.push({ from: center, to: node.key, kind: "cite" });
  }
  const gray = new Set<string>();
  for (const key of lit) {
    const around = graph.edges.filter((e) => e.from === key || e.to === key)
      .map((e) => e.from === key ? e.to : e.from).filter((k) => k !== center && !lit.has(k) && !gray.has(k));
    for (const k of around.slice(0, Math.min(2, 10 - gray.size))) gray.add(k);
  }
  const included = new Set([...lit, ...gray]);
  const others = new Map(graph.nodes.filter((n) => included.has(n.key)).map((n) => [n.key, n]));
  for (const node of sources.values()) others.set(node.key, node);
  edges.push(...graph.edges.filter((e) => included.has(e.from) && included.has(e.to)));
  return { center, lit: [...lit], nodes: [me, ...others.values()], edges };
}

const handlers: Record<string, (a: Args) => unknown> = {
  maps_list: () => mergeOrder([...mockMaps].map(([name, { content, modified }]) => {
    const sheets = JSON.parse(content) as XmindSheet[];
    return { name, modified, title: sheets[0].rootTopic.title, sheets: sheets.map((sheet) => sheet.title) };
  }), mockMapOrder),
  maps_order_set: ({ names }) => { mockMapOrder = [...new Set(names as string[])].filter((name) => mockMaps.has(name)); },
  map_read: ({ name }) => {
    const doc = mockMaps.get(String(name));
    if (!doc) throw "这张导图不在了。";
    return { name, content: doc.content, stamp: doc.stamp };
  },
  map_create: ({ name, content }) => createMockMap(String(name).trim(), String(content)),
  map_duplicate: ({ from, name, content }) => {
    if (!mockMaps.has(String(from))) throw "原导图不在了。";
    const doc = createMockMap(String(name).trim(), String(content));
    const prefix = `${from}/`;
    for (const [key, image] of [...mockMapImages]) {
      if (key.startsWith(prefix)) mockMapImages.set(`${doc.name}/${key.slice(prefix.length)}`, image);
    }
    return doc;
  },
  // 第一个文件两张画布，第二个读不了，其余一张
  map_import: ({ paths }) => (paths as string[]).map((file, index): ImportRow => {
    const base = file.split(/[/\\]/).at(-1)!.replace(/\.xmind$/i, "");
    if (index === 1) return { file, sheets: 0, topics: 0, images: 0, relationships: 0, summaries: 0, boundaries: 0, missing: [], error: "不是 XMind 文件。" };
    const sheets = index === 0 ? [sampleSheet, { ...newSheet("org"), title: "画布 2" }] : [sampleSheet];
    const { name } = createMockMap(base, JSON.stringify(sheets));
    mockMapImages.set(`${name}/${sampleImagePath}`, sampleImage);
    const row: ImportRow = { file, name, sheets: sheets.length, topics: 0, images: 0, relationships: sampleSheet.relationships?.length ?? 0,
      summaries: 0, boundaries: 0, missing: index === 0 ? ["主题样式"] : [] };
    const count = (topic: XmindSheet["rootTopic"]) => {
      row.topics++;
      row.images += Number(!!topic.image);
      row.summaries += topic.summaries?.length ?? 0;
      row.boundaries += topic.boundaries?.length ?? 0;
      for (const kind of ["attached", "detached", "summary"] as const) topic.children?.[kind]?.forEach(count);
    };
    sheets.forEach((sheet) => count(sheet.rootTopic));
    return row;
  }),
  map_export: (params) => { console.info("map_export", params); return null; },
  map_save: ({ name, content, base }) => {
    const doc = mockMaps.get(String(name));
    if (!doc) throw "这张导图不在了。";
    if (doc.stamp !== base) throw "导图在别处改过，已重新读。";
    if (doc.content !== content) {
      doc.content = String(content);
      doc.stamp = String(Number(doc.stamp) + 1);
      doc.modified = new Date().toISOString();
    }
    return doc.stamp;
  },
  map_rename: ({ name, to }) => {
    const doc = mockMaps.get(String(name));
    if (!doc) throw "这张导图不在了。";
    const next = String(to).trim().replace(/\p{Cc}/gu, "");
    if (!next || next.startsWith(".") || /[/\\:]/.test(next) || [...next].length > 80) throw "导图名不能用。";
    if (next === name) return next;
    if (mockMaps.has(next)) throw "已经有这个名字的导图。";
    mockMaps.delete(String(name));
    mockMaps.set(next, doc);
    mockMapOrder = mockMapOrder.map((item) => item === name ? next : item);
    for (const [key, image] of [...mockMapImages]) {
      if (key.startsWith(`${name}/`)) mockMapImages.set(`${next}${key.slice(String(name).length)}`, image);
    }
    return next;
  },
  map_delete: ({ name }) => {
    mockMaps.delete(String(name));
    mockMapOrder = mockMapOrder.filter((item) => item !== name);
  },
  map_source_candidates: () => mockMapSources.map(({ passages: _, ...source }) => source),
  map_source_search: ({ sources, query, limit = 8 }) => {
    const scope = new Set(sources as string[]);
    const text = String(query).trim().toLowerCase();
    if (!text) return [];
    const words = text.match(/[\p{L}\p{N}]+/gu) ?? [];
    const pairs = [...text.matchAll(/(?=(\p{Script=Han}{2}))/gu)].map((match) => match[1]);
    const terms = [...new Set([...words, ...pairs])];
    return mockMapHits.filter((hit) => scope.has(hit.source)).map((hit) => {
      const body = hit.text.toLowerCase();
      const score = (body.includes(text) ? 5 : 0) + terms.filter((term) => body.includes(term)).length;
      return { hit, score };
    }).filter(({ score }) => score > 0).sort((a, b) => b.score - a.score).slice(0, Number(limit)).map(({ hit }) => hit);
  },
  map_refs: ({ handles }) => {
    const wanted = new Set(handles as string[]);
    return Object.fromEntries(mockMapHits.filter(({ passage }) => wanted.has(passage)).map(({ passage, source }) => [passage, source]));
  },
  map_image_put: ({ name, data, ext }) => {
    const src = `xap:resources/${newId()}.${ext ?? "png"}`;
    mockMapImages.set(`${name}/${src}`, data ? `data:image/${ext === "jpg" ? "jpeg" : ext};base64,${data}` : sampleImage);
    return src;
  },
  // 导图小窗的 AI（3.4.0 第 6 期）：只在内存里；一回 1.2 秒，带一条工具步骤；初始化在中心主题下加一枝（磁盘上换了新版，小窗那边会安静换进来）
  map_ai_open: ({ session, map, sheetId }) => {
    mockAiRooms.clear();
    mockAiRooms.set(String(session), { map: String(map), sheetId: String(sheetId), messages: [], live: null });
    return null;
  },
  map_ai_send: ({ session, map, sheet, sheetId, text, init }) => {
    const key = String(session);
    const room = mockAiRooms.get(key);
    const doc = mockMaps.get(String(map));
    if (!room || room.map !== map || room.sheetId !== sheetId || !doc ||
      (JSON.parse(doc.content) as XmindSheet[])[Number(sheet)]?.id !== sheetId) throw "AI_SESSION_CLOSED";
    if (room.live) throw "还在回答上一句。";
    const kind = (init as { kind?: string } | null)?.kind;
    const scope = String((init as { scope?: string } | null)?.scope ?? "").split(/\s+/).filter(Boolean).join(" ");
    const said = kind
      ? `初始化 · ${kind}${scope ? ` · ${scope}` : ""}`
      : String(text ?? "").trim();
    if (!said) throw "说点什么。";
    room.messages.push({ who: "you", text: said });
    const review = said === "点评这张图";
    const steps: ChatStep[] = [{ agent: "think", text: "想了想" }, { agent: "search", text: "在挂的原文里找「分工」：3 段" },
      ...["P12", "P13", "P14"].map((p) => ({ agent: "read", text: `读原文 ${p}` }))];
    room.live = { text: "", steps: steps.slice(0, 1), writes: { round: newId(), stamps: [] } };
    const live = room.live;
    setTimeout(() => { if (room.live === live) live.steps = steps; }, 400);
    setTimeout(() => {
      if (room.live !== live || mockAiRooms.get(key) !== room) return;
      if (kind) {
        const doc = mockMaps.get(String(map));
        if (doc && (JSON.parse(doc.content) as XmindSheet[])[Number(sheet)]?.id === sheetId) {
          const sheets = JSON.parse(doc.content) as XmindSheet[];
          const root = sheets[Number(sheet)].rootTopic;
          const children = root.children ??= {};
          (children.attached ??= []).push({ id: newId(), class: "topic", title: `${kind} · 第一部分`, children: { attached: [{ id: newId(), class: "topic", title: "分工提高效率", pith: { refs: ["P12"] } }] } } as XmindSheet["rootTopic"]);
          doc.content = JSON.stringify(sheets);
          doc.stamp = String(Number(doc.stamp) + 1);
          doc.modified = now();
          live.writes.stamps.push(doc.stamp);
          live.steps = [...steps, { agent: "save", text: "改导图（Markdown）" }];
        }
      }
      const answer = review
        ? "结构清楚，一级主题的说法统一。两处可以再看：\n\n- 「价格」一枝没挂原文编号，挂的书里有一段讲减价和运货 [P14]。\n- 「制针工场」下面可以加一句分工为什么省时间 [P12]。"
        : kind ? "初版写好了：加了一枝「第一部分」，挂了原文编号 [P12]。范围里还有两章没找到原文。"
        : "分工受市场范围的限制：市场小，木匠只能兼做几门 [P13]。";
      room.messages.push({ who: "ai", text: answer, steps: live.steps, ending: "done", writes: live.writes });
      room.live = null;
    }, 1200);
    return null;
  },
  map_ai_live: ({ session }) => {
    const room = mockAiRooms.get(String(session));
    if (!room) throw "AI_SESSION_CLOSED";
    return structuredClone({ messages: room.messages, live: room.live });
  },
  map_ai_stop: ({ session }) => {
    const room = mockAiRooms.get(String(session));
    if (room?.live) {
      room.messages.push({ who: "ai", text: room.live.text, steps: room.live.steps, ending: "stopped", writes: room.live.writes });
      room.live = null;
    }
    return null;
  },
  map_ai_clear: ({ session }) => {
    const key = String(session);
    const room = mockAiRooms.get(key);
    mockAiRooms.delete(key);
    const writes = room?.messages.flatMap((said) => said.writes?.stamps.length ? [said.writes] : []) ?? [];
    if (room?.live?.writes.stamps.length) writes.push(room.live.writes);
    return writes;
  },
  // 阅读器的 AI 侧栏（3.4.0 第 8 期）：和导图小窗同一套房间；一回 1 秒，读眼前这一段、引它的编号
  reader_ai_open: ({ session, source }) => {
    mockAiRooms.clear();
    mockAiRooms.set(String(session), { map: "", sheetId: "", reader: JSON.stringify(source), messages: [], live: null });
    return mockReaderMaterial(source as ReaderAiSource);
  },
  reader_ai_send: ({ session, source, at, text }) => {
    const key = String(session);
    const room = mockAiRooms.get(key);
    if (!room || room.reader !== JSON.stringify(source)) throw "AI_SESSION_CLOSED";
    if (room.live) throw "还在回答上一句。";
    const said = String(text ?? "").trim();
    if (!said) throw "说点什么。";
    room.messages.push({ who: "you", text: said });
    const spot = at as ReaderAiSpot;
    const passage = mockReaderPassage(source as ReaderAiSource, spot);
    const steps: ChatStep[] = [{ agent: "think", text: "想了想" }, ...(passage ? [{ agent: "read", text: `读原文 P${passage}` }] : [])];
    const live = room.live = { text: "", steps: steps.slice(0, 1), writes: { round: newId(), stamps: [] } };
    setTimeout(() => { if (room.live === live) live.steps = steps; }, 400);
    setTimeout(() => {
      if (room.live !== live || mockAiRooms.get(key) !== room) return;
      const answer = passage
        ? `这是开发版的模拟回答。眼前这一页从这一段讲起 [P${passage}]。${spot.selection ? "选中的那句也看了。" : ""}`
        : "这是开发版的模拟回答。眼前这一页没有读出字。";
      room.messages.push({ who: "ai", text: answer, steps: live.steps, ending: "done" });
      room.live = null;
    }, 1000);
    return null;
  },
  reader_ai_live: ({ session }) => {
    const room = mockAiRooms.get(String(session));
    if (!room?.reader) throw "AI_SESSION_CLOSED";
    return structuredClone({ messages: room.messages, live: room.live });
  },
  reader_ai_stop: ({ session }) => {
    const room = mockAiRooms.get(String(session));
    if (room?.live) {
      room.messages.push({ who: "ai", text: room.live.text, steps: room.live.steps, ending: "stopped" });
      room.live = null;
    }
    return null;
  },
  reader_ai_clear: ({ session }) => {
    mockAiRooms.delete(String(session));
    return null;
  },
  graph_get: () => mockGraph ??= buildMockGraph(),
  graph_local: ({ uid }) => mockLocal(String(uid)),
  app_info: () => info,
  app_flushed: ({ ok }) => {
    if (typeof ok !== "boolean") throw "缺少存盘结果。";
    return null;
  },
  app_reveal_data_dir: () => null,
  autostart_status: () => autostart,
  autostart_set: ({ on }) => (autostart = on as boolean),
  engine_tools_matrix: engineToolsMatrix,
  engine_tools_set: ({ caller, target, on }) => {
    if (typeof on !== "boolean") throw new Error("开关值有误。");
    for (const group of engineGroups) {
      for (const tool of group.tools) {
        if (group.engine !== target && tool.name !== target) continue;
        const cell = tool.cells.find((cell) => cell.caller === caller);
        if (cell && !cell.locked) cell.on = on;
      }
    }
    return engineToolsMatrix();
  },
  engine_tools_reset: ({ caller }) => {
    for (const group of engineGroups) {
      for (const tool of group.tools) {
        for (const cell of tool.cells) {
          if (!caller || cell.caller === caller) cell.on = !cell.locked && (cell.caller === "pith" ? group.engine !== "web" : tool.name !== "pdf_mathpix");
        }
      }
    }
    return engineToolsMatrix();
  },
  pith_tools_matrix: () => pithToolsMatrix("/Applications/Pith.app/Contents/MacOS/pith"),
  pith_tools_set: ({ family, tool, value }) => {
    setPithTool(family, tool, value);
    return pithToolsMatrix("/Applications/Pith.app/Contents/MacOS/pith");
  },
  mcp_remote_view: () => {
    if (mcpRemote.pair && mcpRemote.pair.until <= Date.now() / 1000) mcpRemote.pair = null;
    return { ...mcpRemote };
  },
  mcp_remote_set: ({ on }) => {
    mcpRemote.on = Boolean(on);
    mcpRemote.state = mcpRemote.on ? "on" : "off";
    if (!mcpRemote.on) {
      mcpRemote.pair = null;
      mcpAsk = null;
    }
  },
  mcp_remote_host: ({ host }) => {
    const value = String(host).trim().toLowerCase().replace(/^https?:\/\//, "").replace(/\/$/, "");
    if (!/^(?!www\.)([a-z0-9-]+\.){2,}[a-z]{2,}$/.test(value)) throw new Error("要子域名");
    mcpRemote.host = value;
    mcpRemote.url = `https://${value}/mcp`;
    return value;
  },
  mcp_remote_pair: () => {
    if (!mcpRemote.on) throw new Error("云端已关闭");
    if (mcpRemote.pair) return mcpRemote.pair;
    if (mcpAsk) throw new Error("待确认");
    const pair = { code: "4817", until: Math.floor(Date.now() / 1000) + 120, seconds: 120 };
    mcpRemote.pair = pair;
    setTimeout(() => {
      if (mcpRemote.pair !== pair) return;
      mcpRemote.pair = null;
      mcpAsk = { id: "mock-muse", name: "Muse", family: "muse", pair: pair.code };
      mcpAskUntil = Date.now() + 300_000;
      void emit("mcp-ask", mcpAsk);
    }, 3500);
    return pair;
  },
  mcp_remote_asks: () => {
    if (Date.now() >= mcpAskUntil) mcpAsk = null;
    return mcpAsk ? [mcpAsk] : [];
  },
  mcp_remote_answer: ({ id, allow }) => {
    if (!mcpAsk || id !== mcpAsk.id) throw new Error("已过期");
    if (allow) {
      const { name, family } = mcpAsk;
      mcpRemote.grants = [...mcpRemote.grants, { id: `${id}-${Date.now()}`, name, family, used: Math.floor(Date.now() / 1000) }];
      const column = pithToolFamilies.find((row) => row.slug === family);
      if (column) Object.assign(column, { seen: true, client: name });
    }
    mcpAsk = null;
  },
  mcp_remote_revoke: ({ id }) => {
    mcpRemote.grants = mcpRemote.grants.filter((grant) => grant.id !== id);
  },
  studio_home_set: ({ path }) => (info.studioDir = path ? String(path) : `${info.dataDir}/Studio`),
  studio_reveal: () => null,
  studio_search: ({ q, limit }) => {
    const words = String(q ?? "").trim().toLowerCase().split(/\s+/).filter(Boolean);
    return words.length ? studioHits.filter((r) => words.every((w) => `${r.title} ${r.snippet}`.toLowerCase().includes(w))).slice(0, Number(limit ?? 18)) : [];
  },
  studio_open_file: () => null,
  note_fill: ({ path, rev, fill }) => mockNoteFill(String(path), String(rev), fill as Fill, (mockGraph ??= buildMockGraph()).nodes),
  note_read: ({ target }) => mockNoteRead(String(target), (mockGraph ??= buildMockGraph()).nodes),
  reports_open_latest: () => null,
  decks_open_latest: () => null,
  ...studioLogHandlers,
  ...labHandlers,
  lab_read: ({ name }) => mockLabDoc(name),
  lab_snapshot: ({ name, rev, insight, values, step, round }): NoteSaved => {
    mockLabOpened(name, rev);
    const spec = mockLabSpec(name);
    const claim = String(insight).trim().replace(/\s+/g, " ");
    if (!claim) throw "claim 不能为空，请写一句结论。";
    const given = values as LabValues;
    if (Object.keys(given).some((id) => !spec.params.some((p) => p.id === id))) throw "实验刚改过。";
    const now = new Date();
    const id = `n-${now.toISOString().slice(0, 10).replaceAll("-", "")}-${String(labNotes.length + 1).padStart(4, "0")}`;
    const row = {
      lab: mockLabId(name), note: id, path: `Notes/${claim.replace(/[/\\:*?"<>|]/g, "")}.md`, claim,
      values: Object.fromEntries(spec.params.map((p) => [p.id, given[p.id] ?? p.default])),
      step: spec.kind === "steps" ? Number(step ?? 0) : null, round: spec.kind === "rounds" ? Number(round ?? spec.rounds!.default) : null,
      created: now.toISOString(),
    };
    labNotes.push(row);
    addMockSnapshot(row.path, id, claim, spec.title, { id: row.lab, values: row.values, step: row.step, round: row.round }, mockLabName);
    const graph = mockGraph ??= buildMockGraph();
    const lab = graph.nodes.find((n) => n.kind === "lab" && n.title === spec.title);
    if (!graph.nodes.some((n) => n.key === row.path)) {
      graph.nodes.push({ key: row.path, kind: "note", title: claim, edits: 1, cited: 0, weight: 1, created: row.created });
      if (lab) graph.edges.push({ from: row.path, to: lab.key, kind: "link" });
    }
    void emit("studio-changed");
    return { id, path: row.path, warnings: [], similar: [] };
  },
  lab_snapshots: ({ name }): LabSnapshot[] => {
    const { id } = JSON.parse(labHandlers.lab_read({ name }).spec ?? "{}") as { id?: string };
    return labNotes.filter((n) => n.lab === id).map(({ lab: _lab, ...row }) => structuredClone(row));
  },
  lab_anchor: ({ name, rev, index }): LabSpot => {
    mockLabOpened(name, rev);
    const anchor = mockLabSpec(name).anchor?.[Number(index)] as (typeof labAnchors)[number] | undefined;
    if (!anchor) throw "实验刚改过。";
    if (!anchor.ref) throw "这份 PDF 不在了。";
    if (anchor.ref === "P7010") return { kind: "attachment", attachment: 101, page: 2, passage: 7010 };
    if (anchor.ref.startsWith("[[")) return { kind: "note", note: "n-20261213-0002", path: "Notes/抽样误差的估计.md", heading: null, quote: null };
    const at = chatHandlers.kb_passage_where({ passage: anchor.ref }) as PassageAt | null;
    if (!at) throw "这一段原文不在了。";
    return { kind: "material", ...at };
  },
  library_overview: () => ({
    items: items.filter((i) => !i.deletedAt).length,
    trash: [...items, ...atts, ...notes, ...colls].filter((x) => x.deletedAt).length,
    collections: liveColls().length, tags: new Set(allTagged().flatMap((x) => x.tags)).size,
    attachments: atts.filter((a) => !a.deletedAt).length, notes: notes.filter((n) => !n.deletedAt).length,
    missingFiles: atts.filter((a) => !a.deletedAt && a.status === "missing").length,
    unfiled: items.filter((i) => !i.deletedAt && named(i.collectionIds).length === 0).length, duplicates: dupGroups().length,
    review: reviewIds().filter((id) => !findItem(id).deletedAt).length,
  }),
  items_list: ({ query }) => list(query as ListQuery),
  bibtex_export: ({ ids, scope }) => {
    const n = scope ? list({ scope: scope as ListQuery["scope"], q: "", tags: [], itemType: null, sort: null, desc: false }).filter((r) => r.kind === "item").length : (ids as number[]).length;
    if (!n) throw "没有文献可导出。";
    return n;
  },
  tags_list: () => {
    const counts = new Map<string, number>();
    for (const x of [...items, ...atts, ...notes].filter((x) => !x.deletedAt)) for (const tg of x.tags) counts.set(tg, (counts.get(tg) ?? 0) + 1);
    return [...counts].map(([name, count]) => ({ id: tagId(name), name, count })).sort((a, b) => a.name.localeCompare(b.name));
  },
  items_get: ({ id }) => itemDetail(findItem(id)),
  items_create: ({ itemType, collectionId }) => {
    const id = nextId++;
    items.push({ id, uid: `M${id}`, itemType: itemType as string, fields: {}, creators: [], tags: [], collectionIds: collectionId ? [collectionId as number] : [], source: "manual", createdAt: now(), updatedAt: now(), deletedAt: null });
    return id;
  },
  items_update: ({ id, patch }) => {
    const p = patch as ItemPatch;
    applyPatch(findItem(id), p);
    const touched = Object.entries(p.fields ?? {}).some(([k, v]) => ["DOI", "ISBN", "extra"].includes(k) && v.trim());
    if (touched && mSettings.enabled && mSettings.auto) startLookups([id as number], "edit");
  },
  word_status: () => wordStatus(),
  word_install: () => {
    wordInstalledAt = now();
    return { status: wordStatus().install, templateError: null };
  },
  word_install_into: () => {
    wordInstalledAt = now();
    return { status: wordStatus().install, templateError: null };
  },
  word_uninstall: () => {
    wordInstalledAt = null;
    return wordStatus().install;
  },
  word_reveal: () => undefined,
  word_reveal_file: () => undefined,
  cite_styles_list: () => citeStyles(),
  cite_style_import: () => {
    const style = { id: "http://www.zotero.org/styles/synthetic-journal", label: "Synthetic Journal of Social Science", en: "Synthetic Journal of Social Science", file: "synthetic-journal.csl", uri: "http://www.zotero.org/styles/synthetic-journal", kind: "author-date", imported: true };
    const replaced = importedStyles.some((x) => x.id === style.id);
    if (!replaced) importedStyles.push(style);
    return { style, replaced };
  },
  cite_style_remove: ({ id }) => {
    importedStyles = importedStyles.filter((x) => x.id !== id);
  },
  word_zotero_inspect: ({ path }) => ({
    found: { codes: Array(63).fill(" ADDIN ZOTERO_ITEM CSL_CITATION {}"), bibliography: true, bibliographyTexts: [], fields: 64, zoteroStyle: "http://www.zotero.org/styles/china-national-standard-gb-t-7714-2015-numeric", noteStyle: false, hasPith: false },
    stats: { citations: 63, converted: 63, items: 87, inLibrary: 85, fromDocument: 2, missing: 0, edited: 0 },
    style: "GB/T 7714-2015 顺序编码制",
    out: String(path).replace(/\.docx$/, "（Pith）.docx"),
  }),
  word_zotero_convert: ({ path }) => ({
    out: String(path).replace(/\.docx$/, "（Pith）.docx"),
    report: {
      stats: { citations: 63, converted: 63, items: 87, inLibrary: 85, fromDocument: 2, missing: 0, edited: 0 },
      notes: ["第 12 处：「示例：不在文献库里的文献」不在文献库里，用文档里自带的数据"],
      bibliography: true,
      zoteroStyle: "http://www.zotero.org/styles/china-national-standard-gb-t-7714-2015-numeric",
      style: "gbt7714-2015-numeric",
      styleNote: null,
      left: 0,
      sameCitations: 63,
      citationDiffs: [],
      zoteroEntries: 61,
      sameEntries: 60,
      entryDiffs: [{ index: 6, zotero: "[7]\t示例作者. 示例报告: 卷 46 46[R/OL].", pith: "[7]\t示例作者. 示例报告: 46[R/OL]." }],
    },
  }),
  picker_session: () => pickerSession,
  picker_search: ({ q }) => {
    const query = String(q ?? "").trim().toLowerCase();
    return items
      .filter((i) => !i.deletedAt && (!query || (i.fields.title ?? "").toLowerCase().includes(query) || i.creators.some((c) => c.name.toLowerCase().includes(query))))
      .slice(0, 50)
      .map(pickInfo);
  },
  picker_done: ({ session, done }) => {
    console.info("mock：搜索窗结束", session, done);
    // 预览时再开一次，方便连着试
    pickerSession = { ...pickerSession, id: pickerSession.id + 1 };
    setTimeout(() => void emit("picker-open", pickerSession), 600);
  },
  metadata_settings_get: () => ({ ...mSettings }),
  metadata_settings_set: ({ patch }) => {
    const p = patch as MetadataSettingsPatch;
    if (p.email !== undefined && p.email.trim() && !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(p.email.trim())) fail(`邮箱格式不对：${p.email}`);
    if (p.enabled !== undefined) mSettings.enabled = p.enabled;
    if (p.auto !== undefined) mSettings.auto = p.auto;
    if (p.email !== undefined) mSettings.email = p.email.trim() || null;
    return { ...mSettings };
  },
  metadata_status: () => ({ ...progress }),
  metadata_cancel: () => void (lookupCancel = true),
  metadata_lookup: ({ ids }) => {
    requireEnabled();
    startLookups(ids as number[], "manual");
    return (ids as number[]).length;
  },
  metadata_lookup_run: () => {
    requireEnabled();
    const ids = withIdentifier();
    startLookups(ids, "import");
    return ids.length;
  },
  metadata_lookup_all: () => {
    requireEnabled();
    const ids = withIdentifier();
    startLookups(ids, "import");
    return ids.length;
  },
  metadata_latest: ({ itemId }) => lookups.get(itemId as number) ?? null,
  metadata_resolve: ({ lookupId, field, accept }) => {
    const l = findLookup(lookupId);
    const c = l.changes.find((x) => x.field === field && x.state === "pending") ?? fail("这一处已经处理过了，请刷新");
    if (accept) findItem(l.itemId).fields[c.field] = c.found;
    c.state = accept ? "accepted" : "ignored";
    l.updatedAt = now();
    return l;
  },
  metadata_undo: ({ lookupId }) => {
    const l = findLookup(lookupId);
    const i = findItem(l.itemId);
    let reverted = 0;
    for (const c of l.changes.filter((x) => x.state === "applied")) {
      if (i.fields[c.field] === c.found) {
        delete i.fields[c.field];
        c.state = "undone";
        reverted++;
      } else c.state = "kept";
    }
    return { lookup: l, reverted };
  },
  intake_by_ids: ({ text, collectionId }) => {
    requireEnabled();
    const report: AddReport = { created: [], existing: [], notFound: [], offline: [], invalid: [] };
    for (const tok of String(text).split(/[\s,，;；]+/).filter(Boolean)) {
      const doi = /^(?:https?:\/\/(?:dx\.)?doi\.org\/|doi:)?(10\.\d+\/\S+)$/i.exec(tok)?.[1];
      const arxiv = /^(?:https?:\/\/arxiv\.org\/abs\/|arxiv:)?(\d{4}\.\d{4,5})(?:v\d+)?$/i.exec(tok)?.[1];
      const isbn = /^[\d-]{10,17}[\dXx]?$/.test(tok) ? tok.replace(/-/g, "") : undefined;
      const url = !doi && !arxiv && /^https?:\/\//i.test(tok) ? tok : undefined;
      if (!doi && !arxiv && !isbn && !url) {
        report.invalid.push(tok);
        continue;
      }
      const hit = items.find((i) => !i.deletedAt && (doi ? i.fields.DOI?.toLowerCase() === doi.toLowerCase() : arxiv ? i.fields.archiveID === `arXiv:${arxiv}` : isbn ? i.fields.ISBN?.replace(/-/g, "") === isbn : i.fields.url === url));
      if (hit) {
        report.existing.push({ itemId: hit.id, title: hit.fields.title ?? null });
        continue;
      }
      if (tok.includes("missing")) {
        report.notFound.push(tok);
        continue;
      }
      const [itemType, fields]: [string, Record<string, string>] = doi
        ? ["journalArticle", { title: `联网添加的示例文章（${doi}）`, DOI: doi, date: "2022-05", publicationTitle: "Journal of Synthetic Studies", volume: "12", issue: "4", pages: "101-120" }]
        : arxiv
          ? ["preprint", { title: `联网添加的示例预印本（${arxiv}）`, archiveID: `arXiv:${arxiv}`, repository: "arXiv", date: "2021" }]
          : isbn
            ? ["book", { title: "联网添加的示例图书", ISBN: isbn, date: "2018", publisher: "Synthetic Press", place: "London" }]
            : ["webpage", { title: "联网添加的示例网页", url: url! }];
      const id = nextId++;
      items.push({ id, uid: `L${id}`, itemType, fields, creators: [person("Doe", "Jane")], tags: [], collectionIds: collectionId ? [collectionId as number] : [], source: "intake", createdAt: now(), updatedAt: now(), deletedAt: null });
      report.created.push(id);
    }
    return report;
  },
  items_set_field: ({ ids, field, value }) => (ids as number[]).forEach((id) => applyPatch(findItem(id), field === "itemType" ? { itemType: value as string } : { fields: { [field as string]: value as string } })),
  items_merge: ({ masterId, otherIds }) => {
    const m = findItem(masterId);
    for (const o of (otherIds as number[]).map(findItem)) {
      for (const [k, v] of Object.entries(o.fields)) if (!m.fields[k]) m.fields[k] = v;
      m.tags = [...new Set([...m.tags, ...o.tags])];
      m.collectionIds = [...new Set([...m.collectionIds, ...o.collectionIds])];
      atts.filter((a) => a.itemId === o.id).forEach((a) => (a.itemId = m.id));
      notes.filter((n) => n.itemId === o.id).forEach((n) => (n.itemId = m.id));
      o.deletedAt = now();
    }
  },
  duplicates_dismiss: ({ ids }) => {
    const v = ids as number[];
    v.forEach((a) => v.forEach((b) => a < b && dismissed.add(`${a}-${b}`)));
  },
  attachments_get: ({ id }): AttachmentDetail => {
    const a = atts.find((x) => x.id === id) ?? fail("找不到这个附件，可能已被删除");
    const parent = a.itemId ? findItem(a.itemId) : null;
    return { id: a.id, uid: `A${a.id}`, kind: a.kind, title: a.title, originalName: a.originalName, originalPath: null, url: null, contentType: a.contentType, status: a.status, size: a.size, sha256: null, parent: parent ? { kind: "item", id: parent.id, title: parent.fields.title ?? null } : null, tags: a.tags, collections: named(a.collectionIds), note: null, annotationCount: annCount(a.id), readable: readable(a), pdfText: mockPdfText(a), createdAt: a.createdAt, deletedAt: a.deletedAt };
  },
  app_open_url: ({ url }) => void console.info(`（预览）打开网址：${url}`),
  reader_get: ({ id }) => {
    const a = atts.find((x) => x.id === id) ?? fail("找不到这个附件，可能已被删除");
    if (a.status === "missing") fail("这个附件的文件缺失，导入时就没有找到");
    if (!readable(a)) fail("这个附件不是 PDF，App 里还不能阅读；请用「打开」交给系统程序");
    const parent = a.itemId ? findItem(a.itemId) : null;
    const readonly = a.deletedAt ? "这个附件在回收站里，只能阅读；恢复后才能加标注" : parent?.deletedAt ? "所属文献在回收站里，只能阅读；恢复后才能加标注" : null;
    return { id: a.id, title: a.title || "PDF", parent: parent ? { kind: "item", id: parent.id, title: parent.fields.title ?? null } : null, size: a.size, readonly, state: readerStates.get(a.id) ?? null, fileSha256: null };
  },
  reader_save_state: ({ id, reading }) => void readerStates.set(id as number, reading as ReadingState),
  annotations_list: ({ attachmentId }) =>
    anns.filter((x) => x.attachmentId === attachmentId && !x.deletedAt).sort((a, b) => a.sortKey.localeCompare(b.sortKey) || a.id - b.id).map(({ attachmentId: _, deletedAt: __, ...a }) => a),
  annotations_create: ({ input }) => {
    const n = input as NewAnnotation;
    const text = n.text?.replace(/-\n(?=[a-z])/g, "").replace(/\s+/g, " ").trim() ?? null;
    const markup = n.kind === "highlight" || n.kind === "underline" || n.kind === "strikeout";
    if (markup && !text) fail("没有选中文字（这一页可能是扫描图片，没有文字层）");
    // 很粗的合并：同一行（上沿相差不到 3pt）的并成一个；真正的规则在 Rust
    const lines: number[][] = [];
    for (const r of [...n.rects].sort((a, b) => b[3] - a[3] || a[0] - b[0])) {
      const l = lines.find((x) => Math.abs(x[3] - r[3]) < 3);
      if (l) [l[0], l[1], l[2], l[3]] = [Math.min(l[0], r[0]), Math.min(l[1], r[1]), Math.max(l[2], r[2]), Math.max(l[3], r[3])];
      else lines.push([...r]);
    }
    // 1.2.0 第 4 期：文本框、手绘、形状的位置多几样（真正的规则在 Rust）
    const rects = n.kind === "ink" ? [] : lines.map((r) => r.map((v) => Math.round(v * 1000) / 1000));
    const box = n.kind === "ink" ? [[Math.min(...(n.paths ?? []).flat()), 0, 0, 792]] : rects;
    const a = ann(nextId++, n.attachmentId, n.kind, n.pageIndex, box, markup || n.kind === "text" ? text : null, n.color ?? "#ffd400", { pageLabel: n.pageLabel, createdAt: now(), updatedAt: now() });
    a.position = {
      pageIndex: n.pageIndex,
      ...(n.kind === "ink" ? { paths: n.paths, width: n.width ?? 2 } : { rects }),
      ...(n.kind === "text" ? { fontSize: n.fontSize ?? 12 } : {}),
      ...(n.kind === "shape" ? { shape: n.shape, width: n.width ?? 2, ...(n.points ? { points: n.points } : {}) } : {}),
      ...(markup && n.nextPageRects?.length ? { nextPageRects: n.nextPageRects } : {}),
    };
    anns.push(a);
    const { attachmentId: _, deletedAt: __, ...out } = a;
    return out;
  },
  annotations_update: ({ id, patch }) => {
    const a = anns.find((x) => x.id === id && !x.deletedAt) ?? fail("找不到这条标注，可能已被删除");
    if (!a.editable) fail("这条标注来自 PDF 文件本身，不能修改");
    const p = patch as AnnotationPatch;
    if (p.color !== undefined) a.color = p.color;
    if (p.comment !== undefined) a.comment = p.comment.trim() || null;
    if (p.text !== undefined) a.text = p.text.trim() || null;
    if (p.moved && a.position) {
      const [dx, dy] = p.moved;
      const mv = (v: number[]) => v.map((x, i) => x + (i % 2 ? dy : dx));
      a.position = { ...a.position, rects: a.position.rects?.map(mv), paths: a.position.paths?.map(mv), points: a.position.points ? mv(a.position.points) : undefined };
    }
    // 第 7 期：拉了大小（真正的检查在 Rust）
    if (p.reshaped && a.position) {
      if (["highlight", "underline", "strikeout", "note"].includes(a.kind)) fail("这种标注不能拉大小");
      const r = p.reshaped;
      a.position = { ...a.position, ...(r.rects?.length ? { rects: r.rects } : {}), ...(r.points ? { points: r.points } : {}), ...(r.paths ? { paths: r.paths } : {}) };
    }
    a.updatedAt = now();
    const { attachmentId: _, deletedAt: __, ...out } = a;
    return out;
  },
  // 1.2.0 第 4 期：查找（模拟：合成 PDF 每页的几行里找，框按行算）、导出带标注的 PDF（模拟：只数条数）
  reader_find: ({ query }) => {
    const q = String(query).trim().toLowerCase();
    const lines = ["Political efficacy is the feeling that individual political action does have an impact.", "Scholars distinguish internal efficacy, the belief that one can understand politics,", "from external efficacy, the belief that the government responds to citizens.", "This synthetic page exists only so the reader can be tried in the browser preview.", "Select a sentence, pick a colour, and the highlight appears in the sidebar list."];
    const hits = [1, 2, 3].flatMap((page) =>
      lines.flatMap((l, i) => {
        const at = l.toLowerCase().indexOf(q);
        if (!q || at < 0) return [];
        return [{ location: { page, label: ["i", "1", "2"][page - 1], rects: [{ x: 72 + at * 5.3, y: 666 - i * 15 - 2, width: q.length * 5.3, height: 12 }] }, before: l.slice(Math.max(0, at - 30), at), matched: l.slice(at, at + q.length), after: l.slice(at + q.length, at + q.length + 30), how: "phrase", source: "text" }];
      }),
    );
    return { hits, total: hits.length, truncated: false };
  },
  annotations_export: ({ id }) => anns.filter((x) => x.attachmentId === id && !x.deletedAt && !x.isExternal).length,
  // 1.2.0 第 5 期：整理页面、填表、签名、密码（模拟：另存只在内存里多一个附件，标注照页复制过去；真正的规则在 Rust 的 reader::copy）
  reader_pdf_info: () => ({
    pages: 3,
    encrypted: false,
    fields: [{ name: "name", kind: "text", value: null, options: [], widgets: [{ page: 3, rect: { x: 72, y: 116, width: 228, height: 26 } }], readOnly: false }],
    outline: [
      { title: "Introduction", target: { kind: "page", page: 1, y: 792 }, children: [{ title: "Political efficacy", target: { kind: "page", page: 2, y: 720 } }] },
      { title: "The form", target: { kind: "page", page: 3, y: 792 } },
    ],
  }),
  reader_pdf_annotations: () => [],
  reader_save_copy: ({ id, request }) => {
    const src = atts.find((a) => a.id === id) ?? fail("找不到这个附件");
    const r = request as CopyRequest;
    const suffix = { organized: "整理过", filled: "填好的", signed: "签好的", unlocked: "去掉密码" }[r.made];
    if (r.made !== "unlocked" && !Object.keys(r.plan).length) fail("没有改动");
    const base = (src.title || "PDF").replace(/\.pdf$/i, "").replace(/（(整理过|填好的|签好的|去掉密码)）$/, "");
    const title = `${base}（${suffix}）`;
    const nid = nextId++;
    atts.push({ ...src, id: nid, title, originalName: `${title}.pdf`, createdAt: now(), deletedAt: null });
    const map = r.plan.pages ? r.plan.pages.flatMap((p, i) => (p.source === 0 ? [[p.page, i + 1]] : [])) : [1, 2, 3].map((p) => [p, p]);
    let n = 0;
    for (const a of anns.filter((x) => x.attachmentId === id && !x.deletedAt && !x.isExternal)) {
      for (const [, to] of map.filter(([from]) => from === a.pageIndex + 1)) {
        anns.push({ ...a, id: nextId++, attachmentId: nid, pageIndex: to - 1, pageLabel: ["i", "1", "2", "3", "4", "5"][to - 1] ?? String(to - 1), position: a.position ? { ...a.position, pageIndex: to - 1 } : a.position, sortKey: `${String(to - 1).padStart(5, "0")}${a.sortKey.slice(5)}` });
        n++;
      }
    }
    return { id: nid, title, annotations: n, flattened: !!r.plan.pages };
  },
  reader_lock_export: () => null,
  reader_source_read: () => samplePdf("Inserted sample PDF").buffer,
  signatures_list: () => [...signatures].sort((a, b) => (b.usedAt ?? b.createdAt).localeCompare(a.usedAt ?? a.createdAt)),
  signatures_add: ({ kind, data }) => {
    const same = signatures.find((x) => x.kind === kind && JSON.stringify(x.data) === JSON.stringify(data));
    if (same) return ((same.usedAt = now()), same);
    const sig: SavedSignature = { id: nextId++, kind: kind as SignatureKind, data: data as Record<string, unknown>, createdAt: now(), usedAt: now() };
    signatures.push(sig);
    return sig;
  },
  signatures_used: ({ id }) => void ((signatures.find((x) => x.id === id) ?? fail("找不到这个签名")).usedAt = now()),
  signatures_delete: ({ id }) => void signatures.splice(signatures.findIndex((x) => x.id === id), 1),
  "plugin:dialog|save": ({ options }) => {
    const dialog = options as { title?: string; defaultPath?: string } | undefined;
    return dialog?.title?.match(/^导出( BibTeX)?$/) && dialog.defaultPath ? `/tmp/${dialog.defaultPath}` : "/tmp/模拟导出（带标注）.pdf";
  },
  annotations_delete: ({ ids }) => (ids as number[]).forEach((id) => ((anns.find((x) => x.id === id) ?? fail("找不到这条标注")).deletedAt = now())),
  annotations_restore: ({ ids }) => (ids as number[]).forEach((id) => ((anns.find((x) => x.id === id) ?? fail("找不到这条标注")).deletedAt = null)),
  attachments_open: ({ id }) => (atts.find((a) => a.id === id)?.status === "missing" ? fail("这个附件的文件缺失，导入时就没有找到") : null),
  attachments_add: ({ itemId, path }) => {
    const id = nextId++;
    const name = String(path).split("/").pop() ?? "file";
    atts.push({ id, itemId: (itemId as number | null) ?? null, kind: "stored", title: name, originalName: name, contentType: name.endsWith(".pdf") ? "application/pdf" : "application/octet-stream", status: "ok", size: 123456, tags: [], collectionIds: [], createdAt: now(), deletedAt: null });
    return id;
  },
  attachments_rename: ({ id, title }) => void ((atts.find((a) => a.id === id) ?? fail("找不到这个附件")).title = String(title).trim() || fail("附件名不能为空")),
  notes_get: ({ id }): NoteDetail => {
    const n = notes.find((x) => x.id === id) ?? fail("找不到这条笔记，可能已被删除");
    const parent = n.itemId ? findItem(n.itemId) : null;
    return { id: n.id, uid: `N${n.id}`, title: n.title, text: n.text, parent: parent ? { kind: "item", id: parent.id, title: parent.fields.title ?? null } : null, tags: n.tags, collections: named(n.collectionIds), imageCount: n.imageCount, createdAt: n.createdAt, updatedAt: n.updatedAt, deletedAt: n.deletedAt };
  },
  tags_add: ({ targets, name }) => {
    const nm = String(name).trim() || fail("标签不能为空");
    for (const tg of targets as Target[]) { const h = tagHolder(tg); if (!h.tags.includes(nm)) h.tags.push(nm); }
  },
  tags_remove: ({ targets, name }) => (targets as Target[]).forEach((tg) => { const h = tagHolder(tg); h.tags = h.tags.filter((x) => x !== name); }),
  tags_rename: ({ id, name }) => {
    const old = [...tagIds].find(([, v]) => v === id)?.[0] ?? fail("找不到这个标签");
    for (const h of allTagged()) if (h.tags.includes(old)) h.tags = [...new Set(h.tags.map((x) => (x === old ? String(name) : x)))];
  },
  tags_delete: ({ id }) => {
    const old = [...tagIds].find(([, v]) => v === id)?.[0];
    for (const h of allTagged()) h.tags = h.tags.filter((x) => x !== old);
  },
  collections_list: (): CollectionNode[] =>
    liveColls().map((c) => ({ id: c.id, parentId: c.parentId, name: c.name, itemCount: [...items, ...atts.filter((a) => a.itemId === null), ...notes.filter((n) => n.itemId === null)].filter((x) => !x.deletedAt && x.collectionIds.includes(c.id)).length })).sort((a, b) => a.name.localeCompare(b.name)),
  collections_get: ({ id }) => {
    const c = colls.find((x) => x.id === id) ?? fail("找不到这个集合");
    return { id: c.id, name: c.name, parentName: colls.find((p) => p.id === c.parentId)?.name ?? null, children: colls.filter((k) => k.parentId === c.id).length, members: items.filter((i) => i.collectionIds.includes(c.id)).length, createdAt: c.createdAt, deletedAt: c.deletedAt };
  },
  collections_create: ({ name, parentId }) => {
    const id = nextId++;
    colls.push({ id, parentId: (parentId as number | null) ?? null, name: String(name).trim() || fail("集合名不能为空"), createdAt: now(), deletedAt: null });
    return id;
  },
  collections_rename: ({ id, name }) => void ((colls.find((c) => c.id === id) ?? fail("找不到这个集合")).name = String(name)),
  collections_move: ({ id, parentId }) => {
    for (let p = parentId as number | null; p !== null; p = colls.find((c) => c.id === p)?.parentId ?? null) if (p === id) fail("不能把集合移到它自己或它的下级集合里");
    colls.find((c) => c.id === id)!.parentId = (parentId as number | null) ?? null;
  },
  collections_add: ({ id, targets }) => {
    let n = 0;
    for (const tg of targets as Target[]) {
      const r = rowOf(tg);
      if (tg.kind === "collection" || (r.itemId !== undefined && r.itemId !== null) || !r.collectionIds) continue;
      if (!r.collectionIds.includes(id as number)) { r.collectionIds.push(id as number); n++; }
    }
    return n;
  },
  collections_remove: ({ id, targets }) => {
    let n = 0;
    for (const tg of targets as Target[]) { const r = rowOf(tg); if (r.collectionIds?.includes(id as number)) { r.collectionIds.splice(r.collectionIds.indexOf(id as number), 1); n++; } }
    return n;
  },
  trash_move: ({ targets }) => (targets as Target[]).forEach((tg) => { const r = rowOf(tg); r.deletedAt ??= now(); }),
  trash_restore: ({ targets }) => (targets as Target[]).forEach((tg) => {
    rowOf(tg).deletedAt = null;
    const parent = (rowOf(tg).itemId ?? null) as number | null;
    if (parent) findItem(parent).deletedAt = null;
  }),
  trash_delete: ({ targets }) => {
    for (const tg of targets as Target[]) {
      const arr: { id: number }[] = tg.kind === "item" ? items : tg.kind === "attachment" ? atts : tg.kind === "note" ? notes : colls;
      arr.splice(arr.findIndex((x) => x.id === tg.id), 1);
    }
    return { records: (targets as Target[]).length, filesRemoved: 0, backupFile: "library-20261108-120000-before-delete.db" };
  },
  trash_empty: () => {
    const n = [...items, ...atts, ...notes, ...colls].filter((x) => x.deletedAt).length;
    for (const arr of [items, atts, notes, colls] as { deletedAt: string | null }[][]) for (let i = arr.length - 1; i >= 0; i--) if (arr[i].deletedAt) arr.splice(i, 1);
    return { records: n, filesRemoved: 1, backupFile: "library-20261108-120000-before-delete.db" };
  },
  search_rebuild: () => items.length + atts.length + notes.length,
  backups_list: () => backups,
  backups_create: () => addBackup("manual"),
  backups_restore: ({ fileName }) => {
    const b = backups.find((x) => x.fileName === fileName) ?? fail("找不到这份备份，可能已经被清理了");
    const safety = addBackup("before-restore");
    return { source: b.fileName, safetyBackup: safety.fileName, fromSchema: 5, toSchema: 5, counts: counts(), checks: [], filesCopied: 0, filesKept: 0, missingFiles: 0 } satisfies RestoreReport;
  },
  export_create: ({ dir }) => ({ path: `${dir}/Pith 导出 ${stampOf(new Date())}`, counts: counts(), checks: tableChecks(), missingFiles: [] }),
  export_reveal: () => null,
  export_inspect: ({ dir }) => {
    if (!String(dir).includes("导出")) fail("这个文件夹里没有 library.json，不是 Pith 的整库导出");
    return { path: String(dir), exportedAt: "2026-11-09T05:00:00.000Z", appVersion: "0.1.0", schemaVersion: 5, counts: counts(), missingFiles: 1 };
  },
  export_restore: ({ dir }) => {
    const safety = addBackup("before-restore");
    return { source: String(dir), safetyBackup: safety.fileName, fromSchema: 5, toSchema: 5, counts: counts(), checks: tableChecks(), filesCopied: 2, filesKept: 1, missingFiles: 1 } satisfies RestoreReport;
  },
  import_zotero_preview: ({ dir, baseDir }) => zoteroPreview(dir as string, (baseDir as string | null) ?? null),
  import_zotero_run: ({ dir }) => {
    if (runs.some((r) => r.source === "zotero")) fail("这个 Zotero 库已经导入过（21 条记录已在库里），没有重复导入。");
    return finishRun("zotero", dir as string, 3, { attachments: 13, notes: 4, annotations: 4, collections: 8, newTags: 9, filesCopied: 9, filesReused: 1, bytesCopied: 6_400_000, missingFiles: 1, trash: 4 });
  },
  import_file_preview: ({ path }) => filePreview(path as string),
  import_file_run: ({ path, skipDuplicates, intoCollection }) =>
    finishRun(filePreview(path as string).format, path as string, skipDuplicates ? 2 : 3, { skipped: skipDuplicates ? 1 : 0, notes: 1, collections: intoCollection ? 1 : 0, newTags: 2, attachments: 1, filesCopied: 1, bytesCopied: 840_000, skippedAttachments: 1 }),
  import_runs_list: () => runs.map(({ report: _, ...s }) => s),
  import_runs_get: ({ id }) => runs.find((r) => r.id === id) ?? fail("找不到这次导入的记录"),
  // 解析成文本、读书（mockBook.ts）
  ...bookHandlers,
  // 对话和原文层（mockChat.ts）
  chat_attach_drop: ({ names }) => ({
    files: (names as string[]).map((title) => ({ path: `/Users/mock/Downloads/${title}`, title, image: mediaOf(title) === "image" })),
    errors: [],
  }),
  chat_attach_pick: ({ paths }) => ({ files: (paths as string[]).map((path) => ({ path, title: path.split("/").pop(), image: mediaOf(String(path)) === "image" })), errors: [] }),
  chat_attach_exists: ({ paths }) => (paths as string[]).map((p) => !p.includes("/missing/")),
  chat_attach_open: () => null,
  ...chatHandlers,
  // 项目（mockProject.ts）
  ...projectHandlers,
  // 模型和用量（mockModel.ts）
  ...modelHandlers,
  // 设置 › Agent「对峙」（3.4.0 第 4 期）
  agent_confront_set: ({ on }) => setConfront(on),
  // 文献入库、盯着的文件夹（mockIntake.ts，2.0.0 第 17 期）
  ...intakeHandlers,
  // 系统对话框（@tauri-apps/plugin-dialog）：返回合成路径
  "plugin:dialog|open": (a) => {
    const o = (a.options ?? {}) as { directory?: boolean; multiple?: boolean; title?: string; filters?: unknown[]; defaultPath?: string };
    if (o.title === "附件") return ["/Users/mock/Downloads/Lindqvist 2021 - Open data.pdf", "/Users/mock/Downloads/示例.png"];
    if (o.title === "插入图片") return "/Users/mock/Downloads/示例.png";
    if (o.title === "导入 .xmind") return ["/Users/mock/Downloads/导图示例.xmind", "/Users/mock/Downloads/课程笔记.xmind"];
    // 文献库「＋ 新建 › 入库文件…」（2.0.0 第 17 期）
    if (o.multiple && o.title === "入库的文件") return ["/Users/mock/Downloads/Lindqvist 2021 - Open data.pdf", "/Users/mock/Downloads/refs.bib"];
    if (o.directory) {
      if (o.title?.includes("整库导出的文件夹")) return "/Users/mock/Documents/Sandbox/Pith Dev/exports/Pith 导出 20261109-130000";
      if (o.title?.includes("导出到")) return "/Users/mock/Documents/Sandbox/Pith Dev/exports";
      // 项目（2.0.0 第 2 期）：挂一个、换主文件夹
      if (o.title === "挂一个文件夹") return "/Users/mock/Documents/Sandbox/survey-2026";
      if (o.title === "主文件夹") return `/Users/mock/Archive/${String(o.defaultPath ?? "project").split("/").pop()}`;
      // 设置 › 文献库：盯着的文件夹（2.0.0 第 17 期）
      if (o.title === "盯着的文件夹") return "/Users/mock/Desktop/待读";
      return o.title?.includes("根目录") ? "/Users/mock/Documents/papers" : "/Users/mock/Documents/Sandbox/zotero-copy";
    }
    if ((o.filters as { extensions: string[] }[] | undefined)?.some((f) => f.extensions.includes("pdf"))) return "/Users/mock/Downloads/插入的样本.pdf";
    return o.filters ? "/Users/mock/Downloads/refs.bib" : "/Users/mock/Downloads/新下载的论文.pdf";
  },
};

// ---------- Word 集成 ----------

let wordInstalledAt: string | null = null;

function wordStatus() {
  const dataDir = "/Users/mock/Documents/Sandbox/Pith Dev";
  return {
    install: {
      record: wordInstalledAt ? { version: "0.2.0", hash: "mock", template: "/Users/mock/Library/Group Containers/UBF8T346G9.Office/User Content.localized/Startup.localized/Word/Pith.dotm", installedAt: wordInstalledAt } : null,
      upToDate: wordInstalledAt !== null,
      scriptInstalled: wordInstalledAt !== null,
      bridgeDataDir: wordInstalledAt ? dataDir : null,
      bridgeLaunchMissing: false,
      startupDir: "/Users/mock/Library/Group Containers/UBF8T346G9.Office/User Content.localized/Startup.localized/Word",
      scriptsDir: "/Users/mock/Library/Application Scripts/com.microsoft.Word",
      manualTemplate: null,
    },
    wordInstalled: true,
    servicePort: 51234,
    serviceError: null,
    rendererReady: true,
    dataDir,
    styles: citeStyles(),
  };
}

let importedStyles: { id: string; label: string; en: string; file: string; uri: string; kind: string; imported: boolean; parent?: string }[] = [];

function citeStyles() {
  const builtin = [
    { id: "gbt7714-2015-numeric", label: "GB/T 7714-2015 顺序编码制", en: "GB/T 7714-2015 (numeric)", kind: "numeric", locator: "after-brackets" },
    { id: "gbt7714-2015-author-date", label: "GB/T 7714-2015 著者-出版年制", en: "GB/T 7714-2015 (author-date)", kind: "author-date" },
    { id: "apa", label: "APA 第 7 版", en: "APA 7th edition", kind: "author-date" },
    { id: "chicago-author-date", label: "Chicago 著者-日期", en: "Chicago (author-date)", kind: "author-date" },
    { id: "gbt7714-2025-numeric", label: "GB/T 7714-2025 顺序编码制", en: "GB/T 7714-2025 (numeric)", kind: "numeric", locator: "after-brackets" },
  ].map((x) => ({ ...x, file: "", uri: `http://www.zotero.org/styles/${x.id}`, imported: false }));
  return [...builtin, ...importedStyles];
}

function pickInfo(i: MItem) {
  return {
    uid: i.uid,
    title: i.fields.title ?? "（无标题）",
    creators: i.creators.length > 1 ? `${i.creators[0].name} 等` : (i.creators[0]?.name ?? ""),
    year: i.fields.date ? Number(i.fields.date.slice(0, 4)) : null,
    container: i.fields.publicationTitle ?? null,
    itemType: i.itemType,
    inLibrary: true,
    inTrash: !!i.deletedAt,
  };
}

// 搜索窗预览：?mock&window=picker 是新插入；加 &edit 是编辑一处已有引文（预填两条，其中一条不在文献库里）
let pickerSession = new URLSearchParams(location.search).has("edit")
  ? {
      id: 1,
      editing: true,
      items: [
        { cite: { id: "U1", locator: "17", prefix: "参见" }, info: pickInfo(items[0]) },
        { cite: { id: "zotero-u-SYNTH006" }, info: { uid: "zotero-u-SYNTH006", title: "Open data for local labour markets", creators: "Lindqvist", year: 2021, container: null, itemType: null, inLibrary: false, inTrash: false } },
      ],
    }
  : { id: 1, editing: false, items: [] as { cite: { id: string; locator?: string; prefix?: string }; info: ReturnType<typeof pickInfo> }[] };

// 文献库 ⌘Z（2.0.0 第 9 期）：能撤的命令跑之前拍一份文献库的样子，撤销、重做就换回去
const UNDOABLE: Record<string, string> = {
  items_create: "新建条目", items_update: "改条目", items_set_field: "批量改", items_merge: "合并", attachments_rename: "改附件名",
  tags_add: "加标签", tags_remove: "去掉标签", tags_rename: "改标签名", tags_delete: "删标签",
  collections_create: "新建集合", collections_rename: "改集合名", collections_move: "挪集合", collections_add: "放进集合", collections_remove: "移出集合",
  trash_move: "移进回收站", trash_restore: "拿回来",
};
type Snap = { items: MItem[]; atts: MAtt[]; notes: MNote[]; colls: MColl[]; tags: [string, number][]; nextId: number };
const undone: { label: string; snap: Snap }[] = [];
const redone: { label: string; snap: Snap }[] = [];
const snapLib = (): Snap => structuredClone({ items, atts, notes, colls, tags: [...tagIds], nextId });
const putLib = (x: Snap) => {
  items.splice(0, items.length, ...x.items);
  atts.splice(0, atts.length, ...x.atts);
  notes.splice(0, notes.length, ...x.notes);
  colls.splice(0, colls.length, ...x.colls);
  tagIds.clear();
  x.tags.forEach(([k, v]) => tagIds.set(k, v));
  nextId = x.nextId;
};
handlers.library_undo = () => {
  const s = undone.pop();
  if (!s) return { label: null };
  redone.push({ label: s.label, snap: snapLib() });
  putLib(s.snap);
  return { label: s.label };
};
handlers.library_redo = () => {
  const s = redone.pop();
  if (!s) return { label: null };
  undone.push({ label: s.label, snap: snapLib() });
  putLib(s.snap);
  return { label: s.label };
};

// 对话里 Agent 的写工具（2.0.0 第 14 期，mockChat 的 lib）：改同一份假文献库；一次调用记一步 ⌘Z，撤销回答里那一行时从 ⌘Z 里拿掉
Object.assign(lib, {
  firstItems: (n: number) => items.filter((i) => !i.deletedAt).slice(0, n).map((i) => i.id),
  item: (id: number) => {
    const i = findItem(id);
    return { title: i.fields.title ?? "（无标题）", tags: [...i.tags], colls: named(i.collectionIds).map((c) => c.name) };
  },
  fields: (id: number) => {
    const i = items.find((x) => x.id === id);
    return i ? { title: i.fields.title ?? "（无标题）", fields: { ...i.fields }, gone: !!i.deletedAt } : { title: "", fields: {}, gone: true };
  },
  collectionId: (name: string) => liveColls().find((c) => c.name === name)?.id ?? null,
  run: (cmd: string, args: Args) => handlers[cmd](args),
  step: (label: string) => {
    const e = { label, snap: snapLib() };
    undone.push(e);
    redone.length = 0;
    return e;
  },
  drop: (e: object) => {
    const k = undone.indexOf(e as (typeof undone)[number]);
    if (k >= 0) undone.splice(k, 1);
  },
  removeCollection: (id: number) => {
    const k = colls.findIndex((c) => c.id === id);
    if (k >= 0) colls.splice(k, 1);
  },
});

// 文献入库（mockIntake.ts）：入库好了的条目写进同一份假文献库，带一个 PDF 附件
Object.assign(intakeLib, {
  create: (title: string, creator: string, year: string, pdf: string | null, extra: Record<string, string> = {}) => {
    const id = nextId++;
    items.push({ id, uid: `I${id}`, itemType: "journalArticle", fields: { title, ...(year ? { date: year } : {}), ...extra }, creators: creator ? [single(creator)] : [], tags: [], collectionIds: [], source: "intake", createdAt: now(), updatedAt: now(), deletedAt: null });
    if (pdf) atts.push({ id: nextId++, itemId: id, kind: "stored", title: "Full Text PDF", originalName: pdf, contentType: "application/pdf", status: "ok", size: 240_000, tags: [], collectionIds: [], createdAt: now(), deletedAt: null });
    return id;
  },
  title: (id: number) => findItem(id).fields.title ?? "（无标题）",
  fill: (id: number, field: string, value: string) => {
    const i = findItem(id);
    if (!i.fields[field]) i.fields[field] = value;
  },
  attach: (id: number, pdf: string) => void atts.push({ id: nextId++, itemId: id, kind: "stored", title: "Full Text PDF", originalName: pdf, contentType: "application/pdf", status: "ok", size: 240_000, tags: [], collectionIds: [], createdAt: now(), deletedAt: null }),
});

export async function installMockIpc() {
  const picker = new URLSearchParams(location.search).get("window") === "picker";
  mockWindows(picker ? "picker" : "main");
  mockIPC(
    (cmd, payload) => {
      const h = handlers[cmd];
      if (!h) throw `mock 里没有命令 ${cmd}`;
      if (UNDOABLE[cmd]) {
        undone.push({ label: UNDOABLE[cmd], snap: snapLib() });
        redone.length = 0;
      }
      return h((payload ?? {}) as Args);
    },
    { shouldMockEvents: true },
  );
  // 原始字节的 invoke（intake_upload）：mockIPC 只交 args，名字在头里，这里一起交给假后端
  const tauri = (window as unknown as { __TAURI_INTERNALS__: { invoke: (cmd: string, args?: unknown, options?: { headers?: HeadersInit }) => Promise<unknown> } }).__TAURI_INTERNALS__;
  const rawInvoke = tauri.invoke;
  tauri.invoke = (cmd, args, options) => {
    if (cmd !== "intake_upload") return rawInvoke(cmd, args, options);
    const name = new Headers(options?.headers).get("x-name");
    return rawInvoke(cmd, { bytes: args, name: name ? decodeURIComponent(name) : "" }, options);
  };
  const mockWebImage = `data:image/svg+xml,${encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="480" height="270" viewBox="0 0 480 270"><rect width="480" height="270" fill="#efe9dd"/><path d="M40 220 L140 120 L220 180 L320 70 L440 200" fill="none" stroke="#8a6f4e" stroke-width="6"/><text x="40" y="50" font-family="sans-serif" font-size="20" fill="#5a4a36">示例市地铁客流（合成）</text></svg>')}`;
  // rl-file 协议在浏览器里没有：按附件 id 给一份合成 PDF（blob 地址）。
  // 调阅读器时可以 ?mock&pdf=/local/某个.pdf：所有附件都打开这个文件（放在不进 Git 的 local/ 里）
  const internals = (window as unknown as { __TAURI_INTERNALS__: { convertFileSrc: (path: string, protocol?: string) => string } }).__TAURI_INTERNALS__;
  const realPdf = new URLSearchParams(location.search).get("pdf");
  const localPdfUrls = new Set<string>();
  const realFetch = window.fetch.bind(window);
  window.fetch = async (input, init) => {
    const response = await realFetch(input, init);
    if (typeof input !== "string" || !localPdfUrls.has(input) || !response.ok) return response;
    const bytes = await response.arrayBuffer();
    const hash = await crypto.subtle.digest("SHA-256", bytes);
    const headers = new Headers(response.headers);
    headers.set("X-Pith-Pdf-Sha256", Array.from(new Uint8Array(hash), (b) => b.toString(16).padStart(2, "0")).join(""));
    return new Response(bytes, { status: response.status, headers });
  };
  internals.convertFileSrc = (path) => {
    if (path.startsWith("map-image/")) {
      const [, map, ...file] = path.split("/");
      return mockMapImages.get(`${map}/xap:resources/${file.join("/")}`) ?? "";
    }
    // 网页里的图（1.3.0）：一张合成的示意图
    if (path.startsWith("web-image/") || path.startsWith("kb-image/")) return mockWebImage;
    if (realPdf?.startsWith("/local/")) {
      if (path.startsWith("kb-file/")) localPdfUrls.add(realPdf);
      return realPdf;
    }
    // 原文层的本机 PDF：也给合成的那份
    const id = path.startsWith("kb-file/") ? 9000 + Number(path.slice(8)) : Number(path);
    if (!samplePdfUrls.has(id)) {
      // 合成 PDF 只用标准字体（不含中文），标题用英文
      samplePdfUrls.set(id, URL.createObjectURL(new Blob([samplePdf(`Synthetic sample PDF #${id}`)], { type: "application/pdf" })));
    }
    const url = samplePdfUrls.get(id)!;
    if (path.startsWith("kb-file/")) localPdfUrls.add(url);
    return url;
  };
}
