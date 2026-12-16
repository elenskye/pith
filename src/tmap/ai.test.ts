import assert from "node:assert/strict";
import test from "node:test";
import { bare, clampBox, numberRefs, pullTarget, resizeBox, savedBox, typing } from "./ai.ts";

test("小窗留在舞台里：出界挪回、太大缩小，舞台比最小还小时铺满", () => {
  assert.deepEqual(clampBox({ x: 900, y: -20, w: 360, h: 460 }, 1000, 800), { x: 640, y: 0, w: 360, h: 460 });
  assert.deepEqual(clampBox({ x: 10, y: 10, w: 2000, h: 2000 }, 1000, 800), { x: 0, y: 0, w: 1000, h: 800 });
  assert.deepEqual(clampBox({ x: 10, y: 10, w: 100, h: 100 }, 1000, 800), { x: 10, y: 10, w: 280, h: 220 });
  assert.deepEqual(clampBox({ x: 10, y: 10, w: 360, h: 460 }, 200, 150), { x: 0, y: 0, w: 200, h: 150 });
});

test("拖右下角放大缩小，拖左边、上边对边不动，不小于最小、不出舞台", () => {
  const start = { x: 100, y: 100, w: 360, h: 400 };
  assert.deepEqual(resizeBox(start, "se", 50, -30, 1000, 800), { x: 100, y: 100, w: 410, h: 370 });
  assert.deepEqual(resizeBox(start, "se", -500, -500, 1000, 800), { x: 100, y: 100, w: 280, h: 220 });
  assert.deepEqual(resizeBox(start, "se", 5000, 5000, 1000, 800), { x: 100, y: 100, w: 900, h: 700 });
  assert.deepEqual(resizeBox(start, "w", -40, 0, 1000, 800), { x: 60, y: 100, w: 400, h: 400 });
  assert.deepEqual(resizeBox(start, "w", -400, 0, 1000, 800), { x: 0, y: 100, w: 460, h: 400 });
  assert.deepEqual(resizeBox(start, "n", 0, 300, 1000, 800), { x: 100, y: 280, w: 360, h: 220 });
  for (const edge of ["n", "s", "e", "w", "se"]) {
    assert.deepEqual(resizeBox(start, edge, -20, -20, 200, 150), { x: 0, y: 0, w: 200, h: 150 });
  }
});

test("存着的位置大小读回来；没存、坏了的放左下角", () => {
  assert.deepEqual(savedBox(JSON.stringify({ x: 20, y: 30, w: 300, h: 300 }), 1000, 800, 16), { x: 20, y: 30, w: 300, h: 300 });
  for (const raw of [null, "坏了", JSON.stringify({ x: "1" })]) {
    const box = savedBox(raw, 1000, 800, 16);
    assert.equal(box.x, 16);
    assert.equal(box.y + box.h <= 800, true);
  }
  const fallback = savedBox(null, 1000, 800, Number.NaN);
  assert.equal(Number.isFinite(fallback.x) && Number.isFinite(fallback.y), true);
  assert.equal(fallback.x >= 0 && fallback.y >= 0 && fallback.y + fallback.h <= 800, true);
});

test("回答里的原文编号换成 [n]，同一段同一个号，几段一起的拆开；网页编号原样", () => {
  assert.deepEqual(numberRefs("分工 [P12]，市场 [P13, P12]、价格 [P14][P13]；网页 [W7]。"), {
    text: "分工 [1]，市场 [2][1]、价格 [3][2]；网页 [W7]。",
    refs: ["P12", "P13", "P14"],
  });
  assert.deepEqual(numberRefs("没有编号"), { text: "没有编号", refs: [] });
  assert.deepEqual(numberRefs("合写 [P12/P13]"), { text: "合写 [1][2]", refs: ["P12", "P13"] });
});

test("拉进来：只选中一个就拉到它下面，没选、选了几个、选的是概要都拉到中心主题下", () => {
  const summary = (uid: string) => uid === "s";
  assert.equal(pullTarget([{ uid: "a" }], "root", summary), "a");
  assert.equal(pullTarget([], "root", summary), "root");
  assert.equal(pullTarget([{ uid: "a" }, { uid: "b" }], "root", summary), "root");
  assert.equal(pullTarget([{ uid: "s" }], "root", summary), "root");
});

test("只有中心主题才出「初始化」；⌘J 在输入框里不认", () => {
  assert.equal(bare({ attached: [], detached: [] }), true);
  assert.equal(bare({ attached: [{}], detached: [] }), false);
  assert.equal(bare({ attached: [], detached: [{}] }), false);
  const el = (match: boolean, editable = false) => ({ closest: () => (match ? {} : null), isContentEditable: editable }) as unknown as EventTarget;
  assert.equal(typing(el(true)), true);
  assert.equal(typing(el(false, true)), true);
  assert.equal(typing(el(false)), false);
  assert.equal(typing(null), false);
});
