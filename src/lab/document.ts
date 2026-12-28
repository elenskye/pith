// 一份实验的整份文档：外壳的脚本和样式、声明、画布代码、默认参数的静态图都在一个 HTML 里。
// App 里当沙箱 iframe 的 srcdoc，导出就把它存成文件，两处走的是同一条路。
import type { LabDoc } from "@/shared/ipc";
import type { Spec } from "./shell/values";

export type Still = { svg: string; under: string };
export const NO_STILL: Still = { svg: "", under: "" };
export type ShellLook = { palette: string; theme: "light" | "dark" | "system" };
export type ShellData = ShellLook & {
  spec: Spec;
  canvas: string;
  /** App 里这一次打开的号；导出件没有父页面，是 null */
  session: string | null;
  /** Worker 起不来时放的那张：上面的 SVG，和 `paint` 那一层的位图（没有是空的） */
  still: Still;
  fonts: { family: string; weight: string; file: string }[];
};

const escape = (text: string) => text.replace(/[&<>"]/g, (c) => `&#${c.charCodeAt(0)};`);

/** 外壳单独打包（scripts/lab-shell.ts），用到时才载入 */
export async function labDocument(given: Omit<ShellData, "fonts">): Promise<string> {
  const { script, style, scriptHash, styleHash, fonts } = await import("virtual:lab-shell");
  // 脚本、样式只认外壳自己的那两段；模型的代码只能从 blob 进 Worker。跳去别处由主页面的 frame-src 拦（index.html）
  const csp = `default-src 'none'; script-src '${scriptHash}'; style-src '${styleHash}'; worker-src blob:; img-src data: blob:; base-uri 'none'; form-action 'none'`;
  // 只当数据：`<` 都写成转义，拼不出标签
  const data = JSON.stringify({ ...given, fonts } satisfies ShellData).replace(/</g, "\\u003c");
  return `<!doctype html>
<html lang="zh-CN"><head><meta http-equiv="Content-Security-Policy" content="${csp}"><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover"><title>${escape(given.spec.title)}</title><style>${style}</style></head><body><script type="application/json" id="lab-data">${data}</script><script>${script}</script></body></html>
`;
}

/** 导出的单文件：断网双击能开，明暗跟系统 */
export async function exportHtml(doc: LabDoc, still: Still): Promise<string> {
  const palette = document.documentElement.dataset.palette ?? "paper-sea";
  return labDocument({ spec: JSON.parse(doc.spec!) as Spec, canvas: doc.canvas!, session: null, still, palette, theme: "system" });
}
