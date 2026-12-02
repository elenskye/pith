// 页面上的坐标换算，marks、tools 共用（不从 index 导出）。PDF 坐标是左下原点、含 CropBox 偏移的点。
import type { Point, Rect } from "./plan.js";
import type { PageView } from "./viewer.js";

export const SVG = "http://www.w3.org/2000/svg";

/** 屏幕上的点 → 这一页的 PDF 坐标；`clamp` 时先收进页面里。 */
export function toPdf(view: PageView, clientX: number, clientY: number, clamp = false): Point {
  const element = view.div.querySelector(".canvasWrapper") ?? view.div;
  const box = element.getBoundingClientRect();
  let left = (clientX - box.left) * view.viewport.width / box.width;
  let top = (clientY - box.top) * view.viewport.height / box.height;
  if (clamp) {
    left = Math.max(0, Math.min(view.viewport.width, left));
    top = Math.max(0, Math.min(view.viewport.height, top));
  }
  const [x, y] = view.viewport.convertToPdfPoint(left, top);
  return { x, y };
}

/** PDF 坐标的框 → 页面 SVG 里的框（左上原点） */
export function viewBox(view: PageView, r: Rect): Rect {
  const [x1, y1] = view.viewport.convertToViewportPoint(r.x, r.y);
  const [x2, y2] = view.viewport.convertToViewportPoint(r.x + r.width, r.y + r.height);
  return { x: Math.min(x1, x2), y: Math.min(y1, y2), width: Math.abs(x2 - x1), height: Math.abs(y2 - y1) };
}
