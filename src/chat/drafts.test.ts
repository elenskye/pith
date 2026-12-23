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

test("两份合起来发不出去：后写的附件和技能留着，先发的放不下的交回名字", () => {
  const pdf = (n: number) => ({ kind: "file", uid: `/${n}.pdf`, title: `${n}.pdf`, path: `/${n}.pdf` }) as Ask["refs"][number];
  const ten = Array.from({ length: 10 }, (_, i) => pdf(i));
  keepDraft("c3", { text: "后写的", command: "pith-lab", refs: [pdf(99)] });
  const left = giveBack("c3", { text: "先发的", command: "pith-maps", refs: ten });
  const back = draftOf("c3")!;
  assert.equal(back.text, "先发的\n后写的");
  assert.equal(back.command, "pith-lab");
  assert.deepEqual(back.refs, [pdf(99), ...ten.slice(0, 9)]);
  assert.deepEqual(left, ["/pith-maps", "9.pdf"]);
  assert.deepEqual(giveBack("c4", { text: "", command: "pith-lab", refs: ten }), [], "没有后写的，原样放回");
  assert.equal(draftOf("c4")!.refs.length, 10);
});
