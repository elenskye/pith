// 回答的轻量 Markdown：一段文字拆成小标题、列表、普通的几行（Reply 照它画）。单独放一个文件，node --test 能直接测。
const LIST = /^\s*([-*•]|\d+[.、)])\s+/;
/** 单独一行的小标题：# 开头（「### 标题」，模型也常写「###标题」；单个 # 要带空格，免得把「#暂存箱」当标题；结尾的 # 去掉），
 *  或者整行加粗（「**1. 核心论证**」）。level：# 的个数，整行加粗算 3 */
const headOf = (l: string): { text: string; level: number } | null => {
  const h = /^\s*(#{1,6})(?:\s+|(?<=##)(?=[^#\s]))(.*?)\s*#*\s*$/.exec(l);
  if (h && h[2].trim()) return { text: h[2].trim(), level: h[1].length };
  const b = /^\*\*([^*]+)\*\*[:：]?$/.exec(l.trim());
  return b ? { text: b[1], level: 3 } : null;
};
/** 单独一行的分隔线：---、***、___（中间可以有空格） */
const RULE = /^\s*([-*_])(?:\s*\1){2,}\s*$/;

export type Seg =
  | { kind: "head"; text: string; level: number }
  | { kind: "rule" }
  | { kind: "list"; ordered: boolean; items: string[] }
  | { kind: "quote"; lines: string[] }
  | { kind: "table"; head: string[] | null; rows: string[][] }
  | { kind: "code"; lang: string; lines: string[] }
  | { kind: "p"; lines: string[] };

/** 围栏代码块的开头、结尾：``` 或 ~~~，后面可以带一串说明（语言，也认带空格、中文的：「```jsx demo」「```示例」）。
 *  和 Rust 的 `chat::run::paragraphs` 同一个规矩：说明里只能是字母、数字和 `+#.-_ `；同一种围栏的下一行就是收尾，带不带说明都算 */
const FENCE = /^(```|~~~)([\p{Alphabetic}\p{N}+#.\-_ ]*)$/u;
const fenceOf = (l: string): { mark: string; lang: string } | null => {
  const m = FENCE.exec(l.trim());
  return m ? { mark: m[1], lang: m[2].trim().split(" ")[0] } : null;
};

/** 回答拆成段：空行隔开，但围栏代码块里的空行不算（Rust 的 `chat::run::paragraphs` 是同一个规矩） */
export function paragraphsOf(text: string): string[] {
  const out: string[] = [];
  let cur: string[] = [];
  let fence: string | null = null;
  const flush = () => {
    const t = cur.join("\n").trim();
    if (t) out.push(t);
    cur = [];
  };
  for (const l of text.split("\n")) {
    const f = fenceOf(l);
    if (f) fence = fence === null ? f.mark : f.mark === fence ? null : fence;
    if (fence === null && !f && !l.trim()) flush();
    else cur.push(l);
  }
  flush();
  return out;
}

/** 表格的一行：「| a | b |」（模型常用来列清单，1.3.0 第 7 期在真窗口里看到画成了一串竖线）；至少两格 */
const ROW = /^\s*\|.*\|\s*$/;
/** 表头下面的分隔行：| --- | :---: | */
const DIVIDER = /^\s*\|?\s*:?-{3,}:?\s*(\|\s*:?-{3,}:?\s*)+\|?\s*$/;
const cells = (l: string) => l.trim().replace(/^\|/, "").replace(/\|$/, "").split("|").map((c) => c.trim());

/** 一段文字拆成几截：小标题、列表（- 或 1.）、「>」引文、普通的几行。模型常常只用单个换行把它们隔开 */
export function segments(text: string): Seg[] {
  const out: Seg[] = [];
  let code: { kind: "code"; lang: string; lines: string[]; fence: string } | null = null;
  for (const l of text.split("\n")) {
    // 围栏代码块：原样收着（空行、缩进、# 都不当 Markdown），到同样的围栏为止；没收尾的到这一段结束
    const f = fenceOf(l);
    if (code) {
      if (f && f.mark === code.fence) {
        out.push({ kind: "code", lang: code.lang, lines: code.lines });
        code = null;
      } else code.lines.push(l);
      continue;
    }
    if (f) {
      code = { kind: "code", lang: f.lang, lines: [], fence: f.mark };
      continue;
    }
    if (!l.trim()) continue;
    const last = out[out.length - 1];
    const head = headOf(l);
    const quote = /^\s*>\s?(.*)$/.exec(l);
    if (ROW.test(l) && cells(l).length >= 2) {
      // 连着的几行是一张表；第二行是分隔行，第一行就是表头
      if (DIVIDER.test(l)) {
        if (last?.kind === "table" && !last.head && last.rows.length === 1) last.head = last.rows.pop()!;
        continue;
      }
      if (last?.kind === "table") last.rows.push(cells(l));
      else out.push({ kind: "table", head: null, rows: [cells(l)] });
    } else if (RULE.test(l)) out.push({ kind: "rule" });
    else if (quote) {
      // 「>」引文：连着的几行是一段；空的「>」行只是分隔
      if (!quote[1].trim()) continue;
      if (last?.kind === "quote") last.lines.push(quote[1]);
      else out.push({ kind: "quote", lines: [quote[1]] });
    } else if (head !== null) out.push({ kind: "head", ...head });
    else if (LIST.test(l)) {
      const ordered = /^\s*\d/.test(l);
      const item = l.replace(LIST, "");
      if (last?.kind === "list" && last.ordered === ordered) last.items.push(item);
      else out.push({ kind: "list", ordered, items: [item] });
    } else if (last?.kind === "p") last.lines.push(l);
    else out.push({ kind: "p", lines: [l] });
  }
  if (code) out.push({ kind: "code", lang: code.lang, lines: code.lines });
  return out;
}

const REF = String.raw`(?<!\\)\[\d+\]`;
const WRAPPED = new RegExp(String.raw`[（(]\s*((?:${REF}[\s,，、;；]*)*${REF})\s*[）)]`, "g");
const SPACE_BEFORE = new RegExp(String.raw`(?<=\S)[ \t ]+(${REF})`, "g");
const SPACE_AFTER = new RegExp(String.raw`(${REF})[ \t ]+(?=[⺀-鿿　-〿＀-￯])`, "g");

/** 编号贴着字画（只动怎么画，不动存下的字）：外面只包着一对括号的不画括号（模型爱写「（[2]）」，上标外面再套括号是多余的）；
 *  编号前面的空格不画；后面紧跟汉字、全角标点的空格也不画。行内代码里的不动；`\[2]` 不是编号（见 plainRefs） */
export function tidyRefs(text: string): string {
  return text
    .split(/(`[^`]+`)/g)
    .map((part, i) =>
      i % 2
        ? part
        : part
            .replace(WRAPPED, (_, refs: string) => refs.replace(/[\s,，、;；]+/g, ""))
            .replace(SPACE_BEFORE, "$1")
            .replace(SPACE_AFTER, "$1"),
    )
    .join("");
}

/** 模型自己写的方括号数字（论文的参考文献号之类，不是引用；存的时候前面加了反斜杠，Rust `cite::escape_bare`）照字面画 */
export const plainRefs = (text: string) => text.replace(/\\(\[\d+\])/g, "$1");
