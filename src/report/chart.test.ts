/// <reference types="node" />
// 报告的图（2.0.0 第 16 期）：四种图都画得出来，颜色只走图表变量（导出时换成色值），点上带数和编号，不画图片
import { test } from "node:test";
import assert from "node:assert/strict";
import type { ReportFigure } from "@/shared/ipc";
import { CHART_CSS, categories, chartSvg, fmt, niceTicks, numOf, refOf, resolvePalette, standaloneSvg, timeOf, wrap } from "./chart.ts";

const line: ReportFigure = {
  id: "b6",
  type: "figure",
  kind: "line",
  title: "16–24 岁失业率",
  unit: "%",
  series: [
    { name: "旧口径", points: [{ x: "2023-01", y: 17.3, ref: "1" }, { x: "2023-06", y: 21.3, ref: "[2]" }] },
    { name: "新口径", points: [{ x: "2023-12", y: 14.9, ref: 3 }, { x: "2024-08", y: 18.8, ref: "C1" }, { x: "2024-12", y: 15.7 }] },
  ],
  note: "2023 年 12 月起不含在校生",
};
const bar: ReportFigure = { id: "b7", type: "figure", kind: "bar", title: "年均", series: [{ name: "中国", points: [{ x: "2022", y: 17.6, ref: "1" }, { x: "2024", y: 16.1, ref: "2" }] }, { name: "日本", points: [{ x: "2022", y: 4.4 }, { x: "2024", y: 4.0, ref: "4" }] }] };
const dot: ReportFigure = { id: "b8", type: "figure", kind: "dot", title: "各口径", unit: "%", series: [{ name: "城镇", points: [{ x: "16–24 岁", y: 15.7, ref: "1" }, { x: "25–29 岁", y: 6.6 }] }, { name: "全国", points: [{ x: "16–24 岁", y: 17 }] }] };
const compare: ReportFigure = {
  id: "b9",
  type: "figure",
  kind: "compare",
  title: "中日口径对照",
  series: [
    { name: "中国", points: [{ x: "年龄段", y: "16–24 岁" }, { x: "在校生", y: "不算（2023 年 12 月起）", ref: "3" }, { x: "2024 年平均", y: 16.1, ref: "C1" }] },
    { name: "日本", points: [{ x: "年龄段", y: "15–24 岁" }, { x: "在校生", y: "在找工作的算", ref: "5" }, { x: "2024 年平均", y: 4.0, ref: "6" }] },
  ],
};

const count = (s: string, re: RegExp) => (s.match(re) ?? []).length;

test("line: one path per series, a dot and a hit target per point, refs on the hits", () => {
  const svg = chartSvg(line);
  assert.match(svg, /^<svg class="ch ch-b6"/);
  assert.equal(count(svg, /<path /g), 2);
  assert.equal(count(svg, /class="ch-hit /g), 5);
  assert.equal(count(svg, /class="ch-tip /g), 5);
  assert.deepEqual([...svg.matchAll(/data-ref="([^"]+)"/g)].map((m) => m[1]), ["1", "2", "3", "C1"]);
  // 小签写数和编号
  assert.match(svg, /2023-06 21\.3% · 2/);
  // 两个系列：有图例
  assert.match(svg, />旧口径</);
  assert.match(svg, />新口径</);
});

test("line breaks at an empty point and spaces dates by time", () => {
  const gap: ReportFigure = { ...line, series: [{ name: "a", points: [{ x: "2023-01", y: 1 }, { x: "2023-02", y: 2 }, { x: "2023-03", y: null }, { x: "2023-04", y: 3 }, { x: "2023-05", y: 4 }] }] };
  assert.equal(count(chartSvg(gap), /<path /g), 2);
  assert.ok(timeOf("2024-01")! - timeOf("2023-12")! === 1);
  assert.deepEqual(categories([{ name: "a", points: [{ x: "2024-01", y: 1 }, { x: "2023-06", y: 2 }] }]), ["2023-06", "2024-01"]);
  assert.deepEqual(categories([{ name: "a", points: [{ x: "乙", y: 1 }, { x: "甲", y: 2 }] }]), ["乙", "甲"]);
});

test("bar: a rect per value growing from zero, ticks start at zero", () => {
  const svg = chartSvg(bar);
  assert.equal(count(svg, /<rect class="m\d+/g), 4);
  assert.match(svg, />0<\/text>/);
});

test("dot: a row per category, a dot per value", () => {
  const svg = chartSvg(dot);
  assert.equal(count(svg, /<circle class="ch-mark/g), 3);
  assert.match(svg, />16–24 岁</);
  assert.match(svg, />25–29 岁</);
});

test("compare: columns are series, rows are x, text and numbers both drawn", () => {
  const svg = chartSvg(compare);
  for (const t of ["中国", "日本", "年龄段", "在校生", "16–24 岁", "15–24 岁", "在找工作的算", "16.1", "4"]) assert.ok(svg.includes(t), t);
  assert.equal(count(svg, /class="ch-hit /g), 6);
});

test("colors only through chart variables with fallbacks; resolved palette inlines values", () => {
  for (const f of [line, bar, dot, compare]) {
    const svg = chartSvg(f);
    assert.ok(!/#[0-9a-f]{3,8}\b/i.test(svg), `${f.kind} has a literal color`);
    assert.ok(!/<image|<foreignObject|href=/i.test(svg), `${f.kind} draws an image`);
    assert.match(svg, /var\(--color-chart-1, var\(--color-accent\)\)/);
    const colors = [...svg.matchAll(/(?:fill|stroke)="var\((--[\w-]+)/g)].map((m) => m[1]);
    for (const c of colors) assert.ok(/^--color-chart-|^--color-text-2$|^--color-surface$/.test(c), `${f.kind}: ${c}`);
  }
  const vars: Record<string, string> = { "--color-accent": "#04a5bb", "--color-second": "#960462", "--color-line": "#e3e3e0", "--color-text-4": "#72706d", "--color-chart-1": "#123456" };
  const pal = resolvePalette((n) => vars[n] ?? "");
  assert.equal(pal.series[0], "#123456");
  assert.equal(pal.series[1], "#960462");
  assert.equal(pal.grid, "#e3e3e0");
  const svg = chartSvg(line, { palette: pal });
  assert.ok(!svg.includes("var("));
  assert.match(svg, /stroke="#123456"/);
});

test("reduced motion stops every animation; animate:false draws without classes", () => {
  assert.match(CHART_CSS, /prefers-reduced-motion: reduce[\s\S]*\.ch-draw \{ animation: none; stroke-dashoffset: 0; \}/);
  const still = chartSvg(line, { animate: false });
  assert.ok(!/ch-draw|ch-pop|ch-grow/.test(still));
});

test("text is escaped; empty figure is a small blank", () => {
  const svg = chartSvg({ ...bar, id: "x", title: "<b>", series: [{ name: "a&b<", points: [{ x: "\"q\"", y: 1 }] }, { name: "c", points: [] }] });
  assert.ok(svg.includes("a&amp;b&lt;"));
  assert.ok(!svg.includes("<b>"));
  const blank = chartSvg({ ...line, series: [] });
  assert.match(blank, /viewBox="0 0 640 40"/);
});

test("helpers: refs, numbers, ticks, wrapping", () => {
  assert.equal(refOf("[3]"), "3");
  assert.equal(refOf(7), "7");
  assert.equal(refOf("W3"), "W3");
  assert.equal(refOf(""), null);
  assert.equal(fmt(12345.678), "12,345.68");
  assert.equal(fmt(-4), "−4");
  // 很小的数不抹成 0：至少三位有效数字
  assert.equal(fmt(1 / 300), "0.00333");
  assert.equal(fmt(-0.0327332242), "−0.0327");
  assert.equal(fmt(61.971831), "61.97");
  assert.equal(fmt(0), "0");
  // 写成字的数和 Rust 核数同一个规矩：百分号、千分位认，别的字不认
  assert.equal(numOf({ x: "a", y: "21.3%" }), 21.3);
  assert.equal(numOf({ x: "a", y: "1,234" }), 1234);
  assert.equal(numOf({ x: "a", y: "−3.2" }), -3.2);
  for (const y of ["16–24 岁", ",12", "12.", "约 3"]) assert.equal(numOf({ x: "a", y }), null, y);
  assert.deepEqual(niceTicks(0, 21.3), [0, 10, 20, 30]);
  assert.deepEqual(niceTicks(14.9, 21.3), [14, 16, 18, 20, 22]);
  const lines = wrap("不算在校生（2023 年 12 月起）", 60, 13);
  assert.ok(lines.length > 1);
  assert.equal(lines.join("").replace(/\s/g, ""), "不算在校生（2023年12月起）");
});

test("导出 Word 用的单张图：带样式、没有悬停小签和动效，宽高读得出", () => {
  const pal = resolvePalette(() => "#123456");
  for (const fig of [line, bar, dot, compare]) {
    const { svg, width, height } = standaloneSvg(fig, pal);
    assert.equal(width, 672, "四边各留 16");
    assert.ok(svg.startsWith(`<svg class="ch ch-${fig.id}"`) && svg.includes(` viewBox="-16 -16 672 ${height}"`), svg.slice(0, 200));
    assert.ok(height > 30, `${fig.kind} 高 ${height}`);
    assert.ok(svg.startsWith("<svg") && svg.endsWith("</svg>") && svg.includes('xmlns="http://www.w3.org/2000/svg"'));
    assert.ok(svg.includes(".ch-tip { opacity: 0;"), "样式在 SVG 里");
    assert.ok(!svg.includes("ch-tips") && !svg.includes('class="ch-tip'), "小签去掉了");
    const body = svg.slice(svg.indexOf("</style>"));
    assert.ok(!body.includes("ch-draw") && !/(fill|stroke)="var\(/.test(body), "没有动效、颜色全是色值");
  }
});
