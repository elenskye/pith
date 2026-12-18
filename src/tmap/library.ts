/** 新图按改动时间排在手动顺序之前；已删的名字不参与排序。 */
export function mergeOrder<T extends { name: string; modified: string }>(maps: T[], names: string[]): T[] {
  const rank = new Map(names.map((name, index) => [name, index]));
  return [...maps].sort((a, b) => {
    const first = rank.get(a.name), second = rank.get(b.name);
    if (first === undefined && second === undefined) return b.modified.localeCompare(a.modified);
    return (first ?? -1) - (second ?? -1);
  });
}

export function moveMap(names: string[], from: number, to: number): string[] {
  if (from === to || from < 0 || from >= names.length || to < 0 || to >= names.length) return names;
  const next = [...names];
  next.splice(to, 0, ...next.splice(from, 1));
  return next;
}
