import assert from "node:assert/strict";
import test from "node:test";
import { sampleSheet } from "./sample.ts";
import { applyTopicStyle, fromXmind, htmlToTitle, newSheet, runsToHtml, structureClass, toXmind, type Structure, type XmindSheet } from "./xmind.ts";

test("带全部元素的样例逐字段、逐键顺序往返", () => {
  const tree = fromXmind(sampleSheet);
  assert.equal(tree.root.attached[0].summary[0].title, "生产力");
  assert.equal(tree.root.detached[0].attached[0].title, "和斯密的早期讲义对读");
  assert.equal(tree.root.attached[1].attached[1].image?.width, 112);
  const result = toXmind(tree, sampleSheet);
  assert.deepEqual(result, sampleSheet);
  assert.equal(JSON.stringify(result), JSON.stringify(sampleSheet));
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

test("五个结构往返，空图与新主题用 26 位小写 ID", () => {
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

test("画布偏好和背景写回，重开后的序列与第一次相同", () => {
  const original: XmindSheet = { ...sampleSheet, style: { id: "sheet-style", properties: { custom: "保留" } } };
  const tree = fromXmind(original);
  Object.assign(tree, { background: "tint", backgroundColor: "#ebe8e3", palette: "branches", line: "elbow", compact: true, free: true });
  const first = toXmind(tree, original);
  assert.deepEqual(first.pith, { ...original.pith, background: "tint", palette: "branches", line: "elbow", compact: true, free: true });
  assert.deepEqual(first.style, { id: "sheet-style", properties: { custom: "保留", "svg:fill": "#ebe8e3" } });
  const second = toXmind(fromXmind(JSON.parse(JSON.stringify(first))), first);
  assert.equal(JSON.stringify(second), JSON.stringify(first));
});
