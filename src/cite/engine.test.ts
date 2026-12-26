/// <reference types="node" />
import { test } from "node:test";
import assert from "node:assert/strict";
import { bilingualLayouts, collapseNumbers, render, renderHtml } from "./engine.ts";
import { htmlToRuns } from "./runs.ts";
import { runsSignature, runsToText } from "./runs.test-helpers.ts";
import { STYLES } from "./styles.ts";
import { library, locales, styleSource, styleXml } from "./testing.ts";

const CITES = [
  { id: "c1", items: [{ id: "rl-item-0001" }] },
  { id: "c2", items: [{ id: "rl-item-0003", locator: "17" }, { id: "rl-item-0002" }] },
  { id: "c3", items: [{ id: "rl-item-0005" }, { id: "rl-item-0006" }] },
  { id: "c4", items: [{ id: "rl-item-0004" }, { id: "rl-item-0007" }] },
];

const run = (style: string) => renderHtml({ styleXml: styleXml(style), locales: locales(), items: library(), citations: CITES });
const text = (html: string | undefined) => runsToText(htmlToRuns(html ?? ""));

test("APA 7：作者-年份、同作者同年消歧、et al.、页码", () => {
  const r = run("apa");
  assert.equal(text(r.citations.get("c1")), "(Lindqvist & Okafor, 2021)");
  assert.equal(text(r.citations.get("c2")), "(Halvorsen, 2018; 王 & 李, 2020, p. 17)");
  assert.equal(text(r.citations.get("c3")), "(Lindqvist, 2021a, 2021b)");
  assert.equal(text(r.citations.get("c4")), "(Moreau et al., 2023; 张, 2019)");
  const bib = r.bibliography!;
  assert.equal(bib.entries.length, 7);
  assert.equal(bib.hangingIndent, true);
  const first = htmlToRuns(bib.entries[0]);
  assert.equal(runsToText(first), "Halvorsen, I. (2018). The architecture of evidence. Northbridge University Press.");
  assert.deepEqual(first[1], { text: "The architecture of evidence", italic: true });
});

test("GB/T 7714-2015 顺序编码：按首次出现编号、上标、英文 4 位作者用「et al.」", () => {
  const r = run("gbt7714-2015-numeric");
  assert.deepEqual(
    CITES.map((c) => runsSignature(htmlToRuns(r.citations.get(c.id) ?? ""))),
    ["^{[1]}", "^{[2,3]}", "^{[4,5]}", "^{[6,7]}"],
  );
  const bib = r.bibliography!;
  assert.deepEqual(bib.itemIds, ["rl-item-0001", "rl-item-0003", "rl-item-0002", "rl-item-0005", "rl-item-0006", "rl-item-0004", "rl-item-0007"]);
  const texts = bib.entries.map((e) => runsToText(htmlToRuns(e)));
  assert.equal(texts[1], "[2]\t王晓明, 李华. 合成数据中的政治效能感测量[J]. 社会科学方法, 2020, 8(2): 15-29.");
  assert.match(texts[6], /^\[7\]\tMOREAU C, SATO K, ABEBE H, et al\. /);
  assert.equal(bib.secondFieldAlign, "flush");
});

test("GB/T 7714：「等」和「et al.」按文献的语言分", () => {
  const ad = run("gbt7714-2015-author-date");
  assert.equal(text(ad.citations.get("c1")), "(Lindqvist et al., 2021)");
  assert.equal(text(ad.citations.get("c2")), "(王等, 2020; Halvorsen, 2018)");
  assert.equal(text(ad.citations.get("c4")), "(张, 2019; Moreau et al., 2023)");
  assert.match(text(ad.bibliography!.entries[6]), /^MOREAU C, SATO K, ABEBE H, et al\., 2023\. /);
  assert.match(text(run("gbt7714-2025-numeric").bibliography!.entries[6]), /Abebe H，et al\. /);
  // 文献没写语言：照样式的默认语言
  const items = library();
  delete items["rl-item-0007"].language;
  const plain = renderHtml({ styleXml: styleXml("gbt7714-2015-numeric"), locales: locales(), items, citations: CITES });
  assert.match(text(plain.bibliography!.entries[6]), /ABEBE H, 等\. /);
  // 不是中文的样式、自己带了分语言布局的样式不动
  const apa = styleXml("apa");
  assert.equal(bilingualLayouts(apa), apa);
  const own = bilingualLayouts(styleXml("gbt7714-2015-numeric"));
  assert.equal(bilingualLayouts(own), own);
  assert.equal(own.match(/<layout\b/g)?.length, 3, "正文引文只出编号，不补；书目补一份");
});

test("GB/T 7714：编号经宏出、标了 numeric、自闭合布局、单引号，补布局都不坏", () => {
  // 把正文的编号挪进宏里（用户导入的样式常这样写）：两条一组还是「[1,2]」
  const viaMacro = styleXml("gbt7714-2015-numeric")
    .replace(/<citation\b/, '<macro name="num"><text variable="citation-number"/></macro><macro name="num2"><text macro="num"/></macro><citation')
    .replace(/(<citation\b[\s\S]*?)<text variable="citation-number"\/>/, '$1<text macro="num2"/>')
    .replace(/<category citation-format="numeric"\/>/, "");
  assert.ok(viaMacro.includes('<text macro="num2"/>'));
  const pair = [{ id: "c1", items: [{ id: "rl-item-0001" }, { id: "rl-item-0003" }] }];
  const out = renderHtml({ styleXml: viaMacro, locales: locales(), items: library(), citations: pair });
  assert.equal(text(out.citations.get("c1")), "[1,2]");
  const mini = (cite: string) => `<style default-locale='zh-CN'><info><category citation-format="author-date"/></info>${cite}<bibliography><layout><text variable="title"/></layout></bibliography></style>`;
  assert.equal(
    bilingualLayouts(mini("<citation><layout/></citation>")),
    mini("<citation><layout/></citation>").replace("<bibliography><layout>", '<bibliography><layout locale="en"><text variable="title"/></layout><layout>'),
  );
  const own = mini('<citation><layout locale = "en"><text variable="title"/></layout><layout><text variable="title"/></layout></citation>');
  assert.equal(bilingualLayouts(own), own);
  const numeric = mini("<citation><layout><text macro=\"x\"/></layout></citation>").replace("author-date", "numeric");
  assert.equal((bilingualLayouts(numeric).match(/<layout/g) ?? []).length, 3);
});

test("同一份数据切换样式，输出随样式改变", () => {
  const apa = run("apa");
  const gbt25 = run("gbt7714-2025-numeric");
  const chicago = run("chicago-author-date");
  assert.notEqual(text(apa.citations.get("c1")), text(gbt25.citations.get("c1")));
  assert.equal(text(chicago.citations.get("c1")), "(Lindqvist and Okafor 2021)");
});

test("交给 Rust 的结果：片段与书目参数（字段名与 Rust 的 Rendered 一致）", () => {
  const out = render({ style: "gbt7714-2015-numeric", items: library(), citations: CITES }, styleSource("gbt7714-2015-numeric"), locales());
  assert.deepEqual(out.citations.c1, [{ text: "[1]", sup: true }]);
  assert.deepEqual(out.citations.c2, [{ text: "[2]17,[3]", sup: true }], "有页码的那条页码在方括号外");
  assert.equal(out.bibliography?.entries.length, 7);
  assert.equal(out.bibliography?.secondFieldAlign, "flush");
  assert.equal(typeof out.bibliography?.maxOffset, "number");
  assert.equal(out.bibliography?.hangingIndent, false);
});

test("没有引文时书目为空", () => {
  const r = renderHtml({ styleXml: styleXml("apa"), locales: locales(), items: library(), citations: [] });
  assert.equal(r.bibliography?.entries.length, 0);
});

test("每个内置样式都能排", () => {
  for (const s of STYLES) {
    const r = run(s.id);
    assert.equal(r.citations.size, 4, s.id);
    assert.equal(r.bibliography?.entries.length, 7, s.id);
  }
});

test("GB/T 顺序编码：同一文献再引，页码在方括号外「[2]17」；编号与书目一致", () => {
  const cites = [
    { id: "a", items: [{ id: "rl-item-0001" }, { id: "rl-item-0002" }, { id: "rl-item-0003" }] },
    { id: "b", items: [{ id: "rl-item-0002", locator: "17" }] },
    { id: "c", items: [{ id: "rl-item-0004" }, { id: "rl-item-0001", locator: "3-5" }, { id: "rl-item-0002" }] },
    { id: "d", items: [{ id: "rl-item-0003" }] },
  ];
  for (const style of ["gbt7714-2015-numeric", "gbt7714-2025-numeric"]) {
    const src = styleSource(style);
    assert.equal(src.locatorAfterBrackets, true, style);
    const r = renderHtml({ styleXml: src.xml, locatorAfterBrackets: true, locales: locales(), items: library(), citations: cites });
    const t = (id: string) => runsSignature(htmlToRuns(r.citations.get(id) ?? ""));
    assert.equal(t("a"), "^{[1–3]}", `${style}：没有页码的照旧合并`);
    assert.equal(t("b"), "^{[2]17}", style);
    assert.equal(t("c"), "^{[1]3-5,[2,4]}", style);
    assert.equal(t("d"), "^{[3]}", style);
  }
  assert.equal(styleSource("apa").locatorAfterBrackets, false);
});

test("编号合并与 citeproc 一致：连续 3 个以上用连接号", () => {
  assert.equal(collapseNumbers([1, 2]), "1,2");
  assert.equal(collapseNumbers([1, 2, 3, 5, 7, 8, 9, 10]), "1–3,5,7–10");
  assert.equal(collapseNumbers([4]), "4");
});

test("GB/T 顺序编码：前后缀在方括号里，有没有页码写法一样；省作者不影响编号", () => {
  const items = (locator?: string) => ({
    west: [{ id: "rl-item-0002", locator, prefix: "see", suffix: "for more" }],
    cjk: [{ id: "rl-item-0003", locator, prefix: "参见", suffix: "等" }],
    none: [{ id: "rl-item-0002", locator, "suppress-author": true }],
  });
  const src = styleSource("gbt7714-2015-numeric");
  const out = (locator?: string) => {
    const citations = Object.entries(items(locator)).map(([id, items]) => ({ id, items }));
    const r = renderHtml({ styleXml: src.xml, locatorAfterBrackets: true, locales: locales(), items: library(), citations });
    return ["west", "cjk", "none"].map((id) => runsSignature(htmlToRuns(r.citations.get(id) ?? "")));
  };
  assert.deepEqual(out(), ["^{[see 1 for more]}", "^{[参见2等]}", "^{[1]}"]);
  assert.deepEqual(out("17"), ["^{[see 1 for more]17}", "^{[参见2等]17}", "^{[1]17}"]);
});

test("GB/T 顺序编码：前后缀和编号之间空不空格，有没有页码一个样", () => {
  const src = styleSource("gbt7714-2015-numeric");
  const out = (affix: { prefix?: string; suffix?: string }, locator?: string) => {
    const r = renderHtml({ styleXml: src.xml, locatorAfterBrackets: true, locales: locales(), items: library(), citations: [{ id: "a", items: [{ id: "rl-item-0002", locator, ...affix }] }] });
    return runsSignature(htmlToRuns(r.citations.get("a") ?? ""));
  };
  const cases: [string, string][] = [["cf.", "cf. 1"], ["cf. ", "cf. 1"], ["e.g.,", "e.g., 1"], ["see:", "see: 1"], ["see also", "see also 1"], ["(cf.)", "(cf.) 1"], ["(", "(1"], ["参见：", "参见：1"], ["参见", "参见1"], ["см.", "см. 1"]];
  for (const [prefix, want] of cases) {
    assert.equal(out({ prefix }), `^{[${want}]}`, prefix);
    assert.equal(out({ prefix }, "17"), `^{[${want}]17}`, prefix);
  }
  for (const [suffix, want] of [[", note", "1, note"], ["(a)", "1 (a)"], ["ff.", "1 ff."], ["等", "1等"], ["，下同", "1，下同"], ["2nd", "1 2nd"]]) {
    assert.equal(out({ suffix }), `^{[${want}]}`, suffix);
    assert.equal(out({ suffix }, "17"), `^{[${want}]17}`, suffix);
  }
});

test("前后缀、不显示作者（小窗里填的，Zotero 转换来的也会带）", () => {
  const r = renderHtml({
    styleXml: styleXml("apa"),
    locales: locales(),
    items: library(),
    citations: [
      { id: "a", items: [{ id: "rl-item-0002", locator: "3", prefix: "see", suffix: "for details" }] },
      { id: "b", items: [{ id: "rl-item-0002", "suppress-author": true }] },
    ],
  });
  assert.equal(text(r.citations.get("a")), "(see Halvorsen, 2018, p. 3 for details)");
  assert.equal(text(r.citations.get("b")), "(2018)");
});

test("中文全名（Rust 交来时已合成 literal）：APA 正文引文出全名", () => {
  const items = library();
  items["rl-item-0003"] = { ...items["rl-item-0003"], author: [{ literal: "王晓明" }, { literal: "李华" }] };
  const r = renderHtml({ styleXml: styleXml("apa"), locales: locales(), items, citations: [{ id: "a", items: [{ id: "rl-item-0003" }] }] });
  assert.equal(text(r.citations.get("a")), "(王晓明 & 李华, 2020)");
  const g = renderHtml({ styleXml: styleXml("gbt7714-2015-numeric"), locales: locales(), items, citations: [{ id: "a", items: [{ id: "rl-item-0003" }] }] });
  assert.match(runsToText(htmlToRuns(g.bibliography!.entries[0])), /^\[1\]\t王晓明, 李华\. 合成数据/, "GB/T 书目不变");
});
