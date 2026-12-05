/// <reference types="node" />
// 权限表的纯函数（2.0.0 第 14 期）
import { test } from "node:test";
import assert from "node:assert/strict";
import type { PermRow } from "@/shared/ipc";
import { canPick, groupRows, setLevel } from "./perm.ts";

const row = (tool: string, x: Partial<PermRow> = {}): PermRow => ({ tool, plugin: "library", label: tool, writes: "library", undo: "library", level: "auto", fixed: false, ...x });

test("tools that cannot be undone cannot be set to auto; fixed rows cannot be changed at all", () => {
  assert.equal(canPick(row("library_tag"), "auto"), true);
  assert.equal(canPick(row("library_tag"), "never"), true);
  const research = row("research_start", { plugin: "basic", undo: "none", level: "ask" });
  assert.equal(canPick(research, "auto"), false);
  assert.equal(canPick(research, "ask"), true);
  assert.equal(canPick(research, "never"), true);
  const fixed = row("project_write", { plugin: "project", fixed: true, undo: "round" });
  for (const l of ["never", "ask", "auto"] as const) assert.equal(canPick(fixed, l), false);
});

test("groups by plugin in a fixed order, unknown plugins last, rows keep their order", () => {
  const g = groupRows([row("chat_preset", { plugin: "basic" }), row("x", { plugin: "zzz" }), row("kb_add", { plugin: "kb" }), row("library_tag"), row("library_trash"), row("p", { plugin: "project" })]);
  assert.deepEqual(g.map((x) => x.name), ["文献库", "知识库", "基础", "项目", "zzz"]);
  assert.deepEqual(g[0].rows.map((r) => r.tool), ["library_tag", "library_trash"]);
});

test("setLevel only changes the clicked row and only to a level it may take", () => {
  const rows = [row("library_tag"), row("research_start", { undo: "none", level: "ask" })];
  assert.equal(setLevel(rows, "library_tag", "ask")[0].level, "ask");
  assert.equal(setLevel(rows, "library_tag", "ask")[1].level, "ask");
  assert.equal(setLevel(rows, "research_start", "auto")[1].level, "ask");
});
