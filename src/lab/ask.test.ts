import assert from "node:assert/strict";
import test from "node:test";
import { labAsk } from "./ask.ts";

test("划词做实验的第一句：引文、题名、编号、物理页码；印的页码不一样才写", () => {
  const at = { title: "国富论", source: "PDF-35", page: 14, last: 14 };
  assert.equal(labAsk({ ...at, text: " 分工受市场\n\n范围的限制\nby extent\nof market ", label: () => "12" }), "做成实验：“分工受市场范围的限制 by extent of market”\n\n出处：《国富论》（第 12 页，PDF-35 第 14 页）");
  assert.match(labAsk({ ...at, source: "FILE-3", text: "x", label: String }), /（FILE-3 第 14 页）$/);
  assert.ok(labAsk({ ...at, text: "长".repeat(5000), label: () => null }).length < 2100);
  assert.match(labAsk({ ...at, last: 16, text: "x", label: (n) => String(n - 2) }), /（第 12–14 页，PDF-35 第 14–16 页）$/);
});
