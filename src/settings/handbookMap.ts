// 设置 › Agent 说明书（2.0.0 第 15 期）要的纯函数：图怎么摆（角色一排、七站一圈、子代理一排、站和它靠的角色或子代理之间的细线）、
// 技能按来源分组。数据都是后端 agent_handbook 交回的，这里只照着摆。单测在 handbookMap.test.ts。
import type { Handbook, HandbookSkill, LoopUse } from "@/shared/ipc";

/** 图的坐标系（viewBox）：宽 720、高 440；HTML 的圆钮照百分比放在同一处 */
export const VIEW = { w: 720, h: 440 };
const ROW_TOP = 56;
const ROW_BOTTOM = VIEW.h - 56;
/** 七站那一圈：椭圆 */
export const RING = { cx: VIEW.w / 2, cy: 220, rx: 232, ry: 84 };

/** 图上一个点：role:<uid>、crew:<kind>、loop:<id> */
export type NodeKey = `role:${string}` | `crew:${string}` | `loop:${string}`;
export type Pt = { key: NodeKey; x: number; y: number };
export type Edge = { from: NodeKey; to: NodeKey; d: string };
export type Layout = { roles: Pt[]; crew: Pt[]; loop: Pt[]; edges: Edge[]; ring: string; arrow: string };

/** 一排 n 个，均匀铺开（两头各留半格） */
function row(n: number, y: number): { x: number; y: number }[] {
  return Array.from({ length: n }, (_, i) => ({ x: Math.round((VIEW.w * (i + 0.5)) / n), y }));
}

/** 七站在椭圆上均匀排开：第一站在左上，顺着左边往下、底下居中的是正中那一站（读），再从右边上去，圈在顶上合拢 */
export function ringPoints(n: number): { x: number; y: number }[] {
  if (n <= 0) return [];
  const step = (2 * Math.PI) / n;
  const start = Math.PI / 2 + ((n - 1) / 2) * step;
  return Array.from({ length: n }, (_, k) => {
    const a = start - k * step;
    return { x: Math.round(RING.cx + RING.rx * Math.cos(a)), y: Math.round(RING.cy + RING.ry * Math.sin(a)) };
  });
}

/** 一站连到哪个点：靠的是说明书里有的子代理、角色才连（工具、功能写在那一站的卡里）。图上的细线和站卡里能点过去的是同一份 */
export function edgeTarget(u: LoopUse, h: Pick<Handbook, "roles" | "crew">): NodeKey | null {
  if (u.kind === "crew" && h.crew.some((c) => c.kind === u.id)) return `crew:${u.id}`;
  if (u.kind === "role" && h.roles.some((r) => r.uid === u.id)) return `role:${u.id}`;
  return null;
}

/** 竖着的一根 S 形细线 */
const curve = (a: { x: number; y: number }, b: { x: number; y: number }) => {
  const my = Math.round((a.y + b.y) / 2);
  return `M${a.x} ${a.y}C${a.x} ${my} ${b.x} ${my} ${b.x} ${b.y}`;
};

/** Picky（uid pith）排第一，别的照后端给的顺序 */
export function orderRoles<T extends { uid: string }>(roles: T[]): T[] {
  return [...roles.filter((r) => r.uid === "pith"), ...roles.filter((r) => r.uid !== "pith")];
}

export function layout(h: Pick<Handbook, "roles" | "crew" | "loop">): Layout {
  const roles = orderRoles(h.roles);
  const rp = row(roles.length, ROW_TOP).map((p, i) => ({ ...p, key: `role:${roles[i].uid}` as NodeKey }));
  const cp = row(h.crew.length, ROW_BOTTOM).map((p, i) => ({ ...p, key: `crew:${h.crew[i].kind}` as NodeKey }));
  const lp = ringPoints(h.loop.length).map((p, i) => ({ ...p, key: `loop:${h.loop[i].id}` as NodeKey }));
  const at = new Map<NodeKey, Pt>([...rp, ...cp, ...lp].map((p) => [p.key, p]));
  const edges: Edge[] = [];
  h.loop.forEach((s, i) => {
    const seen = new Set<NodeKey>();
    for (const u of s.uses) {
      const to = edgeTarget(u, h);
      const b = to && at.get(to);
      if (!to || !b || seen.has(to)) continue;
      seen.add(to);
      edges.push({ from: lp[i].key, to, d: curve(lp[i], b) });
    }
  });
  const { cx, cy, rx, ry } = RING;
  const ring = `M${cx - rx} ${cy}A${rx} ${ry} 0 1 0 ${cx + rx} ${cy}A${rx} ${ry} 0 1 0 ${cx - rx} ${cy}Z`;
  // 圈在顶上合拢的地方一个小箭头：从最后一站（右上）回到第一站（左上），朝左
  const top = cy - ry;
  const arrow = `M${cx + 5} ${top - 5}L${cx - 2} ${top}L${cx + 5} ${top + 5}`;
  return { roles: rp, crew: cp, loop: lp, edges, ring, arrow };
}

/** 和选中的那个连着的点（含自己）：图上它们亮，别的淡 */
export function linked(edges: Edge[], key: NodeKey | null): Set<NodeKey> {
  const out = new Set<NodeKey>();
  if (!key) return out;
  out.add(key);
  for (const e of edges) {
    if (e.from === key) out.add(e.to);
    if (e.to === key) out.add(e.from);
  }
  return out;
}

export type SkillGroup = { key: string; origin: HandbookSkill["origin"]; project?: string; skills: HandbookSkill[] };

/** 技能卡片墙按来源分组：自带、你的、项目的（一个项目一组，照出现的先后）；空的组不出，「你的」总在（新建的「＋」在它最后） */
export function groupSkills(skills: HandbookSkill[]): SkillGroup[] {
  const groups: SkillGroup[] = [
    { key: "builtin", origin: "builtin", skills: skills.filter((s) => s.origin === "builtin") },
    { key: "user", origin: "user", skills: skills.filter((s) => s.origin === "user") },
  ];
  const projects: string[] = [];
  for (const s of skills) if (s.origin === "project" && !projects.includes(s.project ?? "")) projects.push(s.project ?? "");
  for (const p of projects) groups.push({ key: `project:${p}`, origin: "project", project: p || undefined, skills: skills.filter((s) => s.origin === "project" && (s.project ?? "") === p) });
  return groups.filter((g) => g.skills.length > 0 || g.origin === "user");
}

/** 新建技能时名字边打边整理（和后端一样：小写，空格、`_` 换成 `-`；别的照后端校验） */
export const tidySkillName = (raw: string) => raw.toLowerCase().replace(/[\s_]/g, "-");

/** 一张技能卡的键（同名的技能在不同来源里各是各的） */
export const skillKey = (s: Pick<HandbookSkill, "origin" | "name" | "project">) => `${s.origin}:${s.project ?? ""}:${s.name}`;
