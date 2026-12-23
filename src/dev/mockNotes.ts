// 阅读器（note_read）的样例：几篇合成的 Markdown。?mock 里点脉上的笔记、⌘K 搜「抽样」都到这里。
import { apply } from "@/note/form";
import type { Fill, GraphNode, NoteDoc, NoteLink } from "@/shared/ipc";
import { mockForms } from "./mockForms";

type Sample = Partial<Omit<NoteDoc, "path" | "body" | "links">> & { body: string };

const samples: Record<string, Sample> = {
  "Notes/分工受市场范围限制.md": {
    kind: "note", id: "n-20261213-0001", claim: "分工受市场范围限制", confidence: "高", as_of: "1776",
    client: "ChatGPT", model: "gpt-6.2-sol", created: "2026-12-13T15:30+08:00", updated: "2026-12-20T09:12+08:00", supersedes: ["n-20261201-0004"],
    body: `# 分工受市场范围限制

## 结论

**市场越大，分工能分得越细。** 一个人专做一件事的前提，是他能把用不完的那部分换成别人的东西 [P12]。市场太小时，没有人敢只做一件事。

## 依据

| 地方 | 市场多大 | 分工到什么程度 | 产量（枚/天） |
| :--- | :---: | :--- | ---: |
| 苏格兰高地的农户 | 方圆几里 | 自己当屠户、面包师、酿酒师 | — |
| 单干的别针匠 | 一个村 | 一个人做完十八道工序 | 20 |
| 别针工厂 | 沿海和内河 | 十个人各做一两道，见 [[别针工厂：分工让产量翻几倍\\|别针工厂]] | 48,000 |

水运打开的市场比陆运大得多[^水运]，所以分工先在沿海、沿河的地方出现，再慢慢往内陆走 [P13, P14]：

1. 先是大城市里出现只做一件事的行当
   - 搬运工，见[[为什么搬运工只在大城市有活干]]
   - 专做钉子的铁匠
     - 一天能做 2,300 枚
     - 前提是卖得掉
2. 再是同一件东西拆成几道工序
3. 最后机器替掉其中几道

## 写成式子

把市场大小记作 $S$，分工的层数 $n$ 随它增加，但每多分一层都要付协调的成本 $c$：

$$
n^* = \\arg\\max_{n \\ge 1} \\left[ S \\cdot \\left( 1 - \\frac{1}{n} \\right) - c\\,n \\right] = \\sqrt{\\frac{S}{c}}
$$

所以 $S$ 变成四倍，层数只翻一倍。运费从 $5 降到 $2 时，$S$ 会先涨。

## 条件和例外

> 分工受交换能力大小的限制，也就是受市场范围的限制。
>
> > 换成今天的话：不是想分多细就能分多细。

- [x] 核对第三章的原文
- [x] 对照 [[分工、市场和城市]]
- [ ] 查 [[十八世纪的运河里程]] 有没有数据

~~运费是唯一的原因。~~ 关税、货币和治安也算，网上的讨论见 https://example.org/smith/ch3，还有[一份讲义](<https://example.org/notes/division of labour.pdf>) [W3]。

---

算法很短：

\`\`\`python
def layers(market: float, cost: float) -> int:
    """市场越大，分得越细；最少一层。"""
    return max(1, round((market / cost) ** 0.5))
\`\`\`

## 相关

- [[看不见的手]]
- [[Reports/分工与市场|报告：分工与市场]]
- [[Maps/读《国富论》]]

[^水运]: 六到八个人驾一条船，运的货抵得上五十辆大车、一百个人和四百匹马 [P14]。
`,
  },
  "Notes/别针工厂：分工让产量翻几倍.md": {
    kind: "note", id: "n-20261213-0002", claim: "别针工厂：分工让产量翻几倍", confidence: "中", client: "Claude", model: "claude-opus-5-5", updated: "2026-12-14T10:00+08:00",
    body: `## 结论

十个人分工，一天能做四万八千枚；各做各的，一人一天也许一枚都做不出来 [P5]。

## 依据

三个原因：

1. 熟练
2. 省下换活的时间
3. 用上了机器

回到 [[分工受市场范围限制]]。
`,
  },
  "Notes/分工没有上限.md": {
    kind: "note", id: "n-20261201-0004", claim: "分工没有上限", confidence: "低", client: "Gemini", updated: "2026-12-01T20:00+08:00", superseded_by: ["n-20261213-0001"],
    body: "## 结论\n\n只要愿意，分工可以一直细下去。\n\n## 依据\n\n没有找到原文支持。\n",
  },
  "Notes/看不见的手.md": {
    kind: "note", id: "n-20261213-0005", confidence: "中", client: "Muse", updated: "2026-12-15T08:00+08:00", as_of: "2026-12-15",
    claim: "「看不见的手」在《国富论》里只出现过一次，说的是商人偏爱把资本留在国内，后人才把它读成整个市场会自动把一切安排好",
    body: "# 看不见的手\n\n## 结论\n\n原文只有一处，讲的是**资本留在国内**，不是整个市场。\n\n## 依据\n\n第四篇第二章 [P21、P22]。\n\n<details><summary>原始 HTML 照字面显示</summary></details>\n\n![第四篇的扉页](images/title-page.png)\n",
  },
  "Notes/抽样误差的估计.md": {
    kind: "note", id: "n-20261213-0009", claim: "抽样误差的估计", confidence: "高", client: "ChatGPT", updated: "2026-12-13T15:42+08:00",
    body: `## 结论

样本量翻四倍，误差才减一半。

## 依据

标准误差是 \\(\\sigma / \\sqrt{n}\\)，95% 置信区间：

\\[
\\bar{x} \\pm 1.96 \\cdot \\frac{\\sigma}{\\sqrt{n}}
\\]

| $n$ | 100 | 400 | 1,600 | 6,400 | 25,600 | 102,400 | 409,600 | 1,638,400 | 6,553,600 | 26,214,400 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 误差 | 9.8% | 4.9% | 2.45% | 1.23% | 0.61% | 0.31% | 0.15% | 0.08% | 0.04% | 0.02% |

## 怎么用

抽样分布的标准差可以估计抽样误差。总体方差不知道时，用样本方差代替。

## 相关

[[抽样设计讨论]]
`,
  },
  "Chats/Claude/抽样设计讨论.md": {
    kind: "chat", id: "c-20261213-0001", title: "抽样设计讨论", client: "Claude", model: "claude-opus-5-5", created: "2026-12-13", updated: "2026-12-13T16:20+08:00",
    body: `**问了什么：**怎样比较分层抽样和简单随机抽样？

**得出什么：**层内差异小、层间差异大时，分层抽样的误差更小；写进了 [[抽样误差的估计]]。

**还没解决：**
- 层怎么分
- 每层抽多少
`,
  },
  "Skills/抽样分析/SKILL.md": {
    kind: "skill", title: "抽样分析",
    body: "# 抽样分析\n\n先核对样本覆盖率，再算置信区间。步骤见 [references/steps.md](references/steps.md)。\n\n## 什么时候用\n\n- 拿到一份抽样数据\n- 要报误差\n",
  },
  "Skills/抽样分析/references/steps.md": { kind: "file", title: "三步", body: "# 三步\n\n1. 看覆盖率\n2. 算标准误差\n3. 报区间\n\n回到 [技能](../SKILL.md)。\n" },
};

const extra: (NoteLink & { id?: string; where?: () => string | undefined })[] = [
  { kind: "report", key: "Reports/分工与市场", title: "分工与市场" },
  { kind: "map", key: "Maps/读《国富论》", title: "读《国富论》" },
];
const nameOf = (path: string) => path.replace(/\.md$/, "").split("/").at(-1)!;

function resolve(target: string, graph: GraphNode[]): NoteLink | null {
  const bare = target.split("#")[0].trim().replace(/\.md$/, "");
  const path = Object.keys(samples).find((p) => samples[p].id === bare || p === `${bare}.md` || (!bare.includes("/") && nameOf(p) === bare));
  if (path && !["skill", "file", "form"].includes(samples[path].kind!)) return { kind: samples[path].kind as "note" | "chat", key: path, title: samples[path].claim ?? samples[path].title ?? nameOf(path) };
  const at = extra.find((x) => x.key === bare || x.id === bare);
  if (at) {
    const key = at.where ? at.where() : at.key;
    return key ? { kind: at.kind, key, title: at.title } : null;
  }
  const node = graph.find((n) => n.kind === "note" && (n.key === `${bare}.md` || nameOf(n.key) === bare));
  return node ? { kind: "note", key: node.key, title: node.title } : null;
}

/** 在页面里改、删样例，看开着的阅读器跟不跟：改完发 studio-changed */
export function changeMockNote(path: string, body: string | null) {
  if (body === null) delete samples[path];
  else samples[path] = { ...samples[path], body };
}

/** 实验页存的快照也读得到。正文的双链写实验的编号，`where` 找它现在的文件夹：改了名也点得开 */
export function addMockSnapshot(path: string, id: string, claim: string, title: string, lab: { id: string } & Record<string, unknown>, where: (id: string) => string | undefined) {
  extra.push({ kind: "lab", id: lab.id, key: "", where: () => { const name = where(lab.id); return name && `WonderLab/${name}`; }, title });
  samples[path] = { kind: "note", id, claim, confidence: "中", client: "Pith", created: new Date().toISOString(), updated: new Date().toISOString(), lab, body: `## 结论\n\n${claim}\n\n## 依据\n\n实验 [[${lab.id}|${title}]]。\n` };
}

for (const [path, { title, form }] of Object.entries(mockForms)) samples[path] = { kind: "form", title, form, client: "Claude", updated: "2026-12-23T16:00+08:00", body: JSON.stringify(form) };

export function mockNoteFill(path: string, rev: string, fill: Fill, graph: GraphNode[]): NoteDoc {
  if (mockNoteRead(path, graph).rev !== rev) throw "内容刚改过，请再点一次。";
  const form = apply(samples[path].form!, fill);
  samples[path] = { ...samples[path], form, body: JSON.stringify(form) };
  return mockNoteRead(path, graph);
}

export function mockNoteRead(target: string, graph: GraphNode[]): NoteDoc {
  const bare = target.split("#")[0].trim();
  const path = [target, `${target}.md`].find((p) => samples[p]) ?? resolve(target, graph)?.key;
  if (!path || !/\.md$/.test(path)) throw bare.includes("..") ? "文件位置不对。" : "找不到文件。";
  // 图上别的点没有写样例：给一篇短的
  const s: Sample = samples[path] ?? { kind: path.startsWith("Chats/") ? "chat" : "note", client: "Claude", updated: "2026-12-10T12:00+08:00", body: "## 结论\n\n这一篇只有一句话。\n\n## 相关\n\n[[分工受市场范围限制]]\n" };
  const links: NoteDoc["links"] = {};
  for (const m of s.body.matchAll(/\[\[([^\]|\\]+)(?:\\?\|[^\]]*)?\]\]/g)) links[m[1].trim()] = resolve(m[1], graph);
  for (const id of [...(s.supersedes ?? []), ...(s.superseded_by ?? [])]) links[id] = resolve(id, graph);
  return {
    path, rev: s.body, kind: s.kind ?? "note", id: s.id ?? null, title: s.claim ?? s.title ?? nameOf(path), claim: s.claim ?? null,
    confidence: s.confidence ?? null, as_of: s.as_of ?? null, client: s.client ?? null, model: s.model ?? null,
    created: s.created ?? null, updated: s.updated ?? null, supersedes: s.supersedes ?? null, superseded_by: s.superseded_by ?? null,
    lab: s.lab ?? null, body: s.body, form: s.form ?? null, links,
  };
}
