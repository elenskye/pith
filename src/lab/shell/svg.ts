// 画布交回的 SVG 不直接放进页面：照白名单（../svg.json，和检查器同一张）一个个重建，表外的一处都不收，整帧不画。
// 核对只看结构（DOM 的 Element 正好合用），测试里不用浏览器也能跑。
import table from "../svg.json" with { type: "json" };

const SVG = "http://www.w3.org/2000/svg";
const XMLNS = "http://www.w3.org/2000/xmlns/";

export type AttrLike = { localName: string; name: string; namespaceURI: string | null; value: string };
export type NodeLike = {
  nodeType: number;
  nodeValue: string | null;
  localName?: string;
  namespaceURI?: string | null;
  attributes?: ArrayLike<AttrLike>;
  childNodes: ArrayLike<NodeLike>;
};

const values = new Map(Object.entries(table.values).map(([name, pattern]) => [name, new RegExp(`^(?:${pattern})$`, "u")]));
const common = new Map(Object.entries(table.common));
const elements = new Map(Object.entries(table.elements).map(([name, own]) => [name, new Map(Object.entries(own as Record<string, string>))]));

export class Unsafe extends Error {}

function viewBox(value: string): boolean {
  const parts = value.split(/[ ,]+/).filter(Boolean).map(Number);
  return parts.length === 4 && parts.every((n) => Number.isFinite(n) && Math.abs(n) <= 10_000) && parts[2] > 0 && parts[3] > 0;
}

/** 核对过的一个元素：名字、属性、里面的元素和字 */
export type Clean = { name: string; attrs: [string, string][]; kids: (Clean | string)[] };

/** 核对一帧，不过就抛 */
export function clean(root: NodeLike): Clean {
  const ids = new Set<string>();
  const refs = new Set<string>();
  let nodes = 0;
  const walk = (node: NodeLike, depth: number): Clean => {
    const name = node.localName ?? "";
    const own = elements.get(name);
    if (!own || (node.namespaceURI && node.namespaceURI !== SVG)) throw new Unsafe(`不收 <${name}>`);
    if (depth > table.limits.depth) throw new Unsafe("嵌得太深");
    if (++nodes > table.limits.nodes) throw new Unsafe("元素太多");
    if ((name === "svg") !== (depth === 1)) throw new Unsafe("<svg> 只能是最外层");
    const attrs: [string, string][] = [];
    for (const attr of Array.from(node.attributes ?? [])) {
      // 命名空间的声明不带过去
      if (attr.namespaceURI === XMLNS) continue;
      const rule = attr.namespaceURI ? undefined : (own.get(attr.localName) ?? common.get(attr.localName));
      if (!rule || !values.get(rule)?.test(attr.value)) throw new Unsafe(`<${name}> 不收 ${attr.name}`);
      if (attr.localName === "id") {
        if (ids.has(attr.value)) throw new Unsafe("id 重复");
        ids.add(attr.value);
      }
      const ref = /^url\(#(.+)\)$/.exec(attr.value);
      if (ref) refs.add(ref[1]);
      attrs.push([attr.localName, attr.value]);
    }
    if (depth === 1 && !viewBox(attrs.find(([key]) => key === "viewBox")?.[1] ?? "")) throw new Unsafe("viewBox 不对");
    const kids: (Clean | string)[] = [];
    for (const kid of Array.from(node.childNodes)) {
      if (kid.nodeType === 1) kids.push(walk(kid, depth + 1));
      else if (kid.nodeType === 3 || kid.nodeType === 4) kids.push(kid.nodeValue ?? "");
    }
    return { name, attrs, kids };
  };
  const out = walk(root, 1);
  for (const ref of refs) if (!ids.has(ref)) throw new Unsafe("url(#…) 指到了外面");
  return out;
}

/** 按 UTF-8 字节数，和检查器一样 */
const tooLong = (text: string) => text.length > table.limits.chars || (text.length * 3 > table.limits.chars && new TextEncoder().encode(text).length > table.limits.chars);

/** 每个 id 和指它的 `url(#…)` 前面加上 `prefix`：几张图放进同一页才不会串（表里没有别的引用写法） */
export function scoped({ name, attrs, kids }: Clean, prefix: string): Clean {
  const own = ([key, value]: [string, string]): [string, string] => [key, key === "id" ? prefix + value : value.replace(/^url\(#(.+)\)$/, (_, id: string) => `url(#${prefix}${id})`)];
  return { name, attrs: attrs.map(own), kids: kids.map((kid) => typeof kid === "string" ? kid : scoped(kid, prefix)) };
}

/** 模型交回的字符串 → 新建的 SVG 元素；同一页里不止一张时给 `prefix`，一张一个 */
export function rebuild(text: string, prefix = ""): SVGSVGElement {
  // 声明里能写实体，先挡掉
  if (tooLong(text) || /<!DOCTYPE/i.test(text)) throw new Unsafe("不收");
  const doc = new DOMParser().parseFromString(text, "image/svg+xml");
  if (doc.getElementsByTagName("parsererror").length || !doc.documentElement) throw new Unsafe("不是合规的 XML");
  const make = ({ name, attrs, kids }: Clean): SVGElement => {
    const el = document.createElementNS(SVG, name);
    for (const [key, value] of attrs) el.setAttribute(key, value);
    for (const kid of kids) el.append(typeof kid === "string" ? kid : make(kid));
    return el;
  };
  return make(scoped(clean(doc.documentElement as unknown as NodeLike), prefix)) as SVGSVGElement;
}
