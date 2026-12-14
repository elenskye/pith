/// <reference types="node" />
import { test } from "node:test";
import assert from "node:assert/strict";
import { latestOnly, splitRefs } from "./refs.ts";

test("段落编号切出来，别的字原样", () => {
  assert.deepEqual(splitRefs("扣针工场 [P5003]。市场 [P5009, P5010]、高地[P7，P8]"), ["扣针工场 ", [5003], "。市场 ", [5009, 5010], "、高地", [7, 8]]);
  assert.deepEqual(splitRefs("没有编号 [1] [p3] [P]"), ["没有编号 [1] [p3] [P]"]);
});

test("跳段只认最后一次点的：先点的晚回来作废，关掉面板全作废", () => {
  const jumps = latestOnly();
  const p1 = jumps.next();
  const p2 = jumps.next();
  assert.equal(p1(), false);
  assert.equal(p2(), true);
  const p3 = jumps.next();
  jumps.cancel();
  assert.equal(p3(), false);
});
