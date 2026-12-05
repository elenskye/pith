// 报告页、报告卡、导出要的纯函数（2.0.0 第 16 期）：去掉编号、取前几句、块里有哪些编号、块写成回答那一套 Markdown、来源按等级排。
// 不碰界面和 IPC，单测在 text.test.ts。
import type { ReportBlock, ReportSource, ReportTier } from "@/shared/ipc";
import { chartRefs, refOf } from "./chart.ts";

/** 去掉出处编号：原编号 [P12] [W3] [C1]、换过的 [3]、几个挤在一起的 [P1, W2]，全角的【】也认 */
export const stripRefs = (s: string) => s.replace(/\s*[[【](?:[PWC]?\d+[\s,，、–-]*)+[\]】]/g, "");

/** 前 n 句（。！？!? 断句；英文的句点要后面跟空白才算，21.3% 里的点不算） */
export function firstSentences(s: string, n = 2): string {
  const out: string[] = [];
  let cur = "";
  const chars = [...s.trim()];
  for (let i = 0; i < chars.length && out.length < n; i++) {
    const ch = chars[i];
    cur += ch;
    if (/[。！？!?]/.test(ch) || (ch === "." && (i === chars.length - 1 || /\s/.test(chars[i + 1])))) {
      out.push(cur.trim());
      cur = "";
    }
  }
  if (out.length < n && cur.trim()) out.push(cur.trim());
  return out.join(/[⺀-鿿]/.test(s) ? "" : " ");
}

/** 一段字里的旁注号（[3]、[3][5]） */
export function numsIn(text: string): number[] {
  return [...text.matchAll(/\[(\d+)\]/g)].map((m) => Number(m[1]));
}

/** 一块里有哪些旁注号：字里的 [n]、引文的 ref、图上的点 */
export function blockRefs(b: ReportBlock): number[] {
  const out = new Set<number>();
  const add = (t: string) => numsIn(t).forEach((n) => out.add(n));
  switch (b.type) {
    case "heading":
    case "para":
      add(b.text);
      break;
    case "quote": {
      add(b.text);
      const r = refOf(b.ref);
      if (r && /^\d+$/.test(r)) out.add(Number(r));
      break;
    }
    case "list":
      b.items.forEach(add);
      break;
    case "table":
      [...b.head, ...b.rows.flat()].forEach(add);
      break;
    case "figure":
      chartRefs(b).forEach((r) => /^\d+$/.test(r) && out.add(Number(r)));
      break;
  }
  return [...out];
}

const cell = (s: string) => s.replace(/\|/g, "／").replace(/\n/g, " ");

/** 字块写成回答那一套 Markdown（MarkdownView 的 Block、导出的 HTML 都照它画）；图不在这里 */
export function blockMarkdown(b: ReportBlock): string {
  switch (b.type) {
    case "heading":
      return `## ${b.text}`;
    case "para":
      return b.text;
    case "quote": {
      const r = refOf(b.ref);
      const tail = r && !b.text.includes(`[${r}]`) ? ` [${r}]` : "";
      return b.text
        .split("\n")
        .map((l, i, all) => `> ${l}${i === all.length - 1 ? tail : ""}`)
        .join("\n");
    }
    case "list":
      return b.items.map((t) => `- ${t.replace(/\n/g, " ")}`).join("\n");
    case "table": {
      const head = `| ${b.head.map(cell).join(" | ")} |`;
      const div = `| ${b.head.map(() => "---").join(" | ")} |`;
      return [head, div, ...b.rows.map((r) => `| ${r.map(cell).join(" | ")} |`)].join("\n");
    }
    case "figure":
      return "";
  }
}

export const TIERS: ReportTier[] = ["high", "medium", "low"];
/** 三档的名字（权限表那样表头写一次，圆点悬停出名字） */
export const TIER_NAME: Record<ReportTier, string> = { high: "高", medium: "中", low: "低" };

/** 来源按等级排（高、中、低），同一档照编号；没编号的排在同档最后，再照原来的先后 */
/** 来源下面那一行：生产者的中文名 · 理由（理由里已经写了名字就不重复） */
export function sourceWhy(s: Pick<ReportSource, "label" | "reason">): string {
  const label = s.label?.trim() ?? "";
  const reason = s.reason?.trim() ?? "";
  if (!label) return reason;
  if (!reason || reason.startsWith(label)) return reason || label;
  return `${label} · ${reason}`;
}

export function sortSources(sources: ReportSource[]): ReportSource[] {
  const rank = (t: ReportTier) => (TIERS.indexOf(t) < 0 ? TIERS.length : TIERS.indexOf(t));
  return sources
    .map((s, i) => ({ s, i }))
    .sort((a, b) => rank(a.s.tier) - rank(b.s.tier) || (a.s.n ?? Infinity) - (b.s.n ?? Infinity) || a.i - b.i)
    .map((x) => x.s);
}

/** 文件名里不能有的字换掉（导出的 HTML 不由这里命名，只给页面上用） */
/** 只认 http、https 的网址：别的写法（javascript:、file: ……）不出链接 */
export const webUrl = (u: string | null | undefined): string | null => (u && /^https?:\/\/\S+$/i.test(u.trim()) ? u.trim() : null);

export const safeName = (s: string) => s.replace(/[\\/:*?"<>|\n\r]+/g, " ").trim().slice(0, 80) || "报告";
