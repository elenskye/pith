// Rust 命令（src-tauri/src/lib.rs）的类型化封装。界面只经这里调用后端，不碰 SQL；业务规则只写在 Rust。
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { open, save } from "@tauri-apps/plugin-dialog";
import type { Field, OutlineItem, Plan, ReadAnnotation } from "@elenskye/engine-pdf-web";

export type AppInfo = {
  appVersion: string;
  isDev: boolean;
  dataDir: string;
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

// ---- 整库导出与恢复（decisions/0013） ----

/** 各表的行数（含回收站里的）；files / bytes：附件文件个数与总大小 */
export type LibraryCounts = { items: number; attachments: number; notes: number; annotations: number; collections: number; tags: number; files: number; bytes: number };

/** checks：自检，库里（source）↔ 按导出重建的库（stored），逐表 */
/** dataFiles：跟着导出的本机文件（知识库的文件和图、网页快照、来源、对话里的图，2.0.0 第 9 期） */
export type ExportReport = { path: string; counts: LibraryCounts; checks: Check[]; missingFiles: string[]; dataFiles: number };

/** exportedAt：UTC ISO；missingFiles：导出里没有、文件库里也没有的附件文件个数 */
export type ExportPreview = { path: string; exportedAt: string; appVersion: string; schemaVersion: number; counts: LibraryCounts; missingFiles: number };

/** checks：从导出恢复时逐表核对，导出（source）↔ 库里（stored）；从备份恢复为空。
 *  safetyBackup：恢复前自动做的备份；missingFiles：恢复后库里记着、文件库里没有的附件文件 */
export type RestoreReport = {
  source: string;
  safetyBackup: string | null;
  fromSchema: number;
  toSchema: number;
  counts: LibraryCounts;
  checks: Check[];
  filesCopied: number;
  missingFiles: number;
  /** 放回数据目录的本机文件；dataFilesBad：没放回去的（导出里的那一份坏了、写不进） */
  dataFiles: number;
  dataFilesBad: number;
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
export type ReaderDoc = { id: number; title: string; parent: Parent | null; size: number | null; readonly: string | null; state: ReadingState | null };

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

export type AddReport = {
  created: number[];
  existing: { identifier: string; itemId: number; title: string | null }[];
  notFound: { identifier: string; message: string }[];
  invalid: string[];
  failed: string | null;
};

// ---------- Word 集成（v0.2，decisions/0016、0017） ----------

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

/** 引文里的一条文献（Rust 的 CiteItemRef）：页码之外的字段（Zotero 转换来的前后缀等）原样带回 */
export type CiteRef = { id: string; locator?: string; label?: string; [key: string]: unknown };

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

// ---------- 排版 Agent（v0.2 W3，decisions/0018；结构照 src-tauri/src/agent/） ----------

export type AgentTokens = { input: number; output: number; cacheRead: number; cacheWrite: number };

/** 用量账本里的一次模型调用。at：UTC ISO（与库里的时间同格式）；purpose：extract 提炼要求 | plan 文档计划 */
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

export type AgentStatus = {
  mock: boolean;
  hasKey: boolean;
  keyPlace: AgentKeyPlace;
  model: string;
  /** 美元 / 百万 token */
  priceInput: number;
  priceOutput: number;
  budgetUsd: number;
  /** 论文发给模型的方式（默认结构和片段，设置里可换成全文） */
  sendMode: FormatMode;
  /** "2026-11" */
  month: string;
  monthSpentUsd: number;
  /** 最近的调用，新的在前 */
  calls: AgentCall[];
  ledgerError: string | null;
};

/** 发送前的费用估计。typicalUsd：一般情况；maxUsd：最坏情况；withinBudget：最坏情况也不超月度上限 */
export type AgentEstimate = {
  model: string;
  /** 发给哪个接口（排版经预设发） */
  provider: string;
  inputTokens: number;
  typicalUsd: number;
  maxUsd: number;
  budgetUsd: number;
  monthSpentUsd: number;
  withinBudget: boolean;
};

/** 模型调用进行中的进度（事件 agent-progress） */
export type AgentProgress = { thinkingChars: number; outputChars: number };

/** label：R1、R2……要求的出处用它指文档 */
export type FormatDocInfo = { label: string; name: string; chars: number };

/** 确定度：明文 / 只在模板 / 推断 / 未规定 */
export type FormatCertainty = "explicit" | "template" | "inferred" | "unspecified";
/** 处理方式：自动应用 / 要改内容或结构（这一版不做）/ 只检查 / 不动 */
export type FormatHandling = "auto" | "structure" | "check" | "keep";

/** verified：摘录在原文里原样找到了（Rust 核对） */
export type FormatSource = { doc: string; section: string; quote: string; verified: boolean };
/** error：值读不懂（不进规范） */
export type FormatSetting = { target: string; prop: string; value: string; error: string | null };
export type FormatSettingPatch = { target: string; prop: string; value: string };
export type FormatCheckKind = "abstract_zh_chars" | "keywords_count" | "references_count" | "caption_by_chapter";
export type FormatCheckSpec = { kind: FormatCheckKind; min: number | null; max: number | null };

export type FormatRequirement = {
  id: string;
  group: string;
  text: string;
  sources: FormatSource[];
  certainty: FormatCertainty;
  handling: FormatHandling;
  note: string;
  settings: FormatSetting[];
  check: FormatCheckSpec | null;
  /** 关掉的「自动」要求不进规范 */
  enabled: boolean;
};

/** 规范里的一个值和它的来历。requirement 为 null = 排版程序的默认做法 */
export type FormatSpecLine = {
  target: string;
  prop: string;
  targetLabel: string;
  propLabel: string;
  value: string;
  /** null = 排版程序的默认做法（规范没规定、但清掉手动格式后必须有确定值的地方） */
  requirement: string | null;
  certainty: FormatCertainty | null;
  /** 默认做法的理由 */
  note: string | null;
};

/** spec：交给排版器的规范（界面不用它的内容） */
export type FormatAssembled = { spec: unknown; lines: FormatSpecLine[]; problems: string[] };

/** brief：结构和片段；full：全文 */
export type FormatMode = "brief" | "full";

/** state：none 还没排 | delivered 已写出 | blocked 保真校验没过 */
export type FormatRunSummary = {
  id: string;
  thesisName: string;
  thesisPath: string;
  createdAt: string;
  mode: FormatMode;
  mock: boolean;
  costUsd: number;
  state: "none" | "delivered" | "blocked";
};

/** docs：文件名；requirements、runs：条数 */
export type FormatRulesetSummary = { id: string; name: string; createdAt: string; mock: boolean; docs: string[]; requirements: number; runs: number };

export type FormatRulesetView = {
  id: string;
  name: string;
  createdAt: string;
  mock: boolean;
  docs: FormatDocInfo[];
  requirements: FormatRequirement[];
  /** 读回模型输出时改正、丢掉的地方 */
  problems: string[];
  call: AgentCall | null;
  assembled: FormatAssembled;
  runs: FormatRunSummary[];
};

/** to / style 的取值：normal、heading 1…heading 4、caption、bibliography */
export type FormatStyleMapping = { from: string; to: string; reason: string; enabled: boolean };
/** maxChars：0 = 不限制 */
export type FormatRule = { pattern: string; maxChars: number; style: string; reason: string; enabled: boolean };
/** section 从 1 开始数 */
export type FormatProtect = { section: number; reason: string; enabled: boolean };
export type FormatObservation = { text: string; paragraphs: number[] };

/** 分界点：段落编号（从 1 起）+ 那一段开头的文字（Rust 用它核对文档没变） */
export type FormatAnchor = { paragraph: number; text: string };
/** 分区：前置部分（摘要）、正文、正文之后各从哪段开始；duplex = 双面印制 */
export type FormatLayout = {
  frontStart: FormatAnchor | null;
  bodyStart: FormatAnchor | null;
  backStart: FormatAnchor | null;
  reason: string;
  duplex: boolean;
  /** 单面 / 双面的默认值是怎么来的 */
  duplexNote: string;
};
/** table：文档里第几个表格（从 1 起） */
export type FormatTableSkip = { table: number; reason: string; enabled: boolean };
/** state：three_line 会排成三线表 | skipped 计划里说不排（可以改）| auto 程序自己跳过（不能改，why 是原因） */
export type FormatTable = { index: number; rows: number; cols: number; paragraph: number; firstRow: string; state: "three_line" | "skipped" | "auto"; why: string | null };

export type FormatDraft = {
  summary: string;
  styleMap: FormatStyleMapping[];
  paragraphRules: FormatRule[];
  protectSections: FormatProtect[];
  layout: FormatLayout;
  skipTables: FormatTableSkip[];
  observations: FormatObservation[];
  /** 模型给的计划里核对不过、被丢掉的项 */
  problems: string[];
};

/** ok：true 符合 | false 不符合 | null 需人工核对 */
export type FormatCheckLine = { requirement: string; text: string; ok: boolean | null; value: string; detail: string };

export type FormatRunResult = {
  appliedAt: string;
  /** 保真校验通过并写出了文件 */
  delivered: boolean;
  outputPath: string | null;
  reportPath: string | null;
  reportMd: string;
  fidelityProblems: number;
  specChecks: number;
  specFailed: number;
  checks: FormatCheckLine[];
};

export type FormatRun = {
  id: string;
  rulesetId: string;
  createdAt: string;
  thesisPath: string;
  thesisName: string;
  thesisSha256: string;
  mode: FormatMode;
  mock: boolean;
  /** 发给模型的论文原文字数 */
  sentChars: number;
  draft: FormatDraft;
  call: AgentCall | null;
  result: FormatRunResult | null;
};

/** 计划会改到的一批段落。how：rule 文字规则 | style 样式映射；from 是小写的样式名 */
export type FormatHit = { label: string; from: string; to: string; how: string; count: number; samples: string[] };
export type FormatSection = { index: number; paragraphs: number; chars: number; opening: string[] };

/** Run 的字段与预览平铺在一起（Rust 的 serde flatten）。thesisProblem：论文读不到 / 变了，预览算不出来的原因 */
export type FormatRunView = FormatRun & {
  hits: FormatHit[];
  sections: FormatSection[];
  styles: string[];
  /** 规范里有要分区处理的要求（页眉、页码、奇数页起）/ 要三线表：界面据此显示「版式」那几块 */
  needsZones: boolean;
  threeLine: boolean;
  /** 可以当分界点的段落（一级标题） */
  anchors: FormatAnchor[];
  tables: FormatTable[];
  thesisProblem: string | null;
};

export type FormatExtractPreview = { ticket: number; docs: FormatDocInfo[]; estimate: AgentEstimate; mock: boolean; hasKey: boolean };

/** totalChars：论文正文总字数；sentChars：这种方式会发出去的字数 */
export type FormatPlanPreview = {
  ticket: number;
  thesisName: string;
  mode: FormatMode;
  paragraphs: number;
  totalChars: number;
  sentChars: number;
  estimate: AgentEstimate;
  mock: boolean;
  hasKey: boolean;
};

// ---------- 事实调查（v0.3，decisions/0020；Rust：src-tauri/src/research/、crates/research-engine） ----------

export type ResearchStage = "plan" | "search" | "download" | "extract" | "verify" | "conclude" | "report";
/** awaiting_plan 计划出来了等确认 | running 后台在做 | cancelled 停下了（可以接着做）| failed 出错停下（可以接着做）| done 做完 */
export type ResearchRunStatus = "awaiting_plan" | "running" | "cancelled" | "failed" | "done";
export type ResearchTier = "high" | "medium" | "low";
export type ResearchProducerKind =
  | "intl_org"
  | "foreign_gov_stats"
  | "academic"
  | "independent_survey"
  | "platform_data"
  | "industry_report"
  | "commercial_media"
  | "cn_gov_stats"
  | "cn_state_media"
  | "self_media"
  | "unknown";
export type ResearchUncertainty = "not_found" | "conflicting" | "outdated" | "unclear_definition" | "low_trust_only";

export type ResearchSubQuestion = {
  id: string;
  text: string;
  metric: string;
  definition: string;
  population: string;
  region: string;
  period: string;
  /** official 官方统计 | alternative 官方统计之外的维度 */
  angle: "official" | "alternative";
  sourceTypes: string[];
  queries: string[];
  enabled: boolean;
};
export type ResearchDimension = { name: string; why: string; sources: string };
export type ResearchPlan = { summary: string; subQuestions: ResearchSubQuestion[]; dimensions: ResearchDimension[]; caveats: string[]; problems: string[] };
export type ResearchHit = { url: string; title: string; snippet: string; published: string | null };
export type ResearchSearch = { subQuestion: string; query: string; engine: string; hits: ResearchHit[]; error: string | null; at: string };

export type ResearchSource = {
  id: string;
  url: string;
  origin: "search" | "manual";
  subQuestions: string[];
  title: string;
  finalUrl: string | null;
  fetchedAt: string | null;
  sha256: string | null;
  kind: string | null;
  contentType: string | null;
  ext: string | null;
  bytes: number;
  textChars: number;
  fetchError: string | null;
  /** 不是本机直接下载到的：claude_web_fetch = 本机下载失败后改用 Claude 网页抓取 */
  fetchedVia: string | null;
  textError: string | null;
  extracted: boolean;
  readChars: number;
  truncated: boolean;
  extractError: string | null;
  publisher: string;
  published: string;
  tier: ResearchTier | null;
  itemId: number | null;
};

export type ResearchFact = {
  id: string;
  source: string;
  subQuestion: string;
  metric: string;
  value: string;
  unit: string;
  region: string;
  population: string;
  period: string;
  definition: string;
  producer: string;
  producerKind: ResearchProducerKind;
  relayed: boolean;
  quote: string;
  unitQuote: string;
  check: { status: "pending" | "verified" | "unverified"; reason: string | null; span: { start: number; end: number } | null; occurrences: number; parsed: unknown };
  tier: ResearchTier;
};

export type ResearchCalc = { id: string; op: "diff" | "ratio" | "pct_change" | "mean" | "sum"; inputs: string[]; label: string; decimals: number; result: string | null; shown: string; unit: string; steps: string; error: string | null };

export type ResearchSegment = { kind: "text"; text: string } | { kind: "fact"; id: string; text: string } | { kind: "calc"; id: string; text: string } | { kind: "unmatched"; text: string; why: string };

export type ResearchConclusion = { id: string; template: string; segments: ResearchSegment[]; facts: string[]; calcs: string[]; uncertainty: ResearchUncertainty[]; note: string; issues: string[] };

export type ResearchStep = {
  kind: ResearchStage;
  label: string;
  at: string;
  provider: string;
  model: string;
  inputTokens: number;
  outputTokens: number;
  searches: number;
  costUsd: number;
  mock: boolean;
  ok: boolean;
  note: string | null;
};

export type ResearchModelRef = { provider: string; model: string };

export type ResearchRun = {
  uid: string;
  question: string;
  seq: number;
  previous: string | null;
  createdAt: string;
  updatedAt: string;
  finishedAt: string | null;
  stage: ResearchStage;
  status: ResearchRunStatus;
  error: string | null;
  mock: boolean;
  config: { planner: ResearchModelRef; worker: ResearchModelRef; searchEngine: string; trust: { tiers: Partial<Record<ResearchProducerKind, ResearchTier>> }; limits: Record<string, number> };
  plan: ResearchPlan;
  searches: ResearchSearch[];
  sources: ResearchSource[];
  facts: ResearchFact[];
  calcs: ResearchCalc[];
  conclusions: ResearchConclusion[];
  gaps: string[];
  steps: ResearchStep[];
};

/** state：ok 可读并摘过 | failed 下载失败 | no_text 取不出文字 | pending 还没做到 */
export type ResearchSourceRow = ResearchSource & { tierLabel: string | null; facts: number; verified: number; producers: string[]; state: "ok" | "failed" | "no_text" | "pending" };
export type ResearchFactRow = ResearchFact & { producerKindLabel: string; tierLabel: string; sourceTitle: string; sourceUrl: string };
export type ResearchFactBrief = { id: string; metric: string; region: string; population: string; period: string; producer: string; value: string; source: string };
export type ResearchDiff = {
  previousUid: string;
  previousAt: string;
  changed: { old: ResearchFactBrief; new: ResearchFactBrief }[];
  added: ResearchFactBrief[];
  removed: ResearchFactBrief[];
  unchanged: number;
  sourcesAdded: { id: string; title: string; url: string }[];
  sourcesRemoved: { id: string; title: string; url: string }[];
  conclusionsAdded: string[];
  conclusionsRemoved: string[];
  conclusionsSame: number;
};

export type ResearchReport = {
  uid: string;
  question: string;
  seq: number;
  status: ResearchRunStatus;
  createdAt: string;
  finishedAt: string | null;
  mock: boolean;
  plannerModel: string;
  workerModel: string;
  searchEngine: string;
  conclusions: ResearchConclusion[];
  gaps: string[];
  tableName: string;
  table: { tier: ResearchTier; label: string; kinds: string[] }[];
  tableChanges: string[];
  summary: string;
  subQuestions: ResearchSubQuestion[];
  dimensions: ResearchDimension[];
  caveats: string[];
  planProblems: string[];
  searches: ResearchSearch[];
  sources: ResearchSourceRow[];
  facts: ResearchFactRow[];
  calcs: ResearchCalc[];
  steps: ResearchStep[];
  totals: {
    subQuestions: number;
    searches: number;
    sources: number;
    readable: number;
    downloadFailed: number;
    noText: number;
    facts: number;
    verified: number;
    unverified: number;
    conclusionIssues: number;
    costUsd: number;
    calls: number;
  };
  notes: string[];
  diff: ResearchDiff | null;
};

/** 审计：对存下来的调查从头再核一遍发现的问题 */
export type ResearchFinding = { kind: "quote" | "value" | "unit" | "text" | "tier" | "calc" | "conclusion" | "order"; target: string; message: string };

export type ResearchRunView = { questionId: number; run: ResearchRun; report: ResearchReport; findings: ResearchFinding[]; running: boolean; planEditable: boolean };

export type ResearchRunSummary = {
  uid: string;
  seq: number;
  stage: ResearchStage;
  status: ResearchRunStatus;
  mock: boolean;
  createdAt: string;
  finishedAt: string | null;
  sources: number;
  verifiedFacts: number;
  conclusions: number;
  costUsd: number;
};
export type ResearchQuestion = { id: number; uid: string; text: string; createdAt: string; updatedAt: string; runs: ResearchRunSummary[] };

export type ResearchEstimateLine = { label: string; count: number; typicalUsd: number; maxUsd: number };
export type ResearchEstimate = { typicalUsd: number; maxUsd: number; budgetUsd: number; monthSpentUsd: number; withinBudget: boolean; lines: ResearchEstimateLine[] };

export type ResearchPlanPreview = { ticket: number; question: string; chars: number; provider: string; model: string; webSearches: number; estimate: ResearchEstimate; mock: boolean; missingKeys: string[] };
export type ResearchExecutePreview = {
  ticket: number;
  uid: string;
  stage: ResearchStage;
  subQuestions: number;
  queries: number;
  searchEngine: string;
  maxSources: number;
  manualSources: number;
  workerModel: string;
  plannerModel: string;
  estimate: ResearchEstimate;
  mock: boolean;
  missingKeys: string[];
  /** 最坏情况会超过月度上限：做到一半可能停下 */
  mayStop: boolean;
};

export type ResearchProgress = { uid: string | null; stage: ResearchStage; done: number; total: number; message: string };

/** 1.3.4 起事实调查的两个模型是预设：哪个接口的密钥都可能要 */
export type ResearchKeyWhich = ApiKeyWhich;
export type ResearchEndpoint = { provider: "anthropic" | "openai_compatible"; model: string; baseUrl: string | null };
export type ResearchPrice = { input: number; output: number };
export type ResearchSettings = {
  planner: ResearchEndpoint;
  worker: ResearchEndpoint;
  /** 每个模型接口的专用搜索：claude_web_search | none（用 Tavily） */
  dedicatedSearch: Record<string, string>;
  tavilyDepth: "basic" | "advanced";
  planWebSearches: number;
  trust: { tiers: Partial<Record<ResearchProducerKind, ResearchTier>> };
  prices: { models: Record<string, ResearchPrice>; tavilyCreditUsd: number | null; claudeSearchUsd: number | null };
  /** 本机下载失败时改用 Claude 网页抓取（要 Anthropic 的密钥） */
  webFetchFallback: boolean;
  /** 网页抓取用的模型 */
  fetchModel: string;
};
export type ResearchStatus = {
  mock: boolean;
  settings: ResearchSettings;
  keys: { which: ResearchKeyWhich; label: string; has: boolean; place: AgentKeyPlace; needed: boolean }[];
  searchEngine: string;
  planWebSearches: number;
  prices: { role: "planner" | "worker"; model: string; input: number; output: number; known: boolean }[];
  tavilyCreditUsd: number;
  claudeSearchUsd: number;
  trust: { kind: ResearchProducerKind; label: string; hint: string; tier: ResearchTier; defaultTier: ResearchTier }[];
  trustName: string;
  budgetUsd: number;
  month: string;
  monthSpentUsd: number;
  calls: (AgentCall & { provider: string; kind: string; searches: number })[];
  ledgerError: string | null;
  running: string | null;
};
export type ResearchAdded = { key: string; itemId: number; created: boolean; attachmentId: number | null; attachmentError: string | null };
export type ResearchExportFormat = "markdown" | "html" | "docx";

// ---------- 概念研究（v0.4，decisions/0024；Rust：src-tauri/src/concept/、crates/concept-engine） ----------

export type ConceptRole = "body" | "heading" | "sidenote" | "note" | "guide" | "matter";
export type ConceptUnitKind = "book" | "chapter" | "section" | "part" | "container" | "guide" | "notes" | "matter";
export type ConceptNumbering = "glasgow" | "chapter" | "plain";
export type ConceptEntry = "chapter" | "selection" | "question" | "concept" | "card";
export type ConceptProduce = "concept" | "argument" | "comment" | "counterfactual" | "note" | "relation";
export type ConceptCardKind = "concept" | "argument" | "comment" | "counterfactual" | "note";
export type ConceptCategory = "original" | "others" | "explanation" | "speculation";
export type ConceptCheckStatus = "pending" | "verified" | "unanchored" | "speculative";
export type ConceptZhStatus = "verified" | "paragraph_only" | "unaligned";
/** 一章是怎么对上的：exact 段数相同、按顺序对；fitted 段数不同、算法对的（可能有偏差）；none 没对上 */
export type ConceptAlignMethod = "exact" | "fitted" | "none";
export type ConceptRelationKind = "cause" | "contains" | "opposes" | "example" | "premise" | "revises";
export type ConceptRunStatus = "ready" | "running" | "cancelled" | "failed" | "done";
export type ConceptStepKind = "model" | "library" | "web";
/** 1.3.4 起概念研究的模型是预设：哪个接口的密钥都可能要 */
export type ConceptKeyWhich = ApiKeyWhich;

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
  pageSource: string;
  hasPages: boolean;
  originalUid: string | null;
  translationUid: string | null;
  createdAt: string;
  converter: string | null;
  warnings: string[];
};

/** 这个附件已经解析过的文本，和重新解析会动到的研究、卡片（译本还算上原著上的研究） */
export type ConceptExisting = { uid: string; runs: number; cards: number };
/** `existing` 不为空：确认后走 conceptTextReparse（就地替换），不再存第二份 */
export type ConceptTextPreview = { ticket: number; preview: ConceptPreview; candidates: ConceptTextSummary[]; existing: ConceptExisting | null; converter: string | null; mock: boolean };
export type ConceptPrepared =
  | ({ kind: "epub" } & ConceptTextPreview)
  | { kind: "pdf"; ticket: number; pages: number; limit: number; overLimit: boolean; hasMathpix: boolean; costUsd: number; budgetUsd: number; monthSpentUsd: number; mock: boolean; existing: ConceptExisting | null };
/** 重新解析后一句的结果：原位跟过去 / 位置变了 / 没挂上原文 */
export type ConceptReanchorOutcome = "kept" | "moved" | "lost";
/** 有变化的一句：`at` 是卡片编号（K3）或关系编号（R2），`sentence` 从 1 起（关系的说明是 null） */
export type ConceptReanchorChange = { at: string; title: string; sentence: number | null; outcome: ConceptReanchorOutcome; from: string | null; to: string | null; zhLost: boolean; note: string | null };
export type ConceptReparseRun = {
  uid: string;
  textUid: string;
  skillTitle: string;
  label: string;
  cards: number;
  kept: number;
  moved: number;
  lost: number;
  zhLost: number;
  scopeDropped: number;
  changes: ConceptReanchorChange[];
  findings: ConceptFinding[];
};
export type ConceptReparseReport = { uid: string; backup: string; paragraphs: number; cards: number; kept: number; moved: number; lost: number; zhLost: number; findings: number; runs: ConceptReparseRun[] };
export type ConceptReparseResult = { summary: ConceptTextSummary; report: ConceptReparseReport };

export type ConceptUnitInfo = {
  index: number;
  key: string;
  label: string;
  kind: ConceptUnitKind;
  depth: number;
  body: number;
  sidenotes: number;
  notes: number;
  guide: number;
  pages: [string, string] | null;
  aligned: boolean | null;
  otherCount: number | null;
  /** 没有译本是 null */
  method: ConceptAlignMethod | null;
  /** 对得稳的段落占多少（0–1）；low = 要提示「可能有偏差」 */
  confidence: number | null;
  low: boolean | null;
};

export type ConceptTextView = {
  summary: ConceptTextSummary;
  units: ConceptUnitInfo[];
  translation: ConceptTextSummary | null;
  original: ConceptTextSummary | null;
  alignedUnits: number;
  mismatchedUnits: string[];
  /** 段数不同、算法对的章数；其中置信度低的章 */
  fittedUnits: number;
  lowUnits: string[];
  /** 对齐时用的向量模型（null = 只看长度和锚点） */
  alignmentSimilarity: string | null;
};

export type ConceptPageBreak = { at: number; page: string };
export type ConceptPara = {
  seq: number;
  key: string;
  role: ConceptRole;
  number: number | null;
  text: string;
  page: string | null;
  breaks: ConceptPageBreak[];
  attached: number | null;
  marker: string | null;
  /** 对齐的另一边（seq）：一段可能对着几段，没对上是空的 */
  partners: number[];
};

export type ConceptUnitView = {
  textUid: string;
  unit: ConceptUnitInfo;
  paragraphs: ConceptPara[];
  translationUid: string | null;
  translation: ConceptPara[];
  translationLabel: string | null;
  aligned: boolean;
  /** 算法对的章：合并（一对多、多对一）的组数、落空的段数 */
  merged: number;
  unmatched: number;
  language: string;
};

export type ConceptSearchHit = {
  seq: number;
  key: string;
  role: ConceptRole;
  unit: number;
  unitKey: string;
  unitLabel: string;
  text: string;
  viaTranslation: boolean;
  translationKey: string | null;
  translationText: string | null;
};

/** 「问这本书」按意思找到的一段：比按词检索多了相关度和找到的方式 */
export type ConceptAskHit = ConceptSearchHit & {
  /** 相关度 0…1（重排的分数；重排用不了时是向量的相似度；按词检索时是 null） */
  score: number | null;
  via: "semantic" | "keyword" | "both";
};

/** 一份文本的语义索引建到哪了（向量在 search.db，本机模型算的） */
export type ConceptIndexStatus = {
  textUid: string;
  total: number;
  done: number;
  running: boolean;
  error: string | null;
  /** 向量模型的名字；本机模型用不了时是 null，issue 说原因 */
  model: string | null;
  issue: string | null;
};

export type ConceptAskResult = {
  hits: ConceptAskHit[];
  /** semantic：按意思找的；keyword：退回了按词检索 */
  mode: "semantic" | "keyword";
  reranked: boolean;
  note: string | null;
  index: ConceptIndexStatus;
};

export type LocalServiceModel = { key: string; name: string; context: number; query: string | null };

/** 本机模型（~/Documents/LLM 里的向量和重排模型）的状态 */
export type LocalStatus = {
  mode: "real" | "mock" | "off";
  dir: string;
  embedding: LocalServiceModel | null;
  rerank: LocalServiceModel | null;
  embeddingRunning: boolean;
  rerankRunning: boolean;
  issue: string | null;
};

export type ConceptSkillStep = {
  id: string;
  kind: ConceptStepKind;
  title: string;
  produces: ConceptProduce[];
  input: string[];
  maxOutputTokens: number;
  optional: boolean;
  offByDefault: boolean;
  maxResults: number;
  instructions: string;
};
export type ConceptSkill = {
  name: string;
  title: string;
  version: number;
  description: string;
  entries: ConceptEntry[];
  produces: ConceptProduce[];
  steps: ConceptSkillStep[];
  general: string;
  origin: "builtin" | "user";
  overridesBuiltin: boolean;
  needsInstruction: boolean;
};

export type ConceptSettings = {
  model: string;
  effort: string;
  dedicatedSearch: boolean;
  pdfPageLimit: number;
  openaiBase: string | null;
  mathpixBase: string | null;
  prices: ResearchSettings["prices"];
};

export type ConceptStatus = {
  mock: boolean;
  settings: ConceptSettings;
  keys: { which: ConceptKeyWhich; label: string; has: boolean; place: AgentKeyPlace; needed: boolean }[];
  provider: string;
  searchEngine: string;
  skills: ConceptSkill[];
  brokenSkills: { folder: string; error: string }[];
  skillsDir: string;
  priceInput: number;
  priceCached: number;
  priceOutput: number;
  longContextTokens: number;
  webSearchUsd: number;
  mathpixPageUsd: number;
  budgetUsd: number;
  monthSpentUsd: number;
  calls: ResearchStatus["calls"];
  running: string | null;
};

export type ConceptSpan = { start: number; end: number };
export type ConceptCheck = {
  status: ConceptCheckStatus;
  span: ConceptSpan | null;
  pages: string | null;
  zhParagraph: string | null;
  zhStatus: ConceptZhStatus | null;
  zhSpan: ConceptSpan | null;
  note: string | null;
};
export type ConceptSentence = { category: ConceptCategory; text: string; paragraph: string | null; quote: string | null; zh: string | null; source: string | null; check: ConceptCheck };
export type ConceptCard = { id: string; kind: ConceptCardKind; title: string; sentences: ConceptSentence[]; step: string; about: string[] };
export type ConceptRelation = { id: string; from: string; to: string; kind: ConceptRelationKind; note: ConceptSentence; step: string };
export type ConceptSource = {
  id: string;
  origin: "library" | "web";
  title: string;
  itemId: number | null;
  attachmentId: number | null;
  url: string | null;
  finalUrl: string | null;
  sha256: string | null;
  ext: string | null;
  fetchedAt: string | null;
  textChars: number;
  error: string | null;
  addedItem: number | null;
};
export type ConceptScope = {
  entry: ConceptEntry;
  text: string;
  translation: string | null;
  paragraphs: string[];
  unit: string | null;
  question: string | null;
  terms: string[];
  cards: [string, string][];
  instruction: string | null;
  skip: string[];
  with: string[];
};
export type ConceptStepRecord = {
  id: string;
  label: string;
  at: string;
  provider: string;
  model: string;
  inputTokens: number;
  outputTokens: number;
  searches: number;
  costUsd: number;
  mock: boolean;
  ok: boolean;
  note: string | null;
  raw: string | null;
};
export type ConceptRun = {
  uid: string;
  skill: string;
  skillTitle: string;
  skillVersion: number;
  scope: ConceptScope | null;
  status: ConceptRunStatus;
  nextStep: number;
  error: string | null;
  model: { provider: string; model: string };
  effort: string;
  mock: boolean;
  createdAt: string;
  updatedAt: string;
  finishedAt: string | null;
  steps: ConceptStepRecord[];
  cards: ConceptCard[];
  relations: ConceptRelation[];
  sources: ConceptSource[];
  rejected: { step: string; card: string; sentence: ConceptSentence; reason: string }[];
  targets: ConceptCard[];
  previous: string | null;
};
export type ConceptFinding = { at: string; sentence: number | null; message: string };
/** aligned：原著的段落对齐的中译段落（「译:」开头的引用名，一段可能对着几段，都在 paragraphs 里） */
export type ConceptAnchoredParagraph = { key: string; text: string; role: ConceptRole; pages: string | null; unit: number; seq: number; translation: boolean; aligned: string[] };
export type ConceptRunView = {
  textUid: string;
  translationUid: string | null;
  run: ConceptRun;
  findings: ConceptFinding[];
  svg: string;
  running: boolean;
  costUsd: number;
  paragraphs: ConceptAnchoredParagraph[];
};
export type ConceptRunSummary = {
  uid: string;
  textUid: string;
  skill: string;
  skillTitle: string;
  status: ConceptRunStatus;
  mock: boolean;
  unit: string | null;
  firstParagraph: string | null;
  label: string;
  createdAt: string;
  cards: { key: string; kind: ConceptCardKind; title: string }[];
};
export type ConceptRunRequest = {
  textUid: string;
  skill: string;
  entry: ConceptEntry;
  paragraphs?: string[];
  unit?: string | null;
  question?: string | null;
  terms?: string[];
  cards?: [string, string][];
  instruction?: string | null;
  skip?: string[];
  with?: string[];
};
export type ConceptStepLine = { id: string; title: string; kind: ConceptStepKind; sends: string; maxOutputTokens: number; inputTokens: number; typicalUsd: number; maxUsd: number };
export type ConceptRunPreview = {
  ticket: number;
  skill: string;
  skillTitle: string;
  resume: string | null;
  paragraphs: number;
  chars: number;
  languages: string[];
  first: string | null;
  last: string | null;
  targets: string[];
  steps: ConceptStepLine[];
  provider: string;
  model: string;
  effort: string;
  searchEngine: string;
  typicalUsd: number;
  maxUsd: number;
  budgetUsd: number;
  monthSpentUsd: number;
  withinBudget: boolean;
  missingKeys: string[];
  mock: boolean;
};
export type ConceptProgress = { uid: string; step: string; done: number; total: number; message: string };
export type ConceptExportFormat = "markdown" | "html" | "docx";
export type ConceptQuote = {
  runUid: string;
  card: string;
  cardTitle: string;
  text: string;
  language: string;
  paragraph: string;
  pages: string | null;
  zh: string | null;
  zhParagraph: string | null;
};


// ---------- 接口、模型预设和用量（1.3.4 起预设制，decisions/0051；src-tauri/src/gateway/） ----------

/** 十个接口。中国的几家（aliyun、stepfun、kimi、deepseek）走中国站、按人民币计价 */
export type ModelProvider = "anthropic" | "openai" | "google" | "vertex" | "meta" | "aliyun" | "stepfun" | "kimi" | "deepseek" | "openrouter";
export type ApiKeyWhich = "anthropic" | "deepseek" | "tavily" | "openai" | "mathpix" | "google" | "meta" | "aliyun" | "stepfun" | "kimi" | "openrouter";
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
/** find：查和搜（2.0.0 第 13 期加）；subagent：读（第 13 期起叫「读」，键不变）。第 15 期起没有「对话」「编码」两格：主角色用自己的预设 */
export type PresetSlot = "find" | "subagent" | "worker" | "review" | "web" | "import" | "research_plan" | "research_work" | "concept" | "format";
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
export type SlotView = { id: PresetSlot; label: string; hint: string; preset: string };
export type ModelProviderView = {
  id: ModelProvider;
  label: string;
  ready: boolean;
  key: ApiKeyWhich | null;
  keyPlace: AgentKeyPlace | null;
  /** 按人民币计价（中国的几家） */
  cny: boolean;
  /** Gemini、Vertex：标了用免费额度（账本记 0）；别家是 null */
  free: boolean | null;
  /** 清单里有几个模型在这个接口上 */
  models: number;
};
export type ModelKeyView = { which: ApiKeyWhich; label: string; has: boolean; place: AgentKeyPlace };
export type ModelStatus = {
  /** 开发版、测试：模拟模型，不联网、不花钱 */
  mock: boolean;
  providers: ModelProviderView[];
  otherKeys: ModelKeyView[];
  vertex: { project: string; location: string; adc: boolean; gcloud: boolean };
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
  byPurpose: UsageSlice[];
  /** 本月每天（1 号起） */
  days: number[];
  cache: { input: number; read: number; write: number; hitRate: number };
  recent: UsageCall[];
  conversationUsd: number | null;
};

// ---------- 对话、角色、知识库（1.0.2，decisions/0030；1.1.0 起回答是 Agent 循环，src-tauri/src/harness/） ----------

/** 技能：对话里点名用（/），跑的还是原来的那套流程 */
export type SkillId = "research" | "concept" | "format";

export type ChatSummary = {
  /** 以前的调查、研究还没有对话时是 null（点开接着问时再建） */
  uid: string | null;
  title: string;
  role: string;
  skill: SkillId | null;
  refUid: string | null;
  /** 生长阶段：0 发芽、1 生长、2 常青 */
  stage: number;
  /** 属于哪个项目（项目的 uid；2.0.0 第 2 期） */
  project?: string | null;
  createdAt: string;
  updatedAt: string;
};

/** 状态行的一格：Agent 图标 + 一句话；sub 是子代理的 id（收在派它的那一格下面） */
export type ChatStep = { agent: string; text: string; sub?: string | null };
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
  kb?: string | null;
  passage?: number | null;
  item?: number | null;
  /** 网页（1.1.0 第 4 期，回答里的 [W12]）：网址、取回的那一页（存进知识库用） */
  url?: string | null;
  webPage?: number | null;
  /** 出自文献库的 PDF（1.2.0 第 3 期）：附件、物理页码；「在阅读器里打开」跳到那一页、亮出这一段 */
  attachment?: number | null;
  pdfPage?: number | null;
  /** 出自种进知识库的本机 PDF（1.3.0 第 5 期，`kb_files.id`）：「在阅读器里打开」只看 */
  file?: number | null;
  /** 这一段后面的图（1.3.0）：网页里的、知识库里的（`api.pictureUrl`） */
  images?: KbPicture[];
  /** 出自种进知识库的本机文件（1.3.0 第 3 期）：「打开原文件」 */
  openFile?: boolean;
};
/** kind=page（2.0.0 第 8 期）：url 是本机网址，点开是预览窗，不「存进」 */
export type ChatDelivery = { kind: string; title: string; desc: string; meta: string; kb: { uid: string; name: string } | null; body?: string; url?: string | null };
/** 交接单的卡（2.0.0 第 3 期，project/handoff.rs）：handoff 交出去了（编号、标题、文件夹）；takeover 接回来（报告种进了哪个库、交回的文件） */
export type ChatTask = {
  kind: "handoff" | "takeover";
  project: string;
  number: number;
  title: string;
  /** tasks/007-short-name */
  dir: string;
  /** 文件夹的完整路径 */
  path: string;
  report?: { status: string; kb: string; kbUid: string; material: string | null } | null;
  outputs?: { name: string; path: string }[];
};
/** 旧的问题卡（1.1.0–1.3.x）：一句问话、几个选项；1.0.x 的演示回答是一句话。2.0.0 起是 `asks` */
export type ChatAsk = string | { question: string; options: string[] };
/** ASK 卡（2.0.0 第 5 期，照 Claude Code 的 AskUserQuestion）：1–4 题；kind 是 spend：花钱的确认，只有「允许 / 不要」；confirm（第 6 期）：出沙箱、高危命令，只有给的几项。
 *  id：这张卡的号（旧的卡没有），回答时带回去，后端核对答的是不是这一张 */
export type AskChoice = { label: string; description?: string; preview?: string };
export type AskQuestion = { question: string; header: string; multiSelect: boolean; options: AskChoice[] };
export type AskCard = { questions: AskQuestion[]; kind?: string; id?: string; tool?: string; title?: string; changes?: ChangeItem[]; spend?: ChangeSpend | null };
export type AskPicked = { picked: string[]; other: string; note: string };
export type AskAnswer = { skipped: boolean; items: AskPicked[] };
/** 改库卡（kind = change，2.0.0 第 14 期）的一项：改的是谁、改哪、原来的（删除线）、改成的（加粗）；null 是没有（新加的、删掉的） */
export type ChangeItem = { id: string; target: string; field: string; before: string | null; after: string | null; op?: unknown };
/** 改库卡做的时候还要花钱（不画：后端另出花钱卡） */
export type ChangeSpend = { usd: number | null; overBudget: boolean; what: string };
/** 答改库卡：勾了哪几项（项的 id）；全不勾 = 不要，库不变 */
export type ChangeAnswer = { kind: "change"; checked: string[] };
/** 一回里问过的一张：答了带回答；retired：没回答、直接说了别的 */
export type ChatAsked = { card: AskCard; callId: string; answer?: AskAnswer | ChangeAnswer | null; retired?: boolean };
/** 回答里的改动行（2.0.0 第 14 期）：Auto 做的、改库卡确认后做的，一次调用一行；summary 是整句（「加减标签 · 改了 3 条」「开调查 · 开始了」）；
 *  undoable：能不能撤（开调查、开概念研究不能，不画「撤销」）；undone：撤过了 */
export type ChatChange = { id: string; tool: string; summary: string; undoable: boolean; undone: boolean };
/** 写的工具的权限（2.0.0 第 14 期）：never 模型看不到、ask 出改库卡、auto 直接做 */
export type PermLevel = "never" | "ask" | "auto";
/** 设置 › Agent 权限表的一行。undo = none 的不能 auto；fixed：项目里改文件、跑命令的现有规矩，只看不改 */
export type PermRow = {
  tool: string;
  plugin: string;
  label: string;
  writes: "library" | "kb" | "research" | "chat" | "project" | "settings";
  undo: "library" | "kb" | "chat" | "round" | "none";
  level: PermLevel;
  fixed: boolean;
};
/** 提议写的项目技能（propose_skill）：点「存」才写进 path；saved 是存进去的位置 */
export type ChatSkillCard = { name: string; description: string; body: string; path: string; replaces: boolean; saved?: string };
/** 技能（2.0.0 第 5 期，plugins.rs）：origin 是 plugin:<插件>、user、project */
export type SkillFile = { name: string; description: string; title: string; origin: string; path: string | null };
/** done 写完 / asked 问了你 / limit 轮数到了 / looping 打转 / stopped 停了 / budget 月上限 / refusal 拒答 / truncated 被截断 / error 出错 */
export type ChatEnding = "done" | "asked" | "limit" | "looping" | "stopped" | "budget" | "refusal" | "truncated" | "error";
/** 一条消息的内容：你说的只有 text；Pith 的是状态行、段落（[n] 是编号）、出处、问题卡、交付卡，和这一回用的模型、花的钱、怎么结束的 */
export type ChatBody = {
  /** 请来说一条的角色（2.0.0 第 12 期，`ask_role`）；askedBy 是请它的那个 */
  guest?: boolean;
  askedBy?: string;
  text?: string;
  role?: string;
  /** 站主这一句用了斜杠命令（/init） */
  command?: ChatCommand | null;
  /** 站主这一句 @ 点名的以前的对话、调查报告（2.0.0 第 11 期） */
  refs?: ChatRef[];
  mock?: boolean;
  steps?: ChatStep[];
  paragraphs?: string[];
  cites?: ChatCite[];
  ask?: ChatAsk | null;
  /** 这一回问过的 ASK 卡 */
  asks?: ChatAsked[];
  /** 停在最后一张卡上等你 */
  waiting?: boolean;
  /** 提议写的项目技能 */
  skill?: ChatSkillCard | null;
  delivery?: ChatDelivery | null;
  /** 交出去、接回来的卡（2.0.0 第 3 期）；作者是 task 的消息里是后台的活交回的（第 13 期，ChatBgTask） */
  task?: ChatTask | ChatBgTask | null;
  /** 这一回改了项目里的哪些文件（2.0.0 第 6 期）：回答下面「撤销」 */
  undo?: ChatUndo | null;
  /** 这一回改了文献库、知识库的哪几次（2.0.0 第 14 期）：一行「改了 3 条 · 撤销」 */
  changes?: ChatChange[];
  /** 任务板：这一回派的「工」「审」（2.0.0 第 7 期） */
  board?: ChatBoardItem[];
  /** 任务清单（2.0.0 第 11 期） */
  plan?: ChatPlanItem[];
  model?: string;
  costUsd?: number;
  ending?: ChatEnding;
  note?: string | null;
};
/** variants：站主这一句重答过（2.0.0 第 10 期），看着的是第几版（index 从 1 起）、每一版站主那一句的位置 */
export type ChatMessage = { position: number; author: string; body: ChatBody; createdAt: string; variants?: { index: number; positions: number[] } | null };
/** 压过的地方（2.0.0 第 10 期）：盖到 upto 那一条（含），后面画一条细线，点开看摘要 */
export type ChatSummaryMark = { upto: number; text: string; tokensBefore: number; tokensAfter: number; createdAt: string };
/** 小环（2.0.0 第 10 期）：窗口多大、各块估多少；到 threshold（比例）下一回发之前自动压 */
export type ChatContext = { window: number; system: number; tools: number; summary: number; chat: number; used: number; threshold: number; canCompact: boolean };
/** 一回改的文件（kind：create 新建 / modify 改 / delete 删；主文件夹里是相对路径）；undone：撤销过了 */
export type ChatUndo = { project: string; files: { path: string; kind: "create" | "modify" | "delete" }[]; undone?: boolean };
/** 撤销的结果：done；没做是因为这些文件后来又改过（changed），问过站主带 force 再调 */
export type UndoReply = { done: boolean; count: number; changed: string[] };
/** 子代理五种（delegate 的 kind，2.0.0 第 13 期长全）：find 查、search 搜、read 读、review 审、work 工 */
export type CrewKind = "find" | "search" | "read" | "review" | "work";
/** 任务板的一项：「工」（work，paths 是划给它的）、「审」（review），第 13 期起也有查、搜、读；status：waiting 排着 / running 在做 / done 做完 / failed 没做成 */
export type ChatBoardItem = { id: string; kind: CrewKind; title: string; paths?: string[]; status: "waiting" | "running" | "done" | "failed" };
/** 后台的活（2.0.0 第 13 期，chat_tasks 表）：只有查、搜、读能放后台。unfinished：关了 App 没做完 */
export type TaskKind = "find" | "search" | "read";
export type TaskStatus = "running" | "done" | "unfinished" | "stopped" | "failed";
/** 一段对话的后台的活（chat_tasks）：step 是到哪一步（最近一步的文字），summary 是报告开头几句（做完才有） */
export type TaskView = { uid: string; kind: TaskKind; title: string; status: TaskStatus; step: string; summary: string; costUsd: number; startedAt: string; finishedAt: string | null };
/** 任务卡（作者是 task 的那条消息的 body.task）：report 是全文，编号在 body.cites */
export type ChatBgTask = { uid: string; kind: TaskKind; title: string; status: TaskStatus; summary: string; report: string; costUsd: number };
/** 这段对话用到的资料（证据账里 cited 的，按资料分组） */
export type SourceGroup = { source: string; cites: ChatCite[] };
/** 任务清单的一项（2.0.0 第 11 期，update_plan）：同时只有一项 in_progress */
export type ChatPlanItem = { content: string; status: "pending" | "in_progress" | "completed" };
/** @ 点名的以前的一段（2.0.0 第 11 期）：chat 对话（uid 是对话的）、research 调查报告（uid 是调查的） */
export type ChatRef = { kind: "chat" | "research"; uid: string; title: string };
/** 正在回答的那一回（轮询 chat_live） */
export type ChatLive = { run: string; author: string; steps: ChatStep[]; text: string; startedAt: string; ask?: AskCard | null; board?: ChatBoardItem[]; plan?: ChatPlanItem[]; guests?: { author: string; body: ChatBody }[]; changes?: ChatChange[] };
/** pending：等着你回答的 ASK 卡（点过停、App 重开过；正在回答时看 chatLive 的 ask） */
/** preset：输入框下面换过的预设（只这段，2.0.0 第 15 期）；null 跟着主角色。presetEffective：实际用的预设 id */
export type Chat = Omit<ChatSummary, "uid"> & { uid: string; kbs: string[]; messages: ChatMessage[]; running: boolean; pending?: AskCard | null; summaries?: ChatSummaryMark[]; preset: string | null; presetEffective: string };

// ---------- 项目（2.0.0 第 2 期，decisions/0053、0055；src-tauri/src/project/） ----------

export type ProjectFolder = { path: string; writable: boolean; missing: boolean };
export type Project = {
  uid: string;
  name: string;
  slug: string;
  /** code / work / research；挂上的可以没有 */
  kind: string | null;
  /** 主文件夹（能改） */
  root: string;
  /** Pith 在空文件夹里写了骨架；false：只挂上 */
  initialized: boolean;
  kbs: string[];
  suggestHandoff: boolean;
  folders: ProjectFolder[];
  /** 主文件夹不在了 */
  missing: boolean;
  createdAt: string;
  updatedAt: string;
};
export type ProjectKind = { id: string; name: string; line: string; git: boolean; questions: { key: string; ask: string; default: string }[] };
/** snapshots：这台机器上 git 能用（不能用就没有快照、不能撤销） */
export type ProjectSetup = { kinds: ProjectKind[]; home: string; homeSet: boolean; snapshots: boolean };
export type ProjectCreated = { project: Project; how: "initialized" | "attached" | "relinked"; wrote: string[]; git: boolean | null };
export type ProjectPatch = Partial<{ name: string; slug: string; kind: string; kbs: string[]; suggestHandoff: boolean }>;
/** 项目的后台命令（2.0.0 第 8 期，project/background.rs）：keep 是留着的 dev server（退出 Pith 才停） */
export type BackgroundInfo = {
  id: string;
  name: string;
  command: string;
  keep: boolean;
  status: "running" | "exited" | "stopped";
  exitCode: number | null;
  url: string | null;
  port: number | null;
  startedAt: number;
};
/** 提示词（2.0.0 第 8 期，prompts.rs） */
export type Prompt = { uid: string; name: string; body: string; updatedAt: string };
/** 斜杠命令（Pith 自己的）：这一句前面加一段固定的指示 */
export type ChatCommand = "init" | "handoff" | "takeover" | "organize" | (string & {});

export type Role = {
  uid: string;
  name: string;
  /** 头像上的一个字 */
  mark: string;
  line: string;
  prompt: string;
  /** 角色的预设（预设的 id）：每个角色都有，新建时必填；没设过的后端填「日常 · Flash Max」（2.0.0 第 15 期） */
  model: string;
  /** 头像库里的一枚（2.0.0 第 12 期，`marks/avatars/<键>.svg`）；空的用头像字 */
  avatar?: string;
  builtin: boolean;
  edited: boolean;
};

// ---------- Agent 说明书（2.0.0 第 15 期，设置 › Agent）：都从真的清单取 ----------

/** 研究的循环七站：问 拆 找 读 审 写 留（decisions/0060） */
export type LoopId = "ask" | "split" | "find" | "read" | "review" | "write" | "keep";
/** 一站靠的一样：工具、子代理（id 是 kind）、角色（id 是 uid）、App 的功能（ASK 卡、任务清单、知识库……） */
export type LoopUse = { kind: "tool" | "crew" | "role" | "feature"; id: string; label: string };
export type HandbookRole = { uid: string; name: string; avatar: string | null; preset: string; presetLabel: string; prompt: string; builtin: boolean; tools: string[] };
/** 子代理：slot 是它用的那一格的名字（slotKey 是键、preset 是那一格选的预设），提示词只看 */
export type HandbookCrew = { kind: CrewKind; name: string; avatar: string; slot: string; slotKey: PresetSlot; preset: string; presetLabel: string; tools: { name: string; plugin: string }[]; prompt: string };
export type HandbookStation = { id: LoopId; name: string; uses: LoopUse[] };
/** 技能：builtin 自带插件的（只看，要改先复制一份；plugin 是哪个插件）、user 站主的、project 项目的（project 是项目的 uid、projectName 是名字）。
 *  name 是调用名（自带的是「插件:技能」），title 是 / 单子里写的；body 是正文（不带 `---` 头） */
export type HandbookSkill = { name: string; title: string; description: string; origin: "builtin" | "user" | "project"; project?: string; projectName?: string; plugin?: string; editable: boolean; body: string };
export type Handbook = {
  roles: HandbookRole[];
  crew: HandbookCrew[];
  loop: HandbookStation[];
  skills: HandbookSkill[];
  /** prompts.rs 登记的。后端总给，第 15 期界面上不画（提示词库的改法照旧在 ⌘K）；类型照后端交回的写 */
  prompts: { id: string; label: string; editable: boolean }[];
};

export type KnowledgeBase = { uid: string; name: string; note: string; count: number; createdAt: string };

/** 十一种记录（1.3.0 第 4 期加了图片） */
export type MaterialKind = "full" | "excerpt" | "note" | "web" | "file" | "scan" | "concept" | "report" | "wonder" | "answer" | "image";

export type Material = {
  uid: string;
  /** 在一个库里列的时候是那个库；别的时候是它的家（第一次种进的库） */
  kb: string;
  /** 它在哪几个知识库里（1.1.0 起一份材料能进几个库） */
  kbs: string[];
  kind: MaterialKind;
  title: string;
  sub: string;
  body: string;
  stage: number;
  /** concept_text / research_run / concept_card（研究 uid#卡片 key）/ web_page / attachment（文献库的 PDF，1.2.0）/ conversation */
  sourceKind: string | null;
  sourceRef: string | null;
  conversation: string | null;
  createdAt: string;
  tendedAt: string;
  /** 切成了几块（书是段落数） */
  passages: number;
  /** 网页快照的网址（对话里存的、种进来的网址，存下的网页里写着的原网址；1.3.0） */
  url?: string | null;
  /** 图片材料自己那张图（`api.kbImageUrl`，1.3.0 第 4 期） */
  picture?: number | null;
  /** 种进来的本机文件：再导文件夹时发现原文件不在了（什么时候，1.3.0 第 5 期） */
  missing?: string | null;
  /** 文献库里的条目（文献库的 PDF、解析好的书、导入文献库建的） */
  item?: number | null;
  /** 能「导入文献库」的：pdf 种进来的本机 PDF / paper 网页文献页；导过了、不能导是 null */
  toLibrary?: "pdf" | "paper" | null;
};

/** 知识库的一块（书是一段：段落号、页码、所在的章） */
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
/** 知识库里的一张图（1.3.0 第 4 期）：web 是种进来的网页的图，kb 是 EPUB、Markdown 里插的图、图片材料自己那张 */
export type KbPicture = { kind: "web" | "kb"; id: number; caption: string };
/** 种进知识库的本机文件（1.3.0 第 3 期）：原文件在哪、格式、引擎读出的元数据 */
export type KbFile = { id: number; path: string; name: string; format: string; sha256: string; ext: string; bytes: number; modified: string | null; meta: Record<string, unknown>; missingAt?: string | null; attachmentId?: number | null };
/** 种一个本机文件的结果：new 新种的 / updated 文件改过了、更新了同一份 / same 已经有同样的一份 / library 是文献库里的那份 PDF（1.3.0 第 5 期）/
 *  kept 已经导入文献库的 PDF 改过了，文献库里那份没换 / failed 读不了（error 是为什么） */
export type KbFilePlanted = { name: string; status: "new" | "updated" | "same" | "library" | "kept" | "failed"; material: Material | null; error: string | null };
/** 「种进来 › 文件…」认的扩展名（1.3.0 第 5 期起有 PDF） */
export const KB_FILE_EXTENSIONS = ["txt", "text", "md", "markdown", "rtf", "srt", "vtt", "html", "htm", "xhtml", "docx", "doc", "epub", "pdf", "png", "jpg", "jpeg", "gif", "webp", "heic", "heif", "tif", "tiff"];
/** 文件夹扫一遍的清单（1.3.0 第 5 期）：要读的（新的、改过的）、没改的几份、每种几份、原文件不在了的、跳过的和为什么 */
export type KbFolderScan = {
  folder: string;
  name: string;
  todo: { path: string; rel: string; format: string; bytes: number; status: "new" | "changed" }[];
  same: number;
  kinds: { label: string; count: number }[];
  missing: { rel: string; title: string }[];
  skipped: { rel: string; why: string }[];
  known: boolean;
  truncated: boolean;
};
/** 种完一个文件夹：每份的结果、停了没有、还剩几份、原文件不在了的几份 */
export type KbFolderDone = { planted: KbFilePlanted[]; stopped: boolean; left: number; missing: number };
/** 种文件夹的进度（`kb-folder-progress` 事件） */
export type KbFolderProgress = { folder: string; done: number; total: number; name: string };
/** 导过的文件夹 */
export type KbFolder = { path: string; name: string; kb: string; addedAt: string; plantedAt: string | null; files: number; missing: number; exists: boolean };
/** 导入文献库的一份：new 建了条目 / joined 加到同一个 DOI 的条目 / same 文献库里已有这份 PDF / failed；via 条目信息从哪来 */
export type KbImported = { material: string; title: string; status: "new" | "joined" | "same" | "failed"; item: number | null; via: "model" | "doi" | "file" | "paper" | null; pdf: boolean; note: string | null; costUsd: number };
/** 种文献库的 PDF 进知识库的结果：新种的、已经在的（放进了这个库）、后台还没读完的、种不了的 */
export type KbPlanted = { added: number; joined: number; waiting: number; skipped: number; material: Material | null };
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
/** 知识库的检索索引：能读的块一共多少、已经有向量的多少 */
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

export type KbIndexStatus = { total: number; done: number; running: boolean; error: string | null; model: string | null; issue: string | null; materials: number };

export const api = {
  // 对话、角色、知识库
  chatList: () => invoke<ChatSummary[]>("chat_list"),
  chatGet: (uid: string) => invoke<Chat>("chat_get", { uid }),
  /** 在跑的对话（对话历史里标出来，2.0.0 第 7 期） */
  chatRunning: () => invoke<string[]>("chat_running"),
  /** skill 是 null：Pith 在后台回答（running，轮询 chatLive）；点名了技能：先建对话，技能跑起来以后 chatLink */
  /** preset：首页发第一句前在输入框下面换过的（这段对话的覆盖）；null 从角色的预设起步 */
  chatStart: (text: string, role: string, kbs: string[], skill: SkillId | null, project: string | null = null, command: ChatCommand | null = null, refs: ChatRef[] = [], preset: string | null = null) =>
    invoke<Chat>("chat_start", { text, role, kbs, skill, project, command, refs, preset }),
  /** 输入框下面换预设（2.0.0 第 15 期）：只这段对话；null 跟回主角色的 */
  chatSetPreset: (uid: string, preset: string | null) => invoke<Chat>("chat_set_preset", { uid, preset }),
  /** kbs：这一句在输入框里勾的知识库（换掉这段对话的）；null 不动 */
  chatSend: (uid: string, text: string, role: string | null, kbs: string[] | null = null, command: ChatCommand | null = null, refs: ChatRef[] = []) => invoke<Chat>("chat_send", { uid, text, role, kbs, command, refs }),
  /** 正在回答的那一回到哪了；没在回答是 null */
  chatLive: (uid: string) => invoke<ChatLive | null>("chat_live", { uid }),
  chatStop: (uid: string) => invoke<void>("chat_stop", { uid }),
  /** 这段对话的后台的活（在跑的和做完的，按开始时间；2.0.0 第 13 期） */
  chatTasks: (uid: string) => invoke<TaskView[]>("chat_tasks", { uid }),
  /** 停一个后台的活 */
  chatTaskStop: (task: string) => invoke<void>("chat_task_stop", { task }),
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
  chatContext: (uid: string) => invoke<ChatContext | null>("chat_context", { uid }),
  /** 现在就压缩（留最后一回完整） */
  chatCompact: (uid: string) => invoke<Chat>("chat_compact", { uid }),
  /** 提议的项目技能点「存」 */
  chatSkillSave: (uid: string, position: number) => invoke<Chat>("chat_skill_save", { uid, position }),
  /** 输入框 / 里列的技能：自带插件的、站主的、这个项目的 */
  chatSkills: (project: string | null) => invoke<SkillFile[]>("chat_skills", { project }),
  chatOpenRef: (skill: SkillId, refUid: string, title: string) => invoke<string>("chat_open_ref", { skill, refUid, title }),
  chatLink: (uid: string, skill: SkillId, refUid: string) => invoke<void>("chat_link", { uid, skill, refUid }),
  chatRename: (uid: string, title: string) => invoke<void>("chat_rename", { uid, title }),
  chatDelete: (uid: string) => invoke<void>("chat_delete", { uid }),
  projectList: () => invoke<Project[]>("project_list"),
  projectSetup: () => invoke<ProjectSetup>("project_setup"),
  /** 回答下面的「撤销」：position 是那条回答的位置；后来又改过的先交回来（changed），force 照样撤销 */
  projectUndo: (conversation: string, position: number, force: boolean) => invoke<UndoReply>("project_undo", { conversation, position, force }),
  /** null：回到默认位置 */
  projectHomeSet: (path: string | null) => invoke<void>("project_home_set", { path }),
  /** 空文件夹写骨架（用模板的默认回答），有东西的只挂上；path 是 null：默认位置/短名 */
  projectCreate: (path: string | null, name: string, slug: string | null, kind: string | null) => invoke<ProjectCreated>("project_create", { path, name, slug, kind }),
  /** root：换主文件夹（照规矩查过） */
  projectUpdate: (uid: string, patch: ProjectPatch, root: string | null = null) => invoke<Project>("project_update", { uid, patch, root }),
  /** 只删记录：对话变成没有项目的，文件夹一个字不动 */
  projectRemove: (uid: string) => invoke<void>("project_remove", { uid }),
  projectFolderAdd: (uid: string, path: string, writable: boolean) => invoke<Project>("project_folder_add", { uid, path, writable }),
  projectFolderRemove: (uid: string, path: string) => invoke<Project>("project_folder_remove", { uid, path }),
  projectFolderSet: (uid: string, path: string, writable: boolean) => invoke<Project>("project_folder_set", { uid, path, writable }),
  roleList: () => invoke<Role[]>("role_list"),
  roleSave: (role: Role) => invoke<Role>("role_save", { role }),
  /** 内置的是改回默认 */
  roleDelete: (uid: string) => invoke<void>("role_delete", { uid }),
  kbList: () => invoke<KnowledgeBase[]>("kb_list"),
  kbCreate: (name: string, note: string) => invoke<string>("kb_create", { name, note }),
  kbUpdate: (uid: string, name: string, note: string) => invoke<void>("kb_update", { uid, name, note }),
  kbDelete: (uid: string) => invoke<void>("kb_delete", { uid }),
  kbMaterials: (kb: string | null) => invoke<Material[]>("kb_materials", { kb }),
  /** kb 是空串：种进第一个知识库，没有就建「随手存」 */
  kbMaterialAdd: (material: Partial<Material> & { kind: MaterialKind; title: string }) => invoke<Material>("kb_material_add", { material: { kb: "", sub: "", body: "", stage: 0, sourceKind: null, sourceRef: null, conversation: null, ...material } }),
  kbMaterialUpdate: (uid: string, title: string, body: string, stage: number) => invoke<Material>("kb_material_update", { uid, title, body, stage }),
  /** 从一个库里拿掉（kb 空着：哪个库都不要了）；哪个库都没有了就删掉 */
  kbMaterialDelete: (uid: string, kb: string | null) => invoke<void>("kb_material_delete", { uid, kb }),
  /** 再放进一个库 */
  kbMaterialLink: (uid: string, kb: string) => invoke<Material>("kb_material_link", { uid, kb }),
  /** 读一份材料的原文：给了段落读它那一章，给了章（目录下标）读那一章 */
  kbRead: (material: string, unit: number | null, passage: number | null) => invoke<KbView>("kb_read", { material, unit, passage }),
  /** 段落编号在哪份材料、哪个库（面板里点 [P123]）；不在了是 null */
  kbPassageWhere: (passage: number) => invoke<{ kb: string; material: string } | null>("kb_passage_where", { passage }),
  kbIndexStatus: () => invoke<KbIndexStatus>("kb_index_status"),
  pdfIndexStatus: () => invoke<PdfIndexStatus>("pdf_index_status"),
  pdfIndexPause: (paused: boolean) => invoke<PdfIndexStatus>("pdf_index_pause", { paused }),
  /** 对话里取回的一页存进知识库（网页快照）；kb 空着：第一个知识库 */
  kbSaveWeb: (page: number, kb: string | null, conversation: string | null) => invoke<Material>("kb_save_web", { page, kb, conversation }),
  /** 项目里的文件夹、文件在访达里显示（只认这个项目的文件夹里的） */
  projectReveal: (uid: string, path: string) => invoke<void>("project_reveal", { uid, path }),
  /** 暂存箱（inbox/）里有几份 */
  projectInbox: (uid: string) => invoke<number>("project_inbox", { uid }),
  /** 项目的后台命令（对话顶上的小标记）；变了发 `pith:background`（项目的 uid） */
  projectBackground: (project: string) => invoke<BackgroundInfo[]>("project_background", { project }),
  projectBackgroundStop: (id: string) => invoke<void>("project_background_stop", { id }),
  /** 预览窗（只开本机地址） */
  previewOpen: (url: string) => invoke<void>("preview_open", { url }),
  previewBrowser: (url: string) => invoke<void>("preview_browser", { url }),
  /** 预览窗里：挡外网的规则装好了才放 iframe */
  previewGuard: () => invoke<void>("preview_guard"),
  promptList: () => invoke<Prompt[]>("prompt_list"),
  /** name 空着：取正文第一行 */
  promptSave: (name: string, body: string) => invoke<Prompt>("prompt_save", { name, body }),
  promptUpdate: (uid: string, name: string | null, body: string | null) => invoke<Prompt>("prompt_update", { uid, name, body }),
  promptDelete: (uid: string) => invoke<void>("prompt_delete", { uid }),
  /** 种本机文件进知识库（1.3.0 第 3 期）：一份一份读，读不了的写明为什么；kb 空着：第一个知识库 */
  kbPlantFiles: (kb: string | null, paths: string[]) => invoke<KbFilePlanted[]>("kb_plant_files", { kb, paths }),
  /** 种一个网址进知识库（网页快照）：以前种过、存过同一个网址就重抓、更新同一份。返回（材料, 是不是更新了以前的） */
  kbPlantUrl: (kb: string | null, url: string) => invoke<[Material, boolean]>("kb_plant_url", { kb, url }),
  kbFileInfo: (material: string) => invoke<KbFile | null>("kb_file_info", { material }),
  /** 用系统默认的程序打开原文件（不在了开存进来的那一份） */
  kbOpenFile: (material: string) => invoke<void>("kb_open_file", { material }),
  /** 文件夹进知识库（1.3.0 第 5 期）：先扫一遍列清单（不读内容） */
  kbFolderScan: (folder: string) => invoke<KbFolderScan>("kb_folder_scan", { folder }),
  /** 种进清单里的（一份一份，`kb-folder-progress` 报进度，`kbFolderStop` 停） */
  kbFolderPlant: (kb: string | null, folder: string, paths: string[]) => invoke<KbFolderDone>("kb_folder_plant", { kb, folder, paths }),
  kbFolderStop: () => invoke<void>("kb_folder_stop"),
  kbFolders: () => invoke<KbFolder[]>("kb_folders"),
  pickKbFolder: async () => {
    const got = await open({ directory: true, multiple: false, title: "选择要种进来的文件夹" });
    return typeof got === "string" ? got : null;
  },
  /** 知识库里的本机 PDF、网页文献页导入文献库；kb：文献页取回的 PDF 种进哪个库；collection：新条目放进哪个集合 */
  kbToLibrary: (kb: string | null, materials: string[], collection: number | null) => invoke<KbImported[]>("kb_to_library", { kb, materials, collection }),
  /** 阅读器只看种进知识库的本机 PDF（1.3.0 第 5 期） */
  kbFileReader: (file: number) => invoke<ReaderDoc>("kb_file_reader", { file }),
  kbFileFind: (file: number, query: string) => invoke<ReaderFound>("kb_file_find", { file, query }),
  kbFilePdfAnnotations: (file: number, page: number) => invoke<ReadAnnotation[]>("kb_file_pdf_annotations", { file, page }),
  kbFileOpen: (file: number) => invoke<void>("kb_file_open", { file }),
  kbFileUrl: (file: number) => convertFileSrc(`kb-file/${file}`, "rl-file"),
  pickKbFiles: async () => {
    const got = await open({ directory: false, multiple: true, title: "选择要种进来的文件", filters: [{ name: "txt、Markdown、RTF、字幕、存下的网页、Word、EPUB、PDF、图片", extensions: KB_FILE_EXTENSIONS }] });
    return got === null ? [] : Array.isArray(got) ? got : [got];
  },
  /** 在后台补齐向量 */
  kbIndexStart: () => invoke<KbIndexStatus>("kb_index_start"),
  /** 能种进知识库的：解析好的书、做完的调查、概念研究的卡片、文献库的 PDF */
  kbCandidates: () => invoke<Material[]>("kb_candidates"),
  /** 种文献库的 PDF 进知识库：几份附件、一条文献的 PDF、或一个集合里现在有的 PDF（1.2.0 第 3 期）；kb 空着：第一个知识库 */
  kbPlantPdfs: (kb: string | null, what: { attachments?: number[]; item?: number; collection?: number; includeChildren?: boolean }) =>
    invoke<KbPlanted>("kb_plant_pdfs", { kb, attachments: what.attachments ?? null, item: what.item ?? null, collection: what.collection ?? null, includeChildren: what.includeChildren ?? null }),
  /** 一段在它那一页上的框（引用的「在阅读器里打开」亮出这一段） */
  kbPassageMarks: (passage: number) => invoke<KbMarks>("kb_passage_marks", { passage }),
  appInfo: () => invoke<AppInfo>("app_info"),
  /** 网页当前样子的截图（换配色的水面扭曲用）：前 12 字节是宽、高、像素排法（u32 小端），后面是像素；只在 macOS 的 App 里有 */
  appSnapshot: () => invoke<ArrayBuffer>("app_snapshot"),
  revealDataDir: () => invoke<void>("app_reveal_data_dir"),
  overview: () => invoke<Overview>("library_overview"),
  itemsList: (query: ListQuery) => invoke<ListRow[]>("items_list", { query }),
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
  metadataAdd: (text: string, collectionId: number | null) => invoke<AddReport>("metadata_add", { text, collectionId }),
  itemsGet: (id: number) => invoke<ItemDetail>("items_get", { id }),
  attachmentsGet: (id: number) => invoke<AttachmentDetail>("attachments_get", { id }),
  attachmentsOpen: (id: number) => invoke<void>("attachments_open", { id }),
  notesGet: (id: number) => invoke<NoteDetail>("notes_get", { id }),
  /** 文件库里的文件（rl-file 协议，按附件 id，不暴露本机路径） */
  fileUrl: (id: number) => convertFileSrc(String(id), "rl-file"),
  /** 知识库里的图（1.3.0 第 4 期）；pictureUrl：一段后面的图，网页里的（rl-file 协议的 web-image/，只给下载好的）或知识库里的 */
  kbImageUrl: (id: number) => convertFileSrc(`kb-image/${id}`, "rl-file"),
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
  pickSavePath: (title: string, defaultPath: string) => save({ title, defaultPath, filters: [{ name: "PDF", extensions: ["pdf"] }] }),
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
  /** 排版 Agent：状态、密钥、月度上限 */
  agentStatus: () => invoke<AgentStatus>("agent_status"),
  agentBudgetSet: (usd: number) => invoke<AgentStatus>("agent_budget_set", { usd }),
  // 模型和用量（1.1.0）
  modelStatus: () => invoke<ModelStatus>("model_status"),
  modelDefSave: (def: ModelDef, old: string | null) => invoke<ModelStatus>("model_def_save", { def, old }),
  modelDefDelete: (id: string) => invoke<ModelStatus>("model_def_delete", { id }),
  modelPresetSave: (preset: Preset) => invoke<ModelStatus>("model_preset_save", { preset }),
  modelPresetDelete: (id: string) => invoke<ModelStatus>("model_preset_delete", { id }),
  modelSlotSet: (slot: PresetSlot, preset: string) => invoke<ModelStatus>("model_slot_set", { slot, preset }),
  modelRateSet: (cnyPerUsd: number) => invoke<ModelStatus>("model_rate_set", { cnyPerUsd }),
  modelRoundsSet: (rounds: number) => invoke<ModelStatus>("model_rounds_set", { rounds }),
  modelFreeSet: (provider: ModelProvider, free: boolean) => invoke<ModelStatus>("model_free_set", { provider, free }),
  /** Mathpix 要两项：key 是 app_id，appKey 是 app_key */
  modelKeySet: (which: ApiKeyWhich, key: string, appKey?: string) => invoke<ModelStatus>("model_key_set", { which, key, appKey: appKey ?? null }),
  modelKeyClear: (which: ApiKeyWhich) => invoke<ModelStatus>("model_key_clear", { which }),
  modelVertexSet: (config: { project: string; location: string }) => invoke<ModelStatus>("model_vertex_set", { config }),
  usageSummary: (conversation?: string | null) => invoke<UsageSummary>("usage_summary", { conversation: conversation ?? null }),
  agentSendModeSet: (mode: FormatMode) => invoke<AgentStatus>("agent_send_mode_set", { mode }),
  /** 设置 › Agent 的权限表（2.0.0 第 14 期）：一行一个会写的工具，加上项目里的现有规矩（fixed） */
  agentPermissions: () => invoke<PermRow[]>("agent_permissions"),
  /** 改一个工具的档：不能撤的设 auto、fixed 的报错 */
  agentPermissionSet: (tool: string, level: PermLevel) => invoke<PermRow[]>("agent_permission_set", { tool, level }),
  /** 设置 › Agent 的说明书（2.0.0 第 15 期）：角色、子代理、循环七站、技能、提示词 */
  agentHandbook: () => invoke<Handbook>("agent_handbook"),
  /** 自带的技能复制一份成站主的，交回新的那张 */
  skillCopy: (name: string) => invoke<HandbookSkill>("skill_copy", { name }),
  /** 改站主的、项目的技能（自带的报错） */
  skillSave: (origin: "user" | "project", name: string, body: string, project?: string) => invoke<void>("skill_save", { origin, name, body, project: project ?? null }),
  formatRulesetsList: () => invoke<FormatRulesetSummary[]>("format_rulesets_list"),
  formatRulesetGet: (id: string) => invoke<FormatRulesetView>("format_ruleset_get", { id }),
  formatRulesetDelete: (id: string) => invoke<void>("format_ruleset_delete", { id }),
  formatRulesetRename: (id: string, name: string) => invoke<FormatRulesetView>("format_ruleset_rename", { id, name }),
  /** prepare 不联网：读入文件，算出要发什么、大概多少钱；用户确认后拿 ticket 调 run（联网） */
  formatExtractPrepare: (paths: string[]) => invoke<FormatExtractPreview>("format_extract_prepare", { paths }),
  formatExtractRun: (ticket: number) => invoke<FormatRulesetView>("format_extract_run", { ticket }),
  formatRequirementSet: (rulesetId: string, requirementId: string, patch: { enabled?: boolean; settings?: FormatSettingPatch[] }) =>
    invoke<FormatRulesetView>("format_requirement_set", { rulesetId, requirementId, ...patch }),
  /** 发送方式用设置里的默认值；给了 mode 就用给的 */
  formatPlanPrepare: (rulesetId: string, path: string, mode?: FormatMode) => invoke<FormatPlanPreview>("format_plan_prepare", { rulesetId, path, mode }),
  formatPlanRun: (ticket: number) => invoke<FormatRunView>("format_plan_run", { ticket }),
  formatRunGet: (rulesetId: string, runId: string) => invoke<FormatRunView>("format_run_get", { rulesetId, runId }),
  formatRunDelete: (rulesetId: string, runId: string) => invoke<void>("format_run_delete", { rulesetId, runId }),
  /** 改计划（传整个 draft）；之前的排版结果作废 */
  formatPlanUpdate: (rulesetId: string, runId: string, draft: FormatDraft) => invoke<FormatRunView>("format_plan_update", { rulesetId, runId, draft }),
  /** 确定性排版，不联网 */
  formatApply: (rulesetId: string, runId: string) => invoke<FormatRunView>("format_apply", { rulesetId, runId }),
  /** 停止进行中的模型调用 */
  formatCancel: () => invoke<void>("format_cancel"),
  /** 事实调查：设置、密钥 */
  researchStatus: () => invoke<ResearchStatus>("research_status"),
  researchSettingsSet: (settings: ResearchSettings) => invoke<ResearchStatus>("research_settings_set", { settings }),
  /** prepare 不联网：算出要发什么、大概多少钱；用户确认后拿 ticket 调 run（联网） */
  researchPlanPrepare: (question: string) => invoke<ResearchPlanPreview>("research_plan_prepare", { question }),
  researchPlanRun: (ticket: number) => invoke<ResearchRunView>("research_plan_run", { ticket }),
  researchRunGet: (uid: string) => invoke<ResearchRunView>("research_run_get", { uid }),
  researchPlanUpdate: (uid: string, plan: ResearchPlan) => invoke<ResearchRunView>("research_plan_update", { uid, plan }),
  researchSourceAdd: (uid: string, url: string) => invoke<ResearchRunView>("research_source_add", { uid, url }),
  researchSourceRemove: (uid: string, key: string) => invoke<ResearchRunView>("research_source_remove", { uid, key }),
  researchExecutePrepare: (uid: string) => invoke<ResearchExecutePreview>("research_execute_prepare", { uid }),
  /** 在后台做；进度看 research-progress 事件，做完看 research-done */
  researchExecute: (uid: string, ticket: number) => invoke<void>("research_execute", { uid, ticket }),
  researchCancel: () => invoke<void>("research_cancel"),
  researchRerun: (uid: string) => invoke<ResearchRunView>("research_rerun", { uid }),
  researchRunDelete: (uid: string) => invoke<void>("research_run_delete", { uid }),
  /** 写到 dir 下的新文件（不覆盖），返回路径 */
  researchExport: (uid: string, format: ResearchExportFormat, dir: string) => invoke<string>("research_export", { uid, format, dir }),
  researchReveal: (path: string) => invoke<void>("research_reveal", { path }),
  researchAddToLibrary: (uid: string, keys: string[]) => invoke<{ added: ResearchAdded[]; view: ResearchRunView }>("research_add_to_library", { uid, keys }),
  /** 手动加的来源文件 */
  pickResearchFile: async () =>
    (await open({ directory: false, multiple: false, title: "选择要加进来的文件", filters: [{ name: "网页、PDF、表格、文档", extensions: ["pdf", "html", "htm", "xlsx", "xls", "csv", "tsv", "docx", "txt", "md"] }] })) as string | null,
  /** 概念研究：设置、密钥（OpenAI 一个框；Mathpix 两个框：appId、appKey） */
  conceptStatus: () => invoke<ConceptStatus>("concept_status"),
  conceptSettingsSet: (settings: ConceptSettings) => invoke<ConceptStatus>("concept_settings_set", { settings }),
  conceptSkillsReveal: () => invoke<void>("concept_skills_reveal"),
  /** 解析成文本：EPUB 直接出结构预览；PDF 先算页数和费用，确认后 conceptPdfConvert（联网或本机） */
  conceptTextPrepare: (attachmentId: number) => invoke<ConceptPrepared>("concept_text_prepare", { attachmentId }),
  conceptPdfConvert: (ticket: number, local: boolean) => invoke<ConceptTextPreview>("concept_pdf_convert", { ticket, local }),
  conceptTextRenumber: (ticket: number, numbering: ConceptNumbering) => invoke<ConceptTextPreview>("concept_text_renumber", { ticket, numbering }),
  conceptTextSave: (ticket: number, originalUid: string | null) => invoke<ConceptTextSummary>("concept_text_save", { ticket, originalUid }),
  /** 附件已经解析过：就地换掉文本（uid、研究、译本关联都在），重新对齐，旧卡片按引文重新找锚点；先做「导入前」备份 */
  conceptTextReparse: (ticket: number) => invoke<ConceptReparseResult>("concept_text_reparse", { ticket }),
  conceptTextLink: (uid: string, originalUid: string | null) => invoke<ConceptTextSummary>("concept_text_link", { uid, originalUid }),
  conceptTextDelete: (uid: string) => invoke<void>("concept_text_delete", { uid }),
  conceptTextsList: () => invoke<ConceptTextSummary[]>("concept_texts_list"),
  conceptAttachmentText: (attachmentId: number) => invoke<string | null>("concept_attachment_text", { attachmentId }),
  conceptTextGet: (uid: string) => invoke<ConceptTextView>("concept_text_get", { uid }),
  conceptUnitGet: (uid: string, unit: number) => invoke<ConceptUnitView>("concept_unit_get", { uid, unit }),
  /** 段落检索：原著里搜不到的词先搜对齐的中译、再映射回原著；「；」分开的几个词各搜一遍 */
  conceptSearch: (uid: string, query: string, limit?: number) => invoke<ConceptSearchHit[]>("concept_search", { uid, query, limit: limit ?? null }),
  /** 「问这本书」：用本机的向量和重排模型按意思找段落；用不了时退回按词（result.mode、result.note 说明）。会在后台把没建完的索引建完 */
  conceptAskSearch: (uid: string, question: string, limit?: number) => invoke<ConceptAskResult>("concept_ask_search", { uid, question, limit: limit ?? null }),
  /** 在后台给一份文本（和它连着的译本）建语义索引；进度发事件 concept-index */
  conceptIndexStart: (uid: string) => invoke<ConceptIndexStatus>("concept_index_start", { uid }),
  localStatus: () => invoke<LocalStatus>("local_status"),
  /** prepare 不联网：算出每步发什么、最坏多少钱；用户确认后拿 ticket 调 execute（后台跑，事件 concept-progress / concept-done） */
  conceptRunPrepare: (request: ConceptRunRequest) => invoke<ConceptRunPreview>("concept_run_prepare", { request, resume: null }),
  conceptRunResumePrepare: (uid: string) => invoke<ConceptRunPreview>("concept_run_prepare", { request: null, resume: uid }),
  conceptRerunPrepare: (uid: string) => invoke<ConceptRunPreview>("concept_rerun_prepare", { uid }),
  conceptRunExecute: (ticket: number) => invoke<string>("concept_run_execute", { ticket }),
  conceptCancel: () => invoke<void>("concept_cancel"),
  conceptRunsList: (textUid: string) => invoke<ConceptRunSummary[]>("concept_runs_list", { textUid }),
  conceptRunGet: (uid: string) => invoke<ConceptRunView>("concept_run_get", { uid }),
  conceptRunDelete: (uid: string) => invoke<void>("concept_run_delete", { uid }),
  /** 写到 dir 下的新文件（不覆盖），返回路径；在访达中显示用 researchReveal */
  conceptExport: (uid: string, format: ConceptExportFormat, dir: string) => invoke<string>("concept_export", { uid, format, dir }),
  conceptAddToLibrary: (uid: string, keys: string[]) => invoke<{ added: { key: string; itemId: number; created: boolean; attachmentError: string | null }[]; view: ConceptRunView }>("concept_add_to_library", { uid, keys }),
  /** Word 搜索窗：一条文献解析过的书里，卡片上核对通过的原文 */
  conceptQuotes: (itemUid: string) => invoke<ConceptQuote[]>("concept_quotes", { itemUid }),
  /** 置顶搜索窗 */
  pickerSession: () => invoke<PickerSession | null>("picker_session"),
  pickerSearch: (q: string) => invoke<PickInfo[]>("picker_search", { q }),
  pickerDone: (session: number, done: PickerDone) => invoke<void>("picker_done", { session, done }),
  /** 系统的选择文件夹对话框；取消返回 null */
  pickFolder: async (title: string, defaultPath?: string) => (await open({ directory: true, multiple: false, title, defaultPath })) as string | null,
  /** 任意文件（添加附件用） */
  pickAnyFile: async (title: string) => (await open({ directory: false, multiple: false, title })) as string | null,
  pickFile: async (title: string) =>
    (await open({ directory: false, multiple: false, title, filters: [{ name: "文献数据（BibTeX、RIS、CSL JSON）", extensions: ["bib", "bibtex", "ris", "json"] }] })) as string | null,
  pickCsl: async () => (await open({ directory: false, multiple: false, title: "选择 CSL 样式文件", filters: [{ name: "CSL 样式", extensions: ["csl", "xml"] }] })) as string | null,
  /** 学校的规范、模板、附件（可多选） */
  pickFormatDocs: async () => {
    const r = await open({ directory: false, multiple: true, title: "选择学校的规范文档（可多选）", filters: [{ name: "规范文档", extensions: ["docx", "doc", "rtf", "txt", "md"] }] });
    return r === null ? [] : Array.isArray(r) ? r : [r];
  },
  pickThesis: async () => (await open({ directory: false, multiple: false, title: "选择要排版的论文", filters: [{ name: "Word 文档", extensions: ["docx"] }] })) as string | null,
  pickDocx: async () => (await open({ directory: false, multiple: false, title: "选择有 Zotero 引文的 Word 文档", filters: [{ name: "Word 文档", extensions: ["docx"] }] })) as string | null,
};
