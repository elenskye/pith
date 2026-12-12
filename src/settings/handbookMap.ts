// 设置 › Agent 说明书（2.0.0 第 15 期）要的纯函数：研究的循环六站怎么摆成一圈、技能卡的键。
// 数据都是后端 agent_handbook 交回的，这里只照着摆。单测在 handbookMap.test.ts。
import type { Handbook, HandbookSkill } from "@/shared/ipc";

/** 图的坐标系（viewBox）：宽 720、高 240；HTML 的圆钮照百分比放在同一处 */
export const VIEW = { w: 720, h: 240 };
/** 六站那一圈：椭圆 */
export const RING = { cx: VIEW.w / 2, cy: 120, rx: 232, ry: 84 };

/** 图上一站：loop:<id> */
export type NodeKey = `loop:${string}`;
export type Pt = { key: NodeKey; x: number; y: number };
export type Layout = { loop: Pt[]; ring: string; arrow: string };

/** 几站在椭圆上均匀排开：第一站在左上，顺着左边往下、再从右边上去，圈在顶上合拢 */
export function ringPoints(n: number): { x: number; y: number }[] {
  if (n <= 0) return [];
  const step = (2 * Math.PI) / n;
  const start = Math.PI / 2 + ((n - 1) / 2) * step;
  return Array.from({ length: n }, (_, k) => {
    const a = start - k * step;
    return { x: Math.round(RING.cx + RING.rx * Math.cos(a)), y: Math.round(RING.cy + RING.ry * Math.sin(a)) };
  });
}

export function layout(h: Pick<Handbook, "loop">): Layout {
  const loop = ringPoints(h.loop.length).map((p, i) => ({ ...p, key: `loop:${h.loop[i].id}` as NodeKey }));
  const { cx, cy, rx, ry } = RING;
  const ring = `M${cx - rx} ${cy}A${rx} ${ry} 0 1 0 ${cx + rx} ${cy}A${rx} ${ry} 0 1 0 ${cx - rx} ${cy}Z`;
  // 圈在顶上合拢的地方一个小箭头：从最后一站（右上）回到第一站（左上），朝左
  const top = cy - ry;
  const arrow = `M${cx + 5} ${top - 5}L${cx - 2} ${top}L${cx + 5} ${top + 5}`;
  return { loop, ring, arrow };
}

/** 新建技能时名字边打边整理（和后端一样：小写，空格、`_` 换成 `-`；别的照后端校验） */
export const tidySkillName = (raw: string) => raw.toLowerCase().replace(/[\s_]/g, "-").replace(/[^a-z0-9-]/g, "").replace(/-{2,}/g, "-").replace(/^-/, "").slice(0, 64);

/** 一张技能卡的键（同名的技能在不同来源里各是各的） */
export const skillKey = (s: Pick<HandbookSkill, "origin" | "name" | "project">) => `${s.origin}:${s.project ?? ""}:${s.name}`;
