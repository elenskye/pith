/// <reference types="node" />
import { test } from "node:test";
import assert from "node:assert/strict";
import { QueryClient } from "@tanstack/react-query";
import { isTurning, settle, turn, watchTurning } from "./turn.ts";

test("a second switch waits for the first, even after leaving the chat and coming back", async () => {
  // 库停在最后一个做了的，画面停在最后一个回来的
  let stored = 2;
  let shown = 2;
  let back = () => {};
  const to = (uid: string, n: number, wait?: Promise<void>) => turn(uid, async () => {
    stored = n;
    await wait;
    shown = n;
  });
  const seen: boolean[] = [];
  const leave = watchTurning(() => seen.push(isTurning("a")));
  const slow = to("a", 1, new Promise((done) => (back = done)));
  leave();
  // 回来重新看
  const off = watchTurning(() => seen.push(isTurning("a")));
  assert.equal(isTurning("a"), true);
  await to("a", 3);
  assert.deepEqual([stored, shown], [1, 2]);
  // 别的对话不受影响
  assert.equal(isTurning("b"), false);
  back();
  await slow;
  assert.deepEqual([stored, shown], [1, 1]);
  await assert.rejects(turn("a", () => Promise.reject(new Error("没换成"))));
  await to("a", 3);
  assert.deepEqual([stored, shown], [3, 3]);
  off();
  assert.deepEqual(seen, [true, false, true, false, true, false]);
});

test("a read that started before the switch never covers it", async () => {
  const qc = new QueryClient();
  const queryKey = ["chat", "a"];
  qc.setQueryData(queryKey, "旧");
  let back = (_: string) => {};
  const read = qc.fetchQuery({ queryKey, queryFn: () => new Promise<string>((done) => (back = done)) }).catch(() => {});
  await settle(qc, "a", "新");
  back("旧");
  await read;
  assert.equal(qc.getQueryData(queryKey), "新");
  qc.clear();
});
