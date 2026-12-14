export type Structure = "right" | "left" | "org" | "time" | "brace";
export type MapPalette = "ink" | "branches";
export type Line = "curve" | "elbow";
export type Point = { x: number; y: number };
export type BranchColor = 1 | 2 | 3 | 4 | 5;
export type Swatch = BranchColor | "none" | "raised" | "tint";
export type Background = "page" | "raised" | "tint";
export type Marker = "symbol-question" | "star-purple";
type Extra = Record<string, unknown>;
export type Boundary = Extra & { id: string; range: string; title?: string };
export type Summary = Extra & { id: string; range: string; topicId: string };
export type Relationship = Extra & { id: string; end1Id: string; end2Id: string; title?: string; controlPoints?: unknown };
type Image = Extra & { src: string; width?: number; height?: number };
type Notes = Extra & { plain?: Extra & { content: string }; realHTML?: Extra & { content: string } };
export type TitleRun = Extra & { text: string };
export type XmindTopic = Extra & {
  id: string; class: "topic"; title: string; structureClass?: string;
  children?: Extra & { attached?: XmindTopic[]; detached?: XmindTopic[]; summary?: XmindTopic[] };
  boundaries?: Boundary[]; summaries?: Summary[]; markers?: (Extra & { markerId: string })[];
  notes?: Notes; href?: string; image?: Image; labels?: string[]; attributedTitle?: TitleRun[];
  style?: Extra & { id?: string; properties?: Extra }; width?: number; position?: Point & Extra;
  branch?: string; pith?: Extra & { branchColor?: BranchColor; fill?: Swatch; border?: Swatch };
};
export type XmindSheet = Extra & {
  id: string; class: "sheet"; title: string; rootTopic: XmindTopic; relationships?: Relationship[];
  style?: Extra & { properties?: Extra };
  pith?: Extra & { palette?: MapPalette; line?: Line; background?: Background; compact?: boolean; free?: boolean };
};
export const structureClass: Record<Structure, string> = {
  right: "org.xmind.ui.logic.right", left: "org.xmind.ui.logic.left", org: "org.xmind.ui.org-chart.down",
  time: "org.xmind.ui.timeline.vertical", brace: "org.xmind.ui.brace.right",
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

export type Topic = {
  uid: string; title: string; html?: string; width?: number; image?: Image; note?: string; href?: string;
  labels: string[]; markers: string[]; boundaries: Boundary[]; summaries: Summary[];
  attached: Topic[]; detached: Topic[]; summary: Topic[];
  folded: boolean; position?: Point; style: TopicStyle; branchColor?: BranchColor; fill?: Swatch; border?: Swatch;
};
export type MapTree = {
  root: Topic; structure: Structure; palette: MapPalette; line: Line; relationships: Relationship[];
  background?: Background; backgroundColor?: string; compact: boolean; free: boolean;
};

export type TopicStyleUpdate = Partial<TopicStyle> & { bold?: boolean; branchColor?: BranchColor | null; branchInk?: string; fillSwatch?: Swatch; borderSwatch?: Swatch };

export function applyTopicStyle(root: Topic, targets: { topic: Topic; branch: Topic }[], update: TopicStyleUpdate) {
  const { bold, branchColor, branchInk, fillSwatch, borderSwatch, ...style } = update;
  for (const { topic, branch } of targets) {
    const previousShape = topic.style.shape;
    Object.assign(topic.style, style);
    if (topic === root && style.shape === "line") topic.style.shape = previousShape;
    if (bold !== undefined && topic !== root) topic.style.fontWeight = bold ? 600 : 400;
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
  return { uid: newId(), title, labels: [], markers: [], boundaries: [], summaries: [], attached: [], detached: [], summary: [], folded: false, style: {} };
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
  const shape = properties[styleKeys.shape];
  style.shape = (Object.keys(shapes) as (keyof typeof shapes)[]).find((key) => shapes[key] === shape)
    ?? ({ "org.xmind.topicShape.rect": "box", "org.xmind.topicShape.rounded-rectangle": "box", "org.xmind.topicShape.capsule": "pill", "org.xmind.topicShape.ellipse": "pill" } as Record<string, TopicStyle["shape"]>)[String(shape)];
  const line = properties[styleKeys.line];
  style.line = (Object.keys(lines) as Line[]).find((key) => lines[key] === line)
    ?? (line === "org.xmind.branchConnection.roundedElbow" ? "elbow" : undefined);
  return style;
}

function readTopic(raw: XmindTopic, deep: boolean): Topic {
  return {
    uid: raw.id, title: raw.title, html: raw.attributedTitle?.length ? runsToHtml(raw.attributedTitle) : undefined,
    width: raw.width, image: raw.image, note: raw.notes?.plain?.content ?? (raw.notes?.realHTML && htmlToTitle(raw.notes.realHTML.content).title), href: raw.href,
    labels: raw.labels ?? [], markers: raw.markers?.map((marker) => marker.markerId) ?? [],
    boundaries: raw.boundaries ?? [], summaries: raw.summaries ?? [],
    attached: deep ? (raw.children?.attached ?? []).map((node) => readTopic(node, true)) : [],
    detached: deep ? (raw.children?.detached ?? []).map((node) => readTopic(node, true)) : [],
    summary: deep ? (raw.children?.summary ?? []).map((node) => readTopic(node, true)) : [],
    folded: raw.branch === "folded", position: raw.position && { x: raw.position.x, y: raw.position.y },
    style: readStyle(raw.style?.properties ?? {}), branchColor: raw.pith?.branchColor,
    fill: raw.pith?.fill, border: raw.pith?.border,
  };
}

function readStructure(value: string | undefined): Structure {
  return (Object.keys(structureClass) as Structure[]).find((key) => structureClass[key] === value)
    ?? (value === "org.xmind.ui.timeline.vertical.right" ? "time" : "right");
}

export function fromXmind(sheet: XmindSheet): MapTree {
  const backgroundColor = sheet.style?.properties?.["svg:fill"];
  return structuredClone({ root: readTopic(sheet.rootTopic, true), structure: readStructure(sheet.rootTopic.structureClass),
    palette: sheet.pith?.palette === "branches" ? "branches" : "ink",
    line: sheet.pith?.line === "elbow" ? "elbow" : "curve", relationships: sheet.relationships ?? [],
    background: sheet.pith?.background, backgroundColor: typeof backgroundColor === "string" ? backgroundColor : undefined,
    compact: sheet.pith?.compact === true, free: sheet.pith?.free === true });
}

const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);
const childKinds = ["attached", "detached", "summary"] as const;

export function toXmind(tree: MapTree, original: XmindSheet): XmindSheet {
  const originals = new Map<string, XmindTopic>();
  const index = (node: XmindTopic) => {
    originals.set(node.id, node);
    for (const kind of childKinds) node.children?.[kind]?.forEach(index);
  };
  index(original.rootTopic);
  const originalStructure = readStructure(original.rootTopic.structureClass);
  const originalPalette = original.pith?.palette === "branches" ? "branches" : "ink";
  const originalLine = original.pith?.line === "elbow" ? "elbow" : "curve";

  const write = (node: Topic): XmindTopic => {
    const raw = originals.get(node.uid);
    const old = raw && readTopic(raw, false);
    const result: XmindTopic = raw ? { ...raw } : { id: node.uid, class: "topic", title: node.title };
    if (!old || node.title !== old.title || node.html !== old.html) {
      result.title = node.title;
      const attributed = node.html && (node.title === old?.title || node.html !== old?.html) ? htmlToTitle(node.html).attributedTitle : undefined;
      if (attributed) result.attributedTitle = attributed;
      else delete result.attributedTitle;
    }
    for (const key of ["width", "image", "href"] as const) {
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
    if (!same(node.position, old?.position)) {
      if (node.position) result.position = { ...raw?.position, ...node.position };
      else delete result.position;
    }
    if (node.branchColor !== old?.branchColor || node.fill !== old?.fill || node.border !== old?.border) {
      const pith = { ...raw?.pith };
      for (const key of ["branchColor", "fill", "border"] as const) {
        if (node[key] === old?.[key]) continue;
        if (node[key] === undefined) delete pith[key];
        else Object.assign(pith, { [key]: node[key] });
      }
      if (Object.keys(pith).length) result.pith = pith;
      else delete result.pith;
    }
    const properties = { ...raw?.style?.properties };
    let styleChanged = false;
    for (const key of Object.keys(styleKeys) as (keyof TopicStyle)[]) {
      const value = node.style[key];
      if (value === old?.style[key]) continue;
      styleChanged = true;
      if (value === undefined) delete properties[styleKeys[key]];
      else properties[styleKeys[key]] = key === "shape" ? shapes[value as keyof typeof shapes] : key === "line" ? lines[value as Line] : value;
    }
    if (styleChanged) result.style = { ...raw?.style, properties };
    let children = raw?.children;
    for (const kind of childKinds) {
      const updated = node[kind].map(write);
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

  const root = write(tree.root);
  const rootTopic = tree.structure === originalStructure ? root : { ...root, structureClass: structureClass[tree.structure] };
  const result = { ...original, rootTopic };
  if (!same(tree.relationships, original.relationships ?? [])) {
    if (tree.relationships.length) result.relationships = tree.relationships;
    else delete result.relationships;
  }
  if (tree.palette !== originalPalette || tree.line !== originalLine || tree.background !== original.pith?.background
    || tree.compact !== (original.pith?.compact === true) || tree.free !== (original.pith?.free === true)) {
    const pith = { ...original.pith };
    if (tree.palette !== originalPalette) pith.palette = tree.palette;
    if (tree.line !== originalLine) pith.line = tree.line;
    if (tree.background !== original.pith?.background) pith.background = tree.background;
    if (tree.compact !== (original.pith?.compact === true)) pith.compact = tree.compact;
    if (tree.free !== (original.pith?.free === true)) pith.free = tree.free;
    result.pith = pith;
  }
  if (tree.backgroundColor !== original.style?.properties?.["svg:fill"] && tree.backgroundColor !== undefined) {
    result.style = { ...original.style, properties: { ...original.style?.properties, "svg:fill": tree.backgroundColor } };
  }
  return structuredClone(result);
}
