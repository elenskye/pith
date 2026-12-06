// 输入框下面那个预设显示哪个（2.0.0 第 15 期，站主 12-05 定）：角色的预设最高；输入框下面换的只覆盖这段对话。
// 对话里显示后端算好的 presetEffective；首页显示所选角色的，发第一句前换过的作为这段新对话的覆盖。单测在 preset.test.ts。
import type { PresetView } from "@/shared/ipc";

/** 没设过预设的角色、新建角色默认用的：「日常 · Flash Max」（后端 presets::DAILY） */
export const DAILY = "daily";

/** 新建角色时预先填好的预设：Flash Max；预设里没有它就空着（空着存不了） */
export function defaultRolePreset(presets: Pick<PresetView, "id" | "name">[]): string {
  return presets.find((p) => p.id === DAILY)?.id ?? presets.find((p) => /flash max/i.test(p.name))?.id ?? "";
}

/** 显示哪个、是不是换过（换过的旁边一颗小点，点了跟回角色）。
 *  override：这段对话（或首页还没发的）换过的，null 是跟着角色；effective：对话里后端交回的实际用的；role：主角色的预设。
 *  换过的预设后来删了：后端已经跟回角色（effective 不是它），不算换过 */
export function presetShown(x: { override: string | null; role: string | null | undefined; effective?: string | null }): { value: string; overridden: boolean } {
  const value = x.effective || x.override || x.role || "";
  return { value, overridden: !!x.override && (!x.effective || x.override === x.effective) };
}

/** 挑了一个预设（首页、对话里一样）：挑的就是主角色自己的，等于跟回角色（不留覆盖，后端也存成 NULL） */
export function homePick(picked: string, role: string | null | undefined): string | null {
  return !picked || picked === role ? null : picked;
}

/** 首页的预设状态：picked 是站主 @ 的角色（null 用 base：Code 类项目是「编码」，别的是 Picky），override 是发第一句前换过的 */
export type HomePreset = { picked: string | null; base: string; override: string | null };
/** 只有站主自己的动作才改它：@ 换了角色、项目换了默认角色、挑预设、点小点跟回角色。
 *  发送时输入框收起 @ 小标签、没发出去再放回来，都不算换角色（以前会把覆盖悄悄清掉） */
export type HomeEvent = { kind: "role"; picked: string | null } | { kind: "base"; base: string } | { kind: "preset"; id: string; rolePreset: string | null | undefined } | { kind: "reset" };

export const homeRole = (s: HomePreset) => s.picked ?? s.base;

export function homePreset(s: HomePreset, e: HomeEvent): HomePreset {
  switch (e.kind) {
    case "role":
      return e.picked === s.picked ? s : { ...s, picked: e.picked, override: null };
    case "base":
      return e.base === s.base ? s : { ...s, base: e.base, override: s.picked ? s.override : null };
    case "preset":
      return { ...s, override: homePick(e.id, e.rolePreset) };
    case "reset":
      return { ...s, override: null };
  }
}
