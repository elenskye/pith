// 假后端要和真的一样会拒绝，不然 ?mock 里验不出来。样例用 ?raw 引进来，只有 Vite 认，借它载入。
import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { fileURLToPath } from "node:url";
import { createServer, type ViteDevServer } from "vite";
import type { LabInfo } from "../shared/ipc.ts";

const root = fileURLToPath(new URL("../..", import.meta.url));
let vite: ViteDevServer;
let lab: typeof import("./mockLab.ts");
let notes: typeof import("./mockNotes.ts");
before(async () => {
  vite = await createServer({ root, configFile: false, logLevel: "error", appType: "custom", server: { middlewareMode: true, ws: false, watch: null }, optimizeDeps: { noDiscovery: true }, resolve: { alias: { "@": `${root}/src` } } });
  lab = await vite.ssrLoadModule("/src/dev/mockLab.ts") as typeof lab;
  notes = await vite.ssrLoadModule("/src/dev/mockNotes.ts") as typeof notes;
});
after(() => vite.close());

const row = (name: string): LabInfo => lab.labHandlers.labs_list().find((l) => l.name === name)!;
const threw = (work: () => unknown) => assert.throws(work, (e) => e === "这个实验换过了。");

test("旧列表上的改名、删除：同名的换成别的就不做；没有编号的看内容", () => {
  const old = row("Simpson Paradox");
  lab.mockLabWrite("w-20270101-0001", "Simpson Paradox", "换进来的");
  threw(() => lab.labHandlers.lab_rename({ name: old.name, to: "Other", seen: old.mark }));
  threw(() => lab.labHandlers.lab_delete({ name: old.name, seen: old.mark }));
  assert.equal(lab.labHandlers.lab_rename({ name: old.name, to: "Other", seen: row(old.name).mark }), "Other");

  const bare = row("Runaway");
  assert.equal(bare.id, "");
  lab.mockLabId("Runaway");
  threw(() => lab.labHandlers.lab_delete({ name: "Runaway", seen: bare.mark }));
  lab.labHandlers.lab_delete({ name: "Runaway", seen: row("Runaway").mark });
  assert.equal(row("Runaway"), undefined);
});

test("快照头部的实验点得回去，改了名跟着走，删了就没有", () => {
  const { id, name, mark } = row("Bayes Update");
  notes.addMockSnapshot("Notes/快照.md", "n-1", "心得", "贝叶斯", { id }, lab.mockLabName);
  const shot = () => notes.mockNoteRead("Notes/快照.md", []).shot;
  assert.equal(shot()?.key, `WonderLab/${name}`);
  lab.labHandlers.lab_rename({ name, to: "Bayes Two", seen: mark });
  assert.equal(shot()?.key, "WonderLab/Bayes Two");
  lab.labHandlers.lab_delete({ name: "Bayes Two", seen: mark });
  assert.equal(shot(), null);
});
