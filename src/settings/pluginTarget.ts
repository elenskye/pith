// 从别处跳进设置 › 插件、直接打开某一张（说明书里点工具、输入框 / 单子的「插件库…」）：先记下要开哪张，再换到那一页；
// 页面出来（或已经开着）时取走。
import type { Nav } from "@/app/nav";

/** tab：哪个页签；open：插件名（插件页签）或技能卡的键（skillKey，技能页签） */
export type PluginTarget = { tab: "plugins" | "skills"; open?: string };

let pending: PluginTarget | null = null;
const subs = new Set<() => void>();

export function openPlugins(nav: Pick<Nav, "openSettings">, t: PluginTarget = { tab: "plugins" }) {
  pending = t;
  subs.forEach((f) => f());
  nav.openSettings("plugins");
}

/** 取走要开的那张（没有是 null） */
export function takeTarget(): PluginTarget | null {
  const t = pending;
  pending = null;
  return t;
}

/** 页面开着时又跳过来：叫它再取一次 */
export function onTarget(f: () => void): () => void {
  subs.add(f);
  return () => void subs.delete(f);
}
