// 概要、外框、联系线：画出来，加、改字、删，子主题增删挪时跟着改范围
import type { RenderNode } from "../vendor/simple-mind-map/index.js";
import type { MapEditor, MapHit } from "./editor";
import { livePos, center } from "./camera";
import { locateTopics } from "./ops";
import { newId, newTopic, type Point } from "./xmind";

export const rangeOf = (value: string): [number, number] | undefined => {
  const match = /^\(\s*(\d+)\s*,\s*(\d+)\s*\)$/.exec(value);
  return match ? [Number(match[1]), Number(match[2])] : undefined;
};
const rangeText = (first: number, last: number) => `(${first},${last})`;

export function drawAnnotations(editor: MapEditor) {
  editor.frames.clear();
  editor.edges.clear();
  const { n } = editor.look;
  const visit = (node: RenderNode): { left: number; top: number; right: number; bottom: number } => {
    const { x, y } = livePos(node);
    const bounds = { left: x, top: y, right: x + node.width, bottom: y + node.height };
    for (const child of node.children) {
      if (child.getData("pithDetached")) continue;
      const box = visit(child);
      bounds.left = Math.min(bounds.left, box.left);
      bounds.top = Math.min(bounds.top, box.top);
      bounds.right = Math.max(bounds.right, box.right);
      bounds.bottom = Math.max(bounds.bottom, box.bottom);
    }
    return bounds;
  };
  editor.nodes.forEach((node, uid) => {
    const topic = editor.topics.get(uid)?.topic;
    if (!topic || topic.folded) return;
    const children = node.children.filter((child) => !child.getData("pithDetached"));
    for (const boundary of topic.boundaries) {
      const range = rangeOf(boundary.range);
      if (!range || range[0] > range[1] || range[1] >= children.length) continue;
      const boxes = children.slice(range[0], range[1] + 1).map(visit);
      const pad = n("annotation-pad"), left = Math.min(...boxes.map((box) => box.left)) - pad, top = Math.min(...boxes.map((box) => box.top)) - pad;
      const width = Math.max(...boxes.map((box) => box.right)) - left + pad;
      const height = Math.max(...boxes.map((box) => box.bottom)) - top + pad;
      const g = editor.frames.group().addClass("tm-boundary").attr("data-tm-boundary", boundary.id);
      g.rect(width, height).move(left, top).radius(n("box-radius"));
      if (boundary.title) g.plain(boundary.title).attr({ x: left + pad, y: top });
    }
  });
  for (const edge of editor.tree.relationships) {
    const source = editor.nodes.get(edge.end1Id), target = editor.nodes.get(edge.end2Id);
    if (!source || !target || source === target) continue;
    const a = center(source, livePos(source)), b = center(target, livePos(target));
    const dx = b.x - a.x, dy = b.y - a.y;
    const aRatio = Math.max(Math.abs(dx) / (source.width / 2), Math.abs(dy) / (source.height / 2));
    const bRatio = Math.max(Math.abs(dx) / (target.width / 2), Math.abs(dy) / (target.height / 2));
    if (!aRatio || !bRatio) continue;
    const start = { x: a.x + dx / aRatio, y: a.y + dy / aRatio }, end = { x: b.x - dx / bRatio, y: b.y - dy / bRatio };
    const vx = end.x - start.x, vy = end.y - start.y;
    const control = (i: string, point: Point, sign: number) => {
      const raw = (edge.controlPoints as Record<string, { amount?: number; angle?: number }> | undefined)?.[i];
      const amount = typeof raw?.amount === "number" ? raw.amount : .35;
      const angle = (typeof raw?.angle === "number" ? raw.angle : 28) * Math.PI / 180;
      return { x: point.x + amount * (sign * vx * Math.cos(angle) - vy * Math.sin(angle)), y: point.y + amount * (sign * vy * Math.cos(angle) + vx * Math.sin(angle)) };
    };
    const c1 = control("0", start, 1), c2 = control("1", end, -1);
    const group = editor.edges.group().addClass("tm-relationship").attr("data-tm-relationship", edge.id);
    const d = `M${start.x} ${start.y} C${c1.x} ${c1.y} ${c2.x} ${c2.y} ${end.x} ${end.y}`;
    group.path(d).addClass("tm-relationship-hit");
    group.path(d).addClass("tm-relationship-line").marker("end", editor.arrow);
    if (edge.title) group.plain(edge.title).attr({ x: (start.x + end.x + 3 * (c1.x + c2.x)) / 8, y: (start.y + end.y + 3 * (c1.y + c2.y)) / 8 - n("annotation-pad") / 2 });
  }
}

export function annotationRange(editor: MapEditor) {
  const entries = [...editor.selected].map((uid) => editor.topics.get(uid)).filter((entry) => entry !== undefined);
  const first = entries[0];
  if (!first) return;
  const { topic, parent, kind } = first;
  if (parent && kind === "attached" && entries.every((entry) => entry.parent === parent && entry.kind === "attached")) {
    const indexes = entries.map((entry) => parent.attached.indexOf(entry.topic));
    return { topic: parent, range: rangeText(Math.min(...indexes), Math.max(...indexes)) };
  }
  if (entries.length === 1 && kind !== "summary" && topic.attached.length) return { topic, range: rangeText(0, topic.attached.length - 1) };
}

export function canAddAnnotation(editor: MapEditor) { return !!annotationRange(editor); }

export function addSummary(editor: MapEditor) {
  const target = annotationRange(editor);
  if (!target) return;
  const summary = newTopic("概要");
  editor.change(() => {
    target.topic.folded = false;
    target.topic.summaries.push({ id: newId(), topicId: summary.uid, range: target.range });
    target.topic.summary.push(summary);
    editor.selected = new Set([summary.uid]);
    editor.editNext = summary.uid;
    editor.revealNext = summary.uid;
  });
}

export function addBoundary(editor: MapEditor, title?: string) {
  const target = annotationRange(editor);
  if (!target) return;
  editor.change(() => {
    target.topic.folded = false;
    target.topic.boundaries.push({ id: newId(), ...(title ? { title } : {}), range: target.range });
  });
}

export function startRelation(editor: MapEditor, uid = editor.active()) {
  if (!uid || !editor.nodes.has(uid)) return;
  editor.relationFrom = uid;
  editor.el.classList.add("tm-linking");
  editor.el.focus({ preventScroll: true });
}

export function cancelRelation(editor: MapEditor) {
  editor.relationFrom = undefined;
  editor.el.classList.remove("tm-linking");
}

export function completeRelation(editor: MapEditor, uid: string) {
  const source = editor.relationFrom;
  if (!source || source === uid) return;
  cancelRelation(editor);
  if (editor.tree.relationships.some((edge) => edge.end1Id === source && edge.end2Id === uid)) return;
  editor.change(() => { editor.tree.relationships.push({ id: newId(), end1Id: source, end2Id: uid }); });
}

export function annotationTitle(editor: MapEditor, hit: MapHit) {
  if (hit.kind === "boundary") return [...editor.topics.values()].flatMap(({ topic }) => topic.boundaries).find(({ id }) => id === hit.id)?.title;
  if (hit.kind === "relationship") return editor.tree.relationships.find(({ id }) => id === hit.id)?.title;
}

export function setAnnotationTitle(editor: MapEditor, hit: MapHit, title: string) {
  const item = hit.kind === "boundary" ? [...editor.topics.values()].flatMap(({ topic }) => topic.boundaries).find(({ id }) => id === hit.id)
    : editor.tree.relationships.find(({ id }) => id === hit.id);
  if (!item || (item.title ?? "") === title) return;
  editor.change(() => { if (title) item.title = title; else delete item.title; });
}

export function removeAnnotation(editor: MapEditor, hit: MapHit) {
  if (hit.kind === "boundary") {
    const owner = [...editor.topics.values()].find(({ topic }) => topic.boundaries.some(({ id }) => id === hit.id));
    if (owner) editor.change(() => { owner.topic.boundaries = owner.topic.boundaries.filter(({ id }) => id !== hit.id); });
  } else if (hit.kind === "relationship" && editor.tree.relationships.some(({ id }) => id === hit.id)) {
    editor.change(() => { editor.tree.relationships = editor.tree.relationships.filter(({ id }) => id !== hit.id); });
  }
}

export function changeChildren(editor: MapEditor, edit: () => void) {
  const affected = [...editor.topics.values()].flatMap(({ topic }) => {
    if (!topic.boundaries.length && !topic.summaries.length) return [];
    return [{ topic, attached: topic.attached.slice() }];
  });
  edit();
  for (const { topic, attached } of affected) {
    if (topic.attached.length === attached.length && attached.every((child, index) => child === topic.attached[index])) continue;
    const remap = <T extends { range: string }>(entries: T[]) => entries.flatMap((entry) => {
      const range = rangeOf(entry.range);
      if (!range || range[0] > range[1] || range[1] >= attached.length) return [entry];
      const indexes = attached.slice(range[0], range[1] + 1).map((child) => topic.attached.indexOf(child)).filter((index) => index >= 0);
      if (!indexes.length) return [];
      const newRange = rangeText(Math.min(...indexes), Math.max(...indexes));
      return [newRange === rangeText(...range) ? entry : { ...entry, range: newRange }];
    });
    const owned = new Set(topic.summaries.map((item) => item.topicId));
    topic.boundaries = remap(topic.boundaries);
    topic.summaries = remap(topic.summaries);
    const retained = new Set(topic.summaries.map((item) => item.topicId));
    topic.summary = topic.summary.filter((item) => !owned.has(item.uid) || retained.has(item.uid));
  }
  const remaining = locateTopics(editor.tree.root);
  editor.tree.relationships = editor.tree.relationships.filter(({ end1Id, end2Id }) =>
    (remaining.has(end1Id) || !editor.topics.has(end1Id)) && (remaining.has(end2Id) || !editor.topics.has(end2Id)));
}
