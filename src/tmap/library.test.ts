import assert from "node:assert/strict";
import test from "node:test";
import { mergeOrder, moveMap } from "./library.ts";

test("新图在手动顺序之前按改动时间排列，已删的名字跳过", () => {
  const maps = [
    { name: "甲", modified: "2026-12-18" },
    { name: "乙", modified: "2026-12-12" },
    { name: "新图", modified: "2026-12-15" },
    { name: "旧图", modified: "2026-12-13" },
  ];
  assert.deepEqual(mergeOrder(maps, ["乙", "已删", "甲"]).map(({ name }) => name), ["新图", "旧图", "乙", "甲"]);
  assert.deepEqual(mergeOrder(maps, []).map(({ name }) => name), ["甲", "新图", "旧图", "乙"]);
});

test("上下挪动和拖跨多行都保留其余图的相对顺序，边缘停住", () => {
  const names = ["甲", "乙", "丙", "丁"];
  assert.deepEqual(moveMap(names, 0, 2), ["乙", "丙", "甲", "丁"]);
  assert.deepEqual(moveMap(names, 3, 0), ["丁", "甲", "乙", "丙"]);
  assert.deepEqual(moveMap(names, 1, 0), ["乙", "甲", "丙", "丁"]);
  assert.equal(moveMap(names, 0, -1), names);
  assert.equal(moveMap(names, 3, 4), names);
});
