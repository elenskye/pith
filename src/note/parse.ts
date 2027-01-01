// 阅读器的 Markdown：正文 → 语法树（mdast），画在 NoteBody。纯函数，node --test 直接测。
// CommonMark + GFM，加双链、公式（syntax.ts）、原文编号；汉字旁边的 **强调：** 也认（micromark-extension-cjk-friendly）。
// 正文是数据：原始 HTML 不解释，照字面当字；能点的网址只有 http、https、mailto。
import { fromMarkdown } from "mdast-util-from-markdown";
import { gfmFromMarkdown } from "mdast-util-gfm";
import { gfm } from "micromark-extension-gfm";
import { cjkFriendlyExtension } from "micromark-extension-cjk-friendly";
import type { Definition, FootnoteDefinition, Literal, Nodes, Parents, PhrasingContent, Root } from "mdast";
import { HELD_PIPE, syntax, toMdast, URL_TAIL, withBareUrl } from "./syntax.ts";

export interface Cite extends Literal {
  type: "cite";
  /** 括号和分隔照原文，编号单独成项 */
  parts: (string | { kind: "P" | "W"; n: number })[];
}
declare module "mdast" {
  interface PhrasingContentMap {
    cite: Cite;
  }
  interface RootContentMap {
    cite: Cite;
  }
}

export type Doc = {
  root: Root;
  /** [文字][编号] 的网址 */
  links: Map<string, Definition>;
  /** 脚注，按正文里第一次提到的顺序 */
  notes: { id: string; def: FootnoteDefinition }[];
  /** 正文里有公式：要载入公式库 */
  tex: boolean;
};

// 认法和 Rust 的 `kb::cite::cited` 一样，两边对同一份 cite-cases.json。范围的后一个可以不写字母（P12–15）；
// C1 是计算编号，和 P、W 写在一处时照字面留着
const ONE = String.raw`[PWCpwc][1-9]\d*(?:\s*[–—~～-]\s*[PWCpwc]?[1-9]\d*)?`;
const CITES = new RegExp(String.raw`([\[【]\s*${ONE}(?:\s*[,，;；、/／]\s*${ONE})*\s*[\]】])`);

/** 字里的 [P12]、[P12, W3] 切出来：偶数项是字，奇数项是编号 */
export function splitCites(text: string): (string | Cite)[] {
  return text.split(CITES).flatMap((part, i): (string | Cite)[] => {
    if (i % 2 === 0) return part ? [part] : [];
    let letter = "";
    const parts = part.split(/([PWCpwc]?[1-9]\d*)/).map((s, j): Cite["parts"][number] => {
      if (j % 2 === 0) return s;
      if (/\D/.test(s[0])) letter = s[0].toUpperCase();
      return letter === "C" ? s : { kind: letter as "P" | "W", n: Number(s.replace(/\D/, "")) };
    });
    return parts.some((p) => typeof p !== "string") ? [{ type: "cite", value: part, parts: parts.filter((p) => p !== "") }] : [part];
  });
}

/** 能点的外链；别的（javascript:、data:、file:……）交回 null */
export function safeUrl(url: string): string | null {
  const clean = url.trim();
  return /^(?:https?:\/\/[^\s/]|mailto:[^\s])/i.test(clean) && !/[\u0000-\u001f]/.test(clean) ? clean : null;
}

/** 正文里指向另一份 Markdown 的相对链接（技能的 references/x.md）→ Studio 相对路径；别的交回 null */
export function siblingPath(from: string, url: string): string | null {
  let rel = url.split(/[?#]/)[0];
  try {
    rel = decodeURIComponent(rel);
  } catch {}
  if (!/\.md$/i.test(rel) || /^[a-z][a-z\d+.-]*:/i.test(rel) || rel.startsWith("/") || rel.includes("\\")) return null;
  const out = from.split("/").slice(0, -1);
  for (const part of rel.split("/")) {
    if (part === "..") {
      if (!out.length) return null;
      out.pop();
    } else if (part && part !== ".") out.push(part);
  }
  return out.join("/");
}

/** 双链里的竖线（没转义的）先换成一个别处用不到的字，读完再换回来：是不是表格、代码由语法自己认 */
const holdPipes = (body: string) =>
  body.replace(/\[\[(?:[^[\]|\n]|\[[^[\]|\n]*\])+(?<!\\)\|(?:(?!\[\[)[^\]\n])*\]\]/g, (m) => m.replace("|", HELD_PIPE));

function putBack(node: Nodes) {
  for (const [key, value] of Object.entries(node)) if (typeof value === "string" && value.includes(HELD_PIPE)) Object.assign(node, { [key]: value.replaceAll(HELD_PIPE, "|") });
}

const CJK = String.raw`[\u2E80-\u303F\u3041-\u9FFF\uAC00-\uD7AF\uF900-\uFAFF\uFF00-\uFFEF“”‘’…—]`;
// 汉字之间的换行不留空格
const SOFT_BREAK = new RegExp(String.raw`(?<=${CJK})[ \t]*\n[ \t]*(?=${CJK})`, "g");

// 单个波浪号不当删除线：「10~20 元，30~40 元」
const GFM = withBareUrl(gfm({ singleTilde: false }));

// GFM 读完树再找一遍网址，补上语法漏掉的几种写法。一长串不带空白的 www._www._ 里，它从每个开头都重看到底，几万个要好几秒：
// 按「开头数 × 长度」估一下，太贵才关掉这一步（约 2,000 个 www._ 连着）
const TO_MDAST = gfmFromMarkdown();
const TO_MDAST_BARE = TO_MDAST.map((e) => (e.transforms ? { ...e, transforms: [] } : e));
const URL_START = /(?<![\da-z])(?:https?:\/\/|www\.)/gi;
const TOO_MANY = 2e7;
function crowded(text: string): boolean {
  let cost = 0;
  for (const [run] of text.matchAll(/(?<![^\t\n\r ])[^\t\n\r ]{1000,}/g)) cost += run.length * (run.match(URL_START)?.length ?? 0);
  return cost > TOO_MANY;
}

function tidy(parent: Parents, inLink: boolean, seen: { tex: boolean }) {
  const out: Nodes[] = [];
  for (const node of parent.children as Nodes[]) {
    if (node.type === "tex" || node.type === "texBlock") seen.tex = true;
    if (node.type === "text") {
      const value = node.value.replace(SOFT_BREAK, "");
      if (inLink) out.push({ ...node, value });
      else for (const p of splitCites(value)) out.push(typeof p === "string" ? { type: "text", value: p } : p);
      continue;
    }
    if (node.type === "link" && node.children.length === 1 && node.children[0].type === "text") {
      const shown = node.children[0].value;
      const at = shown.search(URL_TAIL);
      const bare = node.position && node.position.end.offset! - node.position.start.offset! === shown.length;
      if (bare && at > 0) {
        const cut = shown.length - at;
        out.push({ type: "link", url: node.url.slice(0, node.url.length - cut), children: [{ type: "text", value: shown.slice(0, at) }] });
        for (const p of splitCites(shown.slice(at))) out.push(typeof p === "string" ? { type: "text", value: p } : p);
        continue;
      }
    }
    if ("children" in node) tidy(node, inLink || node.type === "link" || node.type === "linkReference", seen);
    out.push(node);
  }
  parent.children = out as typeof parent.children;
}

function walk(node: Nodes, f: (n: Nodes) => void) {
  f(node);
  if ("children" in node) for (const c of node.children) walk(c, f);
}

export function parse(body: string): Doc {
  const text = body.replace(/\r\n?/g, "\n");
  const held = holdPipes(text);
  const root = fromMarkdown(held, {
    extensions: [GFM, cjkFriendlyExtension(), syntax(held)],
    mdastExtensions: [crowded(held) ? TO_MDAST_BARE : TO_MDAST, toMdast],
  });
  if (held !== text) walk(root, putBack);
  const seen = { tex: false };
  tidy(root, false, seen);
  const links = new Map<string, Definition>();
  const defs = new Map<string, FootnoteDefinition>();
  const order = new Set<string>();
  walk(root, (n) => {
    if (n.type === "definition" && !links.has(n.identifier)) links.set(n.identifier, n);
    else if (n.type === "footnoteDefinition" && !defs.has(n.identifier)) defs.set(n.identifier, n);
    else if (n.type === "footnoteReference") order.add(n.identifier);
  });
  return { root, links, notes: [...order].flatMap((id) => (defs.has(id) ? [{ id, def: defs.get(id)! }] : [])), tex: seen.tex };
}

/** 一个节点里的字（标记去掉） */
export function plain(node: Nodes | PhrasingContent): string {
  if (node.type === "break") return "\n";
  if ("value" in node) return node.value;
  if ("alt" in node) return node.alt ?? "";
  return "children" in node ? (node.children as Nodes[]).map(plain).join("") : "";
}

/** 比对用：只留字和数字，空白、标点、Markdown 标记都不算 */
export const letters = (s: string) => s.normalize("NFKC").toLowerCase().replace(/[^\p{L}\p{N}]+/gu, "");

/** 开头的小标题和题名是同一句：不重复画 */
export function dropTitle(root: Root, title: string): Root {
  const [first, ...rest] = root.children;
  return first?.type === "heading" && letters(plain(first)) === letters(title) ? { ...root, children: rest } : root;
}

/** 要定位的那句话在哪一块（一块一块的字，按正文顺序）。整句找不到时拿其中最长的一截再找；没有交回 -1 */
export function findQuote(blocks: string[], quote: string): number {
  const all = blocks.map(letters);
  const label = quote.replace(/\[\[[^\]|]*\|([^\]]*)\]\]/g, "$1").replace(/\]\(<?[^)]*>?\)/g, "]");
  const tries = [quote, label, ...label.split(/…|\.{3}|\n|[。！？；]|[.!?;]\s/).sort((a, b) => b.length - a.length)];
  for (const [i, t] of tries.entries()) {
    const want = letters(t);
    if (!want || (i > 1 && want.length < 4)) continue;
    const at = all.findIndex((b) => b.includes(want));
    if (at >= 0) return at;
  }
  return -1;
}
