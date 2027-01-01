import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { openStudio, ownChat, type StudioDoors } from "./open.ts";
import { dropTitle, findQuote, parse, plain, safeUrl, siblingPath } from "./parse.ts";

type N = { type: string; children?: N[]; [k: string]: unknown };
const all = (body: string, type: string): N[] => {
  const out: N[] = [];
  const walk = (n: N) => {
    if (n.type === type) out.push(n);
    n.children?.forEach(walk);
  };
  walk(parse(body).root as unknown as N);
  return out;
};
const text = (body: string) => plain(parse(body).root);
const tex = (body: string) => [...all(body, "tex"), ...all(body, "texBlock")].map((n) => n.value);

test("标题、强调、分隔线、硬换行、引用嵌套", () => {
  assert.deepEqual(all("# 一\n\n### 三", "heading").map((n) => n.depth), [1, 3]);
  assert.equal(all("**结论：**市场越大", "strong").length, 1, "汉字挨着标点也认");
  assert.equal(all("~~旧的~~ 约 3~5 天", "delete").length, 1);
  assert.equal(all("上\n\n---\n\n下", "thematicBreak").length, 1);
  assert.equal(all("上  \n下", "break").length, 1);
  assert.equal(all("> 外\n>\n> > 里", "blockquote").length, 2);
});

test("嵌套列表、任务列表、代码", () => {
  assert.equal(all("1. 一\n   - 二\n     - 三\n2. 四", "list").length, 3);
  assert.deepEqual(all("- [x] 好\n- [ ] 没\n- 普通", "listItem").map((n) => n.checked), [true, false, null]);
  const [code] = all("```python\nx = '[[a]] $b$'\n```", "code");
  assert.equal(code.lang, "python");
  assert.equal(code.value, "x = '[[a]] $b$'");
  assert.equal(all("`[[a]]` `$b$` `[P1]`", "inlineCode").length, 3);
});

test("表格：对齐，格子里的双链带竖线", () => {
  const [t] = all("| 左 | 中 | 右 |\n| :-- | :-: | --: |\n| [[甲|乙]] | [[丙\\|丁]] | 3 |", "table");
  assert.deepEqual(t.align, ["left", "center", "right"]);
  assert.deepEqual(all("| a | b |\n| - | - |\n| [[甲|乙]] | [[丙\\|丁]] |", "wikiLink").map((n) => [n.target, n.value]), [["甲", "乙"], ["丙", "丁"]]);
});

test("双链的竖线：没有起始竖线的表格、引用里的表格也护住，代码块一个字不动", () => {
  const links = (body: string) => all(body, "wikiLink").map((n) => [n.target, n.value]);
  const cells = (body: string) => all(body, "tableRow").map((r) => r.children!.length);
  for (const body of ["[[甲|乙]] | 2\n--- | ---\n3 | [[丙|丁]]", "> [[甲|乙]] | 2\n> --- | ---\n> 3 | [[丙|丁]]"]) {
    assert.deepEqual(links(body), [["甲", "乙"], ["丙", "丁"]]);
    assert.deepEqual(cells(body), [2, 2]);
  }
  for (const body of ["话\n\n    | [[甲|乙]] |", "- 话\n\n      | [[甲|乙]] |", "```\n| [[甲|乙]] |\n```"]) assert.deepEqual(all(body, "code").map((n) => n.value), ["| [[甲|乙]] |"]);
  assert.equal(all("| a |\n| - |\n| `[[甲|乙]]` |", "inlineCode")[0].value, "[[甲|乙]]");
  assert.deepEqual(tex("\\[ [[a|b]] \\]"), ["[[a|b]]"]);
});

test("脚注、自动链接", () => {
  const doc = parse("话[^a]，又[^b]。\n\n[^a]: 甲\n[^b]: 乙");
  assert.deepEqual(doc.notes.map((n) => n.id), ["a", "b"]);
  assert.deepEqual(all("见 https://example.org/a，还有", "link").map((n) => n.url), ["https://example.org/a"]);
  assert.deepEqual(all("见 https://example.org/a，还有[讲义](https://example.org/b)、https://example.org/c。再 www.example.org/d 和 https://example.org/e.", "link").map((n) => n.url), ["https://example.org/a", "https://example.org/b", "https://example.org/c", "http://www.example.org/d", "https://example.org/e"], "网址挨着中文，后面的标记照认");
  const urls = (s: string) => all(s, "link").map((n) => n.url);
  assert.deepEqual(urls("(https://example.org/a_(b)) https://example.org/__init__/x?a=1&b=2. HTTPS://EXAMPLE.org"), ["https://example.org/a_(b)", "https://example.org/__init__/x?a=1&b=2", "HTTPS://EXAMPLE.org"]);
  assert.deepEqual(urls("[见 https://example.org/a](https://example.org/b) `https://example.org/c`"), ["https://example.org/b"]);
  assert.deepEqual(urls("hello www why http https:// xhttps://example.org"), []);
  assert.deepEqual(urls("写信给 a@example.org"), ["mailto:a@example.org"]);
  assert.equal(all("[讲义](<https://example.org/a b.pdf>)", "link")[0].url, "https://example.org/a b.pdf");
});

test("公式四种写法", () => {
  assert.deepEqual(tex("设 $a_1$ 和 \\(b^2\\)"), ["a_1", "b^2"]);
  assert.deepEqual(tex("$$\nx + y\n$$"), ["x + y"]);
  assert.deepEqual(tex("\\[\n\\bar{x} = 1\n\\]"), ["\\bar{x} = 1"]);
  assert.deepEqual(tex("$$ x+y $$"), ["x+y"]);
  assert.deepEqual(tex("$\\frac{总量}{人数}$"), ["\\frac{总量}{人数}"]);
});

test("钱数不是公式", () => {
  for (const s of ["从 $5 降到 $2", "$5 和 $6", "S$0 到 S$2", "$5 million and $10 million", "涨了 $5，后来是 20$", "一共 $5"]) assert.deepEqual(tex(s), [], s);
  assert.match(text("从 $5 降到 $2"), /从 \$5 降到 \$2/);
  assert.deepEqual(tex("\\(2020\\) \\[12\\]"), [], "转义的括号");
});

test("原文编号只当标记", () => {
  const parts = (s: string) => all(s, "cite").map((n) => (n.parts as (string | { kind: string; n: number })[]).filter((p) => typeof p !== "string"));
  assert.deepEqual(parts("话 [P12]。"), [[{ kind: "P", n: 12 }]]);
  assert.deepEqual(parts("话 [P12, P34]"), [[{ kind: "P", n: 12 }, { kind: "P", n: 34 }]]);
  assert.deepEqual(parts("话 [W3]"), [[{ kind: "W", n: 3 }]]);
  assert.equal(all("[P 值]", "cite").length, 0);
  assert.equal(all("[P08]、[P08](https://example.org/8)、[C1]", "cite").length, 0, "带前导零的、链接文字、计算编号不是原文编号");
  const [range] = all("[W3, C1；P5–7]", "cite");
  assert.deepEqual(range.parts, ["[", { kind: "W", n: 3 }, ", ", "C1", "；", { kind: "P", n: 5 }, "–", { kind: "P", n: 7 }, "]"]);
});

// cited 是 Rust 收进来源的，范围展开；shown 是界面上点得到的（不写就和 cited 一样）
test("原文编号的认法和 Rust 一样", () => {
  const cases: { text: string; cited: string[]; shown?: string[] }[] = JSON.parse(readFileSync(new URL("./cite-cases.json", import.meta.url), "utf8"));
  for (const c of cases) {
    const shown = all(c.text, "cite").flatMap((n) => (n.parts as (string | { kind: string; n: number })[]).flatMap((p) => (typeof p === "string" ? [] : `${p.kind}${p.n}`)));
    assert.deepEqual([...new Set(shown)], c.shown ?? c.cited, c.text);
  }
});

test("原始 HTML 当字，危险的链接不能点", () => {
  const evil = '<script>alert(1)</script>\n\n一 <img src=x onerror="alert(1)"> 二';
  assert.equal(all(evil, "html").length > 0, true);
  assert.match(text(evil), /<script>/);
  for (const u of ["javascript:alert(1)", "JaVaScRiPt:alert(1)", " javascript:alert(1)", "java\nscript:alert(1)", "data:text/html,x", "file:///etc/passwd", "vbscript:x", "//example.org"]) assert.equal(safeUrl(u), null, u);
  assert.ok(safeUrl("https://example.org/"));
  assert.ok(safeUrl("mailto:a@example.org"));
});

test("相对链接只在 Studio 里找 .md", () => {
  assert.equal(siblingPath("Skills/甲/SKILL.md", "references/steps.md"), "Skills/甲/references/steps.md");
  assert.equal(siblingPath("Skills/甲/references/steps.md", "../SKILL.md"), "Skills/甲/SKILL.md");
  assert.equal(siblingPath("Skills/甲/SKILL.md", "../../../../etc/x.md"), null);
  assert.equal(siblingPath("Skills/甲/SKILL.md", "/etc/x.md"), null);
  assert.equal(siblingPath("Skills/甲/SKILL.md", "javascript:x.md"), null);
  assert.equal(siblingPath("Skills/甲/SKILL.md", "a.png"), null);
});

test("第一个标题和题名一样就不重复", () => {
  const first = (body: string, title: string) => dropTitle(parse(body).root, title).children[0].type;
  assert.equal(first("# 分工受市场范围限制\n\n话", "分工受市场范围限制"), "paragraph");
  assert.equal(first("# 别的\n\n话", "分工受市场范围限制"), "heading");
});

test("定位一句话：不看空白、标记和省略号", () => {
  const blocks = ["结论", "市场越大，分工能分得越细。", "别的"];
  assert.equal(findQuote(blocks, "…市场越大， **分工**能分得…"), 1);
  assert.equal(findQuote(blocks, "没有这句"), -1);
});

test("点开去哪：自己的对话进对话页，别家的和笔记在阅读器里读，等的时候点了别的就作废", async () => {
  const chats = [{ uid: "0000abcdef" }] as never[];
  assert.ok(ownChat("Chats/Pith/2026-12-01 甲 abcdef.md", chats));
  assert.equal(ownChat("Chats/Claude/2026-12-01 甲 abcdef.md", chats), undefined);
  const seen: string[] = [];
  const to: StudioDoors = {
    chats: async () => chats, maps: async () => [], openMap: (n) => void seen.push(`map ${n}`), openChat: (u) => void seen.push(`chat ${u}`), openLab: (k) => void seen.push(`lab ${k}`),
    openReport: async (k) => void seen.push(`report ${k}`), openDeck: async (k) => void seen.push(`deck ${k}`), openFile: async (k) => void seen.push(`file ${k}`), openNote: (k) => void seen.push(`note ${k}`),
  };
  await openStudio({ kind: "chat", key: "Chats/Pith/甲 abcdef.md" }, () => true, to);
  await openStudio({ kind: "chat", key: "Chats/Claude/甲.md" }, () => true, to);
  await openStudio({ kind: "note", key: "Notes/甲.md" }, () => true, to);
  await openStudio({ kind: "report", key: "Reports/甲" }, () => true, to);
  await openStudio({ kind: "lab", key: "WonderLab/甲" }, () => true, to);
  await openStudio({ kind: "form", key: "Notes/搬家.md" }, () => true, to);
  await openStudio({ kind: "chat", key: "Chats/Pith/甲 abcdef.md" }, () => false, to);
  assert.deepEqual(seen, ["chat 0000abcdef", "note Chats/Claude/甲.md", "note Notes/甲.md", "report Reports/甲", "lab WonderLab/甲", "note Notes/搬家.md"]);
});

test("又长又没收尾的写法不卡：用时跟着长度走", () => {
  const N = 100_000;
  // 量 CPU 时间：机器忙的时候照样准
  const took = (body: string) => {
    const from = process.cpuUsage();
    parse(body);
    const { user, system } = process.cpuUsage(from);
    return (user + system) / 1000;
  };
  parse("热身 https://example.org/a_(b)) [[a|b]] $x$");
  assert.ok(took(`https://example.org/${")".repeat(N)}`) < 200, "十万个右括号");
  for (const s of ["http:/", "&a;", "ha ", "[[a", "\\(", "\\[\n", "$$ a\n", "[http://a.b;", "www._"]) assert.ok(took(s.repeat(40_000 / s.length)) < 2000, s);
  // 收尾有、可是太远：够得着的那个之前，每个开头只多看一眼
  for (const s of ["\\(，", "$$ a\n"]) assert.ok(took(`${s.repeat(40_000 / s.length)}${s[0] === "$" ? "$$" : "\\)"}`) < 2000, `${s} 最后收了尾`);
});

test("几万个 www._ 连着不卡；没那么多时，靠事后那一步才认出来的网址照认", () => {
  const took = (body: string) => {
    const from = process.cpuUsage();
    parse(body);
    const { user, system } = process.cpuUsage(from);
    return (user + system) / 1000;
  };
  for (const s of ["www._", "WWW.-"]) assert.ok(took(s.repeat(32_000)) < 2000, s);
  const urls = (body: string) => all(body, "link").map((n) => n.url);
  // 语法不认中文主机名，事后那一步认
  const late = "见 www.例子.com 。";
  assert.deepEqual(urls(late), ["http://www.例子.com"]);
  assert.deepEqual(urls(`${"www._ ".repeat(3000)}\n\n${late}`), ["http://www.例子.com"], "隔着空白的不贵，不关");
  assert.equal(urls(`${"www._".repeat(1500)}\n\n${late}`).at(-1), "http://www.例子.com", "不够多，不关");
  assert.deepEqual(urls(`${"www._".repeat(3000)}\n\n见 https://example.org/a 。`), ["https://example.org/a"], "关了以后，普通网址照认");
});

test("裸网址碰到哪种空白都停，后面的字和网址各归各的", () => {
  const seen = (body: string) => [all(body, "link").map((n) => n.url), plain(parse(body).root)];
  for (const s of "\u00a0\u1680\u2000\u2003\u2009\u200a\u2028\u2029\u202f\u205f\u3000\ufeff") {
    const name = `U+${s.charCodeAt(0).toString(16)}`;
    const one = `见 https://a.com/1${s}Smith`, two = `https://a.com/1${s}https://b.com/2?q=3${s}www.c.com/4`;
    assert.deepEqual(seen(one), [["https://a.com/1"], one], name);
    assert.deepEqual(seen(two), [["https://a.com/1", "https://b.com/2?q=3", "http://www.c.com/4"], two], name);
  }
});

test("前面有个太长的、没收尾的：后面的公式照认，网址照旧停在中文前", () => {
  const long = "a".repeat(7995);
  for (const [open, close] of [["\\(", "\\)"], ["\\[", "\\]"]]) {
    assert.deepEqual(all(`甲 ${open}${long} ${open}x+1${close}`, "tex").map((n) => n.value), ["x+1"], open);
    assert.deepEqual(all(`甲 ${open}${long}${long} ${open}x+1${close}`, "tex").map((n) => n.value), ["x+1"], `${open} 收尾离前一个太远`);
  }
  for (const [open, close] of [["$$", "$$"], ["\\[", "\\]"]]) assert.deepEqual(all(`${open} ${long}\n${open} x=1 ${close}\n\n尾`, "texBlock").map((n) => n.value), ["x=1"], open);
  const urls = (body: string) => all(body, "link").map((n) => n.url);
  const far = `https://example.com/${"a".repeat(4001)}`;
  assert.deepEqual(urls(`甲${far}。`), [far]);
  assert.deepEqual(urls(`https://example_/${"a".repeat(4001)};https://ab.com/1中文`), ["https://ab.com/1"]);
});
