/// <reference types="node" />
import { test } from "node:test";
import assert from "node:assert/strict";
import { QueryClient } from "@tanstack/react-query";
import { isTurning, sendHome, sendIn, settle, turn, watchTurning } from "./turn.ts";

test("a second switch waits for the first, even after leaving the chat and coming back", async () => {
  // 库停在最后一个做了的，画面停在最后一个回来的
  let stored = 2;
  let shown = 2;
  let back = () => {};
  const to = (uid: string, n: number, wait?: Promise<void>) => turn(uid, async () => {
    stored = n;
    await wait;
    shown = n;
  });
  const seen: boolean[] = [];
  const leave = watchTurning(() => seen.push(isTurning("a")));
  const slow = to("a", 1, new Promise((done) => (back = done)));
  leave();
  // 回来重新看
  const off = watchTurning(() => seen.push(isTurning("a")));
  assert.equal(isTurning("a"), true);
  await to("a", 3);
  assert.deepEqual([stored, shown], [1, 2]);
  // 别的对话不受影响
  assert.equal(isTurning("b"), false);
  back();
  await slow;
  assert.deepEqual([stored, shown], [1, 1]);
  await assert.rejects(turn("a", () => Promise.reject(new Error("没换成"))));
  await to("a", 3);
  assert.deepEqual([stored, shown], [3, 3]);
  off();
  assert.deepEqual(seen, [true, false, true, false, true, false]);
});

test("a read that started before the switch never covers it", async () => {
  const qc = new QueryClient();
  const queryKey = ["chat", "a"];
  qc.setQueryData(queryKey, "旧");
  let back = (_: string) => {};
  const read = qc.fetchQuery({ queryKey, queryFn: () => new Promise<string>((done) => (back = done)) }).catch(() => {});
  await settle(qc, "a", "新");
  back("旧");
  await read;
  assert.equal(qc.getQueryData(queryKey), "新");
  qc.clear();
});

test("switching versions while a message is on its way does nothing, and the message lands", async () => {
  const qc = new QueryClient();
  const queryKey = ["chat", "a"];
  qc.setQueryData(queryKey, "旧");
  let back = (_: string) => {};
  const sent = sendIn(qc, "a", () => new Promise<string>((done) => (back = done)));
  // 切走再回来，点了换版本
  let switched = false;
  assert.equal(await turn("a", async () => void (switched = true)), false);
  assert.equal(switched, false);
  back("发了");
  assert.equal(await sent, true);
  assert.equal(qc.getQueryData(queryKey), "发了");
  qc.clear();
});

test("a message sent while a switch is on its way is not sent and says so", async () => {
  const qc = new QueryClient();
  let back = () => {};
  const slow = turn("a", () => new Promise<void>((done) => (back = done)));
  let calls = 0;
  assert.equal(await sendIn(qc, "a", async () => ++calls), false);
  assert.equal(calls, 0);
  back();
  assert.equal(await slow, true);
  assert.equal(await sendIn(qc, "a", async () => ++calls), true);
  await assert.rejects(sendIn(qc, "a", () => Promise.reject(new Error("没发成"))));
  assert.equal(isTurning("a"), false);
  qc.clear();
});

test("the first message opens its chat only while home is still showing", async () => {
  const qc = new QueryClient();
  const opened: string[] = [];
  let home = true;
  let back = (_: { uid: string }) => {};
  let calls = 0;
  const send = () => sendHome(qc, () => new Promise<{ uid: string }>((done) => (calls++, (back = done))), () => home, (uid) => opened.push(uid));
  const first = send();
  // 切到别的对话再切回来，又点了发送：前一句还在路上，不另起一段
  assert.equal(isTurning(""), true);
  assert.equal(await send(), false);
  assert.equal(calls, 1);
  home = false;
  back({ uid: "a" });
  assert.equal(await first, true);
  assert.deepEqual(opened, []);
  assert.deepEqual(qc.getQueryData(["chat", "a"]), { uid: "a" });
  home = true;
  const second = send();
  back({ uid: "b" });
  assert.equal(await second, true);
  assert.deepEqual(opened, ["b"]);
  qc.clear();
});
