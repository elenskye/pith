// 手势：指针（点选、拖动、改宽、双指缩放）、滚轮、键盘、粘贴图片，拖放后的避让
import type { RenderNode } from "../vendor/simple-mind-map/index.js";
import { cancelRelation, changeChildren, completeRelation } from "./annotations";
import { center, setCamera, stopCamera, toCanvas, toLocal, zoomAt } from "./camera";
import type { MapEditor } from "./editor";
import { avoidShift, type Box } from "./layout";
import { decorate, stopRelayout } from "./renderTree";
import type { Point } from "./xmind";

export type Gesture = { id: number; start: Point; camera: Point; topic?: RenderNode; width?: number; moved: boolean; touch: boolean; timer?: number; opened?: boolean };
const directions: Record<string, Point> = { ArrowLeft: { x: -1, y: 0 }, ArrowRight: { x: 1, y: 0 }, ArrowUp: { x: 0, y: -1 }, ArrowDown: { x: 0, y: 1 } };

export function bindGestures(editor: MapEditor, signal: AbortSignal) {
  const { el } = editor;
  el.addEventListener("keydown", (event) => keydown(editor, event), { signal });
  el.addEventListener("wheel", (event) => wheel(editor, event), { signal, passive: false, capture: true });
  el.addEventListener("pointerdown", (event) => pointerDown(editor, event), { signal });
  el.addEventListener("pointermove", (event) => pointerMove(editor, event), { signal });
  el.addEventListener("pointerup", (event) => finishPointer(editor, event, false), { signal });
  el.addEventListener("pointercancel", (event) => finishPointer(editor, event, true), { signal });
  el.addEventListener("contextmenu", (event) => contextMenu(editor, event), { signal });
  el.addEventListener("dblclick", (event) => doubleClick(editor, event), { signal });
  el.addEventListener("paste", (event) => paste(editor, event), { signal, capture: true });
  el.addEventListener("lostpointercapture", (event) => finishPointer(editor, event, true), { signal });
}

export function keydown(editor: MapEditor, event: KeyboardEvent) {
  if (event.isComposing || event.keyCode === 229 || event.target !== editor.el) return;
  const { key } = event;
  const meta = event.metaKey || event.ctrlKey;
  if (meta && key.toLowerCase() === "z") {
    if (event.shiftKey) editor.redo(); else editor.undo();
  } else if (meta && key.toLowerCase() === "a") editor.select(editor.nodes.keys());
  else if (meta || event.altKey) return;
  else if (key === "Escape") {
    if (editor.relationFrom) cancelRelation(editor);
    else if (editor.highlight) editor.highlightSource();
    else editor.select([]);
  } else if (directions[key]) {
    const start = editor.nodes.get(editor.active() ?? "");
    if (!start) editor.select([editor.tree.root.uid]);
    else {
      const p = center(start), direction = directions[key];
      let best: RenderNode | undefined, score = Infinity;
      editor.nodes.forEach((node) => {
        const q = center(node), dx = q.x - p.x, dy = q.y - p.y;
        const forward = dx * direction.x + dy * direction.y;
        if (forward <= 1) return;
        const distance = forward + Math.abs(dx * direction.y - dy * direction.x) * 2.5;
        if (distance < score) { score = distance; best = node; }
      });
      if (best) editor.select([best.uid]);
    }
  } else if (!editor.selected.size) return;
  else if (key === "Enter" && editor.relationFrom) completeRelation(editor, editor.active()!);
  else if (key === "Enter") editor.addSibling();
  else if (key === "Tab" && !event.shiftKey) editor.addChild();
  else if (key === "F2") editor.editText();
  else if (key === "Delete" || key === "Backspace") editor.remove();
  else if (key === " ") editor.toggleFold();
  else if (key === "ContextMenu" || (key === "F10" && event.shiftKey)) {
    const node = editor.nodes.get(editor.active()!);
    if (node) {
      const rect = node.group.node.getBoundingClientRect();
      const at = { x: rect.right, y: rect.bottom };
      editor.options.onContext?.({ kind: "topic", id: node.uid }, at, toCanvas(editor, at));
    }
  } else return;
  event.preventDefault();
  event.stopPropagation();
}

export function wheel(editor: MapEditor, event: WheelEvent) {
  if ((event.target as Element).closest(".smm-richtext-node-edit-wrap, .tm-note")) return;
  event.preventDefault();
  event.stopPropagation();
  editor.map.richText.hideEditText();
  zoomAt(editor, Math.exp(-event.deltaY * (event.ctrlKey ? .012 : .0016)), toLocal(editor, { x: event.clientX, y: event.clientY }));
}

export function paste(editor: MapEditor, event: ClipboardEvent) {
  const uid = editor.active();
  const file = [...event.clipboardData?.files ?? []].find((item) => item.type.startsWith("image/"));
  if (!file || !uid) return;
  event.preventDefault();
  event.stopImmediatePropagation();
  const ext = file.type.slice("image/".length);
  const version = editor.loadVersion;
  const reader = new FileReader();
  reader.onerror = () => editor.options.onError("图片打不开");
  reader.onload = () => {
    if (editor.destroyed || version !== editor.loadVersion) return;
    const data = String(reader.result).split(",", 2)[1];
    void editor.insertImage({ data, ext }, uid).catch((error) => editor.options.onError(String(error)));
  };
  reader.readAsDataURL(file);
}

export function contextMenu(editor: MapEditor, event: MouseEvent) {
  if ((event.target as Element).closest(".smm-richtext-node-edit-wrap")) return;
  event.preventDefault();
  const target = event.target as Element;
  const boundary = target.closest("[data-tm-boundary]")?.getAttribute("data-tm-boundary");
  const relation = target.closest("[data-tm-relationship]")?.getAttribute("data-tm-relationship");
  const node = targetNode(editor, target);
  const point = { x: event.clientX, y: event.clientY };
  if (node) {
    if (!editor.selected.has(node.uid)) editor.select([node.uid]);
    editor.options.onContext?.({ kind: "topic", id: node.uid }, point, toCanvas(editor, point));
  } else if (boundary || relation) editor.options.onContext?.({ kind: boundary ? "boundary" : "relationship", id: boundary ?? relation! }, point, toCanvas(editor, point));
  else editor.options.onContext?.({ kind: "blank" }, point, toCanvas(editor, point));
}

export function doubleClick(editor: MapEditor, event: MouseEvent) {
  if ((event.target as Element).closest("a, [data-tm-fold], [data-tm-width], .smm-node-note, .smm-richtext-node-edit-wrap")) return;
  const node = targetNode(editor, event.target as Element);
  if (node && !editor.map.richText.showTextEdit) editor.openEdit(node.uid, false);
}

export function targetNode(editor: MapEditor, target: Element | null) {
  const id = target?.closest("[data-tm-topic]")?.getAttribute("data-tm-topic");
  return id ? editor.nodes.get(id) : undefined;
}

export function pointerDown(editor: MapEditor, event: PointerEvent) {
  if (event.button !== 0) return;
  const target = event.target as Element;
  if (target.closest("a, .smm-node-note, .smm-richtext-node-edit-wrap, .tm-note")) return;
  editor.map.richText.hideEditText();
  stopCamera(editor);
  editor.focus();
  const fold = target.closest("[data-tm-fold]")?.getAttribute("data-tm-fold");
  if (fold) { editor.toggleFold([fold]); return; }
  const point = { x: event.clientX, y: event.clientY };
  editor.pointers.set(event.pointerId, point);
  try { editor.el.setPointerCapture(event.pointerId); } catch { /* 指针已经抬起 */ }
  const touch = event.pointerType === "touch";
  if (editor.pointers.size === 2 && touch) {
    restoreGesture(editor);
    clearGesture(editor);
    const [a, b] = [...editor.pointers.values()];
    editor.pinch = { center: { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 }, distance: Math.hypot(b.x - a.x, b.y - a.y) };
    return;
  }
  if (editor.pointers.size !== 1) return;
  const topic = targetNode(editor, target);
  const width = topic && target.closest("[data-tm-width]") ? topic.getData("customTextWidth") ?? Math.max(editor.look.n("leaf-min"), topic.width - 2 * (topic.getData("paddingX") ?? 0)) : undefined;
  const gesture: Gesture = { id: event.pointerId, start: point, camera: { x: editor.map.view.x, y: editor.map.view.y }, topic, width, moved: false, touch };
  editor.gesture = gesture;
  if (touch && topic) gesture.timer = window.setTimeout(() => {
    gesture.opened = true;
    editor.select([topic.uid]);
    editor.options.onContext?.({ kind: "topic", id: topic.uid }, point, toCanvas(editor, point));
  }, 560);
}

export function pointerMove(editor: MapEditor, event: PointerEvent) {
  const point = { x: event.clientX, y: event.clientY };
  if (!editor.pointers.has(event.pointerId)) return;
  editor.pointers.set(event.pointerId, point);
  if (editor.pinch && editor.pointers.size > 1) {
    const [a, b] = [...editor.pointers.values()];
    const midpoint = { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 }, distance = Math.hypot(b.x - a.x, b.y - a.y);
    if (distance && editor.pinch.distance) zoomAt(editor, distance / editor.pinch.distance, toLocal(editor, editor.pinch.center));
    const view = editor.map.view;
    setCamera(editor, view.x + midpoint.x - editor.pinch.center.x, view.y + midpoint.y - editor.pinch.center.y);
    editor.pinch = { center: midpoint, distance };
    return;
  }
  const gesture = editor.gesture;
  if (!gesture || gesture.id !== event.pointerId || gesture.opened || editor.relationFrom) return;
  const dx = point.x - gesture.start.x, dy = point.y - gesture.start.y;
  if (!gesture.moved && Math.hypot(dx, dy) <= 6) return;
  if (!gesture.moved) {
    clearTimeout(gesture.timer);
    gesture.moved = true;
    editor.el.classList.add(gesture.width === undefined ? "tm-dragging" : "tm-sizing");
    stopRelayout(editor);
  }
  if (!gesture.topic) {
    editor.adjustedView = true;
    setCamera(editor, gesture.camera.x + dx, gesture.camera.y + dy);
    return;
  }
  const node = gesture.topic;
  if (gesture.width !== undefined) {
    const outline = node.group.findOne(".tm-ring");
    if (outline) outline.attr("width", Math.max(editor.look.n("leaf-min"), node.width + dx / editor.map.view.scale) + editor.look.n("ring-pad") * 2);
    return;
  }
  if (node.uid === editor.tree.root.uid || node.isGeneralization) return;
  node.group.addClass("tm-drag-topic").front();
  node.pithMotion = { x: node.left + dx / editor.map.view.scale, y: node.top + dy / editor.map.view.scale };
  node.group.transform({ translate: [node.pithMotion.x, node.pithMotion.y] });
  editor.map.renderer.root?.renderLine(true);
  const p = toCanvas(editor, point);
  const candidates = [...editor.nodes.values()].reverse();
  const drop = editor.free ? undefined : candidates.find((other) => other !== node && !other.isGeneralization && p.x >= other.left && p.x <= other.left + other.width && p.y >= other.top && p.y <= other.top + other.height);
  editor.dropTarget?.group.removeClass("tm-drop");
  editor.dropTarget = drop;
  editor.dropTarget?.group.addClass("tm-drop");
}

/** 抬起、取消、丢了捕获走同一个收尾；取消的把拖动中的主题放回原位 */
export function finishPointer(editor: MapEditor, event: PointerEvent, cancelled: boolean) {
  const pinched = !!editor.pinch;
  editor.pointers.delete(event.pointerId);
  if (editor.pointers.size < 2) editor.pinch = undefined;
  const gesture = editor.gesture;
  if (!gesture || gesture.id !== event.pointerId) {
    // 双指放开一指：剩下那一指接着平移
    const rest = [...editor.pointers][0];
    if (pinched && rest && editor.pointers.size === 1) {
      editor.gesture = { id: rest[0], start: rest[1], camera: { x: editor.map.view.x, y: editor.map.view.y }, moved: true, touch: true };
    }
    return;
  }
  if (cancelled) {
    restoreGesture(editor);
    clearGesture(editor);
    return;
  }
  const topic = gesture.topic;
  const drop = editor.dropTarget;
  const position = topic?.pithMotion;
  clearGesture(editor);
  if (gesture.opened) return;
  if (gesture.moved) {
    if (topic && gesture.width !== undefined) {
      const delta = (event.clientX - gesture.start.x) / editor.map.view.scale;
      editor.setWidth(Math.max(editor.look.n("leaf-min"), Math.round(gesture.width + delta)), topic.uid);
    } else if (topic && position) moveTopic(editor, topic, drop, position);
    return;
  }
  if (!topic) {
    if (!editor.relationFrom) editor.select([]);
    return;
  }
  if (editor.relationFrom) { completeRelation(editor, topic.uid); return; }
  if (event.metaKey || event.ctrlKey || event.shiftKey) {
    const ids = new Set(editor.selected);
    if (ids.has(topic.uid)) ids.delete(topic.uid); else ids.add(topic.uid);
    editor.select(ids);
    return;
  }
  const wasSelected = editor.selected.has(topic.uid);
  editor.select([topic.uid]);
  const time = performance.now();
  if (gesture.touch) {
    if (editor.previousTouch?.uid === topic.uid && time - editor.previousTouch.time < 400) {
      editor.previousTouch = undefined;
      editor.openEdit(topic.uid, false);
    } else if (wasSelected) editor.options.onContext?.({ kind: "topic", id: topic.uid }, gesture.start, toCanvas(editor, gesture.start));
    else editor.previousTouch = { uid: topic.uid, time };
  } else if (editor.previousClick?.uid === topic.uid && time - editor.previousClick.time < 400) {
    editor.previousClick = undefined;
    editor.openEdit(topic.uid, false);
  } else editor.previousClick = { uid: topic.uid, time };
}

export function moveTopic(editor: MapEditor, node: RenderNode, drop: RenderNode | undefined, position: Point) {
  const entry = editor.topics.get(node.uid);
  if (!entry?.parent) return;
  const { topic, parent, kind } = entry;
  const target = drop && editor.topics.get(drop.uid)?.topic;
  if (!target && !editor.free && kind !== "detached") { editor.redraw(true); return; }
  let ancestor = drop;
  while (ancestor && ancestor !== node) ancestor = ancestor.parent ?? undefined;
  if (ancestor === node || (target === parent && !topic.position)) { editor.redraw(true); return; }
  editor.change(() => {
    editor.selected = new Set([node.uid]);
    if (target && target !== parent) {
      changeChildren(editor, () => {
        parent[kind] = parent[kind].filter((child) => child !== topic);
        target.attached.push(topic);
        target.folded = false;
        delete topic.position;
      });
    } else if (target) delete topic.position;
    else {
      topic.position = { x: position.x + node.width / 2, y: position.y + node.height / 2 };
      if (editor.free && !editor.overlap) {
        const dx = position.x - node.left, dy = position.y - node.top;
        editor.avoidNext = { uid: node.uid, axis: Math.abs(dx) >= Math.abs(dy) ? "y" : "x" };
      }
    }
  });
}

/**
 * 主题层叠关着时，刚放下的一枝压住别的一级分支、游离主题或中心主题，就沿垂直于拖动的方向推到最近的空处。
 * 推了就停在排之前的样子再排一次，交回 true，下一次排完从原处动过去。
 */
export function avoid(editor: MapEditor, root: RenderNode, { uid, axis }: { uid: string; axis: "x" | "y" }) {
  editor.avoidNext = undefined;
  const all = new Map<string, RenderNode>();
  const collect = (node: RenderNode) => { all.set(node.uid, node); node.children.forEach(collect); };
  collect(root);
  const moving = all.get(uid);
  const topic = editor.topics.get(uid)?.topic;
  if (!moving || !topic?.position) return false;
  let branch = moving;
  while (branch.parent && branch.parent !== root) branch = branch.parent;
  const boxOf = (node: RenderNode): Box => {
    const box = { left: node.left, top: node.top, right: node.left + node.width, bottom: node.top + node.height };
    for (const child of node.children) {
      if (child.getData("pithDetached")) continue;
      const inner = boxOf(child);
      box.left = Math.min(box.left, inner.left);
      box.top = Math.min(box.top, inner.top);
      box.right = Math.max(box.right, inner.right);
      box.bottom = Math.max(box.bottom, inner.bottom);
    }
    return box;
  };
  const obstacles = [{ left: root.left, top: root.top, right: root.left + root.width, bottom: root.top + root.height },
    ...root.children.filter((child) => child !== branch).map(boxOf)];
  const shift = avoidShift(boxOf(moving), obstacles, axis, editor.look.n(axis === "x" ? "branch-gap-x" : "branch-gap-y"));
  if (!shift) return false;
  topic.position = axis === "x" ? { x: topic.position.x + shift, y: topic.position.y } : { x: topic.position.x, y: topic.position.y + shift };
  all.forEach((node) => {
    const from = editor.nodes.get(node.uid)?.pithMotion ?? editor.previousPositions.get(node.uid);
    if (!from) return;
    node.pithMotion = from;
    node.group.transform({ translate: [from.x, from.y] });
  });
  root.renderLine(true);
  editor.redraw(true);
  editor.options.onChange();
  return true;
}

export function clearGesture(editor: MapEditor) {
  if (editor.gesture) {
    clearTimeout(editor.gesture.timer);
    editor.gesture.topic?.group.removeClass("tm-drag-topic");
  }
  editor.gesture = undefined;
  editor.dropTarget?.group.removeClass("tm-drop");
  editor.dropTarget = undefined;
  editor.el.classList.remove("tm-dragging", "tm-sizing");
  decorate(editor);
}

/** 拖到一半的主题和连线放回原位 */
export function restoreGesture(editor: MapEditor) {
  const node = editor.gesture?.topic;
  if (!node?.pithMotion) return;
  node.pithMotion = undefined;
  node.group.transform({ translate: [node.left, node.top] });
  editor.map.renderer.root?.renderLine(true);
}
