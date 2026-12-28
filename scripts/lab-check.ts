// 小实验样例的云端预检：`node scripts/lab-check.ts [名字或文件夹…]`，不写就查 src/lab/samples/ 全部。有问题退出码是 1。
// 跑的是 Node 的 V8，不是原生检查器（src-tauri/src/lab）；规矩见 src/dev/labCheck.ts。
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { basename, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { checkLab, type Report } from "../src/dev/labCheck.ts";

const SAMPLES = fileURLToPath(new URL("../src/lab/samples", import.meta.url));

function check(dir: string): Report {
  const [spec, canvas] = ["spec.json", "canvas.js"].map((file) => (existsSync(join(dir, file)) ? readFileSync(join(dir, file), "utf8") : undefined));
  if (spec !== undefined && canvas !== undefined) return checkLab(spec, canvas);
  const file = spec === undefined ? "spec.json" : "canvas.js";
  return { problems: [{ file, line: 0, message: `没有这份文件（${dir}）`, rule: "native" }], notices: [], runs: 0 };
}

const given = process.argv.slice(2);
const dirs = given.length
  ? given.map((name) => (/^[\w -]+$/.test(name) && existsSync(join(SAMPLES, name)) ? join(SAMPLES, name) : resolve(name)))
  : readdirSync(SAMPLES, { withFileTypes: true }).filter((e) => e.isDirectory()).map((e) => join(SAMPLES, e.name)).sort();

console.log("云端预检（Node 的 V8，不是原生检查器）");
let bad = 0;
for (const dir of dirs) {
  const { problems, notices, runs } = check(dir);
  if (problems.length) bad++;
  console.log(`${problems.length ? "✗" : "✓"} ${basename(dir)}  ${problems.length ? `${problems.length} 处问题` : "过了"}，跑了 ${runs} 次`);
  for (const { file, line, message, rule } of problems) console.log(`    ${rule === "extra" ? "［预检另加］" : ""}${[file, line || ""].filter(Boolean).join(":")} ${message}`);
  for (const notice of notices) console.log(`    （留意）${notice}`);
}
console.log(bad ? `${dirs.length} 份里 ${bad} 份没过` : `${dirs.length} 份都过了预检，只是候选：回 Mac 还要过原生检查器`);
process.exitCode = bad ? 1 : 0;
