/// <reference types="node" />
// 文献库表格窗口化的纯函数：每行位置、看得见哪几行、让某行露出来要滚到哪
import { test } from "node:test";
import assert from "node:assert/strict";
import { indexAt, offsetsOf, rangeOf, revealTop } from "./window.ts";

const even = (n: number, h = 48) => offsetsOf(new Array(n).fill(h));

test("offsets are running sums with the total at the end", () => {
  assert.deepEqual([...offsetsOf([48, 84, 48])], [0, 48, 132, 180]);
  assert.deepEqual([...offsetsOf([])], [0]);
});

test("indexAt finds the row under a position", () => {
  const o = offsetsOf([48, 84, 48]);
  assert.equal(indexAt(o, -10), 0);
  assert.equal(indexAt(o, 0), 0);
  assert.equal(indexAt(o, 47.9), 0);
  assert.equal(indexAt(o, 48), 1);
  assert.equal(indexAt(o, 131), 1);
  assert.equal(indexAt(o, 132), 2);
  assert.equal(indexAt(o, 9999), 2);
  assert.equal(indexAt(offsetsOf([]), 10), 0);
});

test("range covers the viewport plus overscan, clamped to the list", () => {
  const o = even(20000);
  assert.deepEqual(rangeOf(o, 0, 480, 0), { start: 0, end: 11 });
  assert.deepEqual(rangeOf(o, 0, 480, 96), { start: 0, end: 13 });
  // 中间：480 万像素处
  const mid = 10000 * 48;
  assert.deepEqual(rangeOf(o, mid, 480, 96), { start: 9998, end: 10013 });
  // 末尾
  const r = rangeOf(o, 20000 * 48 - 480, 480, 96);
  assert.equal(r.end, 20000);
  assert.equal(r.start, 19988);
  // 一个 DOM 里只有几十行
  assert.ok(r.end - r.start < 30);
});

test("range for an empty list or a viewport past the end", () => {
  assert.deepEqual(rangeOf(offsetsOf([]), 0, 500, 100), { start: 0, end: 0 });
  const o = even(100);
  const r = rangeOf(o, 100_000, 480, 96);
  assert.equal(r.end, 100);
  assert.ok(r.start < 100 && r.start >= 100 - 13);
});

test("range with mixed heights (group headers, PDF hit lines)", () => {
  const o = offsetsOf([48, 48, 112, 48, 48, 75, 48]);
  // 视口 100..200、缓冲 10：第 1 行（48..96）、第 3 行（208..256）在缓冲里，第 2 行（96..208）在里面
  assert.deepEqual(rangeOf(o, 100, 100, 10), { start: 1, end: 4 });
  assert.deepEqual(rangeOf(o, 100, 100, 0), { start: 2, end: 3 });
});

test("reveal scrolls the least, clearing the sticky header", () => {
  const o = even(1000);
  const base = 38;
  const head = 38;
  // 已经露全：不动
  assert.equal(revealTop(o, 2, 0, 600, base, head), null);
  // 往下走出视口底：底对齐
  assert.equal(revealTop(o, 20, 0, 600, base, head), base + 21 * 48 - 600);
  // 往上走到表头下面：上沿贴着表头
  assert.equal(revealTop(o, 10, 10 * 48 + 20, 600, base, head), base + 10 * 48 - head);
  // 第一行：滚到顶
  assert.equal(revealTop(o, 0, 500, 600, base, head), 0);
  // 越界
  assert.equal(revealTop(o, -1, 0, 600, base, head), null);
  assert.equal(revealTop(o, 1000, 0, 600, base, head), null);
});

test("reveal can center a far row, but not past the end", () => {
  const o = even(20000);
  const t = revealTop(o, 15000, 0, 600, 38, 38, true)!;
  const rowTop = 38 + 15000 * 48;
  // 行在表头下面那块的正中
  assert.equal(t + 38 + (600 - 38 - 48) / 2, rowTop);
  // 最后一行居中不了：停在最底
  assert.equal(revealTop(o, 19999, 0, 600, 38, 38, true), 38 + 20000 * 48 - 600);
  // 看得见的不动
  assert.equal(revealTop(o, 3, 0, 600, 38, 38, true), null);
});
