/// <reference types="node" />
// 说明书的纯函数（2.0.0 第 15 期）：图怎么摆、技能怎么分组
import { test } from "node:test";
import assert from "node:assert/strict";
import type { Handbook, HandbookSkill } from "@/shared/ipc";
import { RING, VIEW, edgeTarget, groupSkills, layout, linked, orderRoles, ringPoints, skillKey, tidySkillName } from "./handbookMap.ts";

const LOOP: Handbook["loop"] = [
  { id: "ask", name: "问", uses: [{ kind: "feature", id: "ask_card", label: "ASK 卡" }] },
  { id: "split", name: "拆", uses: [{ kind: "tool", id: "update_plan", label: "任务清单" }] },
  { id: "find", name: "找", uses: [{ kind: "crew", id: "find", label: "查" }, { kind: "crew", id: "search", label: "搜" }] },
  { id: "read", name: "读", uses: [{ kind: "crew", id: "read", label: "读" }, { kind: "tool", id: "pdf_read", label: "读 PDF" }] },
  { id: "review", name: "审", uses: [{ kind: "crew", id: "review", label: "审" }, { kind: "crew", id: "review", label: "审" }] },
  { id: "write", name: "写", uses: [{ kind: "role", id: "pith", label: "Picky" }, { kind: "role", id: "gone", label: "不在了" }] },
  { id: "keep", name: "留", uses: [{ kind: "feature", id: "kb", label: "知识库" }] },
];
const role = (uid: string) => ({ uid, name: uid, mark: uid.slice(0, 1), avatar: null, preset: "daily", presetLabel: "Flash Max", prompt: "", tools: [] });
const crew = (kind: Handbook["crew"][number]["kind"]) => ({ kind, name: kind, avatar: kind, slot: "查和搜", preset: "ember", presetLabel: "Ember", tools: [], prompt: "" });
const H = { roles: ["companion", "pith", "reviewer"].map(role), crew: (["find", "search", "read", "review", "work"] as const).map(crew), loop: LOOP };

test("Picky comes first in the role row, the rest keep their order", () => {
  assert.deepEqual(orderRoles(H.roles).map((r) => r.uid), ["pith", "companion", "reviewer"]);
});

test("seven stations sit on the ring: first top-left, the middle one at the bottom, the loop closes over the top", () => {
  const p = ringPoints(7);
  assert.equal(p.length, 7);
  for (const q of p) {
    const e = ((q.x - RING.cx) / RING.rx) ** 2 + ((q.y - RING.cy) / RING.ry) ** 2;
    assert.ok(Math.abs(e - 1) < 0.05, `on the ellipse: ${e}`);
  }
  assert.ok(p[0].x < RING.cx && p[0].y < RING.cy, "问 top-left");
  assert.equal(p[3].x, RING.cx);
  assert.equal(p[3].y, RING.cy + RING.ry, "读 at the bottom");
  assert.ok(p[6].x > RING.cx && p[6].y < RING.cy, "留 top-right");
  // 左右对称
  assert.equal(p[0].x + p[6].x, 2 * RING.cx);
  assert.equal(ringPoints(0).length, 0);
});

test("roles on top, crew at the bottom, all inside the view", () => {
  const l = layout(H);
  assert.equal(l.roles[0].key, "role:pith");
  assert.ok(l.roles.every((p) => p.y < RING.cy - RING.ry));
  assert.ok(l.crew.every((p) => p.y > RING.cy + RING.ry));
  for (const p of [...l.roles, ...l.crew, ...l.loop]) assert.ok(p.x > 0 && p.x < VIEW.w && p.y > 0 && p.y < VIEW.h);
});

test("lines go only to crew and roles that are on the diagram, once each", () => {
  const l = layout(H);
  const pairs = l.edges.map((e) => `${e.from}>${e.to}`);
  assert.deepEqual(pairs, ["loop:find>crew:find", "loop:find>crew:search", "loop:read>crew:read", "loop:review>crew:review", "loop:write>role:pith"]);
  assert.ok(l.edges.every((e) => e.d.startsWith("M")));
  // 站卡里能点过去的和图上的细线是同一份：说明书里没有的角色、工具、功能不连
  assert.equal(edgeTarget({ kind: "role", id: "gone", label: "" }, H), null);
  assert.equal(edgeTarget({ kind: "tool", id: "pdf_read", label: "" }, H), null);
  assert.equal(edgeTarget({ kind: "crew", id: "read", label: "" }, H), "crew:read");
});

test("picking a node lights it and whatever it is linked to", () => {
  const { edges } = layout(H);
  assert.deepEqual([...linked(edges, "loop:find")].sort(), ["crew:find", "crew:search", "loop:find"]);
  assert.deepEqual([...linked(edges, "crew:read")].sort(), ["crew:read", "loop:read"]);
  assert.equal(linked(edges, null).size, 0);
});

test("skills are grouped builtin, user, then one group per project; empty groups drop out but yours stays", () => {
  const s = (name: string, origin: HandbookSkill["origin"], project?: string): HandbookSkill => ({ name, title: name, description: "", origin, project, editable: origin !== "builtin", body: "" });
  const g = groupSkills([s("p1", "project", "pj-a"), s("b1", "builtin"), s("u1", "user"), s("p2", "project", "pj-b"), s("p3", "project", "pj-a")]);
  assert.deepEqual(g.map((x) => x.key), ["builtin", "user", "project:pj-a", "project:pj-b"]);
  assert.deepEqual(g[2].skills.map((x) => x.name), ["p1", "p3"]);
  assert.deepEqual(groupSkills([s("u1", "user")]).map((x) => x.key), ["user"]);
  assert.deepEqual(groupSkills([s("b1", "builtin"), s("p1", "project", "pj-a")]).map((x) => x.key), ["builtin", "user", "project:pj-a"]);
  assert.equal(tidySkillName("Tidy notes_v2"), "tidy-notes-v2");
  assert.notEqual(skillKey(s("x", "user")), skillKey(s("x", "project", "pj-a")));
});
