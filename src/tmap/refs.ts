export function passageTitle(text: string): string {
  const [sentence] = text.trim().split(/[。？！；.!?;\r\n]/, 1);
  const chars = [...sentence.trim()];
  return chars.length > 40 ? `${chars.slice(0, 40).join("")}…` : chars.join("");
}

export function refsWithoutSources(refs: string[], removed: ReadonlySet<string>, refSources: ReadonlyMap<string, string>): string[] {
  return refs.filter((ref) => !removed.has(refSources.get(ref) ?? ""));
}
