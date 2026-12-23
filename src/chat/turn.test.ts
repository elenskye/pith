/// <reference types="node" />
import { test } from "node:test";
import assert from "node:assert/strict";
import { oneAtATime } from "./turn.ts";

test("a second switch waits for the first to come back, and a failure lets go", async () => {
  const seen: boolean[] = [];
  const turn = oneAtATime((on) => seen.push(on));
  // 库停在最后一个做了的，画面停在最后一个回来的
  let stored = 2;
  let shown = 2;
  let back = () => {};
  const to = (n: number, wait?: Promise<void>) => turn(async () => {
    stored = n;
    await wait;
    shown = n;
  });
  const slow = to(1, new Promise((done) => (back = done)));
  await to(3);
  back();
  await slow;
  assert.deepEqual([stored, shown], [1, 1]);
  await assert.rejects(turn(() => Promise.reject(new Error("没换成"))));
  await to(3);
  assert.deepEqual([stored, shown], [3, 3]);
  assert.deepEqual(seen, [true, false, true, false, true, false]);
});
