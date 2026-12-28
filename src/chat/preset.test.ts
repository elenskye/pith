/// <reference types="node" />
// 输入框下面的预设显示哪个（2.0.0 第 15 期）
import { test } from "node:test";
import assert from "node:assert/strict";
import { homePick, presetShown } from "./preset.ts";

test("in a conversation the effective preset shows; a dot only when this conversation overrides", () => {
  assert.deepEqual(presetShown({ override: null, fallback: "daily", effective: "daily" }), { value: "daily", overridden: false });
  assert.deepEqual(presetShown({ override: "fable", fallback: "daily", effective: "fable" }), { value: "fable", overridden: true });
  // 换过的预设删了：后端跟回默认，不出小点
  assert.deepEqual(presetShown({ override: "gone", fallback: "daily", effective: "daily" }), { value: "daily", overridden: false });
  // 默认预设改了：没换过的对话跟着变（后端交回的 effective 就是新的）
  assert.deepEqual(presetShown({ override: null, fallback: "qwen", effective: "qwen" }), { value: "qwen", overridden: false });
});

test("home shows the default preset until it is changed before the first message", () => {
  assert.deepEqual(presetShown({ override: null, fallback: "terra" }), { value: "terra", overridden: false });
  assert.deepEqual(presetShown({ override: "fable", fallback: "terra" }), { value: "fable", overridden: true });
  assert.deepEqual(presetShown({ override: null, fallback: undefined }), { value: "", overridden: false });
});

test("picking the default preset is no override", () => {
  assert.equal(homePick("daily", "daily"), null);
  assert.equal(homePick("fable", "daily"), "fable");
  assert.equal(homePick("", "daily"), null);
});
