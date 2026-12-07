// 设置 › 插件的流程图（2.0.0 之后补 0047「插件库」）：plugin.json 的 pith.flow 摆成一张从左往右的图。纯函数，单测在 flowLayout.test.ts。
// 步骤一个圆（字多就是胶囊），判断一个菱形：「否」那支接着往右走，「是」那支抬到上面一道；一支以「回到」结尾的不汇合，
// 从它那里拱一道弧回到那一步的头顶。每段线、每个节点按出现的先后编号（order），前端照它一段段长出来。
import type { FlowNode } from "@/shared/ipc";

/** 圆的半径、菱形的半对角、节点之间的空、上面那一道比主线高多少 */
export const FLOW = { r: 19, d: 24, gap: 26, lane: 64, pad: 14 };

export type FlowBox = { key: string; kind: "step" | "branch"; label: string; x: number; y: number; w: number; h: number; order: number; skill?: string; heading?: string };
export type FlowSeg = { key: string; d: string; order: number; back?: boolean };
export type FlowTag = { key: string; text: "是" | "否"; x: number; y: number; order: number };
export type FlowLayout = { boxes: FlowBox[]; segs: FlowSeg[]; tags: FlowTag[]; view: { x: number; y: number; w: number; h: number }; last: number };

/** 线从哪出来：pt 是接下一个节点的点，up 是要拱回去时从哪起（节点的头顶、菱形的上角） */
type Out = { pt: { x: number; y: number }; up: { x: number; y: number } };

const r1 = (v: number) => Math.round(v * 10) / 10;

/** 一步的宽：一个字是圆，多了是胶囊 */
export function stepWidth(label: string): number {
  const n = [...label].length;
  return n <= 1 ? FLOW.r * 2 : Math.max(FLOW.r * 2, n * 15 + 22);
}

/** 两点之间：同一高度一条直线；不同高度一道肘弯（先竖后横，或先横后竖） */
function link(a: { x: number; y: number }, b: { x: number; y: number }, vertical: boolean): string {
  if (Math.abs(a.y - b.y) < 0.5) return `M${r1(a.x)} ${r1(a.y)}H${r1(b.x)}`;
  return vertical ? `M${r1(a.x)} ${r1(a.y)}Q${r1(a.x)} ${r1(b.y)} ${r1(b.x)} ${r1(b.y)}` : `M${r1(a.x)} ${r1(a.y)}Q${r1(b.x - FLOW.gap / 2)} ${r1(a.y)} ${r1(b.x - FLOW.gap / 2)} ${r1((a.y + b.y) / 2)}T${r1(b.x)} ${r1(b.y)}`;
}

export function layoutFlow(flow: FlowNode[]): FlowLayout {
  const boxes: FlowBox[] = [];
  const segs: FlowSeg[] = [];
  const tags: FlowTag[] = [];
  const backs: { from: { x: number; y: number }; to: string; key: string }[] = [];
  let order = 0;
  let id = 0;

  /** 摆一列：从 x 起、在 y 这一道；from 是接进来的线头（几支汇合就有几个）。交回出去的线头和下一个节点能放的 x */
  const place = (list: FlowNode[], x: number, y: number, from: (Out & { vertical?: boolean })[]): { outs: Out[]; x: number } => {
    let outs: (Out & { vertical?: boolean })[] = from;
    for (const n of list) {
      const key = `n${id++}`;
      if (n.kind === "back") {
        for (const o of outs) backs.push({ from: o.up, to: n.to, key });
        outs = [];
        continue;
      }
      const w = n.kind === "step" ? stepWidth(n.heading) : FLOW.d * 2;
      const h = n.kind === "step" ? FLOW.r * 2 : FLOW.d * 2;
      for (const [i, o] of outs.entries()) segs.push({ key: `${key}-in${i}`, d: link(o.pt, { x, y }, !!o.vertical), order: order++ });
      const box: FlowBox = { key, kind: n.kind, label: n.kind === "step" ? n.heading : n.label, x, y, w, h, order: order++ };
      if (n.kind === "step") Object.assign(box, { skill: n.skill, heading: n.heading });
      boxes.push(box);
      if (n.kind === "step") {
        outs = [{ pt: { x: x + w, y }, up: { x: x + w / 2, y: y - h / 2 } }];
        x += w + FLOW.gap;
        continue;
      }
      // 判断：「否」从右角接着往右，「是」从上角抬到上面一道
      const cx = x + FLOW.d;
      const next = x + w + FLOW.gap;
      const top = { x: cx, y: y - FLOW.d };
      tags.push({ key: `${key}-no`, text: "否", x: x + w + 7, y: y - 8, order });
      tags.push({ key: `${key}-yes`, text: "是", x: cx + 9, y: y - FLOW.d - 9, order });
      const no = place(n.no, next, y, [{ pt: { x: x + w, y }, up: top }]);
      const yes = place(n.yes, next, y - FLOW.lane, [{ pt: top, up: top, vertical: true }]);
      outs = [...no.outs, ...yes.outs];
      x = Math.max(no.x, yes.x);
    }
    return { outs, x };
  };

  const { x: end } = place(flow, 0, 0, []);
  // 拱回去的弧：从起点往上拱，落在那一步的头顶，最后补一个小箭头
  let arcTop = 0;
  for (const b of backs) {
    const target = boxes.find((x) => x.kind === "step" && x.heading === b.to);
    if (!target) continue;
    const t = { x: target.x + target.w / 2, y: target.y - target.h / 2 - 3 };
    const peak = Math.min(b.from.y, t.y) - 26 - Math.abs(b.from.x - t.x) * 0.12;
    // 两个控制点同高的三次曲线，最高处是起点和控制点的 1:3
    arcTop = Math.min(arcTop, 0.25 * Math.min(b.from.y, t.y) + 0.75 * peak);
    segs.push({ key: `${b.key}-back`, d: `M${r1(b.from.x)} ${r1(b.from.y)}C${r1(b.from.x)} ${r1(peak)} ${r1(t.x)} ${r1(peak)} ${r1(t.x)} ${r1(t.y)}M${r1(t.x - 4)} ${r1(t.y - 6)}L${r1(t.x)} ${r1(t.y)}L${r1(t.x + 4)} ${r1(t.y - 6)}`, order: order++, back: true });
  }
  const tops = boxes.map((b) => b.y - b.h / 2);
  const minY = Math.min(arcTop, ...tops, ...tags.map((t) => t.y - 8));
  const maxY = Math.max(0, ...boxes.map((b) => b.y + b.h / 2));
  const w = Math.max(0, end - FLOW.gap);
  return { boxes, segs, tags, view: { x: -FLOW.pad, y: r1(minY - FLOW.pad), w: r1(w + FLOW.pad * 2), h: r1(maxY - minY + FLOW.pad * 2) }, last: order };
}

/** 技能里一个小标题下面那一节（到下一个同级或更高的小标题为止），不含小标题那一行 */
export function sectionOf(body: string, heading: string): string {
  const lines = body.split("\n");
  const at = lines.findIndex((l) => /^#{1,6} /.test(l.trim()) && l.trim().replace(/^#+ /, "").trim() === heading);
  if (at < 0) return "";
  const level = /^#+/.exec(lines[at].trim())![0].length;
  const out: string[] = [];
  for (const l of lines.slice(at + 1)) {
    const m = /^(#{1,6}) /.exec(l.trim());
    if (m && m[1].length <= level) break;
    out.push(l);
  }
  return out.join("\n").trim();
}
