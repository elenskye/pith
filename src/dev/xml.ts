// 够用的小 XML 读法：浏览器里是 DOMParser，Node 里没有，只为喂 src/lab/shell/svg.ts 的 `clean`（测试、云端预检用）。读不通就抛。
import type { AttrLike, NodeLike } from "../lab/shell/svg.ts";

const ENTITIES: Record<string, string> = { lt: "<", gt: ">", amp: "&", quot: '"', apos: "'" };
const SPACES: Record<string, string> = { xmlns: "http://www.w3.org/2000/xmlns/", xml: "http://www.w3.org/XML/1998/namespace" };
/** XML 不许出现的字符 */
const BANNED = /[^\t\n\r -\uD7FF\uE000-\uFFFD\u{10000}-\u{10FFFF}]/u;

function plain(text: string): string {
  return text.replace(/&([^;&]*;)?/g, (all, name: string | undefined) => {
    const key = name?.slice(0, -1) ?? "";
    const code = /^#(?:x([0-9a-fA-F]+)|([0-9]+))$/.exec(key);
    const out = code ? String.fromCodePoint(code[1] ? parseInt(code[1], 16) : Number(code[2])) : Object.hasOwn(ENTITIES, key) ? ENTITIES[key] : "";
    if (!out || BANNED.test(out)) throw new Error(`没有实体 ${all}`);
    return out;
  });
}

type Open = { name: string; ns: Record<string, string>; kids: NodeLike[] };

export function parseXml(text: string): NodeLike {
  if (BANNED.test(text)) throw new Error("有不许出现的字符");
  const top: Open = { name: "", ns: SPACES, kids: [] };
  const stack = [top];
  let at = 0;
  const take = (re: RegExp) => {
    re.lastIndex = at;
    const m = re.exec(text);
    if (m) at = re.lastIndex;
    return m;
  };
  take(/<\?xml\s[^]*?\?>/y);
  while (at < text.length) {
    const now = stack.at(-1)!;
    const note = take(/<!--([^]*?)-->/y);
    if (note) {
      if (note[1].includes("--") || note[1].endsWith("-")) throw new Error("注释里有 --");
      continue;
    }
    const close = take(/<\/([\w:.-]+)\s*>/y);
    if (close) {
      if (stack.length === 1 || close[1] !== now.name) throw new Error(`</${close[1]}> 没配上`);
      stack.pop();
      continue;
    }
    const open = take(/<([A-Za-z_][\w:.-]*)((?:\s+[A-Za-z_][\w:.-]*\s*=\s*(?:"[^"<]*"|'[^'<]*'))*)\s*(\/?)>/y);
    if (open) {
      // 属性里的换行、制表符照 XML 当空格
      const pairs = [...open[2].matchAll(/([\w:.-]+)\s*=\s*(?:"([^"]*)"|'([^']*)')/g)]
        .map((m): [string, string] => [m[1], plain((m[2] ?? m[3]).replace(/\r\n|[\t\r\n]/g, " "))]);
      if (new Set(pairs.map(([key]) => key)).size < pairs.length) throw new Error(`<${open[1]}> 的属性重复`);
      const ns = { ...now.ns };
      for (const [key, value] of pairs) if (key === "xmlns" || key.startsWith("xmlns:")) ns[key === "xmlns" ? "" : key.slice(6)] = value;
      const split = (name: string): [string | null, string] => {
        const [first, ...rest] = name.split(":");
        if (!rest.length) return [null, name];
        if (rest.length > 1 || !Object.hasOwn(ns, first)) throw new Error(`没有命名空间 ${first}`);
        return [ns[first], rest[0]];
      };
      const attributes: AttrLike[] = pairs.map(([name, value]) => {
        const [space, localName] = split(name);
        return { name, localName, value, namespaceURI: name === "xmlns" ? SPACES.xmlns : space };
      });
      const [space, localName] = split(open[1]);
      const kids: NodeLike[] = [];
      now.kids.push({ nodeType: 1, nodeValue: null, localName, namespaceURI: space ?? (ns[""] || null), attributes, childNodes: kids });
      if (!open[3]) stack.push({ name: open[1], ns, kids });
      continue;
    }
    const raw = take(/<!\[CDATA\[([^]*?)\]\]>/y);
    const words = raw ?? take(/[^<]+/y);
    if (!words) throw new Error(`第 ${text.slice(0, at).split("\n").length} 行读不通：${text.slice(at, at + 30)}`);
    if (stack.length > 1) {
      if (!raw && words[0].includes("]]>")) throw new Error("字里有 ]]>");
      now.kids.push({ nodeType: raw ? 4 : 3, nodeValue: raw ? raw[1] : plain(words[0]), childNodes: [] });
    } else if (raw || words[0].trim()) throw new Error("最外层只能有一个元素");
  }
  if (stack.length > 1) throw new Error(`<${stack.at(-1)!.name}> 没收尾`);
  if (top.kids.length !== 1) throw new Error("最外层要正好一个元素");
  return top.kids[0];
}
