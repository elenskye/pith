// Worker 的脚本怎么拼。单独一份是为了在 node 里也能跑（engine.ts 的 ?raw 只有 Vite 认）。
/** `bitmaps`：主线程那头接得住位图 */
export type Setup = { seed: number; rounds: boolean; look: Record<string, string>; bitmaps: boolean };

/** 开头（空白、注释不算）写没写 "use strict"。一段一段跳：合成一条正则，注释一多就回溯不完 */
function isStrict(canvas: string): boolean {
  const skip = /\s+|\/\/.*|\/\*[^]*?\*\//y;
  let at = 0;
  while (skip.test(canvas)) at = skip.lastIndex;
  return /^(["'])use strict\1/.test(canvas.slice(at, at + 12));
}

/** 一份经典脚本：开头（worker.js 加运行器）、模型的代码、交接。模型的代码写了 "use strict" 就整份严格（前面那些本来就过得了） */
export function workerSource(prelude: string, runner: string, canvas: string, setup: Setup): string {
  const bind = `__lab_${Math.random().toString(36).slice(2)}`;
  const strict = isStrict(canvas) ? '"use strict";' : "";
  const picker = ["compute", "init", "step", "draw", "paint"].map((n) => `${n}: typeof ${n} === "function" ? ${n} : undefined`).join(", ");
  const head = prelude
    .replace("__RUNNER__", () => runner.trimEnd())
    .replace("__SETUP__", () => JSON.stringify(setup))
    .replaceAll("__BIND__", bind);
  return `${strict}${head}\n;${canvas}\n;globalThis["${bind}"]({ ${picker} });\n`;
}
