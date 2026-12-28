/// <reference types="node" />
// 改库卡的纯函数（2.0.0 第 14 期）
import { test } from "node:test";
import assert from "node:assert/strict";
import type { AskCard } from "@/shared/ipc";
import { changeSaid, diffParts, diffProse, initialChecked, isChangeAnswer, toggleAll } from "./change.ts";

test("lists joined by 、 diff item by item: kept plain, added bold, removed struck", () => {
  assert.deepEqual(diffParts("政治心理、测量", "政治心理、测量、就业"), [
    { text: "政治心理", kind: "same" },
    { text: "测量", kind: "same" },
    { text: "就业", kind: "add" },
  ]);
  assert.deepEqual(diffParts("政治心理、测量", "政治心理"), [
    { text: "政治心理", kind: "same" },
    { text: "测量", kind: "del" },
  ]);
});

test("added only bold, removed only struck, nothing shared means whole before struck and whole after bold", () => {
  assert.deepEqual(diffParts(null, "就业"), [{ text: "就业", kind: "add" }]);
  assert.deepEqual(diffParts("就业", null), [{ text: "就业", kind: "del" }]);
  assert.deepEqual(diffParts("", "就业"), [{ text: "就业", kind: "add" }]);
  assert.deepEqual(diffParts("Old title, part 1", "New title, part 1"), [
    { text: "Old title, part 1", kind: "del" },
    { text: "New title, part 1", kind: "add" },
  ]);
  assert.deepEqual(diffParts("生长", "常青"), [
    { text: "生长", kind: "del" },
    { text: "常青", kind: "add" },
  ]);
  assert.deepEqual(diffParts(null, null), []);
  assert.deepEqual(diffParts("同", "同"), [{ text: "同", kind: "same" }]);
});

test("change answers are told apart and counted against the card", () => {
  const card: AskCard = { kind: "change", questions: [], changes: [1, 2, 3].map((n) => ({ id: `c${n}`, target: `t${n}`, field: "标签", before: null, after: "就业" })) };
  assert.equal(isChangeAnswer({ kind: "change", checked: [] }), true);
  assert.equal(isChangeAnswer({ skipped: false, items: [] }), false);
  assert.equal(isChangeAnswer(null), false);
  assert.deepEqual(changeSaid(card, { kind: "change", checked: ["c1", "c3", "gone"] }), { checked: 2, total: 3 });
  // 全不勾：后端存下的回答不写空的 checked
  assert.deepEqual(changeSaid(card, { kind: "change" } as unknown as { kind: "change"; checked: string[] }), { checked: 0, total: 3 });
});

test("the top box checks all, or clears all when all are checked", () => {
  assert.deepEqual(toggleAll(["a", "b"], ["a", "b"]), []);
  assert.deepEqual(toggleAll(["a", "b"], ["a"]), ["a", "b"]);
  assert.deepEqual(toggleAll(["a", "b"], []), ["a", "b"]);
});

test("a paragraph marks only the changed stretch and keeps its 、 as text", () => {
  assert.deepEqual(diffProse("市场的大小、分工的程度。", "市场的大小、分工的深度。"), [
    { text: "市场的大小、分工的", kind: "same" },
    { text: "程", kind: "del" },
    { text: "深", kind: "add" },
    { text: "度。", kind: "same" },
  ]);
});

test("long unchanged ends keep only the few characters next to the change", () => {
  const head = "甲".repeat(40);
  const parts = diffProse(`${head}旧`, `${head}新`);
  assert.deepEqual(parts[0], { text: `…${"甲".repeat(24)}`, kind: "same" });
  assert.deepEqual(parts.slice(1), [{ text: "旧", kind: "del" }, { text: "新", kind: "add" }]);
});

test("added and deleted paragraphs show whole", () => {
  assert.deepEqual(diffProse(null, "新加的一段"), [{ text: "新加的一段", kind: "add" }]);
  assert.deepEqual(diffProse("删掉的一段", null), [{ text: "删掉的一段", kind: "del" }]);
});

test("a card shown again after closing Word keeps what was checked; a fresh card is all checked", () => {
  const changes = ["1", "2", "3"].map((id) => ({ id, target: `第 ${id} 段`, field: "改", before: "甲", after: "乙" }));
  const card: AskCard = { kind: "change", tool: "word_edit", title: "论文.docx · 3 段", questions: [], changes };
  assert.deepEqual(initialChecked(card), ["1", "2", "3"]);
  assert.deepEqual(initialChecked({ ...card, title: "先关 Word", checked: ["3", "1"] }), ["1", "3"]);
  // 记下的对不上任何一项：照全勾
  assert.deepEqual(initialChecked({ ...card, checked: ["9"] }), ["1", "2", "3"]);
});

test("作者组保留机构里的顿号、署名先后和清空前的整组", () => {
  const before = "甲、乙联合会; Kirby, E. D.";
  const after = "Kirby, E. D.; 甲、乙联合会";
  assert.deepEqual(diffParts(before, after, "作者"), [{ text: before, kind: "del" }, { text: after, kind: "add" }]);
  assert.deepEqual(diffParts(before, null, "作者"), [{ text: before, kind: "del" }]);
  assert.deepEqual(diffParts("甲、乙", "乙、甲", "作者"), [{ text: "甲、乙", kind: "del" }, { text: "乙、甲", kind: "add" }]);
});
