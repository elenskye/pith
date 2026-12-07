/// <reference types="node" />
// 引用编号整段对话连着编（2.0.3）的界面纯函数
import { test } from "node:test";
import assert from "node:assert/strict";
import { citesOf, liveShown } from "./numbers.ts";
import type { ChatCite, ChatLive } from "@/shared/ipc";

const cite = (n: number, text: string): ChatCite => ({ n, kind: "原文", src: "《书》", loc: "", text });

test("这一支的号对着哪一段：同一个号只留第一处", () => {
  const m = citesOf([{ body: { cites: [cite(1, "甲"), cite(2, "乙")] } }, { body: {} }, { body: { cites: [cite(3, "丙"), cite(1, "甲（又引）")] } }]);
  assert.deepEqual([...m.keys()], [1, 2, 3]);
  assert.equal(m.get(1)?.text, "甲");
});

test("接着写进的那条已经在对话里：先存的请来的角色不再画", () => {
  const g = (author: string) => ({ author, body: {} });
  const live: ChatLive = { run: "r", author: "pith", steps: [], text: "", startedAt: "", guests: [g("a"), g("b")], into: 5, guestsSaved: 1 };
  assert.deepEqual(liveShown(live, [{ position: 4 }])?.guests?.map((x) => x.author), ["a", "b"], "对话还没刷新：照旧都画");
  assert.deepEqual(liveShown(live, [{ position: 4 }, { position: 5 }])?.guests?.map((x) => x.author), ["b"]);
  assert.equal(liveShown(null, []), null);
});
