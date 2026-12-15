import assert from "node:assert/strict";
import test from "node:test";
import { latestOnly } from "../source/refs.ts";
import { openMapTitle } from "./openMap.ts";

test("连点导图标题只打开最后一张，迟到的请求不写上次打开", async () => {
  const clicks = latestOnly();
  const opened: string[] = [];
  const rememberAndOpen = (name: string) => { opened.push(name); };
  const openFile = async (key: string) => { assert.fail(key); };
  const first = openMapTitle("Maps/甲", clicks.next(), async () => {
    await Promise.resolve();
    return [{ name: "甲" }];
  }, rememberAndOpen, openFile);
  const second = openMapTitle("Maps/乙", clicks.next(), async () => [{ name: "乙" }], rememberAndOpen, openFile);
  await Promise.all([second, first]);
  assert.deepEqual(opened, ["乙"]);
});

test("离开脉页后导图请求作废，顶层文件仍可从新请求打开", async () => {
  const clicks = latestOnly();
  const openMap = (name: string) => { assert.fail(name); };
  const files: string[] = [];
  const openFile = async (key: string) => { files.push(key); };
  const pending = openMapTitle("Maps/甲", clicks.next(), async () => [{ name: "甲" }], openMap, openFile);
  clicks.cancel();
  await pending;
  const oldFile = openMapTitle("Maps/旧.json", clicks.next(), async () => [], openMap, openFile);
  clicks.cancel();
  await oldFile;
  assert.deepEqual(files, []);
  await openMapTitle("Maps/新.json", clicks.next(), async () => [], openMap, openFile);
  assert.deepEqual(files, ["Maps/新.json"]);
});
