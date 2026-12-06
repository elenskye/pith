/// <reference types="node" />
// 输入框下面的预设显示哪个（2.0.0 第 15 期）
import { test } from "node:test";
import assert from "node:assert/strict";
import { defaultRolePreset, homePick, homePreset, homeRole, presetShown, type HomePreset } from "./preset.ts";

test("in a conversation the effective preset shows; a dot only when this conversation overrides", () => {
  assert.deepEqual(presetShown({ override: null, role: "daily", effective: "daily" }), { value: "daily", overridden: false });
  assert.deepEqual(presetShown({ override: "kimi", role: "daily", effective: "kimi" }), { value: "kimi", overridden: true });
  // 换过的预设删了：后端跟回角色，不出小点
  assert.deepEqual(presetShown({ override: "gone", role: "daily", effective: "daily" }), { value: "daily", overridden: false });
  // 角色的预设改了：没换过的对话跟着变（后端交回的 effective 就是新的）
  assert.deepEqual(presetShown({ override: null, role: "qwen", effective: "qwen" }), { value: "qwen", overridden: false });
});

test("home shows the picked role's preset until it is changed before the first message", () => {
  assert.deepEqual(presetShown({ override: null, role: "terra" }), { value: "terra", overridden: false });
  assert.deepEqual(presetShown({ override: "kimi", role: "terra" }), { value: "kimi", overridden: true });
  assert.deepEqual(presetShown({ override: null, role: undefined }), { value: "", overridden: false });
});

test("picking the role's own preset on home is no override", () => {
  assert.equal(homePick("daily", "daily"), null);
  assert.equal(homePick("kimi", "daily"), "kimi");
  assert.equal(homePick("", "daily"), null);
});

test("a new role starts on Flash Max; without it the field stays empty", () => {
  assert.equal(defaultRolePreset([{ id: "ember", name: "轻快 · Ember" }, { id: "daily", name: "日常 · Flash Max" }]), "daily");
  assert.equal(defaultRolePreset([{ id: "x1", name: "日常 · Flash Max" }]), "x1");
  assert.equal(defaultRolePreset([{ id: "ember", name: "轻快 · Ember" }]), "");
});

test("in a conversation picking the main role's own preset sends null (follow the role)", () => {
  assert.equal(homePick("kimi", "kimi"), null);
  assert.equal(homePick("fable", "kimi"), "fable");
});

test("home: only the owner's own role change clears the override; a failed send keeps it", () => {
  let s: HomePreset = { picked: null, base: "pith", override: null };
  s = homePreset(s, { kind: "role", picked: "companion" });
  s = homePreset(s, { kind: "preset", id: "fable", rolePreset: "kimi" });
  assert.equal(homeRole(s), "companion");
  assert.equal(s.override, "fable");
  // 发送时 Composer 收起 @ 小标签、失败再放回来：不发事件，覆盖还在；同一个角色再报一次也不清
  assert.equal(homePreset(s, { kind: "role", picked: "companion" }), s);
  // 站主换了角色：跟回新角色的预设
  const t = homePreset(s, { kind: "role", picked: "reviewer" });
  assert.equal(t.override, null);
  assert.equal(homeRole(t), "reviewer");
  // 挑回角色自己的 = 没换；小点跟回角色
  assert.equal(homePreset(s, { kind: "preset", id: "kimi", rolePreset: "kimi" }).override, null);
  assert.equal(homePreset(s, { kind: "reset" }).override, null);
});

test("home: switching project changes the default role and drops the override unless a role was @-picked", () => {
  const plain = homePreset({ picked: null, base: "pith", override: "fable" }, { kind: "base", base: "coding" });
  assert.deepEqual(plain, { picked: null, base: "coding", override: null });
  assert.equal(homeRole(plain), "coding");
  const picked = homePreset({ picked: "editor", base: "pith", override: "fable" }, { kind: "base", base: "coding" });
  assert.equal(picked.override, "fable");
  assert.equal(homeRole(picked), "editor");
});
