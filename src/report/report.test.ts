/// <reference types="node" />
// 报告页、报告卡、导出的纯函数（2.0.0 第 16 期）
import { test } from "node:test";
import assert from "node:assert/strict";
import type { ReportBlock, ReportSource, ReportView } from "@/shared/ipc";
import { blockMarkdown, firstSentences, sortSources, sourceWhy, stripRefs, webUrl } from "./text.ts";
import { inlineHtml, markdownHtml, reportHtml, resolvePage } from "./exportHtml.ts";
import { refOf, resolvePalette } from "./chart.ts";

/** 一段字里的旁注号（[3]、[3][5]） */
function numsIn(text: string): number[] {
  return [...text.matchAll(/\[(\d+)\]/g)].map((m) => Number(m[1]));
}

/** 一块里有哪些旁注号：字里的 [n]、引文的 ref、图上的点 */
function blockRefs(b: ReportBlock): number[] {
  const out = new Set<number>();
  const add = (t: string) => numsIn(t).forEach((n) => out.add(n));
  switch (b.type) {
    case "heading":
    case "para":
      add(b.text);
      break;
    case "quote": {
      add(b.text);
      const r = refOf(b.ref);
      if (r && /^\d+$/.test(r)) out.add(Number(r));
      break;
    }
    case "list":
      b.items.forEach(add);
      break;
    case "table":
      [...b.head, ...b.rows.flat()].forEach(add);
      break;
    case "figure":
      for (const s of b.series) for (const p of s.points) {
        const r = refOf(p.ref);
        if (r && /^\d+$/.test(r)) out.add(Number(r));
      }
      break;
  }
  return [...out];
}

test("card text: refs stripped, first two sentences, decimals not split", () => {
  const short = "现在的 16–24 岁失业率不含在校生[W3]，和 2023 年 6 月以前的 21.3% 不能直接比[P2][C1]。口径改过两次[W4, W5]。日本的定义宽得多。";
  assert.equal(stripRefs(short), "现在的 16–24 岁失业率不含在校生，和 2023 年 6 月以前的 21.3% 不能直接比。口径改过两次。日本的定义宽得多。");
  assert.equal(firstSentences(stripRefs(short), 2), "现在的 16–24 岁失业率不含在校生，和 2023 年 6 月以前的 21.3% 不能直接比。口径改过两次。");
  assert.equal(stripRefs("见【3】和 [12]。"), "见和。");
  assert.equal(firstSentences("It rose to 21.3% in June. Then it stopped. Later more.", 2), "It rose to 21.3% in June. Then it stopped.");
  assert.equal(firstSentences("没有句号的一句", 2), "没有句号的一句");
});

test("block refs: text, quote ref, table cells, figure points", () => {
  const blocks: ReportBlock[] = [
    { id: "b1", type: "para", text: "改过两次[1][3]。" },
    { id: "b2", type: "quote", text: "原话", ref: "4" },
    { id: "b3", type: "table", head: ["年份", "值"], rows: [["2023", "21.3% [5]"]] },
    { id: "b4", type: "figure", kind: "line", title: "t", series: [{ name: "a", points: [{ x: "2023", y: 1, ref: "[6]" }, { x: "2024", y: 2, ref: "C1" }] }] },
    { id: "b5", type: "list", items: ["一[7]", "二"] },
  ];
  assert.deepEqual(blocks.map(blockRefs), [[1, 3], [4], [5], [6], [7]]);
});

test("blocks as Markdown: heading, quote with its ref, list, table", () => {
  assert.equal(blockMarkdown({ id: "b1", type: "heading", text: "口径" }), "## 口径");
  assert.equal(blockMarkdown({ id: "b2", type: "quote", text: "不含在校生", ref: "3" }), "> 不含在校生 [3]");
  assert.equal(blockMarkdown({ id: "b2", type: "quote", text: "不含在校生 [3]", ref: "3" }), "> 不含在校生 [3]");
  // report_get 的样子：ref 是 [n]，没有的是空字
  assert.equal(blockMarkdown({ id: "b2", type: "quote", text: "不含在校生", ref: "[3]" }), "> 不含在校生 [3]");
  assert.equal(blockMarkdown({ id: "b2", type: "quote", text: "不含在校生", ref: "" }), "> 不含在校生");
  assert.equal(blockMarkdown({ id: "b3", type: "list", items: ["一", "二"] }), "- 一\n- 二");
  assert.equal(blockMarkdown({ id: "b4", type: "table", head: ["a", "b|c"], rows: [["1", "2"]] }), "| a | b／c |\n| --- | --- |\n| 1 | 2 |");
});

test("sources sorted by tier, then by number", () => {
  const s = (ref: string, tier: ReportSource["tier"], n: number | null): ReportSource => ({ ref, n, title: ref, producer: "x", tier, reason: "" });
  assert.deepEqual(sortSources([s("a", "low", 1), s("b", "high", 4), s("c", "medium", 2), s("d", "high", 3), s("e", "high", null)]).map((x) => x.ref), ["d", "b", "e", "c", "a"]);
});

test("source line: label then reason, no repeat", () => {
  assert.equal(sourceWhy({ label: "国际组织", reason: "按站主的名单" }), "国际组织 · 按站主的名单");
  assert.equal(sourceWhy({ label: "国际组织", reason: "国际组织 · 按站主的名单" }), "国际组织 · 按站主的名单");
  assert.equal(sourceWhy({ label: "国际组织", reason: "" }), "国际组织");
  assert.equal(sourceWhy({ reason: "原始发布" }), "原始发布");
});

test("export: inline Markdown, refs link to notes, figures drawn with resolved colors", () => {
  assert.equal(inlineHtml("**粗** 和 [2] 和 <x>"), "<strong>粗</strong> 和 <sup class=\"ref\"><a href=\"#n2\">2</a></sup> 和 &lt;x&gt;");
  assert.match(markdownHtml("| a | b |\n| --- | --- |\n| 1 | 2 |"), /<table><thead><tr><th>a<\/th>/);
  const view: ReportView = {
    uid: "r1",
    title: "青年失业率怎么算",
    conversation: "c1",
    versions: [{ version: 1, createdAt: "2026-12-05T08:00:00Z" }, { version: 2, createdAt: "2026-12-05T09:00:00Z" }],
    version: 2,
    doc: {
      title: "青年失业率怎么算",
      short: "不含在校生[1]。",
      blocks: [
        { id: "b1", type: "heading", text: "口径改过两次" },
        { id: "b2", type: "figure", kind: "line", title: "16–24 岁", unit: "%", series: [{ name: "中国", points: [{ x: "2023-06", y: 21.3, ref: "1" }, { x: "2023-12", y: 14.9, ref: "2" }] }], note: "不含在校生" },
      ],
      sources: [],
      gaps: "没查到各省的数。",
    },
    cites: [{ n: 2, kind: "calc", src: "计算", loc: "C1", text: "14.9 − 21.3 = −6.4" }, { n: 1, kind: "网页", src: "统计公报", loc: "第 3 段", text: "原话", url: "https://example.gov/a" }],
    sources: [
      { n: 1, title: "统计公报", url: "https://example.gov/a", producer: "cn_gov_stats", label: "中国政府官方统计", tier: "low", tierLabel: "低", reason: "按站主的名单默认降一级" },
      { n: null, title: "没链接的书", url: "", producer: "academic", label: "学术研究", tier: "high", tierLabel: "高", reason: "" },
      { n: null, title: "怪链接", url: "javascript:alert(1)", producer: "unknown", label: "不明", tier: "low", tierLabel: "低", reason: "" },
    ],
  };
  const vars: Record<string, string> = { "--color-accent": "#04a5bb", "--color-page": "#1d1c1a", "--color-line": "#36342f" };
  const html = reportHtml(view, resolvePalette((n) => vars[n] ?? ""), resolvePage((n) => vars[n] ?? ""));
  assert.match(html, /^<!DOCTYPE html>/);
  assert.match(html, /<title>青年失业率怎么算<\/title>/);
  assert.match(html, /第 2 版 · 2026-12-05/);
  assert.match(html, /<h2>口径改过两次<\/h2>/);
  assert.match(html, /<svg class="ch ch-b2"/);
  // 导出的图不放动效：打印、截图时线和点都在
  assert.ok(!/ch-draw|ch-pop|ch-grow/.test(html.match(/<svg[\s\S]*?<\/svg>/)![0]));
  assert.ok(!/var\(--/.test(html.replace(/<style>[\s\S]*?<\/style>/g, "")), "chart colors resolved");
  assert.match(html, /background: #1d1c1a/);
  assert.match(html, /<p class="lbl">没查到<\/p>/);
  assert.match(html, /id="n1"[\s\S]*id="n2"/);
  assert.match(html, /<span class="k">计算<\/span>/);
  assert.match(html, /中国政府官方统计 · 按站主的名单默认降一级/);
  assert.match(html, /没链接的书<\/span>/);
  assert.ok(!/<script/i.test(html));
  // 只给 http、https 出链接
  assert.match(html, /<a href="https:\/\/example.gov\/a">统计公报<\/a>/);
  assert.ok(!/javascript:/.test(html) && /怪链接<\/span>/.test(html));
});

test("only http and https urls become links", () => {
  assert.equal(webUrl(" https://a.org/x "), "https://a.org/x");
  assert.equal(webUrl("HTTP://a.org"), "HTTP://a.org");
  for (const u of ["javascript:alert(1)", "file:///etc/passwd", "data:text/html,x", "", null, undefined, "https://a.org/x y"]) assert.equal(webUrl(u), null, String(u));
});
