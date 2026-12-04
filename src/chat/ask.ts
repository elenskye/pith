// ASK 卡两处共用的小东西（正等着的 AskPanel、问过的 AskedLine）。
const RECOMMENDED = /\s*(（推荐）|\(Recommended\))$/;

/** 选项的字和「推荐」小标签 */
export function labelOf(label: string): { text: string; recommended: boolean } {
  const text = label.replace(RECOMMENDED, "");
  return { text, recommended: text !== label };
}
