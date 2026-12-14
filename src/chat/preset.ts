// 输入框下面那个预设显示哪个（2.0.0 第 15 期，站主 12-05 定）：对话默认预设可以被这段对话的选择覆盖。
// 对话里显示后端算好的 presetEffective；首页显示默认预设，发第一句前换过的作为这段新对话的覆盖。单测在 preset.test.ts。

/** 显示哪个、是不是换过（换过的旁边一颗小点，点了跟回默认）。
 *  override：这段对话（或首页还没发的）换过的，null 是跟着默认；effective：对话里后端交回的实际用的；fallback：对话默认预设。
 *  换过的预设后来删了：后端已经跟回默认（effective 不是它），不算换过 */
export function presetShown(x: { override: string | null; fallback: string | null | undefined; effective?: string | null }): { value: string; overridden: boolean } {
  const value = x.effective || x.override || x.fallback || "";
  return { value, overridden: !!x.override && (!x.effective || x.override === x.effective) };
}

/** 挑了一个预设（首页、对话里一样）：挑的就是 对话默认预设，等于跟回默认（不留覆盖，后端也存成 NULL） */
export function homePick(picked: string, fallback: string | null | undefined): string | null {
  return !picked || picked === fallback ? null : picked;
}
