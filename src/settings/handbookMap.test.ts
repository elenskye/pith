/// <reference types="node" />
// 说明书的纯函数（2.0.0 第 15 期）：图怎么摆、技能怎么分组
import { test } from "node:test";
import assert from "node:assert/strict";
import type { Handbook, HandbookSkill } from "@/shared/ipc";
import { RING, VIEW, layout, ringPoints, skillKey, tidySkillName } from "./handbookMap.ts";

const LOOP: Handbook["loop"] = [
  { id: "ask", name: "问", uses: [{ kind: "tool", id: "ask_user", label: "ask_user" }] },
  { id: "split", name: "拆", uses: [{ kind: "tool", id: "update_plan", label: "update_plan" }] },
  { id: "find", name: "找", uses: [{ kind: "tool", id: "kb_search", label: "kb_search" }] },
  { id: "read", name: "读", uses: [{ kind: "tool", id: "kb_read", label: "kb_read" }, { kind: "feature", id: "engine", label: "引擎" }] },
  { id: "write", name: "写", uses: [{ kind: "tool", id: "word_create", label: "word_create" }] },
  { id: "keep", name: "留", uses: [{ kind: "tool", id: "conversation_read", label: "conversation_read" }] },
];

test("six stations sit on the ring: first top-left, last top-right, symmetric, the loop closes over the top", () => {
  const p = ringPoints(6);
  assert.equal(p.length, 6);
  for (const q of p) {
    const e = ((q.x - RING.cx) / RING.rx) ** 2 + ((q.y - RING.cy) / RING.ry) ** 2;
    assert.ok(Math.abs(e - 1) < 0.05, `on the ellipse: ${e}`);
  }
  assert.ok(p[0].x < RING.cx && p[0].y < RING.cy, "问 top-left");
  assert.ok(p[5].x > RING.cx && p[5].y < RING.cy, "留 top-right");
  assert.ok(p[2].y > RING.cy && p[3].y > RING.cy, "找、读 at the bottom");
  // 左右对称
  assert.equal(p[0].x + p[5].x, 2 * RING.cx);
  assert.equal(ringPoints(0).length, 0);
});

test("every station is inside the view", () => {
  const l = layout({ loop: LOOP });
  assert.deepEqual(l.loop.map((p) => p.key), ["loop:ask", "loop:split", "loop:find", "loop:read", "loop:write", "loop:keep"]);
  for (const p of l.loop) assert.ok(p.x > 0 && p.x < VIEW.w && p.y > 0 && p.y < VIEW.h);
  assert.ok(l.ring.startsWith("M") && l.arrow.startsWith("M"));
});

test("skill names are tidied as typed; the same name in two places is two cards", () => {
  const s = (name: string, origin: HandbookSkill["origin"], project?: string) => ({ name, origin, project });
  assert.equal(tidySkillName("Tidy notes_v2"), "tidy-notes-v2");
  assert.equal(tidySkillName("验收 Brief!"), "brief");
  assert.notEqual(skillKey(s("x", "user")), skillKey(s("x", "project", "pj-a")));
});
