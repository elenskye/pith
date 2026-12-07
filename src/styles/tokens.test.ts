/// <reference types="node" />
// 字号只从方案 pith 的字号阶取（--text-*，tsx 里用 .t-*，导出的 HTML 从 vendor/pith/tokens.ts 取）：扫 src/ 下的 css、tsx 和拼样式的两个 ts，
// 不许写死 font-size: Npx、font: … Npx、text-[Npx]、Tailwind 自带的 text-xs 这类、fontSize: N。clamp() 写的大字不算。
// 该不动的登记在 EXCEPTIONS（文件 + 那一行里的一段），那一行自己也写一句为什么。
import { test } from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const SRC = fileURLToPath(new URL("..", import.meta.url));
const EXTRA = ["report/exportHtml.ts", "report/chart.ts"];

const EXCEPTIONS: [string, string][] = [
  ["styles/app.css", ".top .pith-wordmark"],
  ["reader/reader.css", ".rd-sig-card > button:first-child {"],
  ["reader/reader.css", ".rd-sig-type p {"],
  ["styles/st-agent.css", ".hb-head .hb-av"],
];

const CLAMP = /clamp\((?:[^()]|\([^()]*\))*\)/g;
const RULES: [string, RegExp][] = [
  ["font-size: Npx", /font-size\s*:\s*\d+(?:\.\d+)?px/],
  ["font: … Npx", /\bfont\s*:[^;{}"`]*?\b\d+(?:\.\d+)?px/],
  ["text-[Npx]", /\btext-\[(?:length:)?\d+(?:\.\d+)?(?:px|rem|em)?\]/],
  ["text-xs 这类", /(?<![\w-])text-(?:xs|sm|base|lg|[2-9]?xl)(?![\w-])/],
  ["fontSize: N", /fontSize\s*:\s*["'`]?\d/],
  ['font-size="N"', /font-size=["']?\d/],
];

function files(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) return name === "vendor" || name === "node_modules" ? [] : files(p);
    return /\.(css|tsx)$/.test(name) ? [p] : [];
  });
}

test("字号只用方案的字号阶", () => {
  const all = [...files(SRC), ...EXTRA.map((f) => join(SRC, f))];
  const bad: string[] = [];
  for (const path of all) {
    const rel = relative(SRC, path);
    if (rel === "styles/tokens.test.ts") continue;
    readFileSync(path, "utf8")
      .split("\n")
      .forEach((line, i) => {
        if (EXCEPTIONS.some(([f, s]) => f === rel && line.includes(s))) return;
        // clamp() 不算；/* 注释 */ 不算；font 简写里 / 后面的是行高
        const bare = line.replace(CLAMP, "clamp()").replace(/\/\*.*?\*\//g, "").replace(/\/\d+(?:\.\d+)?px/g, "/LH");
        for (const [name, re] of RULES) if (re.test(bare)) bad.push(`${rel}:${i + 1} ${name}: ${line.trim().slice(0, 90)}`);
      });
  }
  assert.deepEqual(bad, []);
});

test("登记的例外都还在（删了就从 EXCEPTIONS 拿掉）", () => {
  const gone = EXCEPTIONS.filter(([f, s]) => !readFileSync(join(SRC, f), "utf8").includes(s));
  assert.deepEqual(gone, []);
});
