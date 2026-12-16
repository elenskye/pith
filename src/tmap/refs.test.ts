import assert from "node:assert/strict";
import test from "node:test";
import { passageBadges, passageTitle, refsWithoutSources } from "./refs.ts";

test("拉入标题取第一句，认中英文标点和换行", () => {
  for (const stop of ["。", "？", "！", "；", ".", "?", "!", ";", "\n", "\r\n"]) {
    assert.equal(passageTitle(`  这是第一句${stop}这是第二句。`), "这是第一句");
  }
  assert.equal(passageTitle(" 分工，改变了工场 "), "分工，改变了工场");
  assert.equal(passageTitle("\n  \t"), "");
});

test("标题超过四十个字才截，省略号算在四十个字里，按完整字符截取", () => {
  const forty = "𠀀".repeat(40);
  assert.equal(passageTitle(`${forty}。下一句`), forty);
  assert.equal(passageTitle(`${forty}字。下一句`), `${"𠀀".repeat(39)}…`);
  assert.equal([...passageTitle(`${forty}字`)].length, 40);
});

test("小数点不算句末", () => {
  assert.equal(passageTitle("产量增长 3.5%，价格回落。下一句"), "产量增长 3.5%，价格回落");
  assert.equal(passageTitle("增长 3.5. 下一句"), "增长 3.5");
  assert.equal(passageTitle("见第 2 章.下一句"), "见第 2 章");
});

test("摘书只摘属于这些书的编号，保留原顺序和未知编号", () => {
  const refs = ["P12", "W3", "P999", "W7", "P13", "P21"];
  const sources = new Map([
    ["P12", "item:wealth"], ["P13", "item:wealth"], ["P21", "item:work"],
    ["W3", "source:workshop"], ["W7", "source:port"],
  ]);
  assert.deepEqual(refsWithoutSources(refs, new Set(["item:wealth", "source:workshop"]), sources), ["P999", "W7", "P21"]);
  assert.deepEqual(refsWithoutSources(refs, new Set(), sources), refs);
  assert.deepEqual(refs, ["P12", "W3", "P999", "W7", "P13", "P21"]);
});

test("每份原文保留主题里的首个编号，实心按挂载次序，空心按首次出现次序", () => {
  const refs = ["P23", "W7", "P12", "W8", "P999", "P24", "P13", "P999", "W99"];
  const sources = new Map([
    ["P23", "item:second"], ["P24", "item:second"],
    ["P12", "item:first"], ["P13", "item:first"],
    ["W7", "source:removed"], ["W8", "source:removed"],
  ]);
  assert.deepEqual(passageBadges(refs, sources, new Map([["item:first", 1], ["item:second", 2]])), [
    { number: 1, ref: "P12" }, { number: 2, ref: "P23" },
    { number: 0, ref: "W7" }, { number: 0, ref: "P999" }, { number: 0, ref: "W99" },
  ]);
  assert.deepEqual(passageBadges([], sources, new Map()), []);
});
