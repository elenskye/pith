/// <reference types="node" />
// 回答的轻量 Markdown（1.1.0 第 5 期真实验收里发现：模型常用单个换行把小标题、列表、段落隔开）
import { test } from "node:test";
import assert from "node:assert/strict";
import { paragraphsOf, segments } from "./markdown.ts";

test("a block with a bold heading, a list and a plain line comes apart in order", () => {
  const t = "**1. 核心论证（第一篇第三章开头）**\n- 原话：“As it is…” [1]\n- 中译：“交换能力……” [2]\n白话：市场小就卖不掉。\n## 例子\n1. 搬运工\n2. 钉匠";
  assert.deepEqual(segments(t), [
    { kind: "head", text: "1. 核心论证（第一篇第三章开头）", level: 3 },
    { kind: "list", ordered: false, items: ["原话：“As it is…” [1]", "中译：“交换能力……” [2]"] },
    { kind: "p", lines: ["白话：市场小就卖不掉。"] },
    { kind: "head", text: "例子", level: 2 },
    { kind: "list", ordered: true, items: ["搬运工", "钉匠"] },
  ]);
});

test("plain lines stay one paragraph; bold inside a line is not a heading", () => {
  assert.deepEqual(segments("第一行 **要点** 在中间。\n第二行"), [{ kind: "p", lines: ["第一行 **要点** 在中间。", "第二行"] }]);
  assert.deepEqual(segments("**结论：** 斯密的理由是交换。"), [{ kind: "p", lines: ["**结论：** 斯密的理由是交换。"] }]);
  assert.deepEqual(segments("**结论：**"), [{ kind: "head", text: "结论：", level: 3 }]);
});

test("quoted lines become one quote; blank > lines only separate", () => {
  assert.deepEqual(segments("> “Those ten persons…” [1]\n>\n> “But if they had all wrought separately…” [1]\n斯密接着说。"), [
    { kind: "quote", lines: ["“Those ten persons…” [1]", "“But if they had all wrought separately…” [1]"] },
    { kind: "p", lines: ["斯密接着说。"] },
  ]);
});

test("### headings with or without a space, and --- rules (1.2.0 第 6 期)", () => {
  assert.deepEqual(segments("### 第一部分\n正文\n  ####第二部分 ##\n---\n* * *\n___"), [
    { kind: "head", text: "第一部分", level: 3 },
    { kind: "p", lines: ["正文"] },
    { kind: "head", text: "第二部分", level: 4 },
    { kind: "rule" },
    { kind: "rule" },
    { kind: "rule" },
  ]);
  // 单个 # 不带空格是知识库的名字，不是标题；「- - 」开头的是列表不是分隔线
  assert.deepEqual(segments("#暂存箱 里有两本"), [{ kind: "p", lines: ["#暂存箱 里有两本"] }]);
  assert.deepEqual(segments("- 一\n-- 不是线"), [{ kind: "list", ordered: false, items: ["一"] }, { kind: "p", lines: ["-- 不是线"] }]);
  assert.deepEqual(segments("###"), [{ kind: "p", lines: ["###"] }]);
});

test("a markdown table becomes rows of cells, the divider row marks the header", () => {
  const t = "中国栏有四篇：\n| 页 | 讲什么 | 原话 |\n| --- | :---: | --- |\n| 62 | 华为找新客户 | “The operation…” [24] |\n| 70 | 香港 IPO | “The primary…” [31][32] |\n下面是别处。";
  assert.deepEqual(segments(t), [
    { kind: "p", lines: ["中国栏有四篇："] },
    { kind: "table", head: ["页", "讲什么", "原话"], rows: [["62", "华为找新客户", "“The operation…” [24]"], ["70", "香港 IPO", "“The primary…” [31][32]"]] },
    { kind: "p", lines: ["下面是别处。"] },
  ]);
  // 没有分隔行：都是行；一格的不算表
  assert.deepEqual(segments("| a | b |\n| c | d |"), [{ kind: "table", head: null, rows: [["a", "b"], ["c", "d"]] }]);
  assert.deepEqual(segments("|只有一格|"), [{ kind: "p", lines: ["|只有一格|"] }]);
});

test("fenced code stays raw, blank lines and all; paragraphs don't split inside it", () => {
  const t = "改成这样：\n\n```python\n# 不是标题\n\n- 不是列表\n```\n\n好了。";
  assert.deepEqual(paragraphsOf(t), ["改成这样：", "```python\n# 不是标题\n\n- 不是列表\n```", "好了。"]);
  assert.deepEqual(segments(paragraphsOf(t)[1]), [{ kind: "code", lang: "python", lines: ["# 不是标题", "", "- 不是列表"] }]);
  assert.deepEqual(segments("看：\n```\nx\n"), [{ kind: "p", lines: ["看："] }, { kind: "code", lang: "", lines: ["x", ""] }]);
});
