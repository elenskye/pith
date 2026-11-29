// 库里的标注（Zotero 的格式）和 engine-pdf 的 AppMarks 之间换来换去（1.2.0 第 4 期）。只有类型从引擎来，能在 node 里测。
import type { AppMark, AppMarkDraft, AppMarkPart } from "@elenskye/engine-pdf-web";
import type { Annotation, NewAnnotation, Reshaped } from "@/shared/ipc";

const DEFAULT_COLOR = "#ffd400";
type Shape = "rectangle" | "ellipse" | "line" | "arrow";

/** 库里的一条标注 → 引擎画的样子（PDF 文件自带的不画：PDF.js 自己画） */
export function toMark(a: Annotation): AppMark | null {
  const p = a.position;
  if (!p || a.isExternal) return null;
  const rects = toRects(p.rects);
  const base = { id: String(a.id), page: a.pageIndex + 1, color: a.color ?? DEFAULT_COLOR, rects, comment: !!a.comment, readOnly: !a.editable };
  switch (a.kind) {
    case "highlight":
    case "underline":
    case "strikeout": {
      // 跨到下一页的（Zotero 的 nextPageRects）：下一页那一截同一个 id
      const next = toRects(p.nextPageRects);
      return rects.length ? { ...base, kind: a.kind, ...(next.length && { continues: [{ page: base.page + 1, rects: next }] }) } : null;
    }
    case "note":
      return rects.length ? { ...base, kind: a.kind } : null;
    case "text":
      return rects.length ? { ...base, kind: "textBox", text: a.text ?? "", fontSize: p.fontSize ?? 12 } : null;
    case "ink": {
      const points = (p.paths ?? []).map((path) => path.flatMap((_, i) => (i % 2 === 0 ? [{ x: path[i], y: path[i + 1] }] : []))).filter((s) => s.length >= 2);
      return points.length ? { ...base, kind: "ink", points, width: p.width ?? 2 } : null;
    }
    case "shape":
    case "image": {
      const shape = a.kind === "image" ? "rectangle" : (p.shape ?? "rectangle");
      const pt = p.points;
      const points = (shape === "line" || shape === "arrow") && pt?.length === 4 ? [[{ x: pt[0], y: pt[1] }, { x: pt[2], y: pt[3] }]] : undefined;
      return rects.length ? { ...base, kind: shape, points, width: p.width ?? 2 } : null;
    }
    default:
      return null;
  }
}

function toRects(list: number[][] | undefined) {
  return (list ?? []).filter((r) => r.length === 4).map(([x1, y1, x2, y2]) => ({ x: Math.min(x1, x2), y: Math.min(y1, y2), width: Math.abs(x2 - x1), height: Math.abs(y2 - y1) }));
}

/**
 * 跨页选的字（草稿带 continues）→ 存几条：只跨到下一页的是一条（Zotero 的 nextPageRects），
 * 跨了更多页的每页一条（各带那一页的字）
 */
export function splitDraft(d: AppMarkDraft): AppMarkDraft[] {
  const rest = d.continues ?? [];
  if (!rest.length) return [d];
  if (rest.length === 1 && rest[0].page === d.page + 1) return [d];
  const parts: AppMarkPart[] = [{ page: d.page, rects: d.rects, selected: firstText(d, rest) }, ...rest];
  return parts.map((p) => ({ ...d, page: p.page, rects: p.rects, selected: p.selected || d.selected, continues: undefined }));
}

/** 第一页那一截的字：整段去掉后面几页的 */
function firstText(d: AppMarkDraft, rest: readonly AppMarkPart[]): string | undefined {
  let text = d.selected ?? "";
  for (const p of rest.slice().reverse()) {
    const t = (p.selected ?? "").trim();
    if (t && text.endsWith(t)) text = text.slice(0, -t.length).trimEnd();
  }
  return text || d.selected;
}

/** 引擎交回的拉过大小的框和线 → 存进库的位置 */
export function toReshaped(kind: AppMark["kind"], moved: Pick<AppMark, "rects" | "points">): Reshaped {
  const rects = moved.rects.map((r) => [r.x, r.y, r.x + r.width, r.y + r.height] as [number, number, number, number]);
  if (kind === "ink") return { paths: (moved.points ?? []).map((s) => s.flatMap((p) => [p.x, p.y])) };
  const s = moved.points?.[0];
  if ((kind === "line" || kind === "arrow") && s && s.length >= 2) return { rects, points: [s[0].x, s[0].y, s[s.length - 1].x, s[s.length - 1].y] };
  return { rects };
}

/** 引擎交回的草稿 → 存进库的一条（nextBox：跨到下一页时下一页的页面框） */
export function fromDraft(d: AppMarkDraft, attachmentId: number, pageBox: [number, number, number, number], label: string | null, nextBox?: [number, number, number, number]): NewAnnotation {
  const quads = (list: AppMarkDraft["rects"]) => list.map((r) => [r.x, r.y, r.x + r.width, r.y + r.height] as [number, number, number, number]);
  const rects = quads(d.rects);
  const base = { attachmentId, pageIndex: d.page - 1, pageLabel: label, pageBox, rects, color: d.color };
  switch (d.kind) {
    case "highlight":
    case "underline":
    case "strikeout": {
      const next = d.continues?.length === 1 && d.continues[0].page === d.page + 1 ? d.continues[0] : null;
      return { ...base, kind: d.kind, text: d.selected ?? "", ...(next && { nextPageRects: quads(next.rects), nextPageBox: nextBox }) };
    }
    case "note":
      return { ...base, kind: "note" };
    case "textBox":
      return { ...base, kind: "text", text: d.text ?? "", fontSize: d.fontSize };
    case "ink":
      return { ...base, kind: "ink", paths: (d.points ?? []).map((s) => s.flatMap((p) => [p.x, p.y])), width: d.width };
    default: {
      const s = d.points?.[0];
      const points = s && s.length >= 2 ? ([s[0].x, s[0].y, s[s.length - 1].x, s[s.length - 1].y] as [number, number, number, number]) : undefined;
      return { ...base, kind: "shape", shape: d.kind as Shape, width: d.width, points };
    }
  }
}
