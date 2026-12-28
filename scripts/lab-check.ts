// 小实验样例的云端预检：`node scripts/lab-check.ts [名字或文件夹…]`，不写就查 src/lab/samples/ 全部。有问题退出码是 1。
// 加 `--jsc`：再用仓库里的 Rust 检查器在 GTK 版 JavaScriptCore 上查一遍（scripts/lab-jsc.ts，只在云端）。哪边没过都算没过，判得不一样会说。
// 跑的是 Node 的 V8，不是原生检查器（src-tauri/src/lab）；规矩见 src/dev/labCheck.ts。
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { basename, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { checkLab, type Report } from "../src/dev/labCheck.ts";
import { jscChecker } from "./lab-jsc.ts";

const SAMPLES = fileURLToPath(new URL("../src/lab/samples", import.meta.url));

const read = (dir: string) => ["spec.json", "canvas.js"].map((file) => (existsSync(join(dir, file)) ? readFileSync(join(dir, file), "utf8") : undefined));

function check(dir: string): Report {
  const [spec, canvas] = read(dir);
  if (spec !== undefined && canvas !== undefined) return checkLab(spec, canvas);
  const file = spec === undefined ? "spec.json" : "canvas.js";
  return { problems: [{ file, line: 0, message: `没有这份文件（${dir}）`, rule: "native" }], notices: [], runs: 0 };
}

const given = process.argv.slice(2).filter((arg) => arg !== "--jsc");
const jsc = process.argv.includes("--jsc") ? jscChecker() : null;
const dirs = given.length
  ? given.map((name) => (/^[\w -]+$/.test(name) && existsSync(join(SAMPLES, name)) ? join(SAMPLES, name) : resolve(name)))
  : readdirSync(SAMPLES, { withFileTypes: true }).filter((e) => e.isDirectory()).map((e) => join(SAMPLES, e.name)).sort();

console.log(`云端预检（Node 的 V8${jsc ? "，再加 GTK 版 JavaScriptCore" : ""}，不是原生检查器）`);
let bad = 0;
for (const dir of dirs) {
  const { problems, notices, runs } = check(dir);
  let failed = problems.length > 0;
  console.log(`${problems.length ? "✗" : "✓"} ${basename(dir)}  ${problems.length ? `${problems.length} 处问题` : "过了"}，跑了 ${runs} 次`);
  for (const { file, line, message, rule } of problems) console.log(`    ${rule === "extra" ? "［预检另加］" : ""}${[file, line || ""].filter(Boolean).join(":")} ${message}`);
  for (const notice of notices) console.log(`    （留意）${notice}`);
  const [spec, canvas] = read(dir);
  if (jsc && spec !== undefined && canvas !== undefined) {
    const said = jsc(spec, canvas);
    console.log(`  ${said.problems.length ? "✗" : "✓"} GTK 版 JSC  ${said.problems.length ? `${said.problems.length} 处问题` : "过了"}`);
    for (const { file, line, message } of said.problems) console.log(`    ${[file, line || ""].filter(Boolean).join(":")} ${message}`);
    for (const notice of said.notices) console.log(`    （留意）${notice}`);
    // 预检另加的、scene 必有不归它管，只比照它规矩的那些
    const native = problems.some((p) => p.rule === "native" && !p.message.startsWith("scene 没写"));
    if (native !== said.problems.length > 0) console.log("    两边判得不一样：看是引擎不同，还是预检没跟上 Rust");
    failed ||= said.problems.length > 0;
  }
  if (failed) bad++;
}
console.log(bad ? `${dirs.length} 份里 ${bad} 份没过` : `${dirs.length} 份都过了预检，只是候选：回 Mac 还要过原生检查器`);
process.exitCode = bad ? 1 : 0;
