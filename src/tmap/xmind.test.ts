import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync } from "node:fs";
import { fileURLToPath } from "node:url";
import test from "node:test";
import { sampleSheet } from "./sample.ts";
import { applyTopicStyle, fromXmind, htmlToTitle, newSheet, replaceSheet, runsToHtml, structureClass, toXmind, topicNumber, type Structure, type XmindSheet } from "./xmind.ts";

test("本地 XMind 每张画布逐字往返", async (t) => {
  const folder = new URL("../../local/xmind/", import.meta.url);
  if (!existsSync(folder)) {
    t.skip("没有本地 XMind 真图");
    return;
  }
  for (const file of readdirSync(folder).filter((name) => name.endsWith(".xmind"))) {
    await t.test(file, () => {
      const content = execFileSync("unzip", ["-p", fileURLToPath(folder) + file, "content.json"], { encoding: "utf8" });
      for (const [index, sheet] of (JSON.parse(content) as XmindSheet[]).entries()) {
        assert.equal(JSON.stringify(toXmind(fromXmind(sheet), sheet)), JSON.stringify(sheet), `画布 ${index + 1}`);
      }
    });
  }
});

test("带全部元素的样例逐字段、逐键顺序往返", () => {
  const tree = fromXmind(sampleSheet);
  assert.equal(tree.root.attached[0].summary[0].title, "生产力");
  assert.equal(tree.root.detached[0].attached[0].title, "和斯密的早期讲义对读");
  assert.equal(tree.root.attached[1].attached[1].image?.width, 112);
  const result = toXmind(tree, sampleSheet);
  assert.deepEqual(result, sampleSheet);
  assert.equal(JSON.stringify(result), JSON.stringify(sampleSheet));
});

test("原文顺序和主题编号逐字往返，单改只写所在的 pith 字段", () => {
  const original = structuredClone(sampleSheet);
  original.pith!.sources = ["item:wealth", "source:workshop"];
  const division = original.rootTopic.children!.attached![0];
  division.children!.attached![0].pith = { refs: ["P12", "W3"], custom: true };
  division.children!.summary![0].pith = { refs: ["P12"] };
  original.rootTopic.children!.detached![0].pith = { refs: ["P999"] };
  const tree = fromXmind(original);
  const branch = tree.root.attached[0];
  assert.deepEqual(tree.sources, ["item:wealth", "source:workshop"]);
  assert.deepEqual(branch.attached[0].refs, ["P12", "W3"]);
  assert.deepEqual(branch.summary[0].refs, ["P12"]);
  assert.deepEqual(tree.root.detached[0].refs, ["P999"]);
  assert.equal(JSON.stringify(toXmind(tree, original)), JSON.stringify(original));

  const expected = structuredClone(original);
  tree.sources.reverse();
  expected.pith!.sources!.reverse();
  assert.equal(JSON.stringify(toXmind(tree, original)), JSON.stringify(expected));

  tree.sources.reverse();
  expected.pith!.sources!.reverse();
  branch.attached[0].refs = ["W3"];
  expected.rootTopic.children!.attached![0].children!.attached![0].pith!.refs = ["W3"];
  assert.equal(JSON.stringify(toXmind(tree, original)), JSON.stringify(expected));
});

test("原文和编号清空时删除字段，空 pith 也删除", () => {
  const original = newSheet("right");
  const expected = structuredClone(original);
  original.pith = { sources: ["item:wealth"] };
  original.rootTopic.pith = { refs: ["P12"], custom: 1 };
  const tree = fromXmind(original);
  tree.sources = [];
  tree.root.refs = [];
  expected.rootTopic.pith = { custom: 1 };
  assert.equal(JSON.stringify(toXmind(tree, original)), JSON.stringify(expected));

  delete original.rootTopic.pith.custom;
  delete expected.rootTopic.pith;
  assert.equal(JSON.stringify(toXmind(tree, original)), JSON.stringify(expected));
  assert.equal(JSON.stringify(toXmind(fromXmind(expected), expected)), JSON.stringify(expected));
});

test("从旧图新增原文和编号，只添加这两个字段", () => {
  const original = structuredClone(sampleSheet);
  const tree = fromXmind(original);
  tree.sources = ["item:wealth"];
  tree.root.refs = ["P12"];
  const expected = structuredClone(original);
  expected.pith!.sources = ["item:wealth"];
  expected.rootTopic.pith = { refs: ["P12"] };
  assert.equal(JSON.stringify(toXmind(tree, original)), JSON.stringify(expected));
});

test("改一个富文本主题的字只改该主题的标题字段", () => {
  const tree = fromXmind(sampleSheet);
  tree.root.attached[0].attached[1].title = "市场大小";
  const expected = structuredClone(sampleSheet);
  const edited = expected.rootTopic.children!.attached![0].children!.attached![1];
  edited.title = "市场大小";
  delete edited.attributedTitle;
  assert.deepEqual(toXmind(tree, sampleSheet), expected);
});

test("保留未知字段、标记、结构、样式和 Pith 设置", () => {
  const original = structuredClone(sampleSheet);
  original.rootTopic.structureClass = "some.future.structure";
  original.rootTopic.style = { properties: { "shape-class": "example", "line-class": "example", unknown: [1] } };
  const tree = fromXmind(original);
  assert.equal(tree.structure, "right");
  tree.root.style.fill = "red";
  tree.palette = "branches";
  tree.root.attached[0].attached[1].markers.unshift("star-purple");
  const expected = structuredClone(original);
  expected.rootTopic.style!.properties!["svg:fill"] = "red";
  expected.pith!.palette = "branches";
  expected.rootTopic.children!.attached![0].children!.attached![1].markers!.unshift({ markerId: "star-purple" });
  assert.deepEqual(toXmind(tree, original), expected);
});

test("八个结构往返，空图与新主题用 26 位小写 ID", () => {
  for (const kind of Object.keys(structureClass) as Structure[]) {
    const sheet = newSheet(kind);
    assert.match(sheet.id, /^[a-z2-7]{26}$/);
    assert.match(sheet.rootTopic.id, /^[a-z2-7]{26}$/);
    assert.equal(sheet.rootTopic.title, "中心主题");
    assert.equal(sheet.rootTopic.structureClass, structureClass[kind]);
    assert.equal(fromXmind(sheet).structure, kind);
    const tree = fromXmind(sheet);
    assert.deepEqual(toXmind(tree, sheet), sheet);
    const changed = newSheet("left");
    if (kind === "left") changed.rootTopic.structureClass = structureClass.right;
    assert.equal(toXmind(tree, changed).rootTopic.structureClass, structureClass[kind]);
  }
});

test("XMind 结构变体和根的分枝数只影响显示", () => {
  const cases = [
    ["map", "map", undefined], ["map.clockwise", "map", "clockwise"], ["map.anticlockwise", "map", "anticlockwise"],
    ["map.unbalanced", "map", undefined], ["fishbone.leftHeaded", "fish", undefined], ["fishbone.rightHeaded", "fish", "rightHeaded"],
    ["timeline.horizontal", "timeline", undefined], ["timeline.through.horizontal", "timeline", "through"],
    ["timeline.through.vertical", "time", undefined], ["timeline.vertical", "time", undefined],
  ] as const;
  for (const [alias, structure, variant] of cases) {
    const sheet = newSheet("right");
    sheet.rootTopic.structureClass = `org.xmind.ui.${alias}`;
    sheet.rootTopic.extensions = [{ provider: structureClass.map, content: [{ name: "right-number", content: "0" }] }];
    const tree = fromXmind(sheet);
    assert.equal(tree.structure, structure);
    assert.equal(tree.variant, variant);
    assert.equal(tree.rightNumber, alias === "map.unbalanced" ? 0 : undefined);
    assert.equal(JSON.stringify(toXmind(tree, sheet)), JSON.stringify(sheet));
  }
  assert.equal(newSheet("map").rootTopic.structureClass, "org.xmind.ui.map.unbalanced");
  assert.equal(newSheet("fish").rootTopic.structureClass, "org.xmind.ui.fishbone.leftHeaded");
  assert.equal(newSheet("timeline").rootTopic.structureClass, "org.xmind.ui.timeline.horizontal");
  assert.equal(newSheet("time").rootTopic.structureClass, "org.xmind.ui.timeline.through.vertical");
});

test("编号默认用数字，支持小写字母和分级前缀", () => {
  assert.equal(topicNumber(undefined, 0), "");
  assert.equal(topicNumber({ tiered: false }, 2), "3.");
  assert.equal(topicNumber({ pattern: "alphabet-lowercase" }, 1), "b.");
  assert.equal(topicNumber({ pattern: "alphabet-lowercase" }, 26), "aa.");
  assert.equal(topicNumber({ tiered: true }, 0, "1."), "1.1");
  assert.equal(topicNumber({ tiered: true }, 1, "1."), "1.2");
  assert.equal(topicNumber({ tiered: true }, 0, "1.2"), "1.2.1");
  assert.equal(topicNumber({ tiered: false }, 2, "1."), "3.");
});

test("宽度和样式用真图字段显示，改字只写当前画布", () => {
  const first = newSheet("fish");
  const second = newSheet("timeline");
  const third = newSheet("map");
  second.rootTopic.customWidth = 144.5;
  second.rootTopic.style = { properties: { "shape-class": "org.xmind.topicShape.ellipticrectangle", "line-class": "org.xmind.branchConnection.roundedfold" } };
  const original = [first, second, third];
  const tree = fromXmind(second);
  assert.equal(tree.root.width, 144.5);
  assert.equal(tree.root.style.shape, "pill");
  assert.equal(tree.root.style.line, "elbow");
  tree.root.title = "第二张";
  const edited = replaceSheet(original, 1, toXmind(tree, second));
  assert.equal(JSON.stringify(edited), JSON.stringify([first, { ...second, rootTopic: { ...second.rootTopic, title: "第二张" } }, third]));
  const back = fromXmind(edited[0]);
  back.root.title = "第一张";
  const switched = replaceSheet(edited, 0, toXmind(back, edited[0]));
  assert.equal(switched[0].rootTopic.title, "第一张");
  assert.equal(JSON.stringify(switched.slice(1)), JSON.stringify(edited.slice(1)));
  assert.equal(original[1].rootTopic.title, "中心主题");
});

test("Quill 标题支持粗斜体、颜色、下划线、删除线、转义与多行", () => {
  const html = '<p><strong>市场 &amp; 分工</strong><em><s><u><span style="color: rgb(12, 9, 5)"> &lt;</span></u></s></em></p><p><br></p><p>二<br>三</p>';
  const rich = htmlToTitle(html);
  assert.equal(rich.title, "市场 & 分工 <\n\n二\n三");
  assert.equal(rich.attributedTitle?.[0]["fo:font-weight"], "bold");
  assert.equal(rich.attributedTitle?.[1]["fo:font-style"], "italic");
  assert.equal(rich.attributedTitle?.[1]["fo:color"], "rgb(12, 9, 5)");
  assert.deepEqual(htmlToTitle(runsToHtml(rich.attributedTitle!)), rich);
  const original: XmindSheet = newSheet("right");
  const tree = fromXmind(original);
  tree.root.title = rich.title;
  tree.root.html = html;
  const edited = toXmind(tree, original);
  assert.deepEqual(edited.rootTopic.attributedTitle, rich.attributedTitle);
  assert.deepEqual(toXmind(fromXmind(edited), edited), edited);
  const plain = fromXmind(edited);
  plain.root.html = "<p>纯文字</p>";
  plain.root.title = "纯文字";
  assert.equal(toXmind(plain, edited).rootTopic.attributedTitle, undefined);
});

test("多选共用一次样式改动，XMind 写色值与字形，Pith 写色板语义", () => {
  const tree = fromXmind(sampleSheet);
  const [division, prices, growth] = tree.root.attached;
  const [pin, market] = division.attached;
  applyTopicStyle(tree.root, [{ topic: pin, branch: division }, { topic: market, branch: division }], {
    shape: "pill", bold: true, fontStyle: "italic", fontSize: 20, fontFamily: "serif",
    fill: "#ab5819", fillSwatch: 1, borderColor: "#264a8e", borderSwatch: 2, borderWidth: 2,
    branchColor: 3, branchInk: "#1a8279",
  });
  const first = toXmind(tree, sampleSheet);
  const [styled, untouched] = first.rootTopic.children!.attached!;
  const [firstTopic, secondTopic] = styled.children!.attached!;
  const expected = {
    "shape-class": "org.xmind.topicShape.ellipserect", "fo:font-weight": 600, "fo:font-style": "italic",
    "fo:font-size": 20, "fo:font-family": "serif", "svg:fill": "#ab5819",
    "border-line-color": "#264a8e", "border-line-width": 2,
  };
  assert.deepEqual(firstTopic.style?.properties, expected);
  assert.deepEqual(secondTopic.style?.properties, { "line-width": "1.4pt", "vendor:tracking": 2, ...expected });
  assert.deepEqual(firstTopic.pith, { fill: 1, border: 2 });
  assert.deepEqual(secondTopic.pith, firstTopic.pith);
  assert.equal(styled.pith?.branchColor, 3);
  assert.equal(styled.style?.properties?.["line-color"], "#1a8279");
  assert.deepEqual(untouched, sampleSheet.rootTopic.children!.attached![1]);

  applyTopicStyle(tree.root, [{ topic: pin, branch: division }, { topic: tree.root, branch: tree.root }], {
    shape: "line", branchColor: null,
  });
  assert.equal(pin.style.shape, "line");
  assert.equal(tree.root.style.shape, undefined);
  assert.equal(division.branchColor, undefined);
  assert.equal(division.style.lineColor, undefined);
  assert.equal(growth.branchColor, 3);
  assert.equal(prices.branchColor, undefined);
});

test("分支自由布局认 XMind 的 topicPositioning，也认第 6 期的 pith.free", () => {
  assert.equal(fromXmind({ ...sampleSheet, topicPositioning: "free" }).free, true);
  assert.equal(fromXmind({ ...sampleSheet, topicPositioning: "fixed", pith: { free: true } }).free, false);
  const { topicPositioning: _, ...plain } = sampleSheet;
  const old: XmindSheet = { ...plain, pith: { free: true, palette: "ink" } };
  const tree = fromXmind(old);
  assert.equal(tree.free, true);
  assert.equal(JSON.stringify(toXmind(tree, old)), JSON.stringify(old), "不改就不动");
  tree.free = false;
  const off = toXmind(tree, old);
  assert.equal(off.topicPositioning, "fixed");
  assert.deepEqual(off.pith, { palette: "ink" });
});

test("画布偏好和背景写回，重开后的序列与第一次相同", () => {
  const original: XmindSheet = { ...sampleSheet, style: { id: "sheet-style", properties: { custom: "保留" } } };
  const tree = fromXmind(original);
  Object.assign(tree, { background: "tint", backgroundColor: "#ebe8e3", palette: "branches", line: "elbow", compact: true, free: true });
  const first = toXmind(tree, original);
  assert.deepEqual(first.pith, { ...original.pith, background: "tint", palette: "branches", line: "elbow", compact: true });
  assert.equal(first.topicPositioning, "free", "分支自由布局写进 XMind 自己的字段");
  assert.deepEqual(first.style, { id: "sheet-style", properties: { custom: "保留", "svg:fill": "#ebe8e3" } });
  const second = toXmind(fromXmind(JSON.parse(JSON.stringify(first))), first);
  assert.equal(JSON.stringify(second), JSON.stringify(first));
});

test("附着主题的 XMind position 不拿来排、原样带着；Pith 拖过的记在 pith.position，游离的照旧用 position", () => {
  const sheet: XmindSheet = {
    id: "s", class: "sheet", title: "位置", topicPositioning: "free",
    rootTopic: { id: "r", class: "topic", title: "根", children: {
      attached: [{ id: "a", class: "topic", title: "甲", position: { x: 150, y: -318 } }],
      detached: [{ id: "d", class: "topic", title: "游离", position: { x: 40, y: 90 } }],
    } },
  };
  const tree = fromXmind(sheet);
  assert.equal(tree.root.attached[0].position, undefined);
  assert.deepEqual(tree.root.detached[0].position, { x: 40, y: 90 });
  assert.equal(JSON.stringify(toXmind(tree, sheet)), JSON.stringify(sheet));
  tree.root.attached[0].position = { x: 300, y: 10 };
  const dragged = toXmind(tree, sheet);
  const a = dragged.rootTopic.children!.attached![0];
  assert.deepEqual(a.position, { x: 150, y: -318 }, "XMind 的原样不动");
  assert.deepEqual(a.pith, { position: { x: 300, y: 10 } });
  assert.deepEqual(fromXmind(dragged).root.attached[0].position, { x: 300, y: 10 });
  // 游离的挪成附着：XMind 的 position 拿掉
  const moved = fromXmind(sheet);
  moved.root.attached.push(moved.root.detached.pop()!);
  const back = toXmind(moved, sheet).rootTopic.children!;
  assert.equal(back.detached, undefined);
  assert.equal(back.attached![1].position, undefined);
  assert.deepEqual(back.attached![1].pith, { position: { x: 40, y: 90 } });
});
