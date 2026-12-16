// 导图 AI 小窗里几件不碰画布的小规矩（3.4.0 第 6 期），单独放好测。原文编号、⌘J 的规矩和阅读器侧栏共用（aside/refs）。
export { numberRefs, typing } from "../aside/refs.ts";

/** 小窗在舞台里的位置和大小（像素，相对舞台左上角） */
export type Box = { x: number; y: number; w: number; h: number };
export const boxMin = { w: 280, h: 220 };
export const boxKey = "pith.map.ai";
export const pinKey = "pith.map.ai.pin";

/** 留在舞台里：大了缩到放得下（不小于最小），出界的挪回来 */
export function clampBox(box: Box, width: number, height: number, min = boxMin): Box {
  const w = Math.max(Math.min(min.w, width), Math.min(box.w, width));
  const h = Math.max(Math.min(min.h, height), Math.min(box.h, height));
  return { w, h, x: Math.max(0, Math.min(box.x, width - w)), y: Math.max(0, Math.min(box.y, height - h)) };
}

/** 拖边、拖角缩放：edges 是 n、s、e、w 的组合（如「se」），拖的那一边跟着指针走，对边不动 */
export function resizeBox(start: Box, edges: string, dx: number, dy: number, width: number, height: number, min = boxMin): Box {
  start = clampBox(start, width, height, min);
  const minW = Math.min(min.w, width), minH = Math.min(min.h, height);
  let { x, y, w, h } = start;
  if (edges.includes("e")) w = Math.min(Math.max(minW, start.w + dx), width - start.x);
  if (edges.includes("s")) h = Math.min(Math.max(minH, start.h + dy), height - start.y);
  if (edges.includes("w")) {
    const right = start.x + start.w;
    x = Math.min(Math.max(0, start.x + dx), right - minW);
    w = right - x;
  }
  if (edges.includes("n")) {
    const bottom = start.y + start.h;
    y = Math.min(Math.max(0, start.y + dy), bottom - minH);
    h = bottom - y;
  }
  return { x, y, w, h };
}

/** 读存着的位置大小；没存、坏了的放在左下角 */
export function savedBox(raw: string | null, width: number, height: number, inset: number): Box {
  try {
    const box = JSON.parse(raw ?? "") as Box;
    if ([box.x, box.y, box.w, box.h].every((n) => typeof n === "number" && Number.isFinite(n))) return clampBox(box, width, height);
  } catch { /* 没存过 */ }
  const pad = Number.isFinite(inset) ? inset : 0;
  const w = 360, h = 460;
  return clampBox({ x: pad, y: height - h - pad * 6, w, h }, width, height);
}

/** 「拉进来」拉到哪：只选中一个（不是概要）就拉成它的子主题，别的（没选、选了好几个）拉到中心主题下 */
export function pullTarget(selection: { uid: string }[], root: string, isSummary: (uid: string) => boolean) {
  return selection.length === 1 && !isSummary(selection[0].uid) ? selection[0].uid : root;
}

/** 画布只有中心主题（没有子主题、没有游离主题）：画布中间出「初始化」 */
export function bare(root: { attached: unknown[]; detached: unknown[] }) {
  return !root.attached.length && !root.detached.length;
}
