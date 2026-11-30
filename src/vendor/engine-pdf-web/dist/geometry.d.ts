import type { Point, Rect } from "./plan.js";
import type { PageView } from "./viewer.js";
export declare const SVG = "http://www.w3.org/2000/svg";
/** 屏幕上的点 → 这一页的 PDF 坐标；`clamp` 时先收进页面里。 */
export declare function toPdf(view: PageView, clientX: number, clientY: number, clamp?: boolean): Point;
/** PDF 坐标的框 → 页面 SVG 里的框（左上原点） */
export declare function viewBox(view: PageView, r: Rect): Rect;
