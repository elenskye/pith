/// <reference types="node" />
// 输入框下面的预设显示哪个（2.0.0 第 15 期）
import { test } from "node:test";
import assert from "node:assert/strict";
import { homePick, presetShown } from "./preset.ts";

test("in a conversation the effective preset shows; a dot only when this conversation overrides", () => {
  assert.deepEqual(presetShown({ override: null, picky: "daily", effective: "daily" }), { value: "daily", overridden: false });
  assert.deepEqual(presetShown({ override: "kimi", picky: "daily", effective: "kimi" }), { value: "kimi", overridden: true });
  // 换过的预设删了：后端跟回 Picky，不出小点
  assert.deepEqual(presetShown({ override: "gone", picky: "daily", effective: "daily" }), { value: "daily", overridden: false });
  // Picky 的预设改了：没换过的对话跟着变（后端交回的 effective 就是新的）
  assert.deepEqual(presetShown({ override: null, picky: "qwen", effective: "qwen" }), { value: "qwen", overridden: false });
});

test("home shows Picky's preset until it is changed before the first message", () => {
  assert.deepEqual(presetShown({ override: null, picky: "terra" }), { value: "terra", overridden: false });
  assert.deepEqual(presetShown({ override: "kimi", picky: "terra" }), { value: "kimi", overridden: true });
  assert.deepEqual(presetShown({ override: null, picky: undefined }), { value: "", overridden: false });
});

test("picking Picky's own preset is no override", () => {
  assert.equal(homePick("daily", "daily"), null);
  assert.equal(homePick("kimi", "daily"), "kimi");
  assert.equal(homePick("", "daily"), null);
});
