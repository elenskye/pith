import assert from "node:assert/strict";
import test from "node:test";
import { fileDrag, mergeAttachments, refAlive } from "./attachments.ts";

test("拖放文件保留旧引用，按路径去重", () => {
  const previous = [{ kind: "chat" as const, uid: "c1", title: "以前的对话" }];
  const file = { path: "/tmp/note.txt", title: "note.txt", image: false };
  const result = mergeAttachments(previous, [file, file]);
  assert.deepEqual(result.refs, [...previous, { kind: "file", uid: file.path, title: file.title, path: file.path }]);
  assert.equal(result.error, undefined);
});

test("每句只能附十份文件，其中图片八张", () => {
  const photos = Array.from({ length: 10 }, (_, i) => ({ path: `/tmp/${i}.png`, title: `${i}.png`, image: true }));
  const docs = Array.from({ length: 3 }, (_, i) => ({ path: `/tmp/${i}.txt`, title: `${i}.txt`, image: false }));
  const first = mergeAttachments([], photos);
  assert.equal(first.refs.length, 8);
  assert.equal(first.error, "一句最多附 8 张图片。");
  const last = mergeAttachments(first.refs, docs);
  assert.equal(last.refs.length, 10);
  assert.equal(last.error, "一句最多附 10 个文件。");
});

test("只拦系统文件拖放；缺失的附件标签不可打开", () => {
  assert.equal(fileDrag(["text/plain"]), false);
  assert.equal(fileDrag(["Files", "text/plain"]), true);
  const file = { kind: "file" as const, uid: "ATT-1", title: "a.txt", path: "/tmp/a.txt" };
  assert.equal(refAlive(file, undefined, [file.path], [false]), false);
  assert.equal(refAlive(file, undefined, [file.path], [true]), true);
});
