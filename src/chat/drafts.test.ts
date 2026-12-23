import assert from "node:assert/strict";
import { test } from "node:test";
import { draftOf, giveBack, keepDraft, openBox, type Ask } from "./drafts.ts";

const file = { kind: "file", uid: "f1", title: "甲.pdf" } as Ask["refs"][number];
const ask = (text: string, refs: Ask["refs"] = []): Ask => ({ text, command: null, refs });

test("没发出去时输入框已经关了：字和附件留着，下次打开还在", () => {
  const close = openBox("c1", () => assert.fail("关了的不该再放"));
  keepDraft("c1", ask("为什么", [file]));
  // 发送：输入框立刻清空，接着切走
  keepDraft("c1", ask(""));
  assert.equal(draftOf("c1"), undefined);
  close();
  giveBack("c1", ask("为什么", [file]));
  assert.deepEqual(draftOf("c1"), ask("为什么", [file]));
  assert.equal(draftOf(""), undefined, "别的对话不沾");
});

test("没发出去时开着的是新的一个：放进它里面，等的时候又写的接在后面", () => {
  const seen: Ask[] = [];
  const old = openBox("c2", () => assert.fail("旧的那个已经换掉"));
  openBox("c2", (a) => seen.push(a));
  old();
  keepDraft("c2", ask("后来写的", [file]));
  giveBack("c2", ask("先发的", [file]));
  assert.deepEqual(seen, [ask("先发的\n后来写的", [file])]);
  assert.deepEqual(draftOf("c2"), seen[0]);
});
