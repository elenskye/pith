/// <reference types="node" />
// 右侧浮出栏、任务卡的纯函数（2.0.0 第 13 期）
import { test } from "node:test";
import assert from "node:assert/strict";
import type { ChatCite, TaskView } from "@/shared/ipc";
import { finishedTasks, groupSources, jumpOf, numberReport, sideMode, taskPoll, TASK_POLL_MS } from "./side.ts";

const task = (uid: string, status: TaskView["status"]): TaskView => ({ uid, kind: "read", title: uid, status, step: "", summary: "", costUsd: 0, startedAt: "", finishedAt: null });
const cite = (n: number, x: Partial<ChatCite>): ChatCite => ({ n, kind: "原文", src: "《书》", loc: "", text: `第 ${n} 段`, ...x });

test("polls while a task runs or the turn is answering, stops otherwise", () => {
  assert.equal(taskPoll(undefined, false), false);
  assert.equal(taskPoll([task("a", "done"), task("b", "stopped")], false), false);
  assert.equal(taskPoll([task("a", "done"), task("b", "running")], false), TASK_POLL_MS);
  assert.equal(taskPoll([], true), TASK_POLL_MS);
});

test("finished are the ones that were running and are not now", () => {
  const now = [task("a", "done"), task("b", "running"), task("c", "failed"), task("d", "done")];
  assert.deepEqual(finishedTasks(["a", "b", "c"], now).map((t) => t.uid), ["a", "c"]);
  assert.deepEqual(finishedTasks([], now), []);
});

test("a source jumps like the sidenote: reader first, then the kb passage, the web page, the library", () => {
  assert.deepEqual(jumpOf(cite(1, { attachment: 101, pdfPage: 3, passage: 9, material: "m1" })), { kind: "read", attachment: 101, page: 3, passage: 9 });
  assert.deepEqual(jumpOf(cite(1, { file: 4, material: "m1" })), { kind: "file", file: 4, page: undefined, passage: undefined });
  assert.deepEqual(jumpOf(cite(1, { material: "m1", kb: "kb", passage: 9, url: "https://x", item: 2 })), { kind: "kb", kb: "kb", material: "m1", passage: 9 });
  assert.deepEqual(jumpOf(cite(1, { url: "https://x", webPage: 7 })), { kind: "url", url: "https://x" });
  assert.deepEqual(jumpOf(cite(1, { item: 2 })), { kind: "item", item: 2 });
  assert.equal(jumpOf(cite(1, {})), null);
});

test("report handles become sidenote numbers; unknown ones drop, plain [n] stays", () => {
  const cs = [cite(1, { passage: 5009 }), cite(2, { passage: 5010 }), cite(3, { webPage: 701 }), cite(4, { passage: 5011 })];
  assert.equal(numberReport("分工受市场限制 [P5009]。", cs), "分工受市场限制 [1]。");
  assert.equal(numberReport("两段【P5009，P5010】和网页[W701]", cs), "两段[1][2]和网页[3]");
  assert.equal(numberReport("一段范围 [P5009–5011]", cs), "一段范围 [1][2][4]");
  assert.equal(numberReport("没有的 [P1] 去掉", cs), "没有的 去掉");
  assert.equal(numberReport("已经是 [2] 的不动", cs), "已经是 [2] 的不动");
});

test("sources group by name in first-seen order, the same passage once", () => {
  const a = cite(1, { src: "《国富论》", passage: 1 });
  const b = cite(2, { src: "统计公报", webPage: 7 });
  const c = cite(3, { src: "《国富论》", passage: 2 });
  const g = groupSources([a, b, c, { ...a, n: 9 }]);
  assert.deepEqual(g.map((x) => [x.source, x.cites.map((y) => y.n)]), [["《国富论》", [1, 3]], ["统计公报", [2]]]);
});

test("the panel takes the sidenote column only when it fits and no sidenote is open", () => {
  assert.equal(sideMode(400, false, false), "panel");
  assert.equal(sideMode(300, false, false), "dot");
  assert.equal(sideMode(400, true, false), "dot");
  assert.equal(sideMode(400, false, true), "dot");
});
