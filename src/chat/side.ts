// 右侧浮出栏要的纯函数（2.0.0 第 13 期）：资料点了跳哪、栏放不放得下。
// 不碰界面和 IPC，单测在 side.test.ts。
import type { ChatCite } from "@/shared/ipc";

/** 资料点了跳哪：照页边注的顺序，能在阅读器里看的先看，再是知识库里那一段、网页、文献库 */
export type Jump =
  | { kind: "read"; attachment: number; page?: number; passage?: number }
  | { kind: "file"; file: number; page?: number; passage?: number }
  | { kind: "kb"; kb: string | null; material: string; passage: number | null }
  | { kind: "url"; url: string }
  | { kind: "item"; item: number };
export function jumpOf(c: ChatCite): Jump | null {
  const page = c.pdfPage ?? undefined;
  const passage = c.passage ?? undefined;
  if (typeof c.attachment === "number") return { kind: "read", attachment: c.attachment, page, passage };
  if (typeof c.file === "number") return { kind: "file", file: c.file, page, passage };
  if (c.material) return { kind: "kb", kb: c.kb ?? null, material: c.material, passage: c.passage ?? null };
  if (c.url) return { kind: "url", url: c.url };
  if (typeof c.item === "number") return { kind: "item", item: c.item };
  return null;
}

/** 浮出栏的宽、离正文多远（和页边注一样：270、32），再留一点边 */
export const SIDE_W = 270;
export const SIDE_GAP = 32;
const SIDE_EDGE = 16;

/** 栏怎么出：panel 在正文右边（页边注那一栏）；dot 收成输入框旁的小圆点。
 *  放不下（room 是正文右边到窗口右边）、整宽的页（技能）、页边注开着时都是 dot */
export function sideMode(room: number, wide: boolean, noteOpen: boolean): "panel" | "dot" {
  if (wide || noteOpen) return "dot";
  return room >= SIDE_GAP + SIDE_W + SIDE_EDGE ? "panel" : "dot";
}
