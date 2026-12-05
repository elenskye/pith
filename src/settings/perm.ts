// 设置 › Agent 权限表要的纯函数（2.0.0 第 14 期）：档能不能选、按插件分组。规则在 Rust（harness），这里只照着画：
// 点了不能选的那一档，后端也会拒。单测在 perm.test.ts。
import type { PermLevel, PermRow } from "@/shared/ipc";

export const LEVELS: PermLevel[] = ["never", "ask", "auto"];
/** 表头一次写三个档名 */
export const LEVEL_NAME: Record<PermLevel, string> = { never: "不给", ask: "先问", auto: "直接" };
/** 插件的组名 */
const PLUGIN_NAME: Record<string, string> = { library: "文献库", kb: "知识库", basic: "基础", project: "项目" };
const PLUGIN_ORDER = ["library", "kb", "basic", "project"];

/** 这一行能不能选这一档：项目的现有规矩（fixed）哪档都不能改；不能撤的（undo = none）不能直接做 */
export function canPick(row: PermRow, level: PermLevel): boolean {
  if (row.fixed) return false;
  return !(level === "auto" && row.undo === "none");
}

/** 按插件分组，组照文献库、知识库、基础、项目排（别的排在后面，组名用插件名），组里照后端给的顺序 */
export function groupRows(rows: PermRow[]): { plugin: string; name: string; rows: PermRow[] }[] {
  const groups = new Map<string, PermRow[]>();
  for (const r of rows) groups.set(r.plugin, [...(groups.get(r.plugin) ?? []), r]);
  const rank = (p: string) => (PLUGIN_ORDER.includes(p) ? PLUGIN_ORDER.indexOf(p) : PLUGIN_ORDER.length);
  return [...groups.entries()].sort((a, b) => rank(a[0]) - rank(b[0])).map(([plugin, rows]) => ({ plugin, name: PLUGIN_NAME[plugin] ?? plugin, rows }));
}

/** 点了就先画上（后端交回整张表再换成真的） */
export function setLevel(rows: PermRow[], tool: string, level: PermLevel): PermRow[] {
  return rows.map((r) => (r.tool === tool && canPick(r, level) ? { ...r, level } : r));
}
