export type Structure = "right" | "left" | "org" | "time" | "brace" | "map" | "fish" | "timeline";
export type MapPalette = "ink" | "branches";
export type Line = "curve" | "elbow";
export type Point = { x: number; y: number };
export type BranchColor = 1 | 2 | 3 | 4 | 5;
export type Swatch = BranchColor | "none" | "raised" | "tint";
export type Background = "page" | "raised" | "tint";
export type Marker = "symbol-question" | "star-purple";
type Extra = Record<string, unknown>;
type Boundary = Extra & { id: string; range: string; title?: string };
type Summary = Extra & { id: string; range: string; topicId: string };
type Relationship = Extra & { id: string; end1Id: string; end2Id: string; title?: string; controlPoints?: unknown };
type Image = Extra & { src: string; width?: number; height?: number };
type Notes = Extra & { plain?: Extra & { content: string }; realHTML?: Extra & { content: string } };
type Numbering = { pattern?: string; tiered?: boolean };
type TitleRun = Extra & { text: string };
type XmindTopic = Extra & {
  id: string; class: "topic"; title: string; structureClass?: string;
  children?: Extra & { attached?: XmindTopic[]; detached?: XmindTopic[]; summary?: XmindTopic[] };
  boundaries?: Boundary[]; summaries?: Summary[]; markers?: (Extra & { markerId: string })[];
  notes?: Notes; href?: string; image?: Image; labels?: string[]; attributedTitle?: TitleRun[];
  style?: Extra & { id?: string; properties?: Extra }; width?: number; customWidth?: number; position?: Point & Extra;
  extensions?: (Extra & { provider: string; content?: unknown })[];
  branch?: string; pith?: Extra & { branchColor?: BranchColor; fill?: Swatch; border?: Swatch; position?: Point; refs?: string[] };
};
type ChildKind = "root" | "attached" | "detached" | "summary";
const point = (p?: Point) => p && { x: p.x, y: p.y };
/**
 * 手动位置：游离主题用 XMind 的 `position`；附着的主题 XMind 自己不照 `position` 排（旧版留下的，原样带着），
 * 在 Pith 里分支自由布局拖过的记在 `pith.position`。
 */
const placeOf = (raw: XmindTopic, kind: ChildKind) => kind === "detached" ? point(raw.position) : kind === "root" ? undefined : point(raw.pith?.position);
export type XmindSheet = Extra & {
  id: string; class: "sheet"; title: string; rootTopic: XmindTopic; relationships?: Relationship[];
  style?: Extra & { properties?: Extra }; topicPositioning?: string; topicOverlapping?: string; theme?: Extra & { centralTopic?: Extra & { properties?: Extra } };
  pith?: Extra & { palette?: MapPalette; line?: Line; background?: Background; compact?: boolean; free?: boolean; sources?: string[] };
};
/** 分支自由布局：XMind 记在画布的 `topicPositioning`（free / fixed）；第 6 期存过的 `pith.free` 也认 */
const sheetFree = (sheet: XmindSheet) => sheet.topicPositioning === undefined ? sheet.pith?.free === true : sheet.topicPositioning === "free";
/** 主题层叠：画布的 `topicOverlapping: "overlap"`，没有就不层叠 */
const sheetOverlap = (sheet: XmindSheet) => sheet.topicOverlapping === "overlap";
const alignKey = "alignment-by-level";
/** 同级对齐：中心主题样式的 `alignment-by-level`（actived / inactived），没写就看画布主题的中心主题 */
function sheetAlign(sheet: XmindSheet) {
  const own = sheet.rootTopic.style?.properties?.[alignKey];
  return (own === "actived" || own === "inactived" ? own : sheet.theme?.centralTopic?.properties?.[alignKey]) === "actived";
}
const balancedMap = "org.xmind.ui.map";
export const structureClass: Record<Structure, string> = {
  right: "org.xmind.ui.logic.right", left: "org.xmind.ui.logic.left", org: "org.xmind.ui.org-chart.down",
  time: "org.xmind.ui.timeline.through.vertical", brace: "org.xmind.ui.brace.right",
  map: "org.xmind.ui.map.unbalanced", fish: "org.xmind.ui.fishbone.leftHeaded", timeline: "org.xmind.ui.timeline.horizontal",
};

export type TopicStyle = {
  fill?: string; color?: string; fontSize?: number; fontWeight?: string | number; fontFamily?: string; fontStyle?: string;
  borderColor?: string; borderWidth?: number; shape?: "box" | "pill" | "line";
  line?: Line; lineColor?: string; lineWidth?: number;
};
const styleKeys = {
  fill: "svg:fill", color: "fo:color", fontSize: "fo:font-size", fontWeight: "fo:font-weight",
  fontFamily: "fo:font-family", fontStyle: "fo:font-style", borderColor: "border-line-color", borderWidth: "border-line-width",
  shape: "shape-class", line: "line-class", lineColor: "line-color", lineWidth: "line-width",
} as const satisfies Record<keyof TopicStyle, string>;
const shapes = { box: "org.xmind.topicShape.roundedRect", pill: "org.xmind.topicShape.ellipserect", line: "org.xmind.topicShape.underline" } as const;
const lines = { curve: "org.xmind.branchConnection.curve", elbow: "org.xmind.branchConnection.elbow" } as const;
/** 真 XMind 文件里样式的值一律是字符串，字号、线宽带单位 */
function styleValue(key: keyof TopicStyle, value: NonNullable<TopicStyle[keyof TopicStyle]>) {
  if (key === "shape") return shapes[value as keyof typeof shapes];
  if (key === "line") return lines[value as Line];
  if (key === "fontSize" || key === "borderWidth" || key === "lineWidth") return `${value}pt`;
  return String(value);
}

export type Topic = {
  uid: string; title: string; html?: string; width?: number; image?: Image; note?: string; href?: string;
  labels: string[]; markers: string[]; refs: string[]; boundaries: Boundary[]; summaries: Summary[];
  attached: Topic[]; detached: Topic[]; summary: Topic[];
  folded: boolean; position?: Point; style: TopicStyle; branchColor?: BranchColor; fill?: Swatch; border?: Swatch;
  numbering?: Numbering;
};
export type MapTree = {
  root: Topic; structure: Structure; palette: MapPalette; line: Line; relationships: Relationship[]; sources: string[];
  background?: Background; backgroundColor?: string; compact: boolean; free: boolean;
  variant?: "clockwise" | "anticlockwise" | "rightHeaded" | "through";
  /** 思维导图不平衡时右边放几枝（XMind 的 `right-number`） */
  rightNumber?: number;
  /** 自动平衡：思维导图按各枝高度分左右 */
  balanced: boolean;
  /** 同级对齐 */
  align: boolean;
  /** 主题层叠：分支自由布局里放下时允许压住别的 */
  overlap: boolean;
};

export type TopicStyleUpdate = Partial<TopicStyle> & { bold?: boolean; branchColor?: BranchColor | null; branchInk?: string; fillSwatch?: Swatch; borderSwatch?: Swatch };

export function applyTopicStyle(root: Topic, targets: { topic: Topic; branch: Topic }[], update: TopicStyleUpdate) {
  const { bold, branchColor, branchInk, fillSwatch, borderSwatch, ...style } = update;
  for (const { topic, branch } of targets) {
    const previousShape = topic.style.shape;
    Object.assign(topic.style, style);
    if (topic === root && style.shape === "line") topic.style.shape = previousShape;
    if (bold !== undefined && topic !== root) topic.style.fontWeight = bold ? "600" : "400";
    if (fillSwatch !== undefined) topic.fill = fillSwatch;
    if (borderSwatch !== undefined) {
      topic.border = borderSwatch;
      if (!topic.style.borderWidth && borderSwatch !== "none") topic.style.borderWidth = 1;
    }
    if (topic === root || branchColor === undefined) continue;
    if (branchColor === null && branch.branchColor !== undefined) delete branch.style.lineColor;
    if (branchInk !== undefined) branch.style.lineColor = branchInk;
    branch.branchColor = branchColor ?? undefined;
  }
}

export function newId(): string {
  return Array.from(crypto.getRandomValues(new Uint8Array(26)), (n) => "abcdefghijklmnopqrstuvwxyz234567"[n & 31]).join("");
}

export function newTopic(title: string): Topic {
  return { uid: newId(), title, labels: [], markers: [], refs: [], boundaries: [], summaries: [], attached: [], detached: [], summary: [], folded: false, style: {} };
}

export function newSheet(structure: Structure): XmindSheet {
  return { id: newId(), class: "sheet", title: "画布 1", rootTopic: { id: newId(), class: "topic", title: "中心主题", structureClass: structureClass[structure] } };
}

const entities: Record<string, string> = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" };
export const escapeHtml = (value: string) => value.replace(/[&<>"']/g, (c) => entities[c]);
const plainHtml = (text: string) => text.split("\n").map((line) => `<p>${escapeHtml(line) || "<br>"}</p>`).join("");
const weightIsBold = (weight: unknown) => weight === "bold" || (Number(weight) >= 600);
const safeColor = (value: unknown): value is string => typeof value === "string" && /^(?:#[\da-f]{3,8}|[a-z]+|(?:rgba?|hsla?)\([\d.,%\s+-]+\))$/i.test(value);

export function runsToHtml(runs: TitleRun[]): string {
  const paragraphs = [""];
  for (const run of runs) {
    const color = run["fo:color"];
    run.text.split("\n").forEach((line, index) => {
      if (index) paragraphs.push("");
      if (!line) return;
      let html = escapeHtml(line);
      if (safeColor(color)) html = `<span style="color:${color}">${html}</span>`;
      if (String(run["fo:text-decoration"]).includes("underline")) html = `<u>${html}</u>`;
      if (String(run["fo:text-decoration"]).includes("line-through")) html = `<s>${html}</s>`;
      if (run["fo:font-style"] === "italic" || run["fo:font-style"] === "oblique") html = `<em>${html}</em>`;
      if (weightIsBold(run["fo:font-weight"])) html = `<strong>${html}</strong>`;
      paragraphs[paragraphs.length - 1] += html;
    });
  }
  return paragraphs.map((p) => `<p>${p || "<br>"}</p>`).join("");
}

export function htmlToTitle(html: string): { title: string; attributedTitle?: TitleRun[] } {
  const runs: TitleRun[] = [];
  const stack: { tag: string; attrs: Extra }[] = [];
  let paragraph = false;
  const add = (text: string, attrs: Extra = {}) => {
    const last = runs.at(-1);
    if (last && Object.entries(attrs).every(([key, value]) => last[key] === value) && Object.keys(last).length === Object.keys(attrs).length + 1) last.text += text;
    else runs.push({ text, ...attrs });
  };
  for (const match of html.matchAll(/<[^>]*>|[^<]+/g)) {
    const token = match[0];
    if (!token.startsWith("<")) {
      const attrs = Object.assign({}, ...stack.map((entry) => entry.attrs)) as Extra;
      const decorations = stack.flatMap((entry) => typeof entry.attrs["fo:text-decoration"] === "string" ? entry.attrs["fo:text-decoration"].split(" ") : []);
      if (decorations.length) attrs["fo:text-decoration"] = ["underline", "line-through"].filter((value) => decorations.includes(value)).join(" ");
      const text = token.replace(/\uFEFF/g, "");
      if (!text) continue;
      add(text.replace(/&(#x[\da-f]+|#\d+|amp|lt|gt|quot|apos|nbsp);/gi, (entity, code: string) => {
        if (code[0] === "#") {
          const point = /^#x/i.test(code) ? parseInt(code.slice(2), 16) : Number(code.slice(1));
          return point <= 0x10ffff ? String.fromCodePoint(point) : entity;
        }
        if (code === "nbsp") return " ";
        if (code === "apos") return "'";
        return Object.keys(entities).find((key) => entities[key] === entity) ?? entity;
      }), attrs);
      continue;
    }
    const tag = /^<\/?([a-z\d]+)/i.exec(token)?.[1].toLowerCase();
    if (!tag) continue;
    if (token.startsWith("</")) {
      const index = stack.map((entry) => entry.tag).lastIndexOf(tag);
      if (index >= 0) stack.splice(index);
      continue;
    }
    if (tag === "p" || tag === "div") {
      if (paragraph || runs.length) add("\n");
      paragraph = true;
      continue;
    }
    if (tag === "br") {
      const before = html.slice(0, match.index);
      const after = html.slice(match.index + token.length);
      if (!(/<(?:p|div)(?:\s[^>]*)?>$/i.test(before) && /^<\/(?:p|div)>/i.test(after))) add("\n");
      continue;
    }
    const attrs: Extra = {};
    if (tag === "strong" || tag === "b") attrs["fo:font-weight"] = "bold";
    if (tag === "em" || tag === "i") attrs["fo:font-style"] = "italic";
    if (tag === "u") attrs["fo:text-decoration"] = "underline";
    if (tag === "s" || tag === "strike") attrs["fo:text-decoration"] = "line-through";
    const inline = /\bstyle\s*=\s*(["'])(.*?)\1/i.exec(token)?.[2];
    if (inline) for (const declaration of inline.split(";")) {
      const [key, value] = declaration.split(":").map((item) => item.trim());
      if (!value) continue;
      if (key === "color" && safeColor(value)) attrs["fo:color"] = value;
      if (key === "font-weight" && weightIsBold(value)) attrs["fo:font-weight"] = "bold";
      if (key === "font-style" && value === "italic") attrs["fo:font-style"] = value;
      if (key === "text-decoration" && /^(underline|line-through)( (underline|line-through))?$/.test(value)) attrs["fo:text-decoration"] = value;
    }
    stack.push({ tag, attrs });
  }
  const title = runs.map((run) => run.text).join("");
  return runs.some((run) => Object.keys(run).length > 1) ? { title, attributedTitle: runs } : { title };
}

function readStyle(properties: Extra): TopicStyle {
  const style: TopicStyle = {};
  for (const key of ["fill", "color", "fontFamily", "fontStyle", "borderColor", "lineColor"] as const) {
    const value = properties[styleKeys[key]];
    if (typeof value === "string") style[key] = value;
  }
  for (const key of ["fontSize", "borderWidth", "lineWidth"] as const) {
    const value = properties[styleKeys[key]];
    if (typeof value === "number" && Number.isFinite(value)) style[key] = value;
    else if (typeof value === "string" && /^\d+(?:\.\d+)?(?:px|pt)?$/.test(value)) style[key] = parseFloat(value);
  }
  const weight = properties[styleKeys.fontWeight];
  if (typeof weight === "number" || typeof weight === "string") style.fontWeight = weight;
  const shape = String(properties[styleKeys.shape]).replace(/^org\.xmind\.topicShape\./, "");
  if (["rect", "roundedRect", "rounded-rectangle", "singlebreakangle", "stack", "diamond", "hexagon", "parallelogram"].includes(shape)) style.shape = "box";
  if (["ellipserect", "ellipticrectangle", "ellipse", "circle", "capsule"].includes(shape)) style.shape = "pill";
  if (shape === "underline") style.shape = "line";
  const line = String(properties[styleKeys.line]).replace(/^org\.xmind\.branchConnection\./, "");
  if (["bight", "curve"].includes(line)) style.line = "curve";
  if (["roundedfold", "roundedElbow", "fold", "elbow", "straight"].includes(line)) style.line = "elbow";
  return style;
}

export function topicNumber(numbering: Numbering | undefined, index: number, parent = ""): string {
  if (!numbering) return "";
  let number = String(index + 1);
  if (numbering.pattern === "alphabet-lowercase") {
    number = "";
    for (let n = index + 1; n > 0; n = Math.floor((n - 1) / 26)) {
      number = String.fromCharCode(97 + (n - 1) % 26) + number;
    }
  } else if (numbering.pattern && numbering.pattern !== "numeral-arabic") return "";
  return numbering.tiered && parent ? `${parent.replace(/\.$/, "")}.${number}` : `${number}.`;
}

function readTopic(raw: XmindTopic, deep: boolean, kind: ChildKind = "root"): Topic {
  return {
    uid: raw.id, title: typeof raw.title === "string" ? raw.title : "", html: raw.attributedTitle?.length ? runsToHtml(raw.attributedTitle) : undefined,
    width: raw.customWidth ?? raw.width, image: raw.image, note: raw.notes?.plain?.content ?? (raw.notes?.realHTML && htmlToTitle(raw.notes.realHTML.content).title), href: raw.href,
    labels: raw.labels ?? [], markers: raw.markers?.map((marker) => marker.markerId) ?? [], refs: raw.pith?.refs ?? [],
    boundaries: raw.boundaries ?? [], summaries: raw.summaries ?? [],
    attached: deep ? (raw.children?.attached ?? []).map((node) => readTopic(node, true, "attached")) : [],
    detached: deep ? (raw.children?.detached ?? []).map((node) => readTopic(node, true, "detached")) : [],
    summary: deep ? (raw.children?.summary ?? []).map((node) => readTopic(node, true, "summary")) : [],
    folded: raw.branch === "folded", position: placeOf(raw, kind),
    style: readStyle(raw.style?.properties ?? {}), branchColor: raw.pith?.branchColor,
    fill: raw.pith?.fill, border: raw.pith?.border,
    numbering: raw.extensions?.find((extension) => extension.provider === "org.xmind.ui.numbering")?.content as Numbering | undefined,
  };
}

/** 不平衡思维导图的 `right-number`：记在中心主题的扩展里，换成别的结构也留着 */
function readRightNumber(root: XmindTopic) {
  const content = root.extensions?.find((extension) => extension.provider === structureClass.map)?.content;
  const right = Array.isArray(content) ? content.find((item) => item?.name === "right-number")?.content : undefined;
  const number = typeof right === "number" || (typeof right === "string" && right.trim()) ? Number(right) : NaN;
  return Number.isInteger(number) && number >= 0 ? number : undefined;
}

function readStructure(root: XmindTopic): Pick<MapTree, "structure" | "variant" | "rightNumber" | "balanced"> {
  const value = root.structureClass;
  const rightNumber = readRightNumber(root);
  const plain = { rightNumber, balanced: false };
  switch (value) {
    case balancedMap: return { structure: "map", rightNumber, balanced: true };
    case "org.xmind.ui.map.clockwise": return { structure: "map", variant: "clockwise", rightNumber, balanced: true };
    case "org.xmind.ui.map.anticlockwise": return { structure: "map", variant: "anticlockwise", rightNumber, balanced: true };
    case "org.xmind.ui.fishbone.rightHeaded": return { structure: "fish", variant: "rightHeaded", ...plain };
    case "org.xmind.ui.timeline.through.horizontal": return { structure: "timeline", variant: "through", ...plain };
    case "org.xmind.ui.timeline.vertical":
    case "org.xmind.ui.timeline.vertical.right": return { structure: "time", ...plain };
    default: return { structure: (Object.keys(structureClass) as Structure[]).find((key) => structureClass[key] === value) ?? "right", ...plain };
  }
}

function sheetLine(sheet: XmindSheet): Line {
  const line = sheet.pith?.line;
  return line === "curve" || line === "elbow" ? line : readStyle(sheet.rootTopic.style?.properties ?? {}).line ?? "curve";
}

export function fromXmind(sheet: XmindSheet): MapTree {
  const backgroundColor = sheet.style?.properties?.["svg:fill"];
  return structuredClone({ root: readTopic(sheet.rootTopic, true), ...readStructure(sheet.rootTopic),
    palette: sheet.pith?.palette === "branches" ? "branches" : "ink",
    line: sheetLine(sheet), relationships: sheet.relationships ?? [], sources: sheet.pith?.sources ?? [],
    background: sheet.pith?.background, backgroundColor: typeof backgroundColor === "string" ? backgroundColor : undefined,
    compact: sheet.pith?.compact === true, free: sheetFree(sheet), align: sheetAlign(sheet), overlap: sheetOverlap(sheet) });
}

/** 目标画布完整转好后再交给编辑器 */
export function prepareSheet(sheet: XmindSheet) {
  try {
    return { original: structuredClone(sheet), tree: fromXmind(sheet) };
  } catch { throw "打不开"; }
}

const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);
const childKinds = ["attached", "detached", "summary"] as const;

/** 解析并校验整份正本：每张画布有中心主题，每个主题有 id、子主题是列表；不对就抛「打不开」 */
export function parseSheets(content: string): XmindSheet[] {
  let sheets: unknown;
  try { sheets = JSON.parse(content); } catch { throw "打不开"; }
  const object = (value: unknown): value is Extra => !!value && typeof value === "object" && !Array.isArray(value);
  const check = (ok: boolean) => { if (!ok) throw "打不开"; };
  const topic = (raw: unknown) => {
    check(object(raw) && typeof raw.id === "string");
    const { children, ...rest } = raw as Extra;
    for (const key of ["labels", "markers", "boundaries", "summaries"]) check(rest[key] === undefined || Array.isArray(rest[key]));
    if (children === undefined) return;
    check(object(children));
    for (const kind of childKinds) {
      const list = (children as Extra)[kind];
      check(list === undefined || Array.isArray(list));
      (list as unknown[] | undefined)?.forEach(topic);
    }
  };
  check(Array.isArray(sheets) && sheets.length > 0);
  for (const sheet of sheets as unknown[]) {
    check(object(sheet) && object(sheet.rootTopic));
    topic((sheet as Extra).rootTopic);
  }
  return sheets as XmindSheet[];
}

/** 先按画布 id 找，找不到退回下标，下标也不在就第一张 */
export function sheetIndex(sheets: XmindSheet[], id: string | undefined, index: number) {
  const found = id === undefined ? -1 : sheets.findIndex((sheet) => sheet.id === id);
  return found >= 0 ? found : index >= 0 && index < sheets.length ? index : 0;
}

export function replaceSheet(sheets: XmindSheet[], index: number, sheet: XmindSheet): XmindSheet[] {
  return sheets.map((item, at) => at === index ? sheet : item);
}

/** 把右边的枝数写进不平衡思维导图的扩展，别的条目原样 */
function withRightNumber(extensions: XmindTopic["extensions"], count: number): NonNullable<XmindTopic["extensions"]> {
  const list = [...extensions ?? []];
  const entry = { name: "right-number", content: String(count) };
  const at = list.findIndex((extension) => extension.provider === structureClass.map);
  if (at < 0) return [...list, { provider: structureClass.map, content: [entry] }];
  const content: unknown[] = Array.isArray(list[at].content) ? [...list[at].content] : [];
  const index = content.findIndex((item) => (item as Extra | null)?.name === "right-number");
  if (index < 0) content.push(entry);
  else content[index] = { ...content[index] as Extra, content: entry.content };
  list[at] = { ...list[at], content };
  return list;
}

export function toXmind(tree: MapTree, original: XmindSheet): XmindSheet {
  const originals = new Map<string, XmindTopic>();
  const kinds = new Map<string, ChildKind>();
  const index = (node: XmindTopic, kind: ChildKind) => {
    originals.set(node.id, node);
    kinds.set(node.id, kind);
    for (const child of childKinds) node.children?.[child]?.forEach((n) => index(n, child));
  };
  index(original.rootTopic, "root");
  const originalStructure = readStructure(original.rootTopic);
  const originalPalette = original.pith?.palette === "branches" ? "branches" : "ink";
  const originalLine = sheetLine(original);

  const write = (node: Topic, kind: ChildKind): XmindTopic => {
    const raw = originals.get(node.uid);
    const old = raw && readTopic(raw, false, kinds.get(node.uid));
    const result: XmindTopic = raw ? { ...raw } : { id: node.uid, class: "topic", title: node.title };
    if (!old || node.title !== old.title || node.html !== old.html) {
      result.title = node.title;
      const attributed = node.html && (node.title === old?.title || node.html !== old?.html) ? htmlToTitle(node.html).attributedTitle : undefined;
      if (attributed) result.attributedTitle = attributed;
      else delete result.attributedTitle;
    }
    if (node.width !== old?.width) {
      if (node.width === undefined) {
        delete result.customWidth;
        delete result.width;
      } else if (raw?.width !== undefined && raw.customWidth === undefined) result.width = node.width;
      else result.customWidth = node.width;
    }
    for (const key of ["image", "href"] as const) {
      if (same(node[key], old?.[key])) continue;
      if (node[key] === undefined) delete result[key];
      else Object.assign(result, { [key]: node[key] });
    }
    for (const key of ["labels", "boundaries", "summaries"] as const) {
      if (same(node[key], old?.[key] ?? [])) continue;
      if (node[key].length) Object.assign(result, { [key]: node[key] });
      else delete result[key];
    }
    if (node.note !== old?.note) {
      if (node.note === undefined) {
        const { plain: _plain, realHTML: _html, ...rest } = raw?.notes ?? {};
        if (Object.keys(rest).length) result.notes = rest;
        else delete result.notes;
      } else {
        result.notes = { ...raw?.notes, plain: { ...raw?.notes?.plain, content: node.note } };
        if (raw?.notes?.realHTML) result.notes.realHTML = { ...raw.notes.realHTML, content: plainHtml(node.note) };
      }
    }
    if (!same(node.markers, old?.markers ?? [])) {
      const available = [...raw?.markers ?? []];
      if (node.markers.length) result.markers = node.markers.map((markerId) => {
        const at = available.findIndex((marker) => marker.markerId === markerId);
        return at < 0 ? { markerId } : available.splice(at, 1)[0];
      });
      else delete result.markers;
    }
    if (node.folded !== (old?.folded ?? false)) {
      if (node.folded) result.branch = "folded";
      else delete result.branch;
    }
    const refsChanged = !same(node.refs, old?.refs ?? []);
    if (refsChanged || node.branchColor !== old?.branchColor || node.fill !== old?.fill || node.border !== old?.border) {
      const pith = { ...raw?.pith };
      for (const key of ["branchColor", "fill", "border"] as const) {
        if (node[key] === old?.[key]) continue;
        if (node[key] === undefined) delete pith[key];
        else Object.assign(pith, { [key]: node[key] });
      }
      if (refsChanged) {
        if (node.refs.length) pith.refs = node.refs;
        else delete pith.refs;
      }
      if (Object.keys(pith).length) result.pith = pith;
      else delete result.pith;
    }
    // 手动位置放在这一种主题该放的地方（附着、游离之间挪过的，从原来那处拿掉）；没挪过的原样带回
    const wasDetached = kinds.get(node.uid) === "detached";
    const crossed = !!raw && wasDetached !== (kind === "detached");
    if (!raw || crossed || !same(node.position, old?.position)) {
      const xmindAt = kind === "detached" ? node.position : wasDetached ? undefined : point(raw?.position);
      if (!same(xmindAt, point(raw?.position))) {
        if (xmindAt) result.position = { ...raw?.position, ...xmindAt };
        else delete result.position;
      }
      const pithAt = kind === "detached" || kind === "root" ? undefined : node.position;
      if (!same(pithAt, point(result.pith?.position))) {
        const { position: _, ...pith } = result.pith ?? {};
        if (pithAt) result.pith = { ...pith, position: pithAt };
        else if (Object.keys(pith).length) result.pith = pith;
        else delete result.pith;
      }
    }
    const properties = { ...raw?.style?.properties };
    let styleChanged = false;
    for (const key of Object.keys(styleKeys) as (keyof TopicStyle)[]) {
      const value = node.style[key];
      if (value === old?.style[key]) continue;
      styleChanged = true;
      if (value === undefined) delete properties[styleKeys[key]];
      else properties[styleKeys[key]] = styleValue(key, value);
    }
    if (styleChanged) result.style = { ...raw?.style, properties };
    let children = raw?.children;
    for (const kind of childKinds) {
      const updated = node[kind].map((child) => write(child, kind));
      const existing = raw?.children?.[kind] ?? [];
      if (existing.length === updated.length && updated.every((child, at) => child === existing[at])) continue;
      children = { ...children };
      if (updated.length) children[kind] = updated;
      else delete children[kind];
    }
    if (children !== raw?.children) {
      if (children && Object.keys(children).length) result.children = children;
      else delete result.children;
    }
    if (raw && Object.keys(raw).length === Object.keys(result).length && Object.keys(raw).every((key) => result[key] === raw[key])) return raw;
    return result;
  };

  let rootTopic = write(tree.root, "root");
  const map = tree.structure === "map";
  if (tree.structure !== originalStructure.structure || (map && (tree.balanced !== originalStructure.balanced || tree.variant !== originalStructure.variant))) {
    const variant = tree.variant === "clockwise" || tree.variant === "anticlockwise" ? tree.variant : undefined;
    const structure = map && tree.balanced ? (variant ? `${balancedMap}.${variant}` : balancedMap) : structureClass[tree.structure];
    rootTopic = { ...rootTopic, structureClass: structure };
  }
  if (map && !tree.balanced && tree.rightNumber !== undefined && tree.rightNumber !== originalStructure.rightNumber) {
    rootTopic = { ...rootTopic, extensions: withRightNumber(rootTopic.extensions, tree.rightNumber) };
  }
  if (tree.align !== sheetAlign(original)) {
    rootTopic = { ...rootTopic, style: { ...rootTopic.style, properties: { ...rootTopic.style?.properties, [alignKey]: tree.align ? "actived" : "inactived" } } };
  }
  const result = { ...original, rootTopic };
  if (!same(tree.relationships, original.relationships ?? [])) {
    if (tree.relationships.length) result.relationships = tree.relationships;
    else delete result.relationships;
  }
  if (tree.palette !== originalPalette || tree.line !== originalLine || tree.background !== original.pith?.background
    || tree.compact !== (original.pith?.compact === true)) {
    const pith = { ...original.pith };
    if (tree.palette !== originalPalette) pith.palette = tree.palette;
    if (tree.line !== originalLine) pith.line = tree.line;
    if (tree.background !== original.pith?.background) pith.background = tree.background;
    if (tree.compact !== (original.pith?.compact === true)) pith.compact = tree.compact;
    result.pith = pith;
  }
  if (tree.overlap !== sheetOverlap(original)) {
    if (tree.overlap) result.topicOverlapping = "overlap";
    else delete result.topicOverlapping;
  }
  if (tree.free !== sheetFree(original)) {
    result.topicPositioning = tree.free ? "free" : "fixed";
    if (result.pith && "free" in result.pith) {
      const { free: _, ...pith } = result.pith;
      if (Object.keys(pith).length) result.pith = pith; else delete result.pith;
    }
  }
  if (!same(tree.sources, original.pith?.sources ?? [])) {
    const pith = { ...result.pith };
    if (tree.sources.length) pith.sources = tree.sources;
    else delete pith.sources;
    if (Object.keys(pith).length) result.pith = pith;
    else delete result.pith;
  }
  if (tree.backgroundColor !== original.style?.properties?.["svg:fill"] && tree.backgroundColor !== undefined) {
    result.style = { ...original.style, properties: { ...original.style?.properties, "svg:fill": tree.backgroundColor } };
  }
  return structuredClone(result);
}
