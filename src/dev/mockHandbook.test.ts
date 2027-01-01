import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { studioLogHandlers } from "./mockStudioLog.ts";
import { handbook, handbookHandlers, levelOf, pithToolsMatrix, setPithTool, skillFiles } from "./mockHandbook.ts";

test("Pith permissions and external switches share the tools page", () => {
  const matrix = () => pithToolsMatrix("/mock/pith");
  assert.equal(matrix().families[0].slug, "pith");
  const groups = matrix().groups;
  const cells = (name: string) => matrix().groups.flatMap((g) => g.tools).find((row) => row.name === name)!.cells;
  assert.deepEqual(groups.map((g) => g.title), ["脉", "对话和技能", "文献库", "导图", "报告和排版", "联网", "实验"]);
  assert.equal(groups.reduce((n, g) => n + g.tools.length, 0), 56);
  // 联网八件：计费的六件外部各家默认关
  assert.equal(groups[5].tools.length, 8);
  assert.equal(cells("pith_web_crawl")[0].enabled, true);
  assert.equal(cells("pith_web_crawl")[1].enabled, false);
  // 「对话和技能」最后两行只有 Pith 一列
  assert.deepEqual(groups[1].tools.slice(-2).map((row) => [row.name, row.cells.map((cell) => cell.family)]), [["chat_preset", ["pith"]], ["project_init", ["pith"]]]);
  assert.equal(cells("pith_web_search")[0].enabled, true);
  assert.equal(cells("pith_web_search")[1].enabled, false);
  assert.equal(cells("pith_save_chat")[0].level, "never");
  // 盘点清单只默认给外部
  assert.deepEqual(cells("pith_library_list").slice(0, 2).map((cell) => cell.enabled), [false, true]);
  assert.equal(cells("pith_report_readback")[0].level, undefined);
  assert.equal(cells("pith_report_readback")[0].enabled, true);
  assert.equal(cells("deck_draft")[0].level, "auto");
  assert.equal(cells("deck_draft").length, 1);
  assert.equal(cells("pith_deck_publish")[0].level, "auto");
  assert.equal(cells("pith_deck_style")[0].level, "auto");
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

test("工具表按类展开，补齐对话行的列，错误提示带调用原因", () => {
  const page = readFileSync(new URL("../settings/PithToolsPage.tsx", import.meta.url), "utf8");
  assert.match(page, /group\.tools\.map\(row\)/);
  assert.match(page, /tool\.cells\.length < families\.length && <td colSpan=\{families\.length - tool\.cells\.length\}/);
  assert.match(page, /<Alert label="加载失败" title=\{String\(query\.error\)\}/);
  assert.match(page, /<Alert label="保存失败" title=\{String\(set\.error\)\}/);
});

test("项目浮层没有 git 时只显示警示图标", () => {
  const pop = readFileSync(new URL("../app/ProjectPop.tsx", import.meta.url), "utf8");
  const css = readFileSync(new URL("../styles/app.css", import.meta.url), "utf8");
  assert.match(pop, /!setup\.data\.snapshots\s*&&/);
  const tag = pop.match(/<span className="prj-pop-nogit"[^>]*>/)?.[0] ?? "";
  assert.match(tag, /title="没有 git"/);
  assert.match(tag, /aria-label="没有 git"/);
  assert.match(pop, /<TriangleAlert size=\{14\}/);
  assert.match(css, /\.prj-pop-nogit\s*\{[^}]*color:\s*var\(--color-second\)/);
});

test("the skill wall and slash menu use Studio skills", () => {
  const book = handbook();
  assert.equal("plugins" in book, false);
  assert.equal("tools" in book, false);
  assert.ok(book.skills.some((skill) => skill.name === "pith-format"));
  assert.deepEqual(book.skills.map((skill) => skill.name), skillFiles().map((skill) => skill.name));
  assert.ok(skillFiles().every(({ name }) => !name.includes(":")));

  handbookHandlers.skill_save({ name: "trial", body: "做法", create: true });
  handbookHandlers.skill_auto({ name: "trial", auto: false });
  assert.equal(handbook().skills.find(({ name }) => name === "trial")?.auto, false);
  assert.ok(skillFiles().some(({ name }) => name === "trial"));
  handbookHandlers.skill_delete({ name: "trial" });
  assert.ok(!skillFiles().some(({ name }) => name === "trial"));
  const deleted = studioLogHandlers.notes_log({})[0];
  assert.equal(deleted.kind, "skill");
  assert.equal(deleted.action, "delete");
  studioLogHandlers.notes_log_undo({ entry: deleted.id });
  assert.ok(skillFiles().some(({ name }) => name === "trial"));
  assert.ok(studioLogHandlers.notes_log({}).find((row) => row.id === deleted.id)?.undone);
  const created = studioLogHandlers.notes_log({ undoKind: "skill" })[0];
  assert.equal(created.action, "save");
  handbookHandlers.skill_save({ name: "trial", body: "修改" });
  assert.throws(() => studioLogHandlers.notes_log_undo({ entry: created.id }), /后来又改过/);
  studioLogHandlers.notes_log_undo({ entry: studioLogHandlers.notes_log({ undoKind: "skill" })[0].id });
  studioLogHandlers.notes_log_undo({ entry: created.id });
  assert.ok(!skillFiles().some(({ name }) => name === "trial"));
  assert.deepEqual(studioLogHandlers.notes_log({ undoKind: "skill" }), []);
});
