// 只给测试用：把 runs 拼成字、拼成带上下标记号的签名，好和期望的写法比
import type { Run } from "./types.ts";

export function runsToText(runs: Run[]): string {
  return runs.map((r) => r.text).join("");
}

/** 只比文字与上下标 */
export function runsSignature(runs: Run[]): string {
  return runs.map((r) => (r.sup ? `^{${r.text}}` : r.sub ? `_{${r.text}}` : r.text)).join("");
}
