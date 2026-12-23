// 外壳（沙箱里）说给父页面的话。沙箱里的东西一概不信：会话号、种类、大小、参数都对得上才收，别的当没听见。
import type { Still } from "./document.ts";
import { acceptAll, type Spec, type Values } from "./shell/values.ts";

export type ShellSaid =
  | { type: "ready" }
  /** 导出要的那张，问了才给；id 是问的那一回 */
  | { type: "still"; id: number; still: Still }
  | { type: "values"; values: Values; step: number; round: number }
  | { type: "fault"; message: string };

const STILL = 512 * 1024;
export const UNDER = 3 * 1024 * 1024;
const MESSAGE = 300;

const count = (n: unknown, most: number) => typeof n === "number" && Number.isInteger(n) && n >= 0 && n <= most;

export function heard(data: unknown, session: string, spec: Pick<Spec, "params" | "steps" | "rounds">): ShellSaid | null {
  if (data === null || typeof data !== "object") return null;
  const said = data as Record<string, unknown>;
  if (said.lab !== session) return null;
  if (said.type === "ready") return { type: "ready" };
  if (said.type === "still") {
    const { id, svg, under } = said;
    if (typeof id !== "number" || typeof svg !== "string" || svg.length > STILL || typeof under !== "string" || under.length > UNDER) return null;
    return under === "" || /^data:image\/png;base64,[A-Za-z0-9+/]+=*$/.test(under) ? { type: "still", id, still: { svg, under } } : null;
  }
  if (said.type === "fault") return typeof said.message === "string" ? { type: "fault", message: said.message.slice(0, MESSAGE) } : null;
  if (said.type !== "values" || !count(said.step, Math.max(0, (spec.steps?.length ?? 0) - 1)) || !count(said.round, spec.rounds?.max ?? 0)) return null;
  const values = acceptAll(spec.params, said.values);
  return values ? { type: "values", values, step: said.step as number, round: said.round as number } : null;
}
