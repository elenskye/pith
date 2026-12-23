/// <reference types="node" />
import { test } from "node:test";
import assert from "node:assert/strict";
import { coalesce } from "./coalesce.ts";

test("跑着时来的几次合成一次，不同时跑", async () => {
  let now = 0;
  let most = 0;
  let runs = 0;
  const run = coalesce(async () => {
    runs++;
    most = Math.max(most, ++now);
    await new Promise((done) => setTimeout(done, 5));
    now--;
  });
  const first = run();
  void run();
  void run();
  await first;
  assert.deepEqual([runs, most], [2, 1]);
  await run();
  assert.equal(runs, 3);
});

test("出错以后还能再跑", async () => {
  let fail = true;
  const run = coalesce(async () => { if (fail) throw new Error("x"); });
  await assert.rejects(run());
  fail = false;
  await run();
});
