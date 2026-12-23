// Vite 插件：把实验的外壳（src/lab/shell/）单独打成一段脚本、一段样式，连同散列和两种西文字交给 `virtual:lab-shell`。
// 外壳在沙箱 iframe 和导出的单文件里跑，拿不到 App 的包、样式和字体文件，所以全带在身上；CSP 照散列只放行这两段。
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { build, type Plugin } from "vite";

const at = (path: string) => fileURLToPath(new URL(`../${path}`, import.meta.url));
const ID = "virtual:lab-shell";
const CSS = ["src/vendor/pith/pith.css", "src/vendor/pith/bundle.css", "src/lab/shell/shell.css"];
const FONTS = [
  { family: "Lato", weight: "400", path: "node_modules/@fontsource/lato/files/lato-latin-400-normal.woff2" },
  { family: "Lato", weight: "700", path: "node_modules/@fontsource/lato/files/lato-latin-700-normal.woff2" },
  { family: "Newsreader", weight: "200 800", path: "node_modules/@fontsource-variable/newsreader/files/newsreader-latin-opsz-normal.woff2" },
];
/** 外壳用到的方案零件 */
const PARTS = /^(?:\.pith-|:is\(\.pith-)(?:range|seg|check)(?![\w])/;

/** 从方案的 bundle.css 里只挑用到的几件（顶层的规则，和别的零件合写的也要） */
function parts(css: string): string {
  const out: string[] = [];
  for (const [, selector, body] of css.replace(/\/\*[^]*?\*\//g, "").matchAll(/(?:^|\})\s*([^{}@]+)(?=(\{[^{}]*\}))/g)) {
    const all = selector.split(/,(?![^(]*\))/).map((s) => s.trim());
    if (all.some((s) => PARTS.test(s))) out.push(`${all.join(", ")} ${body}`);
  }
  return out.join("\n");
}

const hash = (text: string) => `sha256-${createHash("sha256").update(text).digest("base64")}`;

export function labShell(): Plugin {
  return {
    name: "lab-shell",
    resolveId: (id) => (id === ID ? `\0${ID}` : undefined),
    async load(id) {
      if (id !== `\0${ID}`) return;
      const result = await build({
        configFile: false,
        logLevel: "warn",
        root: at("."),
        build: { write: false, target: "es2022", minify: true, lib: { entry: at("src/lab/shell/main.ts"), formats: ["iife"], name: "lab" } },
      });
      const [bundle] = [result].flat() as { output: { type: string; code?: string; moduleIds?: string[] }[] }[];
      const chunk = bundle.output.find((o) => o.type === "chunk")!;
      for (const file of chunk.moduleIds ?? []) if (file.startsWith("/")) this.addWatchFile(file.split("?")[0]);
      const [tokens, pieces, own] = CSS.map((path) => {
        this.addWatchFile(at(path));
        return readFileSync(at(path), "utf8");
      });
      const script = chunk.code!.trim();
      const style = `${tokens}\n${parts(pieces)}\n${own}`.replace(/\/\*[^]*?\*\//g, "").replace(/\n\s*/g, "\n").trim();
      // 原样放进 HTML，里面有这些就会提前收尾
      if (/<\/?(?:script|style)|<!--|\r/i.test(script + style)) this.error("外壳里有放不进 HTML 的字样");
      const fonts = FONTS.map(({ path, ...font }) => ({ ...font, file: readFileSync(at(path)).toString("base64") }));
      const all = { script, style, scriptHash: hash(script), styleHash: hash(style), fonts };
      return Object.entries(all).map(([name, value]) => `export const ${name} = ${JSON.stringify(value)};`).join("\n");
    },
  };
}
