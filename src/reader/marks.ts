// 库里的标注（Zotero 的格式）和 engine-pdf 的 AppMarks 之间换来换去（1.2.0 第 4 期）。只有类型从引擎来，能在 node 里测。
import type { AppMark, AppMarkDraft } from "@elenskye/engine-pdf-web";
import type { Annotation, NewAnnotation } from "@/shared/ipc";

const DEFAULT_COLOR = "#ffd400";
type Shape = "rectangle" | "ellipse" | "line" | "arrow";

/** 库里的一条标注 → 引擎画的样子（PDF 文件自带的不画：PDF.js 自己画） */
export function toMark(a: Annotation): AppMark | null {
  const p = a.position;
  if (!p || a.isExternal) return null;
  const rects = (p.rects ?? []).filter((r) => r.length === 4).map(([x1, y1, x2, y2]) => ({ x: Math.min(x1, x2), y: Math.min(y1, y2), width: Math.abs(x2 - x1), height: Math.abs(y2 - y1) }));
  const base = { id: String(a.id), page: a.pageIndex + 1, color: a.color ?? DEFAULT_COLOR, rects, comment: !!a.comment, readOnly: !a.editable };
  switch (a.kind) {
    case "highlight":
    case "underline":
    case "strikeout":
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

/** 引擎交回的草稿 → 存进库的一条 */
export function fromDraft(d: AppMarkDraft, attachmentId: number, pageBox: [number, number, number, number], label: string | null): NewAnnotation {
  const rects = d.rects.map((r) => [r.x, r.y, r.x + r.width, r.y + r.height] as [number, number, number, number]);
  const base = { attachmentId, pageIndex: d.page - 1, pageLabel: label, pageBox, rects, color: d.color };
  switch (d.kind) {
    case "highlight":
    case "underline":
    case "strikeout":
      return { ...base, kind: d.kind, text: d.selected ?? "" };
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
