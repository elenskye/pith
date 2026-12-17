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
  // 单个 # 不带空格是普通文本，不是标题；「- - 」开头的是列表不是分隔线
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

test("a fence may carry an info string with spaces or Chinese; the same rule as Rust's paragraphs (2.0.0 审核)", () => {
  const t = "看：\n\n```jsx demo one\nconst a = 1;\n\nconst b = 2;\n```\n\n后面的字。";
  assert.deepEqual(paragraphsOf(t), ["看：", "```jsx demo one\nconst a = 1;\n\nconst b = 2;\n```", "后面的字。"]);
  assert.deepEqual(segments(paragraphsOf(t)[1]), [{ kind: "code", lang: "jsx", lines: ["const a = 1;", "", "const b = 2;"] }]);
  assert.deepEqual(segments("```示例\n# x\n```\n后面"), [{ kind: "code", lang: "示例", lines: ["# x"] }, { kind: "p", lines: ["后面"] }]);
  // 说明里有别的符号（=、引号）不算围栏，两边都当普通的一行
  assert.deepEqual(paragraphsOf("```jsx title=\"a\"\n\nx"), ["```jsx title=\"a\"", "x"]);
  // 拆段和画的时候对「到哪收尾」看法一样：同一种围栏的下一行（带不带说明）就收
  const nested = "```md\n```python\n\n剩下的";
  assert.deepEqual(paragraphsOf(nested), ["```md\n```python", "剩下的"]);
  assert.deepEqual(segments(paragraphsOf(nested)[0]), [{ kind: "code", lang: "md", lines: [] }]);
});

test("reference marks hug the text: wrapping brackets and stray spaces are not drawn", async () => {
  const { tidyRefs, plainRefs } = await import("./markdown.ts");
  // 模型爱把编号再套一层括号：上标外面的括号不画，里面的顿号、空格也去掉
  assert.equal(tidyRefs("在一家重要的银行工作（[2]），后来试用（[3]、[4]）。"), "在一家重要的银行工作[2]，后来试用[3][4]。");
  assert.equal(tidyRefs("see the page ([5]) and ( [6], [7] )."), "see the page[5] and[6][7].");
  // 括号里还有别的字：括号留着
  assert.equal(tidyRefs("（见 [2]）"), "（见[2]）");
  // 前面的空格不画；后面紧跟汉字的空格也不画，跟着英文的留着
  assert.equal(tidyRefs("需要再查一次 [2] 原文。"), "需要再查一次[2]原文。");
  assert.equal(tidyRefs("as Smith says [1] in the book"), "as Smith says[1] in the book");
  // 行内代码、模型自己写的方括号数字（存的时候加了反斜杠）不动
  assert.equal(tidyRefs("`a ([1])` 和 （\\[2]） 和 第 3 段的 \\[1] 来源"), "`a ([1])` 和 （\\[2]） 和 第 3 段的 \\[1] 来源");
  assert.equal(plainRefs("即番茄\\[2]」和 \\[12]"), "即番茄[2]」和 [12]");
});
