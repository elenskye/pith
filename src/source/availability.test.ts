import assert from "node:assert/strict";
import test from "node:test";
import { sourceFileState, sourcePanelKeys } from "./availability.ts";

test("原文层同步刷新当前材料和原文件两条查询", () => {
  assert.deepEqual(sourcePanelKeys("pdf-1"), [["source", "pdf-1"], ["kbFile", "pdf-1"]]);
  assert.deepEqual(sourcePanelKeys("pdf-2"), [["source", "pdf-2"], ["kbFile", "pdf-2"]]);
});

test("原文件移走时任一查询先返回缺失，圆点出现并隐藏原文件入口", () => {
  const pdf = { id: 1, format: "pdf" };
  const gone = { missing: true, canOpenFile: false, localPdf: null };
  assert.deepEqual(sourceFileState({}, pdf), { missing: false, canOpenFile: true, localPdf: 1 });
  assert.deepEqual(sourceFileState({ missing: "2026-12-15" }, pdf), gone);
  assert.deepEqual(sourceFileState({}, { ...pdf, missingAt: "2026-12-15" }), gone);
});
