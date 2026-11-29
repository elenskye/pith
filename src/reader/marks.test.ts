/// <reference types="node" />
import { test } from "node:test";
import assert from "node:assert/strict";
import { fromDraft, splitDraft, toMark, toReshaped } from "./marks.ts";
import type { Annotation } from "@/shared/ipc";

const base: Annotation = {
  id: 7, uid: "A7", kind: "highlight", pageIndex: 2, pageLabel: "47", position: { pageIndex: 2, rects: [[72, 700, 300, 712]] }, sortKey: "", text: "x", comment: "注", color: "#5fb236",
  tags: [], authorName: null, isExternal: false, editable: true, createdAt: "", updatedAt: "",
};

test("库里的标注换成引擎画的样子：物理页、框、颜色、评论", () => {
  const m = toMark(base)!;
  assert.equal(m.id, "7");
  assert.equal(m.page, 3);
  assert.deepEqual(m.rects[0], { x: 72, y: 700, width: 228, height: 12 });
  assert.equal(m.color, "#5fb236");
  assert.equal(m.comment, true);
  // PDF 文件自带的不画（PDF.js 自己画），位置坏了的不画
  assert.equal(toMark({ ...base, isExternal: true }), null);
  assert.equal(toMark({ ...base, position: null }), null);
});

test("手绘、文本框、箭头、Zotero 的框选", () => {
  const ink = toMark({ ...base, kind: "ink", position: { pageIndex: 0, paths: [[1, 2, 3, 4, 5, 6]], width: 3 } })!;
  assert.deepEqual(ink.points, [[{ x: 1, y: 2 }, { x: 3, y: 4 }, { x: 5, y: 6 }]]);
  assert.equal(ink.width, 3);
  const box = toMark({ ...base, kind: "text", text: "字", position: { pageIndex: 0, rects: [[10, 10, 110, 40]], fontSize: 14 } })!;
  assert.equal(box.kind, "textBox");
  assert.equal(box.fontSize, 14);
  const arrow = toMark({ ...base, kind: "shape", position: { pageIndex: 0, rects: [[0, 0, 50, 50]], shape: "arrow", points: [0, 0, 50, 50] } })!;
  assert.equal(arrow.kind, "arrow");
  assert.deepEqual(arrow.points?.[0][1], { x: 50, y: 50 });
  assert.equal(toMark({ ...base, kind: "image" })!.kind, "rectangle");
});

test("引擎交回的草稿换成存进库的一条", () => {
  const box: [number, number, number, number] = [0, 0, 612, 792];
  const hl = fromDraft({ page: 3, kind: "strikeout", color: "#ff6666", rects: [{ x: 72, y: 700, width: 228, height: 12 }], selected: "struck" }, 12, box, "47");
  assert.deepEqual([hl.kind, hl.pageIndex, hl.pageLabel, hl.text], ["strikeout", 2, "47", "struck"]);
  assert.deepEqual(hl.rects[0], [72, 700, 300, 712]);
  const ink = fromDraft({ page: 1, kind: "ink", color: "#000000", rects: [], points: [[{ x: 1, y: 2 }, { x: 3, y: 4 }]], width: 2 }, 12, box, null);
  assert.deepEqual(ink.paths, [[1, 2, 3, 4]]);
  const line = fromDraft({ page: 1, kind: "line", color: "#000000", rects: [{ x: 0, y: 0, width: 10, height: 10 }], points: [[{ x: 0, y: 0 }, { x: 10, y: 10 }]], width: 2 }, 12, box, null);
  assert.deepEqual([line.kind, line.shape, line.points], ["shape", "line", [0, 0, 10, 10]]);
  const tb = fromDraft({ page: 1, kind: "textBox", color: "#000000", rects: [{ x: 0, y: 0, width: 100, height: 30 }], text: "", fontSize: 12 }, 12, box, null);
  assert.deepEqual([tb.kind, tb.fontSize], ["text", 12]);
});

test("跨页的文字标注：下一页那一截同一个 id；只跨一页存一条，跨更多页每页一条", () => {
  const m = toMark({ ...base, position: { pageIndex: 2, rects: [[72, 60, 540, 72]], nextPageRects: [[72, 700, 300, 712]] } })!;
  assert.deepEqual(m.continues, [{ page: 4, rects: [{ x: 72, y: 700, width: 228, height: 12 }] }]);
  const r = { x: 1, y: 1, width: 1, height: 1 };
  const two = { page: 3, kind: "highlight" as const, color: "#ffd400", rects: [r], selected: "ends here goes on", continues: [{ page: 4, rects: [r], selected: "goes on" }] };
  assert.equal(splitDraft(two).length, 1);
  const n = fromDraft(two, 12, [0, 0, 612, 792], "47", [0, 0, 595, 720]);
  assert.deepEqual([n.text, n.nextPageRects, n.nextPageBox], ["ends here goes on", [[1, 1, 2, 2]], [0, 0, 595, 720]]);
  const three = { ...two, selected: "a b c", continues: [{ page: 4, rects: [r], selected: "b" }, { page: 5, rects: [r], selected: "c" }] };
  const parts = splitDraft(three);
  assert.deepEqual(parts.map((p) => [p.page, p.selected, p.continues]), [[3, "a", undefined], [4, "b", undefined], [5, "c", undefined]]);
});

test("拉过大小的位置换成库里的样子", () => {
  const r = { x: 10, y: 20, width: 30, height: 40 };
  assert.deepEqual(toReshaped("textBox", { rects: [r] }), { rects: [[10, 20, 40, 60]] });
  assert.deepEqual(toReshaped("arrow", { rects: [r], points: [[{ x: 0, y: 0 }, { x: 5, y: 6 }]] }).points, [0, 0, 5, 6]);
  assert.deepEqual(toReshaped("ink", { rects: [r], points: [[{ x: 1, y: 2 }, { x: 3, y: 4 }]] }), { paths: [[1, 2, 3, 4]] });
});
