// 阅读器在 CommonMark + GFM 之外多认的写法，做成 micromark 的扩展（不先在字符串上替换，代码里的才不会误认）：
// 双链 [[目标|显示字]]；公式 $…$、$$…$$、\(…\)、\[…\]；挨着中文的裸网址。
// 公式从严：认不准就当普通的字。钱数（$5、S$2）、转义的括号（\[注\]）比漏掉一个公式更常见。
import type { CompileContext, Extension as FromMarkdownExtension, Token } from "mdast-util-from-markdown";
import type { Code, Construct, ConstructRecord, Event, Extension, ParseContext, State, Token as Mark } from "micromark-util-types";
import type { Literal } from "mdast";

export interface WikiLink extends Literal {
  type: "wikiLink";
  /** 目标，照原文（去掉首尾空白）；value 是显示的字 */
  target: string;
}
export interface TexInline extends Literal {
  type: "tex";
  /** 单独成行的样子（$$、\[） */
  display: boolean;
}
export interface TexBlock extends Literal {
  type: "texBlock";
}

declare module "micromark-util-types" {
  interface TokenTypeMap {
    wikiLink: "wikiLink";
    tex: "tex";
    texBlock: "texBlock";
    texBlockFence: "texBlockFence";
    texBlockLine: "texBlockLine";
    literalAutolink: "literalAutolink";
    literalAutolinkHttp: "literalAutolinkHttp";
    literalAutolinkWww: "literalAutolinkWww";
  }
}
declare module "mdast" {
  interface PhrasingContentMap {
    wikiLink: WikiLink;
    tex: TexInline;
  }
  interface RootContentMap {
    wikiLink: WikiLink;
    tex: TexInline;
    texBlock: TexBlock;
  }
}

const DOLLAR = 36, PAREN_L = 40, PAREN_R = 41, BRACKET_L = 91, SLASH = 92, BRACKET_R = 93, PIPE = 124;
const eol = (c: Code) => c === null || c < -2;
const blank = (c: Code) => c === null || c < 0 || c === 32;
const digit = (c: Code) => c !== null && c >= 48 && c <= 57;
const alnum = (c: Code) => digit(c) || (c !== null && ((c >= 65 && c <= 90) || (c >= 97 && c <= 122)));
const shown = (c: Code) => (c === null || c < 0 ? " " : c === HELD ? "|" : String.fromCodePoint(c));
/** 一个公式最多多长：没收尾的 $$ 不用一路找到文末 */
const MAX_TEX = 8000;

/** 表格里 `[[目标|显示字]]` 的竖线先换成这个字（parse.ts），不然会被当成格子的边 */
export const HELD_PIPE = "\uFDD0";
const HELD = HELD_PIPE.charCodeAt(0);

/** 白扫过的地方：从 from 起的写法一直到 to 都没等到收尾，里面同一种开头的不用再扫。不记的话，一串没收尾的开头每个都扫到底 */
type Scanned = { from: number; to: number; /** 太长才停的，不是真到了头 */ cut?: boolean };
type Memo = { dead: Record<string, Scanned>; run?: Scanned & { text: string }; label?: { at: number; token: Mark }; clear?: Mark };
const memos = new WeakMap<ParseContext, Memo>();
function memoOf(parser: ParseContext): Memo {
  let memo = memos.get(parser);
  if (!memo) memos.set(parser, (memo = { dead: {} }));
  return memo;
}
const within = (at: number, scanned?: Scanned) => !!scanned && at >= scanned.from && at < scanned.to;

const WIDE = /[\u2E80-\u9FFF\uAC00-\uD7AF\uF900-\uFAFF\uFF00-\uFFEF]/;
const WIDE_POINT = /[\u3000-\u303F\uFF01-\uFF0F\uFF1A-\uFF1F]/;

/** 花括号里的字拿掉（\text{…}、\frac{总量}{人数}、W_{总}）；没配上对的照原样 */
function outside(tex: string): string {
  const out: string[] = [];
  const opens: number[] = [];
  for (const c of tex) {
    if (c === "}" && opens.length) out.length = opens.pop()!;
    else {
      if (c === "{") opens.push(out.length);
      out.push(c);
    }
  }
  return out.join("");
}

/** 括号里的字像不像公式 */
export function looksLikeTex(raw: string, fence: "$" | "$$" | "(" | "["): boolean {
  const tex = raw.trim();
  if (!tex) return false;
  // 花括号外面有汉字：要有等号之类（「利润 = 收入 - 成本」）、没有句读，不然是两个钱数中间的一句话
  const bare = outside(tex);
  if (WIDE.test(bare) && (WIDE_POINT.test(bare) || /^\d/.test(tex) || !/[\\^_=]/.test(bare))) return false;
  // 「$5 million and 10$」：数字后面跟着单词
  if (fence === "$" && /^\d[\d.,]*\s+[A-Za-z]{2,}/.test(tex)) return false;
  // 转义的括号：\(2020\)、\[12\]、\[Smith 2020\]
  if (fence === "(") return !/^[\d\s.,;–-]+$/.test(tex);
  if (fence === "[") return /[\\^_=+*/<>{}|]/.test(tex);
  return true;
}

/** 目标里可以有一层方括号，和 Rust 的 `notes::markdown::wiki_links` 同一个规矩 */
const wikiLink: Construct = {
  name: "wikiLink",
  tokenize(effects, ok, nok) {
    const self = this;
    const { dead } = memoOf(this.parser);
    const from = this.now().offset;
    let some = false;
    let label = false;
    const start: State = (c) => {
      if (within(from, dead.wiki)) return nok(c);
      effects.enter("wikiLink");
      effects.consume(c);
      return open;
    };
    const open: State = (c) => {
      if (c !== BRACKET_L) return nok(c);
      effects.consume(c);
      return inside;
    };
    const inside: State = (c) => {
      if (eol(c)) {
        dead.wiki = { from, to: self.now().offset };
        return nok(c);
      }
      if (c === BRACKET_R) {
        if (!some) return nok(c);
        effects.consume(c);
        return close;
      }
      if ((c === PIPE || c === HELD) && !label) {
        if (!some) return nok(c);
        label = true;
        effects.consume(c);
        return inside;
      }
      if (c === BRACKET_L && !label) {
        effects.consume(c);
        return nested;
      }
      if (!blank(c)) some = true;
      effects.consume(c);
      return inside;
    };
    const nested: State = (c) => {
      if (eol(c) || c === BRACKET_L || c === PIPE || c === HELD) return nok(c);
      effects.consume(c);
      if (c !== BRACKET_R) return nested;
      some = true;
      return inside;
    };
    const close: State = (c) => {
      if (c !== BRACKET_R) return nok(c);
      effects.consume(c);
      effects.exit("wikiLink");
      return ok;
    };
    return start;
  },
};

/** 行内公式。只在一行里找收尾 */
const texInline = (dollar: boolean): Construct => ({
  name: dollar ? "texDollar" : "texParen",
  // S$5、US$20 里的 $ 是钱
  previous: dollar ? (c) => c !== DOLLAR && !alnum(c) : undefined,
  tokenize(effects, ok, nok) {
    const self = this;
    const { dead } = memoOf(this.parser);
    const from = this.now().offset;
    let fence: "$" | "$$" | "(" | "[" = "$";
    let text = "";
    let last: Code = null;
    const never = (c: Code) => {
      dead[fence] = { from, to: self.now().offset };
      return nok(c);
    };
    // 收尾找到了、可是太远：离它更近的开头还有可能，远的不用再扫
    const far = (c: Code) => {
      dead[fence] = { from, to: self.now().offset - MAX_TEX - 4 };
      return nok(c);
    };
    const start: State = (c) => {
      effects.enter("tex");
      effects.consume(c);
      return dollar ? second : bracket;
    };
    const bracket: State = (c) => {
      if (c !== PAREN_L && c !== BRACKET_L) return nok(c);
      fence = c === PAREN_L ? "(" : "[";
      if (within(from, dead[fence])) return nok(c);
      effects.consume(c);
      return inside;
    };
    const second: State = (c) => {
      if (c === DOLLAR) {
        fence = "$$";
        if (within(from, dead[fence])) return nok(c);
        effects.consume(c);
        return inside;
      }
      return blank(c) ? nok(c) : inside(c);
    };
    const take = (c: NonNullable<Code>, next: State): State => {
      text += shown(c);
      last = c;
      effects.consume(c);
      return next;
    };
    const inside: State = (c) => {
      if (eol(c) || c === null) return never(c);
      if (c === SLASH) return take(c, escaped);
      if (c === DOLLAR && dollar) {
        if (fence === "$" && blank(last)) return nok(c);
        effects.consume(c);
        return fence === "$" ? after : close;
      }
      return take(c, inside);
    };
    const escaped: State = (c) => {
      if (eol(c) || c === null) return never(c);
      if (!dollar && c === (fence === "(" ? PAREN_R : BRACKET_R)) {
        text = text.slice(0, -1);
        effects.consume(c);
        return done;
      }
      return take(c, inside);
    };
    const close: State = (c) => {
      if (c !== DOLLAR) return nok(c);
      effects.consume(c);
      return done;
    };
    // 收尾的 $ 后面紧跟数字、$：是下一个钱数的开头
    const after: State = (c) => (digit(c) || c === DOLLAR ? nok(c) : done(c));
    const done: State = (c) => {
      if (text.length > MAX_TEX) return far(c);
      if (!looksLikeTex(text, fence)) return nok(c);
      effects.exit("tex");
      return ok(c);
    };
    return start;
  },
});

/** 下一行还在同一个容器（引用、列表）里 */
const sameContainer: Construct = {
  partial: true,
  tokenize(effects, ok, nok) {
    const self = this;
    const next: State = (c) => (self.parser.lazy[self.now().line] ? nok(c) : ok(c));
    return (c) => {
      if (c === null) return nok(c);
      effects.enter("lineEnding");
      effects.consume(c);
      effects.exit("lineEnding");
      return next;
    };
  },
};

/** 在原文里先看一眼：从 from 起的公式块够不够得着收尾。宁可多认，真假由 texBlock 自己扫。`lead` 是每行前面最多几个字归容器（引用、列表） */
function closes(source: string, from: number, lead: number, bracket: boolean): boolean {
  const [open, shut] = bracket ? [SLASH, BRACKET_R] : [DOLLAR, DOLLAR];
  const at = (i: number) => source.charCodeAt(i);
  let size = 0;
  for (let i = from + 2; i < source.length && size <= MAX_TEX; i++) {
    const c = at(i);
    if (c === 10) {
      for (let n = lead; n > 0 && /[ \t>]/.test(source[i + 1]); n--) i++;
      continue;
    }
    if (c === open && at(i + 1) === shut) {
      let end = i + 2;
      while (at(end) === 32 || at(end) === 9) end++;
      if (end >= source.length || at(end) === 10) return true;
    }
    // 反斜杠带着后面那个字，和 texBlock 一样算一个
    if (c === SLASH && at(i + 1) !== 10) i++;
    size++;
  }
  return false;
}

/** 单独成段的公式：$$ 或 \[ 开头，可以跨行，收尾后面不能再有字；没收尾的不算 */
const texBlock = (source: string): Construct => ({
  name: "texBlock",
  concrete: true,
  tokenize(effects, ok, nok) {
    const self = this;
    const { dead } = memoOf(this.parser);
    const { offset: from, column } = this.now();
    let bracket = false;
    let line = false;
    let text = "";
    let size = 0;
    const start: State = (c) => {
      bracket = c === SLASH;
      effects.enter("texBlock");
      effects.enter("texBlockFence");
      effects.consume(c);
      return open;
    };
    const open: State = (c) => {
      if (c !== (bracket ? BRACKET_L : DOLLAR)) return nok(c);
      effects.consume(c);
      effects.exit("texBlockFence");
      return begin;
    };
    const begin: State = (c) => {
      // 段落中间另起一行的 \[注\] 不断开段落
      if (self.interrupt && !bracket) return ok(c);
      const scanned = dead[bracket ? "blockBracket" : "blockDollar"];
      return within(from, scanned) && !(scanned.cut && closes(source, from, column - 1, bracket)) ? nok(c) : inside(c);
    };
    const never: State = (c) => {
      dead[bracket ? "blockBracket" : "blockDollar"] = { from, to: self.now().offset, cut: size > MAX_TEX };
      return nok(c);
    };
    const endLine = () => {
      if (line) effects.exit("texBlockLine");
      line = false;
    };
    const inside: State = (c) => {
      if (c === null || size > MAX_TEX) return never(c);
      if (eol(c)) {
        endLine();
        text += "\n";
        return effects.attempt(sameContainer, inside, never)(c);
      }
      if (c === (bracket ? SLASH : DOLLAR)) {
        endLine();
        return effects.attempt(closing(bracket), done, other)(c);
      }
      return other(c);
    };
    const other: State = (c) => {
      if (!line) effects.enter("texBlockLine");
      line = true;
      size++;
      text += shown(c);
      effects.consume(c);
      // 反斜杠后面那个字一起收下：\\]、\$ 不是收尾
      return c === SLASH ? pair : inside;
    };
    const pair: State = (c) => {
      if (eol(c)) return inside(c);
      text += shown(c);
      effects.consume(c);
      return inside;
    };
    const done: State = (c) => {
      if (!looksLikeTex(text, bracket ? "[" : "$$")) return nok(c);
      effects.exit("texBlock");
      return ok(c);
    };
    return start;
  },
});

const closing = (bracket: boolean): Construct => ({
  partial: true,
  tokenize(effects, ok, nok) {
    const start: State = (c) => {
      effects.enter("texBlockFence");
      effects.consume(c);
      return second;
    };
    const second: State = (c) => {
      if (c !== (bracket ? BRACKET_R : DOLLAR)) return nok(c);
      effects.consume(c);
      return tail;
    };
    const tail: State = (c) => {
      if (!eol(c)) {
        if (!blank(c)) return nok(c);
        effects.consume(c);
        return tail;
      }
      effects.exit("texBlockFence");
      return ok(c);
    };
    return start;
  },
});

/** 裸网址后面紧跟的中文不是网址的一部分 */
export const URL_TAIL = /[\u2E80-\u9FFF\uAC00-\uD7AF\uF900-\uFAFF\uFF00-\uFFEF“”‘’…—]/;

/** GFM 自带的裸网址只在空格处停，会把「网址，还有[讲义](…)」整个吞进去：换成自己的，碰到汉字和中文标点就停 */
export function withBareUrl(extension: Extension): Extension {
  const text: ConstructRecord = {};
  for (const [code, list] of Object.entries(extension.text ?? {})) {
    text[Number(code)] = [list ?? []].flat().filter((c) => c.name !== "protocolAutolink" && c.name !== "wwwAutolink");
  }
  for (const code of "hHwW") (text[code.charCodeAt(0)] as Construct[]).push(bareUrl);
  return { ...extension, text };
}

const HOST = /^(?:https?:\/\/|www\.)[a-z\d](?:[-\w.]{0,252}[a-z\d])?(?::\d+)?(?=$|[^\w.-])/i;

/** 一串字开头的网址有几个字；句末的标点、没配对的右括号不算 */
function urlLength(s: string): number {
  const host = HOST.exec(s)?.[0].length ?? 0;
  const url = /[/?#]/.test(s[host] ?? "") ? s : s.slice(0, host);
  // 多出来几个右括号
  let extra = 0;
  for (const c of url) extra += c === ")" ? 1 : c === "(" ? -1 : 0;
  let end = url.length;
  for (; end; end--) {
    const c = url[end - 1];
    if (c === ")" && extra > 0) extra--;
    else if (c === ";") {
      // &amp; 这样的整个去掉
      let at = end - 1;
      while (/[a-z\d]/i.test(url[at - 1])) at--;
      if (at < end - 1 && url[at - 1] === "&") end = at;
    } else if (!/[!"'*,.:?_~]/.test(c)) break;
  }
  return end;
}

/** 在 [文字](网址) 的方括号里：外面已经是链接。往回找到上次找过的地方就停 */
function inLabel(events: Event[], memo: Memo): boolean {
  const { label } = memo;
  if (label && !label.token._balanced && events[label.at]?.[1] === label.token) return true;
  for (let i = events.length; i--; ) {
    const token = events[i][1];
    if ((token.type === "labelLink" || token.type === "labelImage") && !token._balanced) {
      memo.label = { at: i, token };
      return true;
    }
    if (token === memo.clear) break;
  }
  memo.clear = events.at(-1)?.[1];
  return false;
}

const bareUrl: Construct = {
  name: "bareUrl",
  previous: (code) => code === null || code < 0 || !/[a-z\d]/i.test(String.fromCharCode(code)),
  tokenize(effects, ok, nok) {
    const { events } = this;
    const memo = memoOf(this.parser);
    let left = 0;
    let kind: "literalAutolinkHttp" | "literalAutolinkWww" = "literalAutolinkHttp";
    const scan: Construct = {
      partial: true,
      tokenize(effects, ok, nok) {
        const from = this.now().offset;
        let s = "";
        const known: State = (code) => {
          const rest = memo.run!.text.slice(from - memo.run!.from);
          // 先问便宜的：一长串里每个开头都数到底就慢了
          if (!HOST.test(rest) || inLabel(events, memo)) return nok(code);
          left = urlLength(rest);
          return ok(code);
        };
        if (within(from, memo.run)) return known;
        const next: State = (code) => {
          // 不换行空格、全角空格这些也是空白（论文、Word 里粘来的）
          const ends = code === null || code <= 32 || code === 60 || /\s/.test(String.fromCharCode(code)) || URL_TAIL.test(String.fromCharCode(code));
          if (s.length < 4 && ends) return nok(code);
          if (s.length === 4 && !/^(?:http|www\.)$/i.test(s)) return nok(code);
          if (ends) {
            memo.run = { from, to: from + s.length, text: s };
            return known(code);
          }
          s += String.fromCharCode(code);
          effects.consume(code);
          return next;
        };
        return next;
      },
    };
    const take: State = (code) => {
      effects.consume(code);
      if (--left) return take;
      effects.exit(kind);
      effects.exit("literalAutolink");
      return ok;
    };
    return (code) => {
      if (code === 87 || code === 119) kind = "literalAutolinkWww";
      effects.enter("literalAutolink");
      effects.enter(kind);
      return effects.check(scan, take, nok)(code);
    };
  },
};

/** `source` 就是要读的那份（换行只有 \n） */
export const syntax = (source: string): Extension => {
  const block = texBlock(source.replace(/^\uFEFF/, ""));
  return { flow: { [DOLLAR]: block, [SLASH]: block }, text: { [DOLLAR]: texInline(true), [SLASH]: texInline(false), [BRACKET_L]: wikiLink } };
};

export const toMdast: FromMarkdownExtension = {
  enter: {
    wikiLink(this: CompileContext, token: Token) {
      // 表格里的竖线要写成 \|
      const [, target, label] = /^((?:[^|\\]|\\(?!\|))*)(?:\\?\|(.*))?$/s.exec(this.sliceSerialize(token).slice(2, -2).replace(HELD_PIPE, "|")) ?? [];
      const to = (target ?? "").trim();
      this.enter({ type: "wikiLink", target: to, value: label?.trim() || to }, token);
    },
    tex(this: CompileContext, token: Token) {
      const raw = this.sliceSerialize(token);
      const wide = raw.startsWith("$$") || raw.startsWith("\\");
      this.enter({ type: "tex", display: raw.startsWith("$$") || raw.startsWith("\\["), value: raw.slice(wide ? 2 : 1, wide ? -2 : -1).trim() }, token);
    },
    texBlock(this: CompileContext, token: Token) {
      this.enter({ type: "texBlock", value: "" }, token);
    },
  },
  exit: {
    wikiLink(this: CompileContext, token: Token) {
      this.exit(token);
    },
    tex(this: CompileContext, token: Token) {
      this.exit(token);
    },
    texBlockLine(this: CompileContext, token: Token) {
      const node = this.stack[this.stack.length - 1] as unknown as TexBlock;
      // 一行里可能分成几截
      const from = node.position!.end;
      node.value += (node.value && from && from.line !== token.start.line ? "\n" : "") + this.sliceSerialize(token);
      node.position!.end = { ...token.end };
    },
    texBlock(this: CompileContext, token: Token) {
      const node = this.stack[this.stack.length - 1] as unknown as TexBlock;
      node.value = node.value.trim();
      this.exit(token);
    },
  },
};
