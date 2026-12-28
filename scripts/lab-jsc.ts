// 样例的第二层核对（`pnpm lab:check --jsc`）：把仓库里的检查器拷到 local/lab-jsc/ 编出来，在 GTK 版 JavaScriptCore 上跑。只在云端的 Linux 用。
// 仓库里的 Rust 一个字不动，改的两处只在拷出来的那份上：链接的库、读内存占用。那两处的原文变了就停下，要人看过再改这里。
// GTK 版不是 macOS 的那份，过了也只是候选。装法见 docs/testing.md。
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

export type JscReport = { problems: { file: string; line: number; message: string }[]; notices: string[] };

const ROOT = fileURLToPath(new URL("..", import.meta.url));
const OUT = join(ROOT, "local/lab-jsc");
const LIB = "javascriptcoregtk-4.1";

/** 拷出来的那份上改的几处：[文件, 原文, 换成] */
const SWAPS: [string, string, string][] = [
  ["jsc.rs", '#[link(name = "JavaScriptCore", kind = "framework")]', `#[link(name = "${LIB}")]`],
  ["check.rs", `    let mut info: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
    // 结构和 RUSAGE_INFO_V4 对应，指针在调用期间有效。
    let code = unsafe { libc::proc_pid_rusage(pid as i32, libc::RUSAGE_INFO_V4, (&raw mut info).cast()) };
    (code == 0).then_some(info.ri_phys_footprint)
`, `    let text = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    text.lines().find_map(|l| l.strip_prefix("VmRSS:"))?.trim().strip_suffix(" kB")?.parse::<u64>().ok().map(|kb| kb * 1024)
`],
];

/** 依赖的写法照 src-tauri/Cargo.toml，版本照仓库的 Cargo.lock */
function manifest(): string {
  const own = readFileSync(join(ROOT, "src-tauri/Cargo.toml"), "utf8");
  const deps = ["serde", "serde_json", "sha2", "regex", "roxmltree", "libc"].map((name) => {
    const line = new RegExp(`^${name} = .*$`, "m").exec(own)?.[0];
    if (!line) throw new Error(`src-tauri/Cargo.toml 里没找到 ${name}`);
    return line;
  });
  return `[package]\nname = "lab-jsc"\nversion = "0.0.0"\nedition = "2024"\npublish = false\n\n[dependencies]\n${deps.join("\n")}\n\n[workspace]\n`;
}

/** 拼好、编出来，交回程序的位置。没变过的 cargo 自己会跳过 */
function build(): string {
  if (process.platform !== "linux") throw new Error("--jsc 只在云端的 Linux 用；Mac 上有原生检查器");
  if (spawnSync("pkg-config", ["--exists", LIB]).status !== 0) throw new Error(`没装 GTK 版 JavaScriptCore：apt-get update && apt-get install -y lib${LIB}-dev`);
  const lab = join(OUT, "src-tauri/src/lab");
  mkdirSync(lab, { recursive: true });
  mkdirSync(join(OUT, "src/lab"), { recursive: true });
  for (const file of ["runner.js", "svg.json"]) copyFileSync(join(ROOT, "src/lab", file), join(OUT, "src/lab", file));
  for (const file of ["check.rs", "child.rs", "jsc.rs", "spec.rs", "svg.rs"]) {
    let text = readFileSync(join(ROOT, "src-tauri/src/lab", file), "utf8");
    for (const [, from, to] of SWAPS.filter(([name]) => name === file)) {
      if (text.split(from).length !== 2) throw new Error(`src-tauri/src/lab/${file} 里要换的那处变了，先改 scripts/lab-jsc.ts 的 SWAPS`);
      text = text.replace(from, () => to);
    }
    writeFileSync(join(lab, file), text);
  }
  copyFileSync(join(ROOT, "scripts/lab-jsc/main.rs"), join(OUT, "src-tauri/src/main.rs"));
  copyFileSync(join(ROOT, "Cargo.lock"), join(OUT, "src-tauri/Cargo.lock"));
  writeFileSync(join(OUT, "src-tauri/Cargo.toml"), manifest());
  const target = join(OUT, "target");
  const made = spawnSync("cargo", ["build", "--quiet", "--manifest-path", join(OUT, "src-tauri/Cargo.toml"), "--target-dir", target], {
    encoding: "utf8", env: { ...process.env, CARGO_PROFILE_DEV_DEBUG: "0" },
  });
  if (made.status !== 0) throw new Error(`编不出来：${made.error?.message ?? made.stderr}`);
  return join(target, "debug/lab-jsc");
}

/** 编好的检查器：给两份文字，交回它的报告；没查成就抛 */
export function jscChecker(): (spec: string, canvas: string) => JscReport {
  const program = build();
  return (spec, canvas) => {
    // 检查器在这里放占位置的锁文件
    const data = mkdtempSync(join(tmpdir(), "pith-lab-jsc-"));
    try {
      const ran = spawnSync(program, { input: `${JSON.stringify({ data, spec, canvas })}\n`, encoding: "utf8", timeout: 60_000, maxBuffer: 64 * 1024 * 1024 });
      if (ran.status !== 0) throw new Error(`GTK 版检查器没跑成：${ran.error?.message ?? ran.stderr}`);
      const said = JSON.parse(ran.stdout) as JscReport | { refused: string };
      if ("refused" in said) throw new Error(`GTK 版检查器没查成：${said.refused}`);
      return said;
    } finally {
      rmSync(data, { recursive: true, force: true });
    }
  };
}
