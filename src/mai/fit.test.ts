import assert from "node:assert/strict";
import test from "node:test";
import { fitPadding } from "./fit.ts";

test("宽窗看全按实际侧栏边缘避让，关栏后恢复原留白", () => {
  const canvas = { left: 20, top: 60, right: 1020, bottom: 700 };
  const panel = { left: 720, top: 70, right: 1008, bottom: 630 };
  const foot = { left: 36, top: 656, right: 1004, bottom: 686 };
  const base = { left: 24, top: 136, bottom: 70 };
  assert.deepEqual(fitPadding(canvas, base, panel, foot), { ...base, right: 324 });
  assert.deepEqual(fitPadding(canvas, base, { ...panel, left: 750 }, foot), { ...base, right: 294 });
  assert.deepEqual(fitPadding(canvas, base, undefined, foot), { ...base, right: 24 });
});

test("窄窗看全保留底部留白，底栏变高后按实际高度避让", () => {
  const canvas = { left: 0, top: 60, right: 780, bottom: 700 };
  const panel = { left: 8, top: 280, right: 772, bottom: 592 };
  const foot = { left: 10, top: 626, right: 770, bottom: 690 };
  const base = { left: 24, top: 120, bottom: 108 };
  assert.deepEqual(fitPadding(canvas, base, panel, foot), { ...base, right: 24 });
  assert.deepEqual(fitPadding(canvas, base, panel, { ...foot, top: 598 }), { ...base, right: 24, bottom: 126 });
});
