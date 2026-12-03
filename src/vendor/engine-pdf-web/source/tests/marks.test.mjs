import assert from "node:assert/strict";
import test from "node:test";
import { mergeLines, pagesOf, rectsOn, resize, shift } from "../../dist/marks.js";

test("选区里同一行的几个字框并成一个，不同行分开", () => {
  const rects = [
    { x: 72, y: 700, width: 40, height: 11 },
    { x: 114, y: 700.4, width: 60, height: 11 },
    { x: 72, y: 685, width: 90, height: 11 },
  ];
  const lines = mergeLines(rects);
  assert.equal(lines.length, 2);
  assert.deepEqual(lines[0], { x: 72, y: 700, width: 102, height: 11.4 });
  assert.equal(lines[1].y, 685);
});

test("隔得远的同一行两段不并（两栏）", () => {
  const lines = mergeLines([{ x: 72, y: 700, width: 100, height: 11 }, { x: 320, y: 700, width: 100, height: 11 }]);
  assert.equal(lines.length, 2);
});

test("挪一个标注：框和线一起挪", () => {
  const moved = shift({ rects: [{ x: 10, y: 20, width: 5, height: 5 }], points: [[{ x: 1, y: 2 }, { x: 3, y: 4 }]] }, 2, -1);
  assert.deepEqual(moved.rects[0], { x: 12, y: 19, width: 5, height: 5 });
  assert.deepEqual(moved.points[0][1], { x: 5, y: 3 });
  assert.equal(shift({ rects: [] }, 1, 1).points, undefined);
});

test("拉框的一个角：对角不动，不翻过去，最小 4 pt", () => {
  const box = { kind: "rectangle", rects: [{ x: 100, y: 100, width: 50, height: 20 }] };
  // 拖右上角（PDF 坐标 y 朝上）到 (180, 140)
  assert.deepEqual(resize(box, { x: 150, y: 120 }, { x: 180, y: 140 }).rects[0], { x: 100, y: 100, width: 80, height: 40 });
  // 拖左下角往右上越过对角：停在最小 4 pt
  assert.deepEqual(resize(box, { x: 100, y: 100 }, { x: 200, y: 200 }).rects[0], { x: 146, y: 116, width: 4, height: 4 });
  // 文本框一样，字不动
  const text = resize({ kind: "textBox", rects: [{ x: 0, y: 0, width: 10, height: 10 }] }, { x: 10, y: 10 }, { x: 30, y: 20 });
  assert.deepEqual(text.rects[0], { x: 0, y: 0, width: 30, height: 20 });
  assert.equal(text.points, undefined);
});

test("手绘照比例缩放，框跟着点重算", () => {
  const ink = { kind: "ink", width: 2, rects: [{ x: -2, y: -2, width: 14, height: 14 }], points: [[{ x: 0, y: 0 }, { x: 10, y: 10 }, { x: 5, y: 0 }]] };
  const out = resize(ink, { x: 10, y: 10 }, { x: 20, y: 30 });
  assert.deepEqual(out.points[0], [{ x: 0, y: 0 }, { x: 20, y: 30 }, { x: 10, y: 0 }]);
  assert.deepEqual(out.rects[0], { x: -2, y: -2, width: 24, height: 34 });
});

test("直线、箭头挪一头", () => {
  const line = { kind: "arrow", width: 2, rects: [], points: [[{ x: 0, y: 0 }, { x: 10, y: 0 }]] };
  const out = resize(line, "end", { x: 20, y: 5 });
  assert.deepEqual(out.points[0], [{ x: 0, y: 0 }, { x: 20, y: 5 }]);
  assert.deepEqual(out.rects[0], { x: -6, y: -6, width: 32, height: 17 });
  assert.deepEqual(resize(line, "start", { x: -5, y: 0 }).points[0][1], { x: 10, y: 0 });
});

test("跨页的文字标注：占几页、每页的框", () => {
  const m = { page: 3, rects: [{ x: 1, y: 1, width: 1, height: 1 }], continues: [{ page: 4, rects: [{ x: 2, y: 2, width: 2, height: 2 }] }] };
  assert.deepEqual(pagesOf(m), [3, 4]);
  assert.equal(rectsOn(m, 4)[0].x, 2);
  assert.equal(rectsOn(m, 3)[0].x, 1);
  assert.deepEqual(rectsOn(m, 5), []);
  assert.deepEqual(pagesOf({ page: 2 }), [2]);
});
