/// <reference types="node" />
import { test } from "node:test";
import assert from "node:assert/strict";
import { splitRefs } from "./refs.ts";

test("段落编号切出来，别的字原样", () => {
  assert.deepEqual(splitRefs("扣针工场 [P5003]。市场 [P5009, P5010]、高地[P7，P8]"), ["扣针工场 ", [5003], "。市场 ", [5009, 5010], "、高地", [7, 8]]);
  assert.deepEqual(splitRefs("没有编号 [1] [p3] [P]"), ["没有编号 [1] [p3] [P]"]);
});
