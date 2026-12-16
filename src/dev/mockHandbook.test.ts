import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { handbook, handbookHandlers, levelOf, pithToolsMatrix, setPithTool, skillFiles } from "./mockHandbook.ts";

test("Pith permissions and external switches share the tools page", () => {
  const matrix = () => pithToolsMatrix("/mock/pith-mcp");
  assert.equal(matrix().families[0].slug, "pith");
  assert.equal(matrix().tools.length, 34);
  assert.deepEqual(matrix().chat.map((row) => row.cells.map((cell) => cell.family)), [["pith"], ["pith"]]);
  const cells = (name: string) => matrix().tools.find((row) => row.name === name)!.cells;
  assert.equal(cells("pith_web_search")[0].enabled, true);
  assert.equal(cells("pith_web_search")[1].enabled, false);
  assert.equal(cells("pith_save_chat")[0].level, "never");
  assert.equal(cells("pith_report_readback")[0].level, undefined);
  assert.equal(cells("pith_report_readback")[0].enabled, true);
  assert.throws(() => setPithTool("pith", "project_init", "auto"));
  assert.throws(() => setPithTool("pith", "pith_save_note", false));

  try {
    setPithTool("pith", "pith_library_tag", "never");
    setPithTool("claude", "pith_library_tag", true);
    assert.equal(levelOf("pith_library_tag"), "never");
    assert.deepEqual(cells("pith_library_tag").slice(0, 2).map((cell) => cell.enabled), [false, true]);
  } finally {
    setPithTool("pith", "pith_library_tag", "auto");
    setPithTool("claude", "pith_library_tag", false);
  }
});

test("工具表补齐对话行的列，错误提示带调用原因", () => {
  const page = readFileSync(new URL("../settings/PithToolsPage.tsx", import.meta.url), "utf8");
  assert.match(page, /chat\.map\(row\)/);
  assert.match(page, /tool\.cells\.length < families\.length && <td colSpan=\{families\.length - tool\.cells\.length\}/);
  assert.match(page, /<Alert label="加载失败" title=\{String\(query\.error\)\}/);
  assert.match(page, /<Alert label="保存失败" title=\{String\(set\.error\)\}/);
});

test("项目设置没有 git 时使用警示样式", () => {
  const page = readFileSync(new URL("../settings/ProjectSettings.tsx", import.meta.url), "utf8");
  const css = readFileSync(new URL("../styles/app.css", import.meta.url), "utf8");
  assert.match(page, /!setup\.data\.snapshots\s*&&\s*\(\s*<p className="prj-nosnap">/);
  assert.match(css, /\.prj-nosnap\s*\{[^}]*display:\s*flex;[^}]*align-items:\s*center;[^}]*gap:[^}]*font-size:\s*var\(--text-ui\);[^}]*color:\s*var\(--color-second\)/);
});

test("the skill wall and slash menu use Studio skills", () => {
  const book = handbook();
  assert.equal("plugins" in book, false);
  assert.ok(book.tools.some((tool) => tool.name === "pith_format_apply"));
  assert.ok(book.skills.some((skill) => skill.name === "pith-format"));
  assert.deepEqual(book.skills.map((skill) => skill.name), skillFiles().map((skill) => skill.name));
  assert.ok(skillFiles().every(({ name }) => !name.includes(":")));

  handbookHandlers.skill_save({ name: "trial", body: "做法", create: true });
  handbookHandlers.skill_auto({ name: "trial", auto: false });
  assert.equal(handbook().skills.find(({ name }) => name === "trial")?.auto, false);
  assert.ok(skillFiles().some(({ name }) => name === "trial"));
  handbookHandlers.skill_delete({ name: "trial" });
  assert.ok(!skillFiles().some(({ name }) => name === "trial"));
  handbookHandlers.skills_undo({});
  assert.ok(skillFiles().some(({ name }) => name === "trial"));
  handbookHandlers.skills_undo({});
  assert.ok(!skillFiles().some(({ name }) => name === "trial"));
});
