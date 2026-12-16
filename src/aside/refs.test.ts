import assert from "node:assert/strict";
import test from "node:test";
import { asideOverlays, asideWidth, numberRefs, quoteOf, refTarget, stepLabel, visibleRange } from "./refs.ts";

test("侧栏的宽：没存、坏了用 360；不窄于 300，不宽过窗口一半", () => {
  assert.equal(asideWidth(null, 1400), 360);
  assert.equal(asideWidth("abc", 1400), 360);
  assert.equal(asideWidth("480", 1400), 480);
  assert.equal(asideWidth(200, 1400), 300);
  assert.equal(asideWidth(900, 1400), 700);
  assert.equal(asideWidth(500, 500), 300, "窗口很窄：就是最小");
});

test("窗口放不下正文时侧栏浮在正文上", () => {
  assert.equal(asideOverlays(1400, 360), false);
  assert.equal(asideOverlays(900, 360), true);
});

test("选中的字压成一行、太长截断", () => {
  assert.equal(quoteOf("  分工\n\n  受市场\t范围的限制 "), "分工 受市场 范围的限制");
  assert.equal(quoteOf("长".repeat(30), 10), "长".repeat(10));
  assert.equal(quoteOf(" \n "), "");
});

test("回答里的编号：书看是不是这本书（连它的译本），PDF 看材料；不在就开原文面板", () => {
  const book = { material: "m-zh", book: { text: "T-zh", original: { text: "T-en" } } };
  assert.equal(refTarget(book, { material: "m-en", text: "T-en" }), "here", "译本里的段落也算这本书");
  assert.equal(refTarget({ material: "m-en", book: { text: "T-en", original: null } }, { material: "m-en", text: "T-en" }), "here");
  assert.equal(refTarget({ material: "m-x", book: { text: "T-x", original: null } }, { material: "m-en", text: "T-en" }), "panel");
  assert.equal(refTarget({ material: "m-web", book: null }, { material: "m-en", text: "T-en" }), "panel");
  assert.equal(refTarget({ material: "m-pdf", book: null }, { material: "m-pdf" }), "here");
  assert.equal(refTarget({ material: "m-other", book: null }, { material: "m-pdf" }), "panel");
  assert.equal(refTarget({ material: "m-pdf", book: null }, { material: null }), "panel", "这份还没进原文层");
  assert.equal(refTarget(null, { material: "m-pdf" }), "missing");
});

test("书里眼前看得见的段落：和视口有交叠的第一段到最后一段", () => {
  const rows = [{ seq: 3, top: -80, bottom: -10 }, { seq: 4, top: -10, bottom: 40 }, { seq: 5, top: 40, bottom: 300 }, { seq: 6, top: 300, bottom: 520 }, { seq: 7, top: 600, bottom: 700 }];
  assert.deepEqual(visibleRange(rows, 0, 500), { first: 4, last: 6 });
  assert.equal(visibleRange(rows, 800, 900), null);
  assert.equal(visibleRange([], 0, 500), null);
});

test("状态行：「x · 退回对话」那一格标「退回对话」，别的照种类", () => {
  assert.equal(stepLabel({ agent: "think", text: "阅读 · 退回对话" }), "退回对话");
  assert.equal(stepLabel({ agent: "think", text: "导图 · 退回对话" }), "退回对话");
  assert.equal(stepLabel({ agent: "read", text: "读原文 P12" }), "读取");
  assert.equal(stepLabel({ agent: "odd", text: "别的" }), "别的");
});

test("原文编号编成这一条里的 [1]、[2]（和导图小窗同一套）", () => {
  assert.deepEqual(numberRefs("分工 [P12]，市场 [P13, P12]。"), { text: "分工 [1]，市场 [2][1]。", refs: ["P12", "P13"] });
});
