import type { GraphKind } from "../shared/ipc.ts";
import { CHARTS } from "./data.ts";
import { DEFAULT_FORCES, type Forces } from "./sim.ts";

type Group = { id: number; query: string; color: number };
export type Adjustment = Forces & {
  search: string; kinds: Record<GraphKind, boolean>; orphans: boolean;
  byKind: boolean; groups: Group[]; arrows: boolean; names: boolean; textFade: number; linkWidth: number;
};
export const DEFAULT_ADJUSTMENT: Adjustment = {
  ...DEFAULT_FORCES, search: "", kinds: { note: true, source: true, report: true, chat: true, map: true, deck: true, lab: true },
  orphans: true, byKind: false, groups: [], arrows: false, names: true, textFade: .5, linkWidth: .5,
};

export const ADJUSTMENT_KEY = "ui.mai.adjustment";
export const PANEL_KEY = "mai.panel";
export const MOST_GROUPS = 6;

/** 存着的调节：一项一项认，认不出的、后来新加的用默认。搜索词不记（下次打开会以为点丢了） */
export function readAdjustment(text: string | null): Adjustment {
  let saved: Record<string, unknown>;
  try {
    saved = Object(JSON.parse(text ?? "{}"));
  } catch {
    return DEFAULT_ADJUSTMENT;
  }
  const out: Record<string, unknown> = { ...DEFAULT_ADJUSTMENT };
  for (const [key, initial] of Object.entries(DEFAULT_ADJUSTMENT)) {
    const value = saved[key];
    if (typeof initial === "boolean" && typeof value === "boolean") out[key] = value;
    if (typeof initial === "number" && typeof value === "number") out[key] = Math.min(1, Math.max(0, value));
  }
  const kinds = Object(saved.kinds);
  out.kinds = Object.fromEntries(Object.keys(DEFAULT_ADJUSTMENT.kinds).map((kind) => [kind, kinds[kind as GraphKind] !== false]));
  // 编号重新发，新建的接着往后数
  out.groups = (Array.isArray(saved.groups) ? saved.groups : [])
    .filter((g) => typeof g?.query === "string" && Number.isInteger(g.color) && g.color >= 1 && g.color <= CHARTS)
    .slice(0, MOST_GROUPS)
    .map(({ query, color }, id) => ({ id, query, color }));
  return out as Adjustment;
}

export function loadAdjustment() {
  try {
    return readAdjustment(localStorage.getItem(ADJUSTMENT_KEY));
  } catch {
    return DEFAULT_ADJUSTMENT;
  }
}

export function saveAdjustment({ search: _, ...rest }: Adjustment) {
  try {
    localStorage.setItem(ADJUSTMENT_KEY, JSON.stringify(rest));
  } catch {
    // 存不下就只在这次打开里有效
  }
}
