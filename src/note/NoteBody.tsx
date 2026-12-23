// 阅读器的正文：语法树（parse.ts）用 React 画出来，不经 HTML 字符串。
// 公式由 Temml 直接建 MathML 节点（`temml.render` 用 createElementNS，不拼 HTML；trust 关着，\href、\includegraphics、\class 这些一律报错），报错就照原样显示 TeX。
import { createContext, Fragment, useContext, useId, useLayoutEffect, useRef, type ReactNode } from "react";
import { Image as ImageIcon } from "lucide-react";
import type { AlignType, List, ListItem, Nodes, Parents, Table } from "mdast";
import { rebuild } from "@/lab/shell/svg";
import type { NoteLink } from "@/shared/ipc";
import { safeUrl, siblingPath, type Doc } from "./parse";

type Temml = typeof import("temml").default;
export type BodyActions = {
  /** 这份的位置：相对链接从它算起 */
  path: string;
  links: Record<string, NoteLink | null>;
  onLink: (link: NoteLink, heading?: string) => void;
  onNote: (path: string) => void;
  onPassage: (n: number) => void;
  onUrl: (url: string) => void;
  /** 滚到正文里的一处：脚注（data-fn / data-fnref）、小标题 */
  onJump: (to: { note: string } | { ref: string } | { heading: string }) => void;
};
/** figures：```svg 代码块画成图（问卷选项的示意图） */
type Ctx = BodyActions & { doc: Doc; temml: Temml | null; figures?: boolean };
const Body = createContext<Ctx | null>(null);
const useBody = () => useContext(Body)!;

export function NoteBody({ doc, temml, figures, ...actions }: Ctx) {
  return (
    <Body.Provider value={{ ...actions, doc, temml, figures }}>
      <Kids of={doc.root} />
      {doc.notes.length > 0 && (
        <ol className="note-fns">
          {doc.notes.map(({ id, def }, i) => (
            <li key={id} data-fn={id}>
              <button className="note-fn num" onClick={() => actions.onJump({ ref: id })} aria-label={`回到脚注 ${i + 1}`}>{i + 1}</button>
              <div><Kids of={def} /></div>
            </li>
          ))}
        </ol>
      )}
    </Body.Provider>
  );
}

function Kids({ of }: { of: Parents }) {
  return (of.children as Nodes[]).map((n, i) => <Node key={i} n={n} />);
}

/** data-block：定位一句话时比的一块（NotePanel） */
function Node({ n }: { n: Nodes }): ReactNode {
  const { doc, onJump, figures } = useBody();
  switch (n.type) {
    case "paragraph":
      return <p data-block=""><Kids of={n} /></p>;
    case "heading": {
      const Tag = `h${Math.min(6, n.depth + 1)}` as "h2";
      return <Tag data-block="" data-level={n.depth}><Kids of={n} /></Tag>;
    }
    case "blockquote":
      return <blockquote><Kids of={n} /></blockquote>;
    case "list":
      return <ListBlock n={n} />;
    case "code":
      if (figures && n.lang === "svg") return <Figure text={n.value} />;
      return <pre data-block="" tabIndex={0} data-lang={n.lang ?? undefined}><code>{n.value}</code></pre>;
    case "thematicBreak":
      return <hr />;
    case "table":
      return <TableBlock n={n} />;
    // 原始 HTML 不解释，照字面当字（只认换行的 <br>）；自成一段的单独一段
    case "html":
      if (/^<br\s*\/?>$/i.test(n.value)) return <br />;
      return blocksOf(doc.root).has(n) ? <p className="note-raw" data-block="">{n.value}</p> : n.value;
    case "texBlock":
      return <Tex value={n.value} display />;
    case "tex":
      return <Tex value={n.value} display={n.display} inline />;
    case "text":
      return n.value;
    case "break":
      return <br />;
    case "strong":
      return <strong><Kids of={n} /></strong>;
    case "emphasis":
      return <em><Kids of={n} /></em>;
    case "delete":
      return <del><Kids of={n} /></del>;
    case "inlineCode":
      return <code>{n.value}</code>;
    case "link":
      return <Anchor url={n.url}><Kids of={n} /></Anchor>;
    case "linkReference": {
      const def = doc.links.get(n.identifier);
      return def ? <Anchor url={def.url}><Kids of={n} /></Anchor> : <Kids of={n} />;
    }
    // 没有取 Studio 里图片的协议，外网的不取：只显示说明文字
    case "image":
    case "imageReference":
      return <span className="note-pic"><ImageIcon aria-hidden="true" />{n.alt || "图"}</span>;
    case "footnoteReference": {
      const i = doc.notes.findIndex((x) => x.id === n.identifier);
      return i < 0 ? `[^${n.label ?? n.identifier}]` : (
        <sup><button className="note-fnref num" data-fnref={n.identifier} onClick={() => onJump({ note: n.identifier })} aria-label={`脚注 ${i + 1}`}>{i + 1}</button></sup>
      );
    }
    case "wikiLink":
      return <Wiki target={n.target} label={n.value} />;
    case "cite":
      return <Cites parts={n.parts} />;
    default:
      return null;
  }
}

/** 自成一块的节点（不在段落、标题、格子里的） */
const blockCache = new WeakMap<Nodes, Set<Nodes>>();
function blocksOf(root: Doc["root"]): Set<Nodes> {
  let set = blockCache.get(root);
  if (!set) {
    set = new Set();
    const walk = (p: Parents) => {
      if (p.type === "paragraph" || p.type === "heading" || p.type === "tableCell") return;
      for (const c of p.children as Nodes[]) {
        set!.add(c);
        if ("children" in c) walk(c);
      }
    };
    walk(root);
    blockCache.set(root, set);
  }
  return set;
}

function ListBlock({ n }: { n: List }) {
  const loose = n.spread || n.children.some((c) => c.spread);
  const items = n.children.map((item, i) => <Item key={i} n={item} />);
  const task = n.children.some((c) => typeof c.checked === "boolean");
  const cls = [loose && "is-loose", task && "is-task"].filter(Boolean).join(" ") || undefined;
  return n.ordered ? <ol className={cls} start={n.start ?? undefined}>{items}</ol> : <ul className={cls}>{items}</ul>;
}

function Item({ n }: { n: ListItem }) {
  if (typeof n.checked !== "boolean") return <li><Kids of={n} /></li>;
  return (
    <li className="note-task" data-done={n.checked || undefined}>
      <i role="img" aria-label={n.checked ? "做完" : "没做"} />
      <Kids of={n} />
    </li>
  );
}

/** 和小实验同一套白名单（lab/shell/svg.ts）：照着核对过的重新建，不过的照原样显示 */
function Figure({ text }: { text: string }) {
  const ref = useRef<HTMLDivElement>(null);
  const id = useId();
  useLayoutEffect(() => {
    try {
      // 一页好几张图，渐变这类的名字不能撞
      ref.current?.replaceChildren(rebuild(text, `f${id.replace(/\W/g, "")}-`));
    } catch {
      ref.current?.replaceChildren(text);
    }
  }, [text, id]);
  return <div ref={ref} className="form-fig" />;
}

function TableBlock({ n }: { n: Table }) {
  const [head, ...rows] = n.children;
  const side = (i: number) => ({ textAlign: (n.align?.[i] as AlignType) ?? undefined });
  return (
    <div className="note-table" tabIndex={0}>
      <table>
        <thead>
          <tr data-block="">{head.children.map((c, i) => <th key={i} style={side(i)}><Kids of={c} /></th>)}</tr>
        </thead>
        <tbody>
          {rows.map((r, i) => (
            <tr key={i} data-block="">{r.children.map((c, j) => <td key={j} style={side(j)}><Kids of={c} /></td>)}</tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function Anchor({ url, children }: { url: string; children: ReactNode }) {
  const { path, onUrl, onNote, onJump } = useBody();
  const out = safeUrl(url);
  const near = out ? null : siblingPath(path, url);
  if (!out && !near && !url.startsWith("#")) return <span className="note-dead">{children}</span>;
  return (
    <a
      className="note-link"
      href={out ?? "#"}
      title={out ?? undefined}
      onClick={(e) => {
        e.preventDefault();
        if (out) onUrl(out);
        else if (near) onNote(near);
        else onJump({ heading: url.slice(1) });
      }}
    >
      {children}
    </a>
  );
}

function Wiki({ target, label }: { target: string; label: string }) {
  const { links, onLink } = useBody();
  const link = links[target] ?? null;
  // 没写显示字：编号换成题名，带路径的只留名字
  const shown = label !== target ? label : /^n-\d{8}-\d{4}$/.test(target) && link ? link.title : target.replace(/\.md$/i, "").split("/").at(-1);
  if (!link) return <span className="note-dead">{shown}</span>;
  const heading = target.split("#")[1];
  return <button className="note-link is-wiki" title={link.title !== shown ? link.title : undefined} onClick={() => onLink(link, heading)}>{shown}</button>;
}

function Cites({ parts }: { parts: (string | { kind: "P" | "W"; n: number })[] }) {
  const { onPassage } = useBody();
  return (
    <span className="note-cite num">
      {parts.map((p, i) =>
        typeof p === "string" ? <Fragment key={i}>{p}</Fragment>
          : p.kind === "P" ? <button key={i} onClick={() => onPassage(p.n)}>P{p.n}</button>
            : <Fragment key={i}>W{p.n}</Fragment>)}
    </span>
  );
}

function Tex({ value, display, inline = false }: { value: string; display: boolean; inline?: boolean }) {
  const { temml } = useBody();
  const ref = useRef<HTMLElement>(null);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    el.classList.remove("is-raw");
    try {
      if (!temml) throw new Error("公式库没载入");
      temml.render(value, el, { displayMode: display, throwOnError: true, trust: false, maxSize: [40, 400] });
      // Temml 在根号里垫的高度对 STIX Two Math 太矮，横线会压着字、根号往下掉
      for (const strut of el.querySelectorAll('msqrt mspace[width="0pt"]')) strut.setAttribute("height", "0.75em");
    } catch {
      el.textContent = value;
      el.classList.add("is-raw");
    }
  }, [temml, value, display]);
  return inline ? <span ref={ref} className={display ? "note-tex is-display" : "note-tex"} /> : <div ref={ref as React.RefObject<HTMLDivElement>} className="note-tex is-display" data-block="" />;
}

