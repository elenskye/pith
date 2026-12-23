import assert from "node:assert/strict";
import { test } from "node:test";
import { ADJUSTMENT_KEY, DEFAULT_ADJUSTMENT, loadAdjustment, readAdjustment, saveAdjustment } from "./prefs.ts";

test("右栏动过的下次打开还在，搜索词不记", () => {
  const store = new Map<string, string>();
  (globalThis as { localStorage?: unknown }).localStorage = { getItem: (k: string) => store.get(k) ?? null, setItem: (k: string, v: string) => store.set(k, v) };
  const mine = {
    ...DEFAULT_ADJUSTMENT, search: "贝叶斯", byKind: true, arrows: true, orphans: false, nodeSize: .8, linkWidth: .2, repel: .9,
    kinds: { ...DEFAULT_ADJUSTMENT.kinds, chat: false }, groups: [{ id: 7, query: "因果", color: 3 }],
  };
  saveAdjustment(mine);
  assert.deepEqual(loadAdjustment(), { ...mine, search: "", groups: [{ id: 0, query: "因果", color: 3 }] });
  assert.ok(!store.get(ADJUSTMENT_KEY)!.includes("贝叶斯"));
});

test("存坏了、缺了、多了的一项一项回到默认", () => {
  for (const text of [null, "", "不是 JSON", "null", "3", "[]"]) assert.deepEqual(readAdjustment(text), DEFAULT_ADJUSTMENT);
  const got = readAdjustment(JSON.stringify({
    byKind: "是", nodeSize: 9, linkWidth: null, kinds: { note: false, 没有这种: false }, groups: [{ query: 1, color: 1 }, { query: "好", color: 99 }, null], extra: 1,
  }));
  assert.deepEqual(got, { ...DEFAULT_ADJUSTMENT, nodeSize: 1, kinds: { ...DEFAULT_ADJUSTMENT.kinds, note: false } });
});
