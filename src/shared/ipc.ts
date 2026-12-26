// Rust 命令（src-tauri/src/lib.rs）的类型化封装。界面只经这里调用后端，不碰 SQL；业务规则只写在 Rust。
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { open, save } from "@tauri-apps/plugin-dialog";
import type { Field, OutlineItem, Plan, ReadAnnotation } from "@elenskye/engine-pdf-web";
import type { Rendered } from "@/cite/types";

export type AppInfo = {
  appVersion: string;
  isDev: boolean;
  dataDir: string;
  /** Studio：站主的文件（文献原件在它的 Library/） */
  studioDir: string;
  schemaVersion: number | null;
  latestSchema: number;
  startupError: string | null;
};

export type Overview = {
  items: number;
  trash: number;
  collections: number;
  tags: number;
  attachments: number;
  notes: number;
  missingFiles: number;
  /** 不在任何集合里的文献 */
  unfiled: number;
  /** 可能重复的组数 */
  duplicates: number;
  /** 联网补全后有待确认改动的文献 */
  review: number;
};

/** 列表看哪一部分 */
export type Scope =
  | { kind: "all" }
  | { kind: "unfiled" }
  | { kind: "collection"; id: number; includeChildren?: boolean }
  | { kind: "trash" }
  | { kind: "missing" }
  | { kind: "duplicates" }
  | { kind: "review" };

/** sort：added（回收站里是删除时间）| title | creator | year | type | relevance；不填 = 搜索时按相关度，否则加入时间新的在前 */
export type ListQuery = { scope: Scope; q?: string; tags?: string[]; itemType?: string | null; sort?: string | null; desc?: boolean };

/** 列表里的一行：文献，或独立附件 / 笔记；回收站里还有集合。 */
export type RowKind = "item" | "attachment" | "note" | "collection";

export type ListRow = {
  kind: RowKind;
  id: number;
  uid: string;
  /** 文献类型（Zotero 类型名）；附件为 MIME 类型 */
  itemType: string | null;
  title: string | null;
  firstCreator: string | null;
  creatorCount: number;
  year: number | null;
  containerTitle: string | null;
  createdAt: string;
  deletedAt: string | null;
  attachments: number;
  notes: number;
  missingFiles: number;
  /** 「可能重复」视图里的组号与原因 */
  group?: number;
  groupReason?: string;
  /** 搜索时 PDF 里的字命中了（1.2.0）：最相关的那一页 */
  pdfHit?: PdfHit;
};

/** PDF 里命中的一页：page 是物理页码（从 1 起），label 是印刷的页码；pages 是这篇一共几页命中 */
export type PdfHit = { attachmentId: number; page: number; label: string | null; snippet: string; pages: number };

export type Creator = { role: string; name: string; family: string | null; given: string | null; literal: string | null };
export type NamedRef = { id: number; name: string };
export type FieldValue = { name: string; value: string };
export type TagCount = { id: number; name: string; count: number };

/** kind：stored（存在本库）| linked_file | linked_url | embedded_image；status：ok | missing */
/** readable：能在 App 的阅读器里打开（PDF 且文件在） */
export type ChildAttachment = {
  id: number;
  title: string | null;
  kind: string;
  contentType: string | null;
  status: string;
  size: number | null;
  url: string | null;
  readable: boolean;
  annotationCount: number;
  /** 后台读字读到哪（只有能读的 PDF 有） */
  pdfText: PdfText | null;
};
/** 一份 PDF 后台读字读到哪：排着、在读、读完、要密码、读不了 */
export type PdfText = { status: "queued" | "reading" | "done" | "locked" | "failed"; done: number; pages: number };
export type ChildNote = { id: number; title: string | null; preview: string };

export type ItemDetail = {
  id: number;
  uid: string;
  itemType: string;
  title: string | null;
  creators: Creator[];
  /** 日期原文 */
  date: string | null;
  year: number | null;
  containerTitle: string | null;
  /** 「期刊 / 书名」用的字段；为 null 时这种类型没有这一栏 */
  containerField: string | null;
  doi: string | null;
  isbn: string | null;
  language: string | null;
  abstract: string | null;
  extra: string | null;
  /** 常用字段以外的全部字段 */
  otherFields: FieldValue[];
  tags: string[];
  collections: NamedRef[];
  attachments: ChildAttachment[];
  notes: ChildNote[];
  source: string | null;
  createdAt: string;
  updatedAt: string;
  deletedAt: string | null;
};

export type Parent = { kind: "item" | "note"; id: number; title: string | null };

export type AttachmentDetail = {
  id: number;
  uid: string;
  kind: string;
  title: string | null;
  originalName: string | null;
  originalPath: string | null;
  url: string | null;
  contentType: string | null;
  status: string;
  size: number | null;
  sha256: string | null;
  parent: Parent | null;
  tags: string[];
  collections: NamedRef[];
  note: string | null;
  annotationCount: number;
  readable: boolean;
  pdfText: PdfText | null;
  createdAt: string;
  deletedAt: string | null;
};

export type NoteDetail = {
  id: number;
  uid: string;
  title: string | null;
  text: string;
  parent: Parent | null;
  tags: string[];
  collections: NamedRef[];
  imageCount: number;
  createdAt: string;
  updatedAt: string;
  deletedAt: string | null;
};

export type CollectionDetail = { id: number; name: string; parentName: string | null; children: number; members: number; createdAt: string; deletedAt: string | null };

export type CollectionNode = { id: number; parentId: number | null; name: string; itemCount: number };

/** label：daily | manual | before-import | before-restore | before-v<N>。createdAt：本地时间 "YYYY-MM-DD HH:MM:SS"。 */
export type BackupInfo = { fileName: string; label: string; createdAt: string; size: number };

// ---- 整库导出与恢复 ----

/** 各表的行数（含回收站里的）；files / bytes：附件文件个数与总大小 */
export type LibraryCounts = { items: number; attachments: number; notes: number; annotations: number; collections: number; tags: number; files: number; bytes: number };

/** checks：自检，库里（source）↔ 按导出重建的库（stored），逐表 */
/** missingFiles：Studio 里找不到、没导出的原件（Library/、Sources/ 里的，相对 Studio 的路径） */
export type ExportReport = { path: string; counts: LibraryCounts; checks: Check[]; missingFiles: string[] };

/** exportedAt：UTC ISO；missingFiles：导出里没有、Studio 里也没有的原件个数 */
export type ExportPreview = { path: string; exportedAt: string; appVersion: string; schemaVersion: number; counts: LibraryCounts; missingFiles: number };

/** checks：从导出恢复时逐表核对，导出（source）↔ 库里（stored）；从备份恢复为空。
 *  safetyBackup：恢复前自动做的备份；filesCopied：放回 Studio 的原件；filesKept：Studio 里那个位置已有内容不同的文件，没覆盖；
 *  missingFiles：恢复后库里记着、Studio 里没有的原件 */
export type RestoreReport = {
  source: string;
  safetyBackup: string | null;
  fromSchema: number;
  toSchema: number;
  counts: LibraryCounts;
  checks: Check[];
  filesCopied: number;
  filesKept: number;
  missingFiles: number;
};

// ---- 导入 ----

export type FileIssue = { key: string | null; title: string | null; parentTitle: string | null; reason: string; inTrash: boolean };

export type ZoteroPreview = {
  dir: string;
  clientVersion: string | null;
  userdataVersion: number | null;
  versionTested: boolean;
  items: number;
  attachments: number;
  notes: number;
  annotations: number;
  collections: number;
  tags: number;
  trashItems: number;
  trashCollections: number;
  groupLibraries: number;
  files: number;
  bytes: number;
  missingFiles: FileIssue[];
  baseRelative: number;
  alreadyImported: number;
  zoteroRunning: boolean;
  warnings: string[];
  blocked: string | null;
};

export type FilePreview = {
  path: string;
  fileName: string;
  /** bibtex | ris | csl-json */
  format: string;
  records: number;
  byType: { itemType: string; count: number }[];
  duplicates: { index: number; title: string | null; reason: string }[];
  samples: string[];
  notes: number;
  warnings: string[];
};

export type ImportStats = {
  items: number;
  attachments: number;
  notes: number;
  annotations: number;
  collections: number;
  newTags: number;
  filesCopied: number;
  filesReused: number;
  bytesCopied: number;
  missingFiles: number;
  /** BibTeX file / RIS L1 里写着、没收进来的附件 */
  skippedAttachments: number;
  trash: number;
  skipped: number;
};

export type Check = { category: string; label: string; source: number; stored: number; ok: boolean; diff?: string[] };

export type ImportReport = {
  checks: Check[];
  sourceChecks: Check[];
  missingFiles: FileIssue[];
  fileWarnings: FileIssue[];
  notMigrated: { label: string; count: number }[];
  skipped: string[];
  warnings: string[];
};

/** source：zotero | bibtex | ris | csl-json */
export type RunSummary = { id: number; source: string; sourcePath: string | null; backupFile: string | null; startedAt: string; finishedAt: string | null; stats: ImportStats };
export type RunDetail = RunSummary & { report: ImportReport };

// ---- 编辑 ----

/** 操作对象：列表里的一行 */
export type Target = { kind: RowKind; id: number };
export type CreatorInput = { role: string; family?: string | null; given?: string | null; literal?: string | null };
/** fields：字段名 → 新值（空字符串 = 删除）；虚拟名 title / date / container 落到这条文献实际用的字段 */
export type ItemPatch = { itemType?: string; fields?: Record<string, string>; creators?: CreatorInput[] };
export type DeleteReport = { records: number; filesRemoved: number; backupFile: string | null };

// ---- 阅读 ----

/** 阅读位置，键与 Zotero 的阅读状态相同；top / left 为 PDF 坐标（pt） */
export type ReadingState = { pageIndex: number; scale?: number | string; top?: number; left?: number; rotation?: number };

/** readonly：不为空 = 只能看不能加标注，值是原因 */
export type ReaderDoc = { id: number; title: string; parent: Parent | null; size: number | null; readonly: string | null; state: ReadingState | null; fileSha256: string | null };

/** 位置与 Zotero 同格式：PDF 坐标（pt，原点左下），rects 每个 [x1, y1, x2, y2]；ink 为 paths（每笔 [x, y, x, y, …]）、width；
 *  文本框（text）多 fontSize；形状（shape，Pith 自己的）多 shape、width，直线和箭头多 points [x1, y1, x2, y2] */
export type AnnotationPosition = {
  pageIndex: number;
  rects?: number[][];
  paths?: number[][];
  width?: number;
  fontSize?: number;
  shape?: "rectangle" | "ellipse" | "line" | "arrow";
  points?: number[];
  /** 文字标注跨到下一页（Zotero 的格式）：下一页上的框 */
  nextPageRects?: number[][];
};

export type Annotation = {
  id: number;
  uid: string;
  /** highlight | underline | strikeout | note | text（文本框）| ink | shape | image（Zotero 的框选） */
  kind: string;
  pageIndex: number;
  pageLabel: string | null;
  position: AnnotationPosition | null;
  sortKey: string;
  text: string | null;
  comment: string | null;
  color: string | null;
  tags: string[];
  authorName: string | null;
  isExternal: boolean;
  editable: boolean;
  createdAt: string;
  updatedAt: string;
};

/** 新建标注：rects 是选区的原始矩形（PDF 坐标，未合并），合并、取整、排序键都由 Rust 做 */
export type NewAnnotation = {
  attachmentId: number;
  kind: "highlight" | "underline" | "strikeout" | "note" | "text" | "ink" | "shape";
  pageIndex: number;
  pageLabel: string | null;
  pageBox: [number, number, number, number];
  rects: [number, number, number, number][];
  text?: string | null;
  comment?: string | null;
  color?: string | null;
  charOffset?: number | null;
  /** 手绘：几笔 [x, y, x, y, …] */
  paths?: number[][];
  /** 手绘、形状的线宽（pt） */
  width?: number;
  /** 文本框的字号（pt） */
  fontSize?: number;
  shape?: "rectangle" | "ellipse" | "line" | "arrow";
  /** 直线、箭头 [x1, y1, x2, y2] */
  points?: [number, number, number, number];
  /** 文字标注跨到下一页：下一页上的框（未合并）和下一页的页面框 */
  nextPageRects?: [number, number, number, number][];
  nextPageBox?: [number, number, number, number];
};

/** 拉了大小的新位置：文本框、矩形、椭圆一个框；直线、箭头再给起点终点；手绘给笔画（笔数、点数不变） */
export type Reshaped = { rects?: [number, number, number, number][]; points?: [number, number, number, number]; paths?: number[][] };
/** moved：挪了 [dx, dy]（PDF 坐标；便签、文本框、手绘、形状）；reshaped：拉了大小 */
export type AnnotationPatch = { color?: string; comment?: string; text?: string; moved?: [number, number]; reshaped?: Reshaped };

/** 阅读器里查找的结果（engine-pdf 的 find，Web 套件的 FindResult 一样的样子） */
/** 1.2.0 第 5 期：整理、填表要的（页数、有没有密码、表单字段、PDF 自己的目录） */
export type PdfInfo = { pages: number; encrypted: boolean; fields: Field[]; outline: OutlineItem[] };
/** 改出来的是哪种（新附件标题后面写「整理过」「填好的」「签好的」「去掉密码」） */
export type CopyMade = "organized" | "filled" | "signed" | "unlocked";
export type CopyRequest = { made: CopyMade; plan: Plan; sources: string[] };
export type Copied = { id: number; title: string; annotations: number; flattened: boolean };
export type LockRequest = { path: string; password: string; restrict: boolean; withMarks: boolean };
/** 存下来的签名：text {text, fontFamily}；draw {strokes, width, height, thickness}；image {dataUrl} */
export type SignatureKind = "text" | "draw" | "image";
export type SavedSignature = { id: number; kind: SignatureKind; data: Record<string, unknown>; createdAt: string; usedAt: string | null };
export type ReaderFound = {
  hits: { location: { page: number; label?: string; rects: PdfRect[] }; before: string; matched: string; after: string; how: "phrase" | "words"; source: "text" | "ocr" }[];
  total: number;
  truncated: boolean;
};

// ---- 联网补全 ----

/** enabled：null = 还没问过用户（第一次用前要先说明联网范围） */
export type MetadataSettings = { enabled: boolean | null; auto: boolean; email: string | null };
export type MetadataSettingsPatch = { enabled?: boolean; auto?: boolean; email?: string };

/** 后台队列的进度；run 每开始一轮加一 */
export type LookupProgress = {
  running: boolean;
  run: number;
  total: number;
  done: number;
  filledItems: number;
  filledFields: number;
  conflictItems: number;
  notFound: number;
  failed: number;
  skipped: number;
  stopped: string | null;
  finishedAt: string | null;
};

/** field：Zotero 字段名，另有 creators / itemType。kind：fill | conflict。
 *  state：applied（已自动填）| pending（待确认）| accepted | ignored | undone | kept（要撤销时已被改过） */
export type LookupChange = { field: string; current: string | null; found: string; kind: "fill" | "conflict"; state: string };

export type LookupView = {
  id: number;
  itemId: number;
  /** doi:… / isbn:… */
  identifier: string;
  /** import | edit | manual | add */
  trigger: string;
  /** found | not_found | failed */
  status: string;
  /** crossref / datacite / openlibrary … */
  source: string | null;
  message: string | null;
  changes: LookupChange[];
  createdAt: string;
  updatedAt: string;
};

/** 「按编号添加」的结果；后三样是没成的，照写的原样 */
export type AddReport = {
  created: number[];
  existing: { itemId: number; title: string | null }[];
  notFound: string[];
  offline: string[];
  invalid: string[];
};

// ---------- Word 集成 ----------

export type WordInstallRecord = { version: string; hash: string; template: string | null; installedAt: string };

export type WordInstallStatus = {
  record: WordInstallRecord | null;
  /** 已装的模板就是这个版本的 Pith 生成的 */
  upToDate: boolean;
  scriptInstalled: boolean;
  /** 已装的桥接脚本连的数据目录（开发版与正式版不同） */
  bridgeDataDir: string | null;
  /** 桥接脚本要启动的 Pith 已不在原处，要「更新」 */
  bridgeLaunchMissing: boolean;
  startupDir: string;
  scriptsDir: string;
  /** 写不进 Word 启动文件夹时，等用户手动放的模板 */
  manualTemplate: string | null;
};

export type CiteStyle = {
  id: string;
  /** 中文名；导入的样式是它自己的标题 */
  label: string;
  /** Word 里显示的名字 */
  en: string;
  file: string;
  /** CSL 文件里的 <id> */
  uri: string;
  kind: string;
  /** after-brackets：页码标在方括号外「[2]17」 */
  locator?: string;
  imported: boolean;
  /** 导入的依赖样式：母样式 ID */
  parent?: string;
};

export type ImportedStyle = { style: CiteStyle; replaced: boolean };

/** 置顶搜索窗里的一条文献 */
export type PickInfo = {
  uid: string;
  title: string;
  creators: string;
  year: number | null;
  container: string | null;
  itemType: string | null;
  inLibrary: boolean;
  inTrash: boolean;
};

/** 引文里的一条文献（Rust 的 CiteItemRef）：不认识的字段（Zotero 转换来的）原样带回 */
export type CiteRef = { id: string; locator?: string; label?: string; prefix?: string; suffix?: string; "suppress-author"?: boolean; [key: string]: unknown };

export type PickerSession = { id: number; editing: boolean; items: { cite: CiteRef; info: PickInfo }[] };

export type PickerDone = { kind: "cancel" } | { kind: "remove" } | { kind: "items"; items: CiteRef[] };

export type ZoteroStats = { citations: number; converted: number; items: number; inLibrary: number; fromDocument: number; missing: number; edited: number };

export type ZoteroDocPreview = {
  found: { codes: string[]; bibliography: boolean; bibliographyTexts: string[]; fields: number; zoteroStyle: string | null; noteStyle: boolean; hasPith: boolean };
  stats: ZoteroStats;
  /** Zotero 的样式在 Pith 里对应的样式（中文名）；null：没有对应的 */
  style: string | null;
  out: string;
};

export type TextDiff = { index: number; zotero: string; pith: string };

export type ZoteroConvertReport = {
  stats: ZoteroStats;
  notes: string[];
  bibliography: boolean;
  zoteroStyle: string | null;
  style: string;
  styleNote: string | null;
  left: number;
  sameCitations: number;
  citationDiffs: TextDiff[];
  zoteroEntries: number;
  sameEntries: number;
  entryDiffs: TextDiff[];
};

export type WordStatus = {
  install: WordInstallStatus;
  wordInstalled: boolean;
  servicePort: number | null;
  serviceError: string | null;
  rendererReady: boolean;
  dataDir: string;
  styles: CiteStyle[];
};

export type WordInstallReport = { status: WordInstallStatus; templateError: string | null };

// ---------- 用量账本（结构照 src-tauri/src/agent/） ----------

export type AgentTokens = { input: number; output: number; cacheRead: number; cacheWrite: number };

/** 用量账本里的一次模型调用。at：UTC ISO（与库里的时间同格式）；purpose：chat、compact、chat_web、intake、map_ai、pdf_mathpix、audio_transcribe，以前的见 UsageSettings */
export type AgentCall = {
  at: string;
  purpose: string;
  model: string;
  tokens: AgentTokens;
  costUsd: number;
  /** 中断或出错时按估计记 */
  estimated: boolean;
  /** 模拟模型：不联网、不花钱 */
  mock: boolean;
  note: string | null;
  requestId: string | null;
};

/** keychain：macOS 钥匙串；memory：只在这次运行的内存里；file：PITH_API_KEY_FILE 指的文件（界面不能改） */
export type AgentKeyPlace = "keychain" | "memory" | "file";

// ---------- 文本层：解析好的书（Rust：src-tauri/src/concept/、crates/concept-engine） ----------

export type ConceptRole = "body" | "heading" | "sidenote" | "note" | "guide" | "matter";
export type ConceptUnitKind = "book" | "chapter" | "section" | "part" | "container" | "guide" | "notes" | "matter";
export type ConceptNumbering = "glasgow" | "chapter" | "plain";

export type ConceptRoleCounts = { body: number; heading: number; sidenote: number; note: number; guide: number; matter: number };
export type ConceptUnitPreview = { index: number; key: string; label: string; kind: ConceptUnitKind; depth: number; counts: ConceptRoleCounts; pages: [string, string] | null; first: string };
export type ConceptPreview = {
  title: string;
  language: string;
  format: string;
  numbering: ConceptNumbering | null;
  pageSource: string;
  hasPages: boolean;
  totals: ConceptRoleCounts;
  paragraphs: number;
  chars: number;
  units: ConceptUnitPreview[];
  warnings: string[];
};

export type ConceptTextSummary = {
  uid: string;
  title: string;
  language: string;
  format: string;
  itemId: number | null;
  itemTitle: string | null;
  attachmentId: number | null;
  numbering: string;
  hasPages: boolean;
  originalUid: string | null;
  translationUid: string | null;
};

/** `existing`（这个附件已经解析过的文本 uid）不为空：确认后走 conceptTextReparse（就地替换），不再存第二份 */
export type ConceptTextPreview = { ticket: number; preview: ConceptPreview; candidates: ConceptTextSummary[]; existing: string | null; converter: string | null; mock: boolean };
export type ConceptPrepared =
  | ({ kind: "epub" } & ConceptTextPreview)
  | { kind: "pdf"; ticket: number; pages: number; limit: number; overLimit: boolean; hasMathpix: boolean; costUsd: number; budgetUsd: number; monthSpentUsd: number; mock: boolean; existing: string | null };
export type ConceptReparseReport = { uid: string; backup: string; paragraphs: number };
export type ConceptReparseResult = { summary: ConceptTextSummary; report: ConceptReparseReport };

/** 解析成文本的设置：PDF 超过多少页提示改用 EPUB、Mathpix 的接口地址 */
export type ConceptTextSettings = { pdfPageLimit: number; mathpixBase: string | null };
export type ConceptTextSettingsView = { settings: ConceptTextSettings; mathpixPageUsd: number; pdfPageRange: [number, number] };

export type ConceptUnitInfo = {
  index: number;
  key: string;
  label: string;
  body: number;
  sidenotes: number;
  notes: number;
  pages: [string, string] | null;
};

export type ConceptTextView = {
  summary: ConceptTextSummary;
  units: ConceptUnitInfo[];
  translation: ConceptTextSummary | null;
};

export type ConceptPageBreak = { at: number; page: string };
type BookPosition = { text: string; unit: number; seq: number };
export type PassageAt = { material: string; passage: number; book: (BookPosition & { title: string; original: BookPosition | null }) | null };
export type ConceptPara = {
  seq: number;
  key: string;
  role: ConceptRole;
  text: string;
  page: string | null;
  breaks: ConceptPageBreak[];
  attached: number | null;
  /** 对齐的另一边（seq）：一段可能对着几段，没对上是空的 */
  partners: number[];
};

export type ConceptUnitView = {
  unit: ConceptUnitInfo;
  paragraphs: ConceptPara[];
  translation: ConceptPara[];
  aligned: boolean;
};

export type LocalServiceModel = { key: string; id: string; name: string; context: number; dimension: number | null; query: string | null; task: string | null; candidates: number | null; documentTokens: number | null; queryTokens: number | null };

/** 本机模型（Studio/LLM 里的向量和重排模型）的状态 */
/** 设置 › 命令行工具（3.0.0）：Studio/CLI/ 里的一个工具。版本、登录只看文件 */
export type CliTool = "codex";
export type CliToolView = {
  id: CliTool;
  name: string;
  installed: boolean;
  version: string | null;
  /** CLI/<工具>/ */
  dir: string;
  login: boolean;
  running: boolean;
  /** 下载的进度 0–1；跑命令时 null */
  progress: number | null;
  /** 上一回没成的原因 */
  error: string | null;
};
/** `cli-changed` 事件也带这一份 */
export type CliStatus = { tools: CliToolView[]; path: boolean; bin: string };

export type OutsideFamily = "claude" | "chatgpt" | "gemini" | "agy" | "muse" | "other";
export type PithToolFamily = "pith" | OutsideFamily;
export type EngineCaller = "pomelo" | PithToolFamily;
export type EngineToolsMatrix = {
  callers: { id: EngineCaller; name: string; kind: "app" | "agent" }[];
  groups: {
    engine: string;
    title: string;
    tools: {
      name: string;
      title: string;
      paid: boolean;
      cells: { caller: EngineCaller; on: boolean; locked: boolean; lock: "pith" | "paid" | null; calls: number }[];
    }[];
  }[];
  services: { title: string; engine: string; service: string; spent: number; limit: number }[];
  warning: string | null;
  problem: string | null;
};

export type PithToolCell = {
  family: PithToolFamily;
  enabled: boolean;
  calls: number;
  level?: PermLevel;
  auto?: boolean;
};
export type PithToolRow = { name: string; title: string; paid: boolean; cells: PithToolCell[] };
export type PithToolsMatrix = {
  families: { slug: PithToolFamily; label: string; seen: boolean; client: string | null }[];
  /** 一类一组（脉、文献库……），设置页里能整类折起来 */
  groups: { title: string; tools: PithToolRow[] }[];
  /** 给客户端填的命令和参数 */
  command: string;
  args: string[];
};

export type McpRemotePair = { code: string; until: number; seconds: number };
export type McpRemoteAsk = { id: string; name: string; family: OutsideFamily; pair: string };
export type McpRemoteView = {
  on: boolean;
  host: string;
  url: string;
  state: "off" | "starting" | "on" | "failed";
  error: string | null;
  grants: { id: string; name: string; family: OutsideFamily; used: number }[];
  pair: McpRemotePair | null;
};

export type LocalStatus = {
  mode: "real" | "mock" | "off";
  dir: string;
  embedding: LocalServiceModel | null;
  rerank: LocalServiceModel | null;
  embeddingRunning: boolean;
  rerankRunning: boolean;
  issue: string | null;
};

// ---------- 接口、模型预设和用量（1.3.4 起预设制，src-tauri/src/gateway/） ----------

/** 九个接口。中国的几家（aliyun、stepfun、kimi、deepseek）走中国站、按人民币计价 */
export type ModelProvider = "anthropic" | "openai" | "google" | "meta" | "aliyun" | "stepfun" | "kimi" | "deepseek" | "openrouter";
export type ApiKeyWhich = "anthropic" | "deepseek" | "openai" | "mathpix" | "google" | "meta" | "aliyun" | "stepfun" | "kimi" | "openrouter" | "parallel" | "qianfan" | "openalex" | "tavily";
/** always 一直想（只能调强度）；switch 能关；never 不想 */
export type ModelThinking = "always" | "switch" | "never";
export type ModelCurrency = "usd" | "cny";
/** 认得的思考强度，从浅到深 */
export const EFFORTS = ["none", "minimal", "low", "medium", "high", "xhigh", "max"] as const;
/** 站主填的一个模型（价格按 currency：每百万 token） */
export type ModelDef = {
  provider: ModelProvider;
  /** 接口里的名字（deepseek-flash、qwen4-max；OpenRouter 写 厂家/模型） */
  apiModel: string;
  /** 显示名；空着用接口里的名字 */
  label: string;
  /** 最大输入（上下文） */
  context: number;
  /** 最大输出（思考算在里面） */
  maxOutput: number;
  thinking: ModelThinking;
  efforts: string[];
  defaultEffort: string | null;
  vision: boolean;
  currency: ModelCurrency;
  input: number;
  output: number;
  cacheRead: number;
  /** 超过 tokens 个 token 的请求整条换这一档价 */
  above: { tokens: number; input: number; output: number; cacheRead: number } | null;
  /** Anthropic 能关思考的模型关的写法（disabled / between_tools） */
  off?: string | null;
};
export type ModelItemView = { id: string; label: string; def: ModelDef; ready: boolean; presets: string[] };
/** 用在哪的格子：对话、导入文献库、三档子代理 */
export type PresetSlot = "chat" | "import" | "subagent_worker" | "subagent_member" | "subagent_auditor" | "map" | "reader";
export type Preset = { id: string; name: string; model: string; think: boolean; effort: string | null; note: string };
export type PresetView = Preset & {
  modelLabel: string;
  provider: ModelProvider | null;
  /** 实际发的强度（预设没写的是模型的默认；能关的关了是 null） */
  effort: string | null;
  ready: boolean;
  slots: PresetSlot[];
  /** 美元单价（人民币的已经折好），比贵不贵 */
  inputUsd: number;
  outputUsd: number;
  /** 照模型填的币种写的单价（中国的几家是人民币） */
  currency: ModelCurrency;
  input: number;
  output: number;
};
export type SlotView = { id: PresetSlot; label: string; preset: string };
export type ModelProviderView = {
  id: ModelProvider;
  label: string;
  ready: boolean;
  key: ApiKeyWhich | null;
  keyPlace: AgentKeyPlace | null;
  /** 按人民币计价（中国的几家） */
  cny: boolean;
  /** 清单里有几个模型在这个接口上 */
  models: number;
};
export type ModelKeyView = { which: ApiKeyWhich; label: string; has: boolean; place: AgentKeyPlace };
export type ModelStatus = {
  /** 开发版、测试：模拟模型，不联网、不花钱 */
  mock: boolean;
  providers: ModelProviderView[];
  otherKeys: ModelKeyView[];
  /** 装好的 engine（agent-engine）：版本、给模型几个工具；没装 version 是 null */
  engine: { version: string | null; tools: number };
  models: ModelItemView[];
  presets: PresetView[];
  slots: SlotView[];
  /** 1 美元 = 多少元 */
  cnyPerUsd: number;
  budgetUsd: number;
  /** 对话一回最多几轮（5–200，默认 40） */
  rounds: number;
  /** 能填的范围 [下限, 上限]（规矩在 Rust，存之前夹到这里） */
  budgetRange: [number, number];
  roundsRange: [number, number];
  rateRange: [number, number];
};
export type UsageSlice = { key: string; label: string; usd: number; calls: number };
export type UsageCall = AgentCall & { provider: string; kind: string; searches: number; conversation?: string | null };
export type UsageSummary = {
  month: string;
  spentUsd: number;
  budgetUsd: number;
  mock: boolean;
  ledgerError: string | null;
  byProvider: UsageSlice[];
  /** 本月每天（1 号起） */
  days: number[];
  cache: { input: number; read: number; write: number; hitRate: number };
  recent: UsageCall[];
  conversationUsd: number | null;
};

// ---------- 对话、提示词、原文层（1.1.0 起回答是 Agent 循环，src-tauri/src/harness/） ----------

/** 历史对话可能留下的技能标识 */
export type SkillId = string;

export type ChatSummary = {
  uid: string;
  title: string;
  skill: SkillId | null;
  /** 生长阶段：0 发芽、1 生长、2 常青 */
  stage: number;
  /** 属于哪个项目（项目的 uid；2.0.0 第 2 期） */
  project?: string | null;
  createdAt: string;
  updatedAt: string;
};

/** 状态行的一格：Agent 图标 + 一句话 */
export type ChatStep = { agent: string; text: string; delegate?: { id: string; phase: "start" | "work" | "done" } };
/** 页边注（1.1.0 第 3 期起是真的：回答里的 [P123] 换成 [n]，这是那一段原文） */
export type ChatCite = {
  n: number;
  kind: string;
  src: string;
  loc: string;
  text: string;
  translation?: string | null;
  translationLoc?: string | null;
  material?: string | null;
  passage?: number | null;
  item?: number | null;
  /** 网页（1.1.0 第 4 期，回答里的 [W12]）：网址、取回的那一页 */
  url?: string | null;
  webPage?: number | null;
  /** 出自文献库的 PDF（1.2.0 第 3 期）：附件、物理页码；「在阅读器里打开」跳到那一页、亮出这一段 */
  attachment?: number | null;
  pdfPage?: number | null;
  /** 出自原文层的本机 PDF（1.3.0 第 5 期，`kb_files.id`）：「在阅读器里打开」只看 */
  file?: number | null;
  /** 这一段后面的图（1.3.0）：网页和本机原文里的（`api.pictureUrl`） */
  images?: KbPicture[];
  /** 出自原文层的本机文件（1.3.0 第 3 期）：「打开原文件」 */
  openFile?: boolean;
  /** 是哪一段（P123 / W45，2.0.3）：n 是整段对话连着编的号，同一段在这一支里同一个号 */
  handle?: string;
};
export type ChatDelivery = { kind: string; title: string; desc: string; meta: string; body?: string };
/** ASK 卡（2.0.0 第 5 期，照 Claude Code 的 AskUserQuestion）：1–4 题；kind 是 spend：花钱的确认，只有「允许 / 不要」；confirm（第 6 期）：挂文件夹、撤销时文件又被改过这类 Pith 自己要问的，只有给的几项。
 *  id：这张卡的号（旧的卡没有），回答时带回去，后端核对答的是不是这一张 */
export type AskChoice = { label: string; description?: string; preview?: string };
export type AskQuestion = { question: string; header: string; multiSelect: boolean; options: AskChoice[] };
/** whole：改库卡只能整张要或不要（Word 开着的那份对不回请求里哪一项时） */
/** checked：改库卡再出一次（「先关 Word」）时站主上次勾的那几项，没有是全勾 */
export type AskCard = { questions: AskQuestion[]; kind?: string; id?: string; tool?: string; title?: string; changes?: ChangeItem[]; spend?: ChangeSpend | null; whole?: boolean; checked?: string[] };
export type AskPicked = { picked: string[]; other: string; note: string };
export type AskAnswer = { skipped: boolean; items: AskPicked[] };
/** 改库卡（kind = change，2.0.0 第 14 期）的一项：改的是谁、改哪、原来的（删除线）、改成的（加粗）；null 是没有（新加的、删掉的） */
export type ChangeItem = { id: string; target: string; field: string; before: string | null; after: string | null; op?: unknown };
/** 改库卡做的时候还要花钱（不画：后端另出花钱卡） */
export type ChangeSpend = { usd: number | null; overBudget: boolean; what: string };
/** 答改库卡：勾了哪几项（项的 id）；全不勾 = 不要，库不变 */
export type ChangeAnswer = { kind: "change"; checked: string[]; skipped?: boolean };
/** 一回里问过的一张：答了带回答；retired：没回答、直接说了别的 */
export type ChatAsked = { card: AskCard; callId: string; answer?: AskAnswer | ChangeAnswer | null; retired?: boolean };
/** 回答里的改动行（2.0.0 第 14 期）：Auto 做的、改库卡确认后做的，一次调用一行；summary 是整句（「加减标签 · 改了 3 条」）；
 *  undoable：能不能撤（没改成什么的不能，不画「撤销」）；undone：撤过了 */
/** lab：写成的是一个实验，画成点得开的卡 */
export type ChatChange = { id: string; tool: string; summary: string; undoable: boolean; undone: boolean; lab?: { id: string; name: string; title: string } | null };
/** 写的工具的权限（2.0.0 第 14 期）：never 模型看不到、ask 出改库卡、auto 直接做 */
export type PermLevel = "never" | "ask" | "auto";
/** Studio 的斜杠技能。 */
export type SkillFile = { name: string; description: string; title: string; path: string | null; icon?: string };
/** done 写完 / asked 问了你 / limit 轮数到了 / looping 打转 / stopped 停了 / budget 月上限 / refusal 拒答 / truncated 被截断 / error 出错 */
export type ChatEnding = "done" | "asked" | "limit" | "looping" | "stopped" | "budget" | "refusal" | "truncated" | "error";
/** 一条消息的内容：你说的只有 text；Pith 的是状态行、段落（[n] 是编号）、出处、问题卡、交付卡，和这一回用的模型、花的钱、怎么结束的 */
export type ChatBody = {
  text?: string;
  /** 站主这一句用了斜杠命令（/init） */
  command?: ChatCommand | null;
  /** 站主这一句 @ 点名的以前的对话（2.0.0 第 11 期） */
  refs?: ChatRef[];
  mock?: boolean;
  steps?: ChatStep[];
  paragraphs?: string[];
  cites?: ChatCite[];
  /** 这一回问过的 ASK 卡 */
  asks?: ChatAsked[];
  /** 停在最后一张卡上等你 */
  waiting?: boolean;
  delivery?: ChatDelivery | null;
  /** 这一回改了项目里的哪些文件（2.0.0 第 6 期）：回答下面「撤销」 */
  undo?: ChatUndo | null;
  /** 这一回更改了哪些文献库条目（2.0.0 第 14 期）：一行「改了 3 条 · 撤销」 */
  changes?: ChatChange[];
  /** 任务清单（2.0.0 第 11 期） */
  plan?: ChatPlanItem[];
  model?: string;
  costUsd?: number;
  ending?: ChatEnding;
  note?: string | null;
  /** auditor 交回的反方意见（3.4.0 第 4 期，对峙 Hook）：一轮一条，编号已换成这一支的 [n] */
  rebuttals?: ChatRebuttal[];
};
/** 一轮反方意见：第几轮、实际回答的模型（接口里的名字）和它在预设里的显示名（找不到是空的）、摘要原文 */
export type ChatRebuttal = { round: number; model: string; label: string; text: string };
/** variants：站主这一句重答过（2.0.0 第 10 期），看着的是第几版（index 从 1 起）、每一版站主那一句的位置 */
export type ChatMessage = { position: number; author: string; body: ChatBody; createdAt: string; variants?: { index: number; positions: number[] } | null };
/** 压过的地方（2.0.0 第 10 期）：盖到 upto 那一条（含），后面画一条细线，点开看摘要（编号是这一支连着编的 [n]，2.0.3） */
export type ChatSummaryMark = { upto: number; text: string };
/** 小环（2.0.0 第 10 期）：窗口多大、各块估多少；到 threshold（比例）下一回发之前自动压 */
export type ChatContext = { window: number; system: number; tools: number; summary: number; chat: number; used: number; threshold: number; canCompact: boolean };
/** 一回改的文件（kind：create 新建 / modify 改 / delete 删；主文件夹里是相对路径）；undone：撤销过了 */
export type ChatUndo = { project: string; files: { path: string; kind: "create" | "modify" | "delete" }[]; undone?: boolean };

export type StudioHit = { kind: "note" | "form" | "chat" | "skill" | "report" | "deck" | "lab"; key: string; tool: "pith_read" | "ppt_read"; path: string; title: string; snippet: string };

/** 待办、问卷（notes/form.rs）。文字都是一小段 Markdown */
export type FormItem = { n: number; depth: number; on: boolean; text: string; due: string | null; detail: string };
export type FormQuestion = {
  n: number; title: string; ask: "single" | "multi" | "matrix" | "text" | "prose"; max: number | null; hint: string;
  options: { text: string; detail: string; on: boolean; rec: boolean }[];
  scale: string[]; rows: { text: string; cells: ({ on: boolean; rec: boolean } | null)[] }[];
  answer: string;
};
export type NoteForm = {
  kind: "todo" | "survey"; due: string | null; submitted: string | null; done: number; total: number;
  groups: { title: string; due: string | null; done: number; total: number; blocks: ({ text: string } | { item: FormItem })[] }[];
  pages: { title: string; lead: string; questions: FormQuestion[]; note: string }[];
};
/** 填一处。label 是那一处的字：文件这中间换了样就对不上，不写 */
export type Fill =
  | { op: "tick"; n: number; label: string; on: boolean }
  | { op: "pick"; q: number; n: number; label: string; on: boolean }
  | { op: "cell"; q: number; row: number; col: number; label: string; on: boolean }
  | { op: "answer"; q: number; label: string; text: string }
  | { op: "note"; page: number; label: string; text: string }
  | { op: "suggest"; page: number | null }
  | { op: "submit" };

/** 双链指的点：种类和 key 同脉上的点；待办、问卷不上脉，key 是路径 */
export type NoteLink = { kind: GraphKind | "form"; key: string; title: string };
/** 阅读器读的一份 Studio Markdown（字段没有的是 null） */
export type NoteDoc = {
  /** Studio 相对路径 */
  path: string;
  /** 这份的版本，`noteFill` 交回去核对 */
  rev: string;
  kind: "note" | "form" | "chat" | "skill" | "file";
  id: string | null;
  title: string;
  claim: string | null;
  confidence: string | null;
  as_of: string | null;
  /** 哪一家，已经换成给人看的名字（ChatGPT）；认不出的照原样 */
  client: string | null;
  model: string | null;
  created: string | null;
  updated: string | null;
  /** 笔记编号，是哪一篇查 links */
  supersedes: string[] | null;
  superseded_by: string[] | null;
  /** 头部 `lab` 原样转成的 JSON */
  lab: unknown;
  /** 快照的那个实验；删了的是 null */
  shot: NoteLink | null;
  body: string;
  /** 待办、问卷才有 */
  form: NoteForm | null;
  /** 每个双链的目标原文 → 哪个点；没这个东西是 null */
  links: Record<string, NoteLink | null>;
};

export type NotesLogRow = {
  id: string;
  at: string;
  action: "save" | "create" | "number" | "update" | "edit" | "fill" | "merge" | "supersede" | "rename" | "import" | "draft" | "discard" | "publish" | "typeset" | "fork" | "round" | "delete" | "undo" | "external";
  kind: string;
  path: string;
  note?: string;
  title: string;
  client: string;
  model: string;
  deleted?: boolean;
  round?: ChatUndo & { folders: { root: string; before: string; after: string; at: number }[] };
  undoes?: string;
  merged?: string;
  undone: boolean;
  can_undo: boolean;
};
/** 撤销的结果：done；没做是因为这些文件后来又改过（changed），问过站主带 force 再调 */
export type UndoReply = { done: boolean; count: number; changed: string[] };
/** 这段对话用到的资料（证据账里 cited 的，按资料分组） */
export type SourceGroup = { source: string; cites: ChatCite[] };
/** 任务清单的一项（2.0.0 第 11 期，update_plan）：同时只有一项 in_progress */
export type ChatPlanItem = { content: string; status: "pending" | "in_progress" | "completed" };
/** @ 点名的以前的一段对话（2.0.0 第 11 期） */
export type ChatRef = { kind: "chat"; uid: string; title: string } | { kind: "file"; uid: string; title: string; path: string; image?: { mediaType: string; sha256: string; label: string } };
export type DroppedFile = { path: string; title: string; image: boolean };
/** 正在回答的那一回（轮询 chat_live） */
/** into：这一回接着写进的那条消息的位置（停在 ASK 卡上先存过的），对话里不再单画它 */
export type ChatLive = { run: string; steps: ChatStep[]; text: string; startedAt: string; ask?: AskCard | null; plan?: ChatPlanItem[]; changes?: ChatChange[]; into?: number | null; rebuttals?: ChatRebuttal[] };
/** pending：等着你回答的 ASK 卡（点过停、App 重开过；正在回答时看 chatLive 的 ask） */
/** preset：输入框下面换过的预设（只这段，2.0.0 第 15 期）；null 跟着默认预设。presetEffective：实际用的预设 id */
export type Chat = Omit<ChatSummary, "uid"> & { uid: string; messages: ChatMessage[]; running: boolean; pending?: AskCard | null; summaries?: ChatSummaryMark[]; preset: string | null; presetEffective: string };

// ---------- 项目（src-tauri/src/project/） ----------

export type ProjectFolder = { path: string; writable: boolean; missing: boolean };
export type Project = {
  uid: string;
  name: string;
  slug: string;
  /** work / research；挂上的可以没有 */
  kind: string | null;
  /** 主文件夹（能改） */
  root: string;
  /** Pith 在空文件夹里写了骨架；false：只挂上 */
  initialized: boolean;
  folders: ProjectFolder[];
  /** 主文件夹不在了 */
  missing: boolean;
  createdAt: string;
  updatedAt: string;
};
export type ProjectKind = { id: string; name: string; line: string; questions: { key: string; ask: string; default: string }[] };
/** snapshots：这台机器上 git 能用（不能用就没有快照、不能撤销） */
/** home：新项目默认建在哪（`<Studio>/Projects`） */
export type ProjectSetup = { kinds: ProjectKind[]; home: string; snapshots: boolean };
export type ProjectCreated = { project: Project; how: "initialized" | "attached" | "relinked"; wrote: string[] };
export type ProjectPatch = Partial<{ name: string; slug: string; kind: string }>;
/** 提示词（2.0.0 第 8 期，prompts.rs） */
export type Prompt = { uid: string; name: string; body: string; updatedAt: string };
/** 斜杠命令（Pith 自己的）：这一句前面加一段固定的指示 */
export type ChatCommand = "init" | (string & {});

// ---------- Agent 说明书（2.0.0 第 15 期，设置 › Agent）：都从真的清单取 ----------

/** 研究的循环六站：问 拆 找 读 写 留 */
export type LoopId = "ask" | "split" | "find" | "read" | "keep";
/** 一站靠的一样：工具、App 的功能（如引擎的读工具） */
export type LoopUse = { kind: "tool" | "feature"; id: string; label: string };
export type HandbookStation = { id: LoopId; name: string; uses: LoopUse[] };
export type HandbookSkill = { name: string; title: string; description: string; editable: boolean; icon: string; auto: boolean; body: string };
export type Handbook = {
  loop: HandbookStation[];
  skills: HandbookSkill[];
  /** 对峙 Hook 开着（设置 › Agent「对峙」，3.4.0 第 4 期） */
  confront: boolean;
};

export type MaterialKind = "full" | "web" | "file" | "scan" | "image";

export type Material = {
  uid: string;
  kind: MaterialKind;
  title: string;
  sub: string;
  body: string;
  /** concept_text / web_page / attachment / file */
  sourceKind: string | null;
  sourceRef: string | null;
  bookExists: boolean;
  createdAt: string;
  tendedAt: string;
  /** 切成了几块（书是段落数） */
  passages: number;
  url?: string | null;
  picture?: number | null;
  missing?: string | null;
  item?: number | null;
};

/** 原文层的一块（书是一段，带段落号、页码和所在的章） */
export type KbPassage = {
  id: number;
  seq: number;
  role: "body" | "heading" | "sidenote" | "note" | "guide" | "matter";
  key: string;
  unitKey: string;
  unitLabel: string;
  page: string | null;
  text: string;
  /** 出自文献库的 PDF（1.2.0 第 3 期）：附件、物理页码 */
  attachment: number | null;
  pdfPage: number | null;
  /** 引擎给的稳定编号（1.3.0：本机文件、网页） */
  anchor: string | null;
  /** 位置的写法（1.3.0：「〈小标题〉第 3 段」「第 120–135 行」「00:12:03–00:12:30」）；空的照段落号、页码写 */
  loc: string;
};
/** 网页图、文档插图或原图 */
export type KbPicture = { kind: "web" | "kb"; id: number; caption: string };
/** 本机原文件的路径、格式和元数据 */
export type KbFile = { id: number; path: string; name: string; format: string; sha256: string; ext: string; bytes: number; modified: string | null; meta: Record<string, unknown>; missingAt?: string | null; attachmentId?: number | null };
/** 阅读器里亮出一段：那一页上的框（PDF 坐标：pt、左下原点） */
export type PdfRect = { x: number; y: number; width: number; height: number };
export type KbMarks = { attachment: number; page: number; rects: PdfRect[] };
export type KbUnit = { key: string; label: string; count: number; chars: number; first: number };
/** 面板里读一份材料：目录、这一章的块、要看的那一段、对照（块 id → 对面的文字） */
export type KbView = {
  units: KbUnit[];
  unit: number;
  passages: KbPassage[];
  focus: number | null;
  pairs: Record<string, string>;
  pairTitle: string | null;
  /** 这一章每段后面的图（块 id → 图，1.3.0 第 4 期）；picture 是图片材料自己那张 */
  images?: Record<string, KbPicture[]>;
  picture?: KbPicture | null;
};
/** 文献库的 PDF 读到哪了（1.2.0）：files 按内容算（同一个文件只算一次）；current 是正在读的那份 */
export type PdfIndexStatus = {
  files: number;
  done: number;
  locked: number;
  failed: number;
  pages: number;
  ocrPages: number;
  paused: boolean;
  warming: boolean;
  error: string | null;
  current: { title: string; page: number; pages: number; ocr: boolean } | null;
};

/** 文献入库：队列里的一行。queued / reading 在认，completing 在补（断网的也是它），needs_you 要你看，done 好了，failed 出错，skipped 同一份文件 */
export type IntakeStatus = "queued" | "reading" | "completing" | "needs_you" | "done" | "failed" | "skipped";
/** 入库的一步：认 → 查重 → 联网查 → 联网搜（search：OpenAlex 按题名、付费搜索）→ 模型补 → 写 */
export type IntakeStep = "recognize" | "dedup" | "lookup" | "search" | "model" | "write" | "done";
/** label 是文件名或标识；认出了题名 title 就有；step 在哪一步；itemId：入了库的、或 skipped 指已有那条；error 一句中文（skipped 带 error 的是认不出的文件）；
 * note：做完了也想说的一句（模型没读成为什么）；nextTry：断网、限流时什么时候再试 */
export type IntakeRow = {
  uid: string;
  label: string;
  kind: string;
  status: IntakeStatus;
  step: IntakeStep;
  reason: "duplicate" | "unrecognized" | "spend" | "same_file" | null;
  error: string | null;
  note: string | null;
  itemId: number | null;
  title: string | null;
  updatedAt: string;
  nextTry: string | null;
};
/** 盯着的文件夹：missing 是文件夹不在了；since 是加进来的时间（只收这以后新建的） */
export type WatchFolder = { id: number; path: string; enabled: boolean; missing: boolean; since: string };

export type KbIndexStatus = { total: number; done: number; running: boolean; error: string | null; model: string | null; issue: string | null; materials: number };

export type GraphKind = "note" | "source" | "report" | "chat" | "map" | "deck" | "lab";
export type GraphNode = {
  key: string;
  kind: GraphKind;
  title: string;
  material?: string;
  item?: number;
  edits: number;
  cited: number;
  weight: number;
  created: string;
};
export type GraphEdge = { from: string; to: string; kind: "link" | "cite" | "wrote" | "paper" };
export type Graph = { nodes: GraphNode[]; edges: GraphEdge[] };
export type LocalGraph = Graph & { center: string; lit: string[] };

export type LabKind = "tune" | "steps" | "rounds";
/** mark：改名、删的时候交回去，认还是不是列表上那个 */
export type LabInfo = { id: string; mark: string; name: string; title: string; kind: LabKind | null; modified: string };
export type LabProblem = { file: string; line: number; message: string };
/** 过了检查才有 spec、canvas（就是查过的那份字节）；没过只有标题、目标和问题 */
export type LabDoc = { name: string; rev: string; title: string; goal: string; spec: string | null; canvas: string | null; problems: LabProblem[] };
export type LabValues = Record<string, number | boolean | string>;
/** 快照就是一篇笔记：note 是编号（被外面删掉了的给路径），values 每个参数都有；step 从 0 起，只分步型有，round 只推演型有 */
export type LabSnapshot = { note: string; path: string; claim: string; values: LabValues; step: number | null; round: number | null; created: string };
export type NoteSaved = { id: string; path: string; warnings: string[]; similar: string[] };
/** 一条出处现在该打开什么：attachment → read，file → readFile，material → nav.openPassage，note → studioOpenFile(path)，web → openUrl */
export type LabSpot =
  | { kind: "attachment"; attachment: number; page: number; passage: number | null }
  | { kind: "file"; file: number; page: number; passage: number | null }
  | { kind: "note"; note: string | null; path: string; heading: string | null; quote: string | null }
  | ({ kind: "material" } & PassageAt)
  | { kind: "web"; url: string };

export type MapInfo = { name: string; title: string; modified: string; sheets: string[] };
export type MapDoc = { name: string; content: string; stamp: string };
export type MapImageInput = { path: string } | { data: string; ext: string };
export type MapSource = { key: string; title: string; group: "library" | "sources" };
export type MapHit = { passage: string; source: string; at: string; text: string };
export type MapExportFormat = "xmind" | "mm" | "opml" | "md";
/** 导图小窗的 AI（3.4.0 第 6 期）：对话只在内存里，每次开窗一段 */
export type MapAiWrites = { round: string; stamps: string[] };
export type MapAiSaid = { who: "you" | "ai"; text: string; steps?: ChatStep[]; ending?: ChatEnding; note?: string; writes?: MapAiWrites };
export type MapAiView = { messages: MapAiSaid[]; live: { text: string; steps: ChatStep[]; writes: MapAiWrites } | null };
export type MapAiKind = "读书笔记" | "课程和学科大纲" | "历史时间线" | "国家和制度剖析";
/** 原文阅读器的 AI 侧栏（3.4.0 第 8 期）：开在哪一份原文（书、文献库的 PDF 附件、原文层的本机 PDF，三选一） */
export type ReaderAiSource = { text?: string; attachment?: number; file?: number };
/** 读到哪：书是看得见的段落序号（都空着是书的首页），PDF 是物理页码；selection 是选中的字 */
export type ReaderAiSpot = { first?: number | null; last?: number | null; page?: number | null; selection?: string | null };
export type ImportRow = {
  file: string; name?: string; sheets: number; topics: number; images: number; relationships: number;
  summaries: number; boundaries: number; missing: string[]; error?: string;
};

export const api = {
  graphGet: () => invoke<Graph>("graph_get"),
  graphLocal: (uid: string) => invoke<LocalGraph>("graph_local", { uid }),
  labsList: () => invoke<LabInfo[]>("labs_list"),
  /** 没查过的会当场查，可能要几秒 */
  labRead: (name: string) => invoke<LabDoc>("lab_read", { name }),
  /** 交回磁盘上的新名 */
  labRename: (name: string, to: string, seen: string) => invoke<string>("lab_rename", { name, to, seen }),
  labDelete: (name: string, seen: string) => invoke<null>("lab_delete", { name, seen }),
  labExport: (path: string, html: string) => invoke<null>("lab_export", { path, html }),
  /** 存一篇快照笔记；rev 是开着的那一份，磁盘上换了就不存；step、round 照外壳交回的给，用不到的后端不看 */
  labSnapshot: (name: string, rev: string, insight: string, values: LabValues, step: number, round: number) => invoke<NoteSaved>("lab_snapshot", { name, rev, insight, values, step, round }),
  /** 按时间先后；笔记变了听 studio-changed */
  labSnapshots: (name: string) => invoke<LabSnapshot[]>("lab_snapshots", { name }),
  /** 开着的那一份（rev）的第 index 条出处（从 0 起）；资料不在了抛一句话 */
  labAnchor: (name: string, rev: string, index: number) => invoke<LabSpot>("lab_anchor", { name, rev, index }),
  mapsList: () => invoke<MapInfo[]>("maps_list"),
  mapsOrderSet: (names: string[]) => invoke<void>("maps_order_set", { names }),
  mapRead: (name: string) => invoke<MapDoc>("map_read", { name }),
  mapCreate: (name: string, content: string) => invoke<MapDoc>("map_create", { name, content }),
  mapDuplicate: (from: string, name: string, content: string) => invoke<MapDoc>("map_duplicate", { from, name, content }),
  mapSave: (name: string, content: string, base: string) => invoke<string>("map_save", { name, content, base }),
  mapRename: (name: string, to: string) => invoke<string>("map_rename", { name, to }),
  mapDelete: (name: string) => invoke<void>("map_delete", { name }),
  mapSourceCandidates: () => invoke<MapSource[]>("map_source_candidates", {}),
  mapSourceWhere: (key: string) => invoke<{ material: string; text: string | null; title: string; unit: number | null; translation: string | null } | null>("map_source_where", { key }),
  mapSourceSearch: (sources: string[], query: string, limit?: number) => invoke<MapHit[]>("map_source_search", { sources, query, limit }),
  mapRefs: (handles: string[]) => invoke<Record<string, string>>("map_refs", { handles }),
  mapAiOpen: (session: string, map: string, sheetId: string) => invoke<null>("map_ai_open", { session, map, sheetId }),
  /** sheet 从 0 起；init 给了就是初始化（后端拼那一句），不然发 text */
  mapAiSend: (session: string, map: string, sheet: number, sheetId: string, text: string | null, init?: { kind: MapAiKind; scope: string }) =>
    invoke<null>("map_ai_send", { session, map, sheet, sheetId, text, init: init ?? null }),
  mapAiLive: (session: string) => invoke<MapAiView>("map_ai_live", { session }),
  mapAiStop: (session: string) => invoke<null>("map_ai_stop", { session }),
  mapAiClear: (session: string) => invoke<MapAiWrites[]>("map_ai_clear", { session }),
  /** 交回这份原文在原文层里的材料（还没进原文层是 null） */
  readerAiOpen: (session: string, source: ReaderAiSource) => invoke<string | null>("reader_ai_open", { session, source }),
  readerAiSend: (session: string, source: ReaderAiSource, at: ReaderAiSpot, text: string) => invoke<null>("reader_ai_send", { session, source, at, text }),
  readerAiLive: (session: string) => invoke<MapAiView>("reader_ai_live", { session }),
  readerAiStop: (session: string) => invoke<null>("reader_ai_stop", { session }),
  readerAiClear: (session: string) => invoke<null>("reader_ai_clear", { session }),
  mapPickImport: () => open({ title: "导入 .xmind", multiple: true, filters: [{ name: "XMind", extensions: ["xmind"] }] }),
  mapImport: (paths: string[]) => invoke<ImportRow[]>("map_import", { paths }),
  mapPickExport: (name: string, format: MapExportFormat) => save({
    title: "导出", defaultPath: `${name}.${format}`, filters: [{ name: format.toUpperCase(), extensions: [format] }],
  }),
  mapExport: (name: string, format: MapExportFormat, path: string, sheet: number) =>
    invoke<null>("map_export", { name, format, path, sheet }),
  mapImagePut: (name: string, image: MapImageInput) => invoke<string>("map_image_put", { name, ...image }),
  mapImageUrl: (name: string, file: string) => convertFileSrc(`map-image/${name}/${file}`, "rl-file"),
  mapPickImage: () => open({ title: "插入图片", filters: [{ name: "图片", extensions: ["png", "jpg", "jpeg", "gif", "webp"] }] }),
  // 对话和原文层
  chatList: () => invoke<ChatSummary[]>("chat_list"),
  chatGet: (uid: string) => invoke<Chat>("chat_get", { uid }),
  /** 在跑的对话（对话历史里标出来，2.0.0 第 7 期） */
  chatRunning: () => invoke<string[]>("chat_running"),
  /** Pith 在后台回答（running，轮询 chatLive） */
  /** preset：首页发第一句前在输入框下面换过的（这段对话的覆盖）；null 用对话默认预设 */
  chatAttachDrop: (names: string[]) => invoke<{ files: DroppedFile[]; errors: string[] }>("chat_attach_drop", { names }),
  /** 「附件」按钮：系统对话框里选，取消是 null */
  chatAttachPick: async () => {
    const paths = await open({ title: "附件", multiple: true });
    return paths && invoke<{ files: DroppedFile[]; errors: string[] }>("chat_attach_pick", { paths });
  },
  chatAttachExists: (paths: string[]) => invoke<boolean[]>("chat_attach_exists", { paths }),
  chatAttachOpen: (path: string) => invoke<void>("chat_attach_open", { path }),
  chatStart: (text: string, project: string | null = null, command: ChatCommand | null = null, refs: ChatRef[] = [], preset: string | null = null) =>
    invoke<Chat>("chat_start", { text, project, command, refs, preset }),
  /** 输入框下面换预设（2.0.0 第 15 期）：只这段对话；null 跟回默认预设 */
  chatSetPreset: (uid: string, preset: string | null) => invoke<Chat>("chat_set_preset", { uid, preset }),
  chatSend: (uid: string, text: string, command: ChatCommand | null = null, refs: ChatRef[] = []) => invoke<Chat>("chat_send", { uid, text, command, refs }),
  /** 正在回答的那一回到哪了；没在回答是 null */
  chatLive: (uid: string) => invoke<ChatLive | null>("chat_live", { uid }),
  chatStop: (uid: string) => invoke<void>("chat_stop", { uid }),
  /** 这段对话用到的资料：证据账里 cited 的，按资料分组 */
  chatSources: (uid: string) => invoke<SourceGroup[]>("chat_sources", { uid }),
  /** 答 ASK 卡：正等着的接着写；点过停、App 重开过的从那个工具结果接着开一回。card：答的是哪一张（卡的 id） */
  chatAnswer: (uid: string, answer: AskAnswer | ChangeAnswer, card?: string) => invoke<Chat>("chat_answer", { uid, answer, card: card || null }),
  /** 撤销回答里那一行改动（2.0.0 第 14 期，Auto 做的、改库卡确认后做的）：change 是那一行的 id；之后别处又改过同一行报错 */
  chatChangeUndo: (uid: string, change: string) => invoke<Chat>("chat_change_undo", { uid, change }),
  /** 重答（2.0.0 第 10 期）：站主那一句（position）另起一版再答；text 给了是改过的那一句。项目里的：那一版是最近一回改了文件的，先撤销 */
  chatRetry: (uid: string, position: number, text: string | null = null) => invoke<Chat>("chat_retry", { uid, position, text }),
  /** 换着看重答过的几版：站主那一句的另一版的位置 */
  chatVariant: (uid: string, position: number) => invoke<Chat>("chat_variant", { uid, position }),
  /** 小环：这段对话用了窗口的多少（还没答过一回是 null） */
  /** 小环：窗口照 preset（现在挑的）算；没对话（首页）照默认预设 */
  chatContext: (uid: string | null, preset: string | null = null) => invoke<ChatContext | null>("chat_context", { uid, preset }),
  /** 现在就压缩（留最后一回完整） */
  chatCompact: (uid: string) => invoke<Chat>("chat_compact", { uid }),
  chatSkills: () => invoke<{ skills: SkillFile[]; projectInit: boolean }>("chat_skills"),
  chatRename: (uid: string, title: string) => invoke<void>("chat_rename", { uid, title }),
  chatDelete: (uid: string) => invoke<void>("chat_delete", { uid }),
  projectList: () => invoke<Project[]>("project_list"),
  projectSetup: () => invoke<ProjectSetup>("project_setup"),
  /** 回答下面的「撤销」：position 是那条回答的位置；后来又改过的先交回来（changed），force 照样撤销 */
  projectUndo: (conversation: string, position: number, force: boolean) => invoke<UndoReply>("project_undo", { conversation, position, force }),
  /** root：换主文件夹（照规矩查过） */
  projectUpdate: (uid: string, patch: ProjectPatch, root: string | null = null) => invoke<Project>("project_update", { uid, patch, root }),
  /** 只删记录：对话变成没有项目的，文件夹一个字不动 */
  projectRemove: (uid: string) => invoke<void>("project_remove", { uid }),
  projectFolderAdd: (uid: string, path: string, writable: boolean) => invoke<Project>("project_folder_add", { uid, path, writable }),
  projectFolderRemove: (uid: string, path: string) => invoke<Project>("project_folder_remove", { uid, path }),
  projectFolderSet: (uid: string, path: string, writable: boolean) => invoke<Project>("project_folder_set", { uid, path, writable }),
  /** 对话提示词（设置 › Agent） */
  chatPromptGet: () => invoke<string>("chat_prompt_get"),
  chatPromptSet: (prompt: string) => invoke<string>("chat_prompt_set", { prompt }),
  kbMaterial: (uid: string) => invoke<Material>("kb_material", { uid }),
  /** 读一份材料的原文：给了段落读它那一章，给了章（目录下标）读那一章 */
  kbRead: (material: string, unit: number | null, passage: number | null) => invoke<KbView>("kb_read", { material, unit, passage }),
  /** 段落编号在哪份材料、书的哪一章哪一段；不在了是 null */
  kbPassageWhere: (passage: number | string) => invoke<PassageAt | null>("kb_passage_where", { passage }),
  kbIndexStatus: () => invoke<KbIndexStatus>("kb_index_status"),
  pdfIndexStatus: () => invoke<PdfIndexStatus>("pdf_index_status"),
  pdfIndexPause: (paused: boolean) => invoke<PdfIndexStatus>("pdf_index_pause", { paused }),
  promptList: () => invoke<Prompt[]>("prompt_list"),
  /** name 空着：取正文第一行 */
  promptSave: (name: string, body: string) => invoke<Prompt>("prompt_save", { name, body }),
  promptUpdate: (uid: string, name: string | null, body: string | null) => invoke<Prompt>("prompt_update", { uid, name, body }),
  promptDelete: (uid: string) => invoke<void>("prompt_delete", { uid }),
  kbFileInfo: (material: string) => invoke<KbFile | null>("kb_file_info", { material }),
  /** 用系统默认的程序打开原文件（原路径不可用时打开保留的副本） */
  kbOpenFile: (material: string) => invoke<void>("kb_open_file", { material }),
  kbFileReader: (file: number, sha256: string) => invoke<ReaderDoc>("kb_file_reader", { file, sha256 }),
  kbFileSaveState: (sha256: string, reading: ReadingState) => invoke<void>("kb_file_save_state", { sha256, reading }),
  kbFileFind: (file: number, query: string) => invoke<ReaderFound>("kb_file_find", { file, query }),
  kbFilePdfAnnotations: (file: number, page: number) => invoke<ReadAnnotation[]>("kb_file_pdf_annotations", { file, page }),
  kbFileOpen: (file: number) => invoke<void>("kb_file_open", { file }),
  kbFileUrl: (file: number) => convertFileSrc(`kb-file/${file}`, "rl-file"),
  /** 在后台补齐向量 */
  kbIndexStart: () => invoke<KbIndexStatus>("kb_index_start"),
  /** 一段在它那一页上的框（引用的「在阅读器里打开」亮出这一段） */
  kbPassageMarks: (passage: number) => invoke<KbMarks>("kb_passage_marks", { passage }),
  appInfo: () => invoke<AppInfo>("app_info"),
  /** 收到 app:flush 后回报所有存盘是否成功。 */
  appFlushed: (ok: boolean) => invoke<null>("app_flushed", { ok }),
  /** 网页当前样子的截图（换配色的水面扭曲用）：前 12 字节是宽、高、像素排法（u32 小端），后面是像素；只在 macOS 的 App 里有 */
  appSnapshot: () => invoke<ArrayBuffer>("app_snapshot"),
  revealDataDir: () => invoke<void>("app_reveal_data_dir"),
  /** 换 Studio 的位置（null：回到默认），交回新位置；原件不搬，换之前站主自己挪 */
  studioHomeSet: (path: string | null) => invoke<string>("studio_home_set", { path }),
  studioReveal: () => invoke<void>("studio_reveal"),
  studioSearch: (q: string, limit?: number) => invoke<StudioHit[]>("studio_search", { q, limit: limit ?? null }),
  /** target：Studio 相对路径（带不带 .md 都认）、笔记编号、双链里写的文件名 */
  noteRead: (target: string) => invoke<NoteDoc>("note_read", { target }),
  noteFill: (path: string, rev: string, fill: Fill) => invoke<NoteDoc>("note_fill", { path, rev, fill }),
  studioOpenFile: (path: string) => invoke<void>("studio_open_file", { path }),
  reportsOpenLatest: (path: string, file?: string) => invoke<void>("reports_open_latest", { path, file: file ?? null }),
  decksOpenLatest: (path: string, file?: string) => invoke<void>("decks_open_latest", { path, file: file ?? null }),
  notesLog: (limit?: number, undoKind?: string) => invoke<NotesLogRow[]>("notes_log", { limit: limit ?? null, undoKind: undoKind ?? null }),
  notesLogUndo: (entry: string) => invoke<void>("notes_log_undo", { entry }),
  overview: () => invoke<Overview>("library_overview"),
  itemsList: (query: ListQuery) => invoke<ListRow[]>("items_list", { query }),
  /** 导出 BibTeX：选中的几条（ids），或一个集合（scope，和列表里看到的一样）；交回写了几条 */
  bibtexExport: (path: string, ids: number[], scope: Scope | null = null) => invoke<number>("bibtex_export", { path, ids, scope }),
  tagsList: () => invoke<TagCount[]>("tags_list"),
  itemsCreate: (itemType: string, collectionId: number | null) => invoke<number>("items_create", { itemType, collectionId }),
  itemsUpdate: (id: number, patch: ItemPatch) => invoke<void>("items_update", { id, patch }),
  itemsSetField: (ids: number[], field: string, value: string) => invoke<void>("items_set_field", { ids, field, value }),
  itemsMerge: (masterId: number, otherIds: number[]) => invoke<void>("items_merge", { masterId, otherIds }),
  duplicatesDismiss: (ids: number[]) => invoke<void>("duplicates_dismiss", { ids }),
  attachmentsAdd: (itemId: number | null, path: string) => invoke<number>("attachments_add", { itemId, path }),
  attachmentsRename: (id: number, title: string) => invoke<void>("attachments_rename", { id, title }),
  tagsAdd: (targets: Target[], name: string) => invoke<void>("tags_add", { targets, name }),
  tagsRemove: (targets: Target[], name: string) => invoke<void>("tags_remove", { targets, name }),
  tagsRename: (id: number, name: string) => invoke<void>("tags_rename", { id, name }),
  tagsDelete: (id: number) => invoke<void>("tags_delete", { id }),
  collectionsCreate: (name: string, parentId: number | null) => invoke<number>("collections_create", { name, parentId }),
  collectionsRename: (id: number, name: string) => invoke<void>("collections_rename", { id, name }),
  collectionsMove: (id: number, parentId: number | null) => invoke<void>("collections_move", { id, parentId }),
  collectionsAdd: (id: number, targets: Target[]) => invoke<number>("collections_add", { id, targets }),
  collectionsRemove: (id: number, targets: Target[]) => invoke<number>("collections_remove", { id, targets }),
  trashMove: (targets: Target[]) => invoke<void>("trash_move", { targets }),
  /** 文献库 ⌘Z / ⌘⇧Z（2.0.0 第 9 期）：撤销、重做了哪一步；label 是 null = 没有可撤的 */
  libraryUndo: () => invoke<{ label: string | null }>("library_undo"),
  libraryRedo: () => invoke<{ label: string | null }>("library_redo"),
  trashRestore: (targets: Target[]) => invoke<void>("trash_restore", { targets }),
  trashDelete: (targets: Target[]) => invoke<DeleteReport>("trash_delete", { targets }),
  trashEmpty: () => invoke<DeleteReport>("trash_empty"),
  searchRebuild: () => invoke<number>("search_rebuild"),
  // 文献入库（2.0.0 第 17 期）：入口只往队列写一行，后台一步步做；进度听 `intake-changed`
  /** 文件对话框选的、贴的标识（DOI / ISBN / arXiv / 网址）或 BibTeX / RIS 原文；贴的字不像能入库的交回空的 */
  intakeAdd: (input: { paths?: string[]; text?: string }) => invoke<IntakeRow[]>("intake_add", input),
  /** 按 DOI / arXiv / ISBN / 网址当场查、当场建，新建的放进这个集合；不进队列 */
  intakeByIds: (text: string, collectionId: number | null) => invoke<AddReport>("intake_by_ids", { text, collectionId }),
  /** 拖进来的文件：字节走原始字节 IPC，名字放头里 */
  intakeUpload: (name: string, bytes: Uint8Array) => invoke<IntakeRow>("intake_upload", bytes, { headers: { "x-name": encodeURIComponent(name) } }),
  /** 没做完的、要你看的、失败的，加最近 10 秒内做完的 */
  intakeList: () => invoke<IntakeRow[]>("intake_list"),
  intakeRetry: (uid: string) => invoke<IntakeRow>("intake_retry", { uid }),
  /** 只能收起 failed / skipped / needs_you 的 */
  intakeDismiss: (uid: string) => invoke<null>("intake_dismiss", { uid }),
  /** needs_you 那一行的卡（kind change，ChangePanel 画） */
  intakeCard: (uid: string) => invoke<AskCard>("intake_card", { uid }),
  intakeAnswer: (uid: string, answer: ChangeAnswer | AskAnswer) => invoke<IntakeRow>("intake_answer", { uid, answer }),
  watchList: () => invoke<WatchFolder[]>("watch_list"),
  watchAdd: (path: string) => invoke<WatchFolder>("watch_add", { path }),
  watchRemove: (id: number) => invoke<null>("watch_remove", { id }),
  watchSet: (id: number, enabled: boolean) => invoke<null>("watch_set", { id, enabled }),
  metadataSettingsGet: () => invoke<MetadataSettings>("metadata_settings_get"),
  metadataSettingsSet: (patch: MetadataSettingsPatch) => invoke<MetadataSettings>("metadata_settings_set", { patch }),
  metadataStatus: () => invoke<LookupProgress>("metadata_status"),
  metadataCancel: () => invoke<void>("metadata_cancel"),
  metadataLookup: (ids: number[]) => invoke<number>("metadata_lookup", { ids }),
  metadataLookupRun: (runId: number) => invoke<number>("metadata_lookup_run", { runId }),
  metadataLookupAll: () => invoke<number>("metadata_lookup_all"),
  metadataLatest: (itemId: number) => invoke<LookupView | null>("metadata_latest", { itemId }),
  metadataResolve: (lookupId: number, field: string, accept: boolean) => invoke<LookupView>("metadata_resolve", { lookupId, field, accept }),
  metadataUndo: (lookupId: number) => invoke<{ lookup: LookupView; reverted: number }>("metadata_undo", { lookupId }),
  itemsGet: (id: number) => invoke<ItemDetail>("items_get", { id }),
  attachmentsGet: (id: number) => invoke<AttachmentDetail>("attachments_get", { id }),
  attachmentsOpen: (id: number) => invoke<void>("attachments_open", { id }),
  notesGet: (id: number) => invoke<NoteDetail>("notes_get", { id }),
  /** 文件库里的文件（rl-file 协议，按附件 id，不暴露本机路径） */
  fileUrl: (id: number) => convertFileSrc(String(id), "rl-file"),
  /** 原文层的图走 rl-file 协议，网页图和本地图用各自的路径 */
  pictureUrl: (p: { kind: string; id: number }) => (p.kind === "kb" ? convertFileSrc(`kb-image/${p.id}`, "rl-file") : convertFileSrc(`web-image/${p.id}`, "rl-file")),
  /** PDF 里的超链接交给系统浏览器（只认 http(s) / mailto） */
  openUrl: (url: string) => invoke<void>("app_open_url", { url }),
  readerGet: (id: number) => invoke<ReaderDoc>("reader_get", { id }),
  readerSaveState: (id: number, reading: ReadingState) => invoke<void>("reader_save_state", { id, reading }),
  annotationsList: (attachmentId: number) => invoke<Annotation[]>("annotations_list", { attachmentId }),
  annotationsCreate: (input: NewAnnotation) => invoke<Annotation>("annotations_create", { input }),
  annotationsUpdate: (id: number, patch: AnnotationPatch) => invoke<Annotation>("annotations_update", { id, patch }),
  /** 阅读器里查找（engine-pdf 的 find；新的一次停掉上一次） */
  readerFind: (id: number, query: string, password?: string | null) => invoke<ReaderFound>("reader_find", { id, query, password: password ?? null }),
  /** 导出带标注的 PDF 到 path（原文件不动）；open：存好用系统程序打开。交回加进去几条 */
  annotationsExport: (id: number, path: string, open: boolean, password?: string | null) => invoke<number>("annotations_export", { id, path, open, password: password ?? null }),
  /** 1.2.0 第 5 期：整理页面、填表、签名、密码（password：打开时输入的，只在这次打开时记在内存里） */
  readerPdfInfo: (id: number, password?: string | null) => invoke<PdfInfo>("reader_pdf_info", { id, password: password ?? null }),
  readerPdfAnnotations: (id: number, page: number, password?: string | null) => invoke<ReadAnnotation[]>("reader_pdf_annotations", { id, page, password: password ?? null }),
  /** 另存成同一条文献下的新附件（原附件和标注不动，库里的标注跟着页复制过去） */
  readerSaveCopy: (id: number, request: CopyRequest, password?: string | null) => invoke<Copied>("reader_save_copy", { id, request, password: password ?? null }),
  /** 设密码：加锁的副本存到 request.path（不进文献库），存好在访达里显示 */
  readerLockExport: (id: number, request: LockRequest, password?: string | null) => invoke<void>("reader_lock_export", { id, request, password: password ?? null }),
  /** 整理页面时插入的本机 PDF：文件的字节 */
  readerSourceRead: (path: string) => invoke<ArrayBuffer>("reader_source_read", { path }),
  pickPdf: async (title: string) => (await open({ directory: false, multiple: false, title, filters: [{ name: "PDF", extensions: ["pdf"] }] })) as string | null,
  signaturesList: () => invoke<SavedSignature[]>("signatures_list"),
  signaturesAdd: (kind: SignatureKind, data: Record<string, unknown>) => invoke<SavedSignature>("signatures_add", { kind, data }),
  signaturesUsed: (id: number) => invoke<void>("signatures_used", { id }),
  signaturesDelete: (id: number) => invoke<void>("signatures_delete", { id }),
  /** 存文件对话框；取消是 null */
  pickSavePath: (title: string, defaultPath: string, ext = "pdf") => save({ title, defaultPath, filters: [{ name: ext === "bib" ? "BibTeX" : "PDF", extensions: [ext] }] }),
  annotationsDelete: (ids: number[]) => invoke<void>("annotations_delete", { ids }),
  annotationsRestore: (ids: number[]) => invoke<void>("annotations_restore", { ids }),
  collectionsList: () => invoke<CollectionNode[]>("collections_list"),
  collectionsGet: (id: number) => invoke<CollectionDetail>("collections_get", { id }),
  backupsList: () => invoke<BackupInfo[]>("backups_list"),
  backupsCreate: () => invoke<BackupInfo>("backups_create"),
  backupsRestore: (fileName: string) => invoke<RestoreReport>("backups_restore", { fileName }),
  exportCreate: (dir: string) => invoke<ExportReport>("export_create", { dir }),
  exportReveal: (path: string) => invoke<void>("export_reveal", { path }),
  exportInspect: (dir: string) => invoke<ExportPreview>("export_inspect", { dir }),
  exportRestore: (dir: string) => invoke<RestoreReport>("export_restore", { dir }),
  importZoteroPreview: (dir: string, baseDir: string | null) => invoke<ZoteroPreview>("import_zotero_preview", { dir, baseDir }),
  importZoteroRun: (dir: string, baseDir: string | null) => invoke<RunDetail>("import_zotero_run", { dir, baseDir }),
  importFilePreview: (path: string) => invoke<FilePreview>("import_file_preview", { path }),
  importFileRun: (path: string, skipDuplicates: boolean, intoCollection: boolean) => invoke<RunDetail>("import_file_run", { path, skipDuplicates, intoCollection }),
  importRunsList: () => invoke<RunSummary[]>("import_runs_list"),
  importRunsGet: (id: number) => invoke<RunDetail>("import_runs_get", { id }),
  wordStatus: () => invoke<WordStatus>("word_status"),
  wordInstall: () => invoke<WordInstallReport>("word_install"),
  /** 用户在「打开」对话框里选中了 Word 启动文件夹：把模板写进去 */
  wordInstallInto: (dir: string) => invoke<WordInstallReport>("word_install_into", { dir }),
  wordUninstall: () => invoke<WordInstallStatus>("word_uninstall"),
  /** startup：Word 启动文件夹；manual：等待手动安装的模板 */
  wordReveal: (which: "startup" | "manual") => invoke<void>("word_reveal", { which }),
  wordRevealFile: (path: string) => invoke<void>("word_reveal_file", { path }),
  /** Word 外把 Zotero 引文换成 Pith 引文：预览 / 转换（原文件不动，写到旁边的新文件） */
  wordZoteroInspect: (path: string) => invoke<ZoteroDocPreview>("word_zotero_inspect", { path }),
  wordZoteroConvert: (path: string) => invoke<{ out: string; report: ZoteroConvertReport }>("word_zotero_convert", { path }),
  citeStylesList: () => invoke<CiteStyle[]>("cite_styles_list"),
  citeStyleImport: (path: string) => invoke<ImportedStyle>("cite_style_import", { path }),
  citeStyleRemove: (id: string) => invoke<void>("cite_style_remove", { id }),
  // 引文排版桥（cite/renderer.ts）：排版器就绪、交回一次排版；用户导入的样式向 Rust 要原文
  citeRendererReady: () => invoke<void>("cite_renderer_ready"),
  citeRenderDone: (id: number, result: Rendered | null, error: string | null) => invoke<void>("cite_render_done", { id, result, error }),
  citeStyleSource: (id: string) => invoke<{ xml: string | null; builtin: string | null; lang: string | null }>("cite_style_source", { id }),
  /** Agent 状态、月度上限 */
  agentBudgetSet: (usd: number) => invoke<void>("agent_budget_set", { usd }),
  /** 对峙 Hook 开、关（设置键 agent.confront） */
  agentConfrontSet: (on: boolean) => invoke<void>("agent_confront_set", { on }),
  // 模型和用量（1.1.0）
  modelStatus: () => invoke<ModelStatus>("model_status"),
  modelDefSave: (def: ModelDef, old: string | null) => invoke<ModelStatus>("model_def_save", { def, old }),
  modelDefDelete: (id: string) => invoke<ModelStatus>("model_def_delete", { id }),
  modelPresetSave: (preset: Preset) => invoke<ModelStatus>("model_preset_save", { preset }),
  modelPresetDelete: (id: string) => invoke<ModelStatus>("model_preset_delete", { id }),
  modelSlotSet: (slot: PresetSlot, preset: string) => invoke<ModelStatus>("model_slot_set", { slot, preset }),
  modelRateSet: (cnyPerUsd: number) => invoke<ModelStatus>("model_rate_set", { cnyPerUsd }),
  modelRoundsSet: (rounds: number) => invoke<ModelStatus>("model_rounds_set", { rounds }),
  /** Mathpix 要两项：key 是 app_id，appKey 是 app_key */
  modelKeySet: (which: ApiKeyWhich, key: string, appKey?: string) => invoke<ModelStatus>("model_key_set", { which, key, appKey: appKey ?? null }),
  modelKeyClear: (which: ApiKeyWhich) => invoke<ModelStatus>("model_key_clear", { which }),
  usageSummary: (conversation?: string | null) => invoke<UsageSummary>("usage_summary", { conversation: conversation ?? null }),
  agentHandbook: () => invoke<Handbook>("agent_handbook"),
  skillSave: (name: string, body: string) => invoke<void>("skill_save", { name, body, create: null, icon: null }),
  /** 新建一份站主的技能（名字照规矩整理；同名的已经有了报错，不改它） */
  skillCreate: (name: string, body: string, icon?: string) => invoke<void>("skill_save", { name, body, create: true, icon: icon || null }),
  /** 删站主的一个技能，交回整本说明书 */
  skillDelete: (name: string) => invoke<Handbook>("skill_delete", { name }),
  /** 只换站主的一个技能的图标（空的拿掉），正文不动；交回整本说明书 */
  skillIcon: (name: string, icon: string) => invoke<Handbook>("skill_icon", { name, icon }),
  /** 站主的一个技能「自己决定用」开、关 */
  skillAuto: (name: string, auto: boolean) => invoke<Handbook>("skill_auto", { name, auto }),
  /** 解析成文本的设置（PDF 页数上限、Mathpix 的接口地址） */
  conceptTextSettings: () => invoke<ConceptTextSettingsView>("concept_text_settings"),
  conceptTextSettingsSet: (settings: ConceptTextSettings) => invoke<ConceptTextSettingsView>("concept_text_settings_set", { settings }),
  /** 解析成文本：EPUB 直接出结构预览；PDF 先算页数和费用，确认后 conceptPdfConvert（联网或本机） */
  conceptTextPrepare: (attachmentId: number) => invoke<ConceptPrepared>("concept_text_prepare", { attachmentId }),
  conceptPdfConvert: (ticket: number, local: boolean) => invoke<ConceptTextPreview>("concept_pdf_convert", { ticket, local }),
  conceptTextRenumber: (ticket: number, numbering: ConceptNumbering) => invoke<ConceptTextPreview>("concept_text_renumber", { ticket, numbering }),
  conceptTextSave: (ticket: number, originalUid: string | null) => invoke<ConceptTextSummary>("concept_text_save", { ticket, originalUid }),
  /** 附件已经解析过：就地换掉文本（uid、译本关联都在），重新对齐；先做「导入前」备份 */
  conceptTextReparse: (ticket: number) => invoke<ConceptReparseResult>("concept_text_reparse", { ticket }),
  conceptTextLink: (uid: string, originalUid: string | null) => invoke<ConceptTextSummary>("concept_text_link", { uid, originalUid }),
  conceptTextDelete: (uid: string) => invoke<void>("concept_text_delete", { uid }),
  conceptTextsList: () => invoke<ConceptTextSummary[]>("concept_texts_list"),
  conceptAttachmentText: (attachmentId: number) => invoke<string | null>("concept_attachment_text", { attachmentId }),
  conceptTextGet: (uid: string) => invoke<ConceptTextView>("concept_text_get", { uid }),
  conceptUnitGet: (uid: string, unit: number, translation?: string) => invoke<ConceptUnitView>("concept_unit_get", { uid, unit, translation }),
  localStatus: () => invoke<LocalStatus>("local_status"),
  cliStatus: () => invoke<CliStatus>("cli_status"),
  /** 没装就装、装了就更新：后台做，进度听 `cli-changed` */
  cliInstall: (tool: CliTool) => invoke<CliStatus>("cli_install", { tool }),
  /** 加进命令路径（正式版改 ~/.zshenv 里那一段） */
  cliPathSet: (on: boolean) => invoke<CliStatus>("cli_path_set", { on }),
  cliReveal: (tool: CliTool) => invoke<void>("cli_reveal", { tool }),
  engineToolsMatrix: () => invoke<EngineToolsMatrix>("engine_tools_matrix"),
  engineToolsSet: (caller: EngineCaller, target: string, on: boolean) =>
    invoke<EngineToolsMatrix>("engine_tools_set", { caller, target, on }),
  engineToolsReset: (caller?: EngineCaller) => invoke<EngineToolsMatrix>("engine_tools_reset", { caller: caller ?? null }),
  pithToolsMatrix: () => invoke<PithToolsMatrix>("pith_tools_matrix"),
  pithToolsSet: (family: PithToolFamily, tool: string, value: boolean | PermLevel) =>
    invoke<PithToolsMatrix>("pith_tools_set", { family, tool, value }),
  mcpRemoteView: () => invoke<McpRemoteView>("mcp_remote_view"),
  mcpRemoteSet: (on: boolean) => invoke<void>("mcp_remote_set", { on }),
  mcpRemoteHost: (host: string) => invoke<string>("mcp_remote_host", { host }),
  mcpRemotePair: () => invoke<McpRemotePair>("mcp_remote_pair"),
  mcpRemoteAsks: () => invoke<McpRemoteAsk[]>("mcp_remote_asks"),
  mcpRemoteAnswer: (id: string, allow: boolean) => invoke<void>("mcp_remote_answer", { id, allow }),
  mcpRemoteRevoke: (id: string) => invoke<void>("mcp_remote_revoke", { id }),
  autostartStatus: () => invoke<boolean>("autostart_status"),
  autostartSet: (on: boolean) => invoke<boolean>("autostart_set", { on }),
  /** 置顶搜索窗 */
  pickerSession: () => invoke<PickerSession | null>("picker_session"),
  pickerSearch: (q: string) => invoke<PickInfo[]>("picker_search", { q }),
  pickerDone: (session: number, done: PickerDone) => invoke<void>("picker_done", { session, done }),
  /** 系统的选择文件夹对话框；取消返回 null */
  pickFolder: async (title: string, defaultPath?: string) => (await open({ directory: true, multiple: false, title, defaultPath })) as string | null,
  /** 入库的文件（PDF、BibTeX、RIS，可多选；2.0.0 第 17 期） */
  pickIntakeFiles: async () => {
    const r = await open({ directory: false, multiple: true, title: "入库的文件", filters: [{ name: "PDF、BibTeX、RIS", extensions: ["pdf", "bib", "ris"] }] });
    return r === null ? [] : Array.isArray(r) ? r : [r];
  },
  /** 任意文件（添加附件用） */
  pickAnyFile: async (title: string) => (await open({ directory: false, multiple: false, title })) as string | null,
  pickFile: async (title: string) =>
    (await open({ directory: false, multiple: false, title, filters: [{ name: "文献数据（BibTeX、RIS、CSL JSON）", extensions: ["bib", "bibtex", "ris", "json"] }] })) as string | null,
  pickCsl: async () => (await open({ directory: false, multiple: false, title: "选择 CSL 样式文件", filters: [{ name: "CSL 样式", extensions: ["csl", "xml"] }] })) as string | null,
  pickDocx: async () => (await open({ directory: false, multiple: false, title: "选择有 Zotero 引文的 Word 文档", filters: [{ name: "Word 文档", extensions: ["docx"] }] })) as string | null,
};
