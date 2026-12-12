/// <reference types="node" />
// 右侧浮出栏的纯函数（2.0.0 第 13 期）
import { test } from "node:test";
import assert from "node:assert/strict";
import type { ChatCite } from "@/shared/ipc";
import { jumpOf, sideMode } from "./side.ts";

const cite = (n: number, x: Partial<ChatCite>): ChatCite => ({ n, kind: "原文", src: "《书》", loc: "", text: `第 ${n} 段`, ...x });

test("a source jumps like the sidenote: reader first, then the kb passage, the web page, the library", () => {
  assert.deepEqual(jumpOf(cite(1, { attachment: 101, pdfPage: 3, passage: 9, material: "m1" })), { kind: "read", attachment: 101, page: 3, passage: 9 });
  assert.deepEqual(jumpOf(cite(1, { file: 4, material: "m1" })), { kind: "file", file: 4, page: undefined, passage: undefined });
  assert.deepEqual(jumpOf(cite(1, { material: "m1", kb: "kb", passage: 9, url: "https://x", item: 2 })), { kind: "kb", kb: "kb", material: "m1", passage: 9 });
  assert.deepEqual(jumpOf(cite(1, { url: "https://x", webPage: 7 })), { kind: "url", url: "https://x" });
  assert.deepEqual(jumpOf(cite(1, { item: 2 })), { kind: "item", item: 2 });
  assert.equal(jumpOf(cite(1, {})), null);
});

test("the panel takes the sidenote column only when it fits and no sidenote is open", () => {
  assert.equal(sideMode(400, false, false), "panel");
  assert.equal(sideMode(300, false, false), "dot");
  assert.equal(sideMode(400, true, false), "dot");
  assert.equal(sideMode(400, false, true), "dot");
});
