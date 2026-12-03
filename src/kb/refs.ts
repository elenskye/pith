// 字里的段落编号 [P123]、[P1, P2]（外面的 Agent 写的报告、存下的回答）切出来，面板里画成能点的（2.0.0 第 4 期）

/** 切成几段：字是 string，编号那一段是编号的数组 */
export function splitRefs(text: string): (string | number[])[] {
  return text
    .split(/(\[P\d+(?:\s*[,，、]\s*P\d+)*\])/)
    .map((part, i) => (i % 2 ? [...part.matchAll(/P(\d+)/g)].map((x) => Number(x[1])) : part))
    .filter((p) => p !== "");
}
