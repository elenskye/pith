// 云端预检要和原生检查器判得一样：该过的过，该拦的拦（例子照 src-tauri/src/lab/tests.rs）。
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { checkLab, type Problem } from "./labCheck.ts";

type Json = Record<string, any>;
const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8");
const sample = (name: string) => ({ spec: read(`../lab/samples/${name}/spec.json`), canvas: read(`../lab/samples/${name}/canvas.js`) });
const say = (problems: Problem[]) => problems.map((p) => `${p.rule} ${p.file}:${p.line} ${p.message}`).join("\n");

/** 样例改几处，交回列出的问题 */
function refused(edit: (spec: Json, canvas: string) => string | void, name = "simpson-paradox"): string {
  const { spec, canvas } = sample(name);
  const changed = JSON.parse(spec) as Json;
  const code = edit(changed, canvas) ?? canvas;
  return say(checkLab(JSON.stringify(changed), code).problems);
}
const expect = (said: string, ...parts: string[]) => {
  for (const part of parts) assert.ok(said.includes(part), `没提「${part}」：\n${said || "（过了）"}`);
};

const COMPUTE = "function compute(params) {";
const DRAW = "function draw(state, view) {";
const inCompute = (canvas: string, code: string) => canvas.replace(COMPUTE, `${COMPUTE} ${code}`);
const withState = (canvas: string, more: string) => canvas.replace("return { depts,", `return { ${more}, depts,`);
/** 画完再添一段；`code` 是收尾前拼上去的表达式 */
const withSvg = (canvas: string, code: string) => canvas.replace('"</svg>"', `(${code}) + "</svg>"`);

test("现有样例都过", () => {
  for (const name of ["simpson-paradox", "bayes-update", "repeated-prisoner", "berkeley-1973"]) {
    const { spec, canvas } = sample(name);
    const { problems, notices, runs } = checkLab(spec, canvas);
    assert.deepEqual({ problems, notices }, { problems: [], notices: [] }, name);
    assert.ok(runs > 20, name);
  }
});

// ---- 比较 ----

const STATE = "one: 1, near: 1 + 1e-7, list: [1, 2, 3.5], word: '甲', nil: null, big: [1e308, 1e308], up: params.edge, hump: params.edge * (0.3 - params.edge), eps: 1 + 1e-14 * params.edge";
/** 每种比较：该过的、不该过的和要说的话 */
const OPS: [Json, Json, string][] = [
  [{ op: "eq", path: "word", value: "甲" }, { op: "eq", path: "one", than: "near" }, "只差在浮点尾数，用 approx"],
  [{ op: "eq", path: "list.-1", value: 3.5 }, { op: "eq", path: "list.3", value: 3.5 }, "没有这一项（list 是 3 个的数组）"],
  [{ op: "eq", path: "nil", than: "nil" }, { op: "eq", path: "word", than: "list" }, "没法比"],
  [{ op: "approx", path: "near", value: 1 }, { op: "approx", path: "near", value: 1, tol: 1e-8 }, "要约等于 1"],
  [{ op: "gt", path: "near", than: "one" }, { op: "gt", path: "one", value: 1 }, "要大于 1"],
  [{ op: "gte", path: "one", value: 1 }, { op: "gte", path: "one", than: "near" }, "要不小于 near"],
  [{ op: "lt", path: "one", than: "near" }, { op: "lt", path: "word", value: 1 }, "要是一个数"],
  [{ op: "lte", path: "one", value: 1 }, { op: "lte", path: "near", value: 1 }, "要不大于 1"],
  [{ op: "between", path: "one", min: 1, max: 1 }, { op: "between", path: "one", min: 2, max: 3 }, "要在 2 到 3 之间"],
  [{ op: "sum", path: "list", value: 6.5 }, { op: "sum", path: "big", value: 1 }, "合计大得算不出"],
  [{ op: "sum", paths: ["one", "list.1"], value: 3.05, tol: 0.1 }, { op: "sum", paths: ["one", "near"], value: 3 }, "one + near 合计"],
  [{ op: "rises", path: "hump", param: "edge", to: 0.15 }, { op: "rises", path: "hump", param: "edge" }, "没有一路升"],
  [{ op: "falls", path: "hump", param: "edge", from: 0.15 }, { op: "falls", path: "up", param: "edge" }, "没有一路降"],
  [{ op: "rises", path: "up", param: "edge", values: { aEasy: 0 } }, { op: "rises", path: "eps", param: "edge" }, "从头到尾 eps 没有变"],
];

test("每种比较：该过的过，该拦的说得出为什么", () => {
  const invariants = (cases: Json[]) => [0, 1, 2].map((i) => ({ rule: `第 ${i} 条`, cases: cases.slice(i * 5, i * 5 + 5) }));
  assert.equal(refused((s, c) => {
    s.invariants = invariants(OPS.map(([good]) => good));
    return withState(c, STATE);
  }), "");
  const said = refused((s, c) => {
    s.invariants = invariants(OPS.map(([, bad]) => bad));
    return withState(c, STATE);
  }).split("\n");
  assert.equal(said.length, OPS.length, said.join("\n"));
  OPS.forEach(([, , why], i) => expect(said[i], `invariants.${Math.floor(i / 5)}.cases.${i % 5}`, why));
});

// ---- 声明 ----

test("声明写坏的一次列全，不跑代码", () => {
  const { canvas } = sample("simpson-paradox");
  const bad = checkLab("{", canvas);
  expect(say(bad.problems), "不是合规的 JSON");
  assert.equal(bad.runs, 0);
  expect(refused((s) => {
    s.colour = 1;
    s.goal = "";
    s.intent.vars = ["nobody"];
    s.invariants[0].cases[0].path = "a..b";
    s.invariants[1].cases[0].value = 2;
    s.invariants[1].cases[1].round = 3;
    s.invariants[2].cases[0].op = "eval";
    s.invariants[3].cases[0].values = { aEasy: 0.2 };
    s.presets = [{ label: "重", values: { aEasy: 0.03, nobody: 1 } }];
    s.assumptions = [{ from: "source", text: "有依据" }];
    s.anchor = [];
    delete s.scene;
  }), "colour：没有这一项", "goal：是空的", "没有参数「nobody」", "invariants.0.cases.0.path", "invariants.1.cases.0：value", "invariants.1.cases.1.round：没有这一项",
    "invariants.2.cases.0.op：要是 eq", "从头扫到尾", "presets.0.values.aEasy：0.03 不在档上", "presets.0.values.nobody", "只能写 simplified", "scene 没写");
  expect(refused((s) => { s.invariants.length = 2; }), "invariants：有 2 个，要 3 到 5 个");
  expect(refused((s) => { s.scene = "长".repeat(241); }), "scene：最多 240 字");
  expect(refused((s) => { s.params[0].step = 0.3; }), "整数倍");
  expect(refused((s) => { s.params[0].default = 0.33; }), "不在档上");
  expect(refused((s) => { s.anchor = [{ ref: "第五页" }, { attachment: 3 }, { ref: "P1", file: 3 }]; }), "anchor.0.ref", "anchor.1.page：没写", "anchor.2：ref、attachment、file 写一个");
  expect(refused((s) => { s.invariants[4].cases[0].step = 3; }, "bayes-update"), "prior 在第 4 步被 steps.3.values 盖住了");
});

test("出处的几种写法都认", () => {
  assert.equal(refused((s) => {
    s.anchor = [{ ref: "[p12]", quote: "原话" }, { ref: "W3" }, { ref: "[[n-20261201-0001]]" }, { ref: "[[Notes/a.md#依据|甲]]" }, { attachment: 3, page: 5 }, { file: 8, page: 1 }];
    s.assumptions = [{ from: "source", text: "有依据", anchor: 5 }];
  }), "");
});

// ---- 代码 ----

test("抛错带行号，缺函数、碰不到的东西、交回的不对都拦", () => {
  expect(refused((_, c) => c.replace("const depts =", '\nif (params.edge > 0.25) throw new Error("炸了");\nconst depts =')), "native canvas.js:7 Error: 炸了（edge=0.3");
  expect(refused((_, c) => `${c}\nfunction (`), "SyntaxError");
  expect(refused((_, c) => c.replace("function draw", "function sketch")), "顶层没有函数 draw");
  expect(refused((_, c) => inCompute(c, "const t = new Date();")), "Date");
  expect(refused((_, c) => withState(c, "odd: 0 / 0")), "compute 交回的 state.odd 是 NaN");
  // 没人接的 Promise 不能带倒跑测试的这个进程
  expect(refused((_, c) => `${c}\nasync function paint() { throw new Error("没人听见"); }`), "paint 不能是异步的");
  expect(refused((_, c) => c.replace(DRAW, "function draw() { return '<svg viewBox=\"0 0 1 1\"/>';")), "调哪个参数画面都不变");
  expect(refused((s) => { s.steps[0].marks = ["nobody"]; }, "bayes-update"), 'steps.0.marks：这一步的画面里没有 data-mark="nobody"');
});

test("死循环停得下来，说停在哪", () => {
  expect(refused((_, c) => inCompute(c, "while (params.edge > 0.25) {}")), "多半是死循环", "停在：edge=0.3");
});

test("两遍不一样：函数外面藏着会变的东西", () => {
  expect(refused((_, c) => withState(inCompute(`let n = 0;\n${c}`, "n += 1;"), "n")), "两次算的结果不一样");
  expect(refused((_, c) => withSvg(`let n = 0;\n${c}`, "`<text>${n++}</text>`")), "两次画面不一样");
});

test("白名单外的 SVG、对不上的参数", () => {
  for (const [svg, said] of [
    ["<script>1</script>", "不收 <script>"],
    ['<rect fill="#ff0000"/>', "<rect> 不收 fill"],
    ['<rect fill="url(#none)"/>', "url(#…) 指到了外面"],
    ["<text>A & B</text>", "不是合规的 XML"],
    ['<rect x="1" x="2"/>', "不是合规的 XML"],
    ['<g data-drag="edge x 100 100.0"/>', "起点和终点一样"],
    ['<g data-drag="nobody x 1 2"/><g data-set="edge=0.111"/>', "「nobody」不是 slider"],
    ['<g data-set="edge=0.111"/>', "0.111 不在档上"],
  ]) expect(refused((_, c) => withSvg(c, JSON.stringify(svg))), said);
});

// ---- 预检另加的 ----

test("字里的 NaN、Infinity、undefined：白名单拦不到，预检另说", () => {
  const said = refused((_, c) => `${withSvg(withState(c, "note: `占 ${1 / params.edge}`"), "`<text>${state.nobody}</text>`")}\nfunction paint(ctx, state) { ctx.fillText(state.nobody * 1, 1, 2); }`);
  expect(said, "extra canvas.js:0 state.note 里有 Infinity（edge=0）", "extra canvas.js:0 画出来的字里有 undefined", "extra canvas.js:0 paint 写的字里有 NaN");
  assert.ok(!said.includes("native"), said);
});

test("推到两头：原生只看默认轮的，预检连最后一轮也看", () => {
  const said = refused((_, c) => c.replace("const slip =", 'if (round > 100 && params.noise === 0.2) throw new Error("太远");\n  const slip ='), "repeated-prisoner");
  assert.match(said, /^extra canvas\.js:\d+ Error: 太远，第 101 轮（noise=0\.2，到第 200 轮）$/);
});
