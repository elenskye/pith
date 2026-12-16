// 镜头：看全、缩放、平移到看得见、坐标换算、镜头动画
import type { RenderNode } from "../vendor/simple-mind-map/index.js";
import type { MapEditor } from "./editor";
import { stopRelayout } from "./renderTree";
import type { Point } from "./xmind";

export const ease = "cubic-bezier(.23,1,.32,1)";
export const center = (node: RenderNode, from: Point = { x: node.left, y: node.top }) => ({ x: from.x + node.width / 2, y: from.y + node.height / 2 });
/** 重排动画中主题此刻的位置 */
export const livePos = (node: RenderNode): Point => node.pithMotion ?? { x: node.left, y: node.top };

/** 画布上看得见的区域（扣掉左上工具行、右上开合按钮、右侧格式栏、右下按钮、开着的 AI 小窗），画布内坐标 */
function visibleArea(editor: MapEditor) {
  const pad = editor.look.n("fit-inline");
  const box = editor.el.getBoundingClientRect();
  const area = { left: pad, top: pad, right: box.width - pad, bottom: box.height - pad };
  const stage = editor.el.parentElement;
  const rect = (selector: string) => {
    const found = stage?.querySelector<HTMLElement>(selector)?.getBoundingClientRect();
    return found?.width && found.height ? found : undefined;
  };
  for (const selector of [".tm-picker", ".tm-side-btn"]) {
    const top = rect(selector);
    if (top) area.top = Math.max(area.top, top.bottom - box.top + pad);
  }
  const panel = rect(".tm-panel");
  if (panel) area.right = Math.min(area.right, panel.left - box.left - pad);
  const actions = rect(".tm-actions");
  if (actions) area.bottom = Math.min(area.bottom, actions.top - box.top - pad);
  // AI 小窗浮在画布上：让到它旁边剩下最大的那一块；剩下的太小（不到三分之一）就不让
  const ai = rect(".m-ai");
  if (ai) {
    const w = { left: ai.left - box.left - pad, right: ai.right - box.left + pad, top: ai.top - box.top - pad, bottom: ai.bottom - box.top + pad };
    if (w.left < area.right && w.right > area.left && w.top < area.bottom && w.bottom > area.top) {
      const size = (a: typeof area) => Math.max(0, a.right - a.left) * Math.max(0, a.bottom - a.top);
      const best = [
        { ...area, right: Math.min(area.right, w.left) },
        { ...area, left: Math.max(area.left, w.right) },
        { ...area, bottom: Math.min(area.bottom, w.top) },
        { ...area, top: Math.max(area.top, w.bottom) },
      ].reduce((a, b) => (size(b) > size(a) ? b : a));
      if (size(best) * 3 >= size(area)) Object.assign(area, best);
    }
  }
  if (area.right - area.left < pad) area.right = area.left + pad;
  if (area.bottom - area.top < pad) area.bottom = area.top + pad;
  return area;
}

/** 看全：按看得见的区域装下整张图，可以缩到手动下限以下 */
export function fitView(editor: MapEditor, animate = true) {
  if (!editor.nodes.size || !editor.el.clientWidth || !editor.el.clientHeight) return;
  const nodes = [...editor.nodes.values()];
  const left = Math.min(...nodes.map((node) => node.left));
  const right = Math.max(...nodes.map((node) => node.left + node.width));
  const top = Math.min(...nodes.map((node) => node.top));
  const bottom = Math.max(...nodes.map((node) => node.top + node.height));
  const area = visibleArea(editor);
  const width = area.right - area.left, height = area.bottom - area.top;
  const scale = Math.min(1.3, width / Math.max(1, right - left), height / Math.max(1, bottom - top));
  const x = area.left + (width - (right + left) * scale) / 2;
  const y = area.top + (height - (bottom + top) * scale) / 2;
  moveCamera(editor, x, y, scale, animate);
}

/** 主题落在看得见的区域外就把镜头平移到刚好看得见 */
export function reveal(editor: MapEditor, uid: string) {
  const node = editor.nodes.get(uid);
  if (!node || !editor.el.clientWidth) return;
  const { x, y, scale } = editor.map.view;
  const area = visibleArea(editor);
  const left = x + node.left * scale, top = y + node.top * scale;
  const right = left + node.width * scale, bottom = top + node.height * scale;
  const shift = (start: number, end: number, min: number, max: number) =>
    end - start > max - min ? min - start : start < min ? min - start : end > max ? max - end : 0;
  const dx = shift(left, right, area.left, area.right), dy = shift(top, bottom, area.top, area.bottom);
  if (dx || dy) moveCamera(editor, x + dx, y + dy, scale, true);
}

function moveCamera(editor: MapEditor, x: number, y: number, scale: number, animate: boolean) {
  stopCamera(editor);
  editor.cameraTarget = { x, y, scale };
  if (!animate || editor.reduced.matches) { setCamera(editor, x, y, scale); return; }
  const start = { x: editor.map.view.x, y: editor.map.view.y, scale: editor.map.view.scale };
  const timing = editor.el.animate([{ opacity: 1 }, { opacity: 1 }], { duration: 420, easing: ease });
  editor.cameraTiming = timing;
  const frame = () => {
    const t = timing.effect?.getComputedTiming().progress ?? 1;
    setCamera(editor, start.x + (x - start.x) * t, start.y + (y - start.y) * t, start.scale + (scale - start.scale) * t);
    if (t < 1 && timing.playState !== "finished") editor.cameraAnimation = requestAnimationFrame(frame);
    else timing.cancel();
  };
  editor.cameraAnimation = requestAnimationFrame(frame);
}

export function zoomAt(editor: MapEditor, k: number, at = { x: editor.el.clientWidth / 2, y: editor.el.clientHeight / 2 }) {
  editor.adjustedView = true;
  stopCamera(editor);
  const view = editor.map.view;
  const scale = Math.max(Math.min(.25, view.scale), Math.min(3, view.scale * k));
  const ratio = scale / view.scale;
  setCamera(editor, at.x + (view.x - at.x) * ratio, at.y + (view.y - at.y) * ratio, scale);
}

export function stopCamera(editor: MapEditor) {
  cancelAnimationFrame(editor.cameraAnimation);
  editor.cameraTiming?.cancel();
  editor.cameraTarget = undefined;
}

/** 系统改成减弱动效：正在跑的重排和镜头动画直接到终点 */
export function reducedChanged(editor: MapEditor) {
  if (!editor.reduced.matches) return;
  const target = editor.cameraTarget;
  stopRelayout(editor);
  stopCamera(editor);
  if (target) setCamera(editor, target.x, target.y, target.scale);
}

export function setCamera(editor: MapEditor, x: number, y: number, scale = editor.map.view.scale) {
  const view = editor.map.view;
  view.x = x;
  view.y = y;
  view.scale = scale;
  view.transform();
  if (editor.map.richText.showTextEdit) editor.map.richText.updateTextEditNode();
}

export function toLocal(editor: MapEditor, point: Point) {
  const rect = editor.el.getBoundingClientRect();
  return { x: point.x - rect.left, y: point.y - rect.top };
}

export function toCanvas(editor: MapEditor, point: Point) {
  const local = toLocal(editor, point), view = editor.map.view;
  return { x: (local.x - view.x) / view.scale, y: (local.y - view.y) / view.scale };
}
