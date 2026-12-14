/** 第一句：中英文句末标点和换行断句，两边都是数字的点是小数点；超过 40 个字截到 39 个加省略号 */
export function passageTitle(text: string): string {
  const [sentence] = text.trim().split(/[。？！；!?;\r\n]|(?<!\d)\.|\.(?!\d)/, 1);
  const chars = [...sentence.trim()];
  return chars.length > 40 ? `${chars.slice(0, 39).join("")}…` : chars.join("");
}

export function refsWithoutSources(refs: string[], removed: ReadonlySet<string>, refSources: ReadonlyMap<string, string>): string[] {
  return refs.filter((ref) => !removed.has(refSources.get(ref) ?? ""));
}
