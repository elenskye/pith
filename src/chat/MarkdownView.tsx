// 回答的轻量 Markdown 怎么画（拆段在 chat/markdown.ts）：段落、列表、加粗、小标题、表格、代码块；[n] 是编号，点了由外面展开页边注。
// 回答、ASK 卡预览和历史技能卡都用它。
import { Fragment } from "react";
import { api } from "@/shared/ipc";
import { useNav } from "@/app/nav";
import { paragraphsOf, plainRefs, segments, tidyRefs, type Seg } from "@/chat/markdown";

/** 一行里的 **加粗**、*斜体*、`代码`、[n] 编号、[文字](网址)（网址在系统浏览器里打开）；`\[n]` 是模型自己写的方括号数字，照字面画 */
function Inline({ text, open, onRef }: { text: string; open: number | null; onRef: (n: number, at?: HTMLElement) => void }) {
  const nav = useNav();
  const parts = tidyRefs(text).split(/(`[^`]+`|\\\[\d+\]|\[\d+\]|\*\*[^*]+\*\*|\[[^\]]+\]\(https?:\/\/[^\s)]+\)|(?<![*\w])\*[^*\s][^*]*\*(?![*\w]))/g);
  // 编号后面紧跟的句读（。，、」等）和编号拴在一起，不让标点单独掉到下一行
  const tail: Record<number, string> = {};
  parts.forEach((p, i) => {
    const m = /^\[\d+\]$/.test(p) ? /^[。，、；：！？）」』》”’.,;:!?)]{1,2}/.exec(parts[i + 1] ?? "") : null;
    if (!m) return;
    tail[i] = m[0];
    parts[i + 1] = parts[i + 1].slice(m[0].length);
  });
  return (
    <>
      {parts.map((p, i) => {
        const link = /^\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)$/.exec(p);
        if (link)
          return (
            <a key={i} className="pith-inline-link" href={link[2]} onClick={(e) => (e.preventDefault(), void api.openUrl(link[2]).catch((err) => nav.say(String(err))))}>
              {plainRefs(link[1])}
            </a>
          );
        const code = /^`([^`]+)`$/.exec(p);
        if (code) return <code key={i} className="pith-code">{code[1]}</code>;
        const em = /^\*([^*]+)\*$/.exec(p);
        if (em) return <em key={i}>{plainRefs(em[1])}</em>;
        const ref = /^\[(\d+)\]$/.exec(p);
        if (ref) {
          const n = Number(ref[1]);
          const chip = (
            <b key={i} className={`pith-ref ${open === n ? "is-on" : ""}`} onClick={(e) => onRef(n, e.currentTarget)} role="button" aria-label={`引用 ${n}`}>
              {n}
            </b>
          );
          return tail[i] ? (
            <span key={i} className="ref-keep">
              {chip}
              {tail[i]}
            </span>
          ) : (
            chip
          );
        }
        const bold = /^\*\*([^*]+)\*\*$/.exec(p);
        if (bold) return <strong key={i}>{plainRefs(bold[1])}</strong>;
        return <Fragment key={i}>{plainRefs(p)}</Fragment>;
      })}
    </>
  );
}

/** 一段：小标题、列表、段落按原来的顺序排 */
export function Block({ text, open, onRef, className, style }: { text: string; open: number | null; onRef: (n: number, at?: HTMLElement) => void; className: string; style?: React.CSSProperties }) {
  const segs = segments(text);
  // 首字下沉只给第一截
  const cls = (key: number) => (key === 0 ? className : className.replace(/\bcap\b/, ""));
  const one = (seg: Seg, key: number) => {
    const className = cls(key);
    if (seg.kind === "rule") return <hr key={key} className="pith-rule" style={style} />;
    if (seg.kind === "code")
      return (
        <pre key={key} className={`${className.replace(/\bcap\b/, "")} pith-pre`} style={style} data-lang={seg.lang || undefined}>
          <code>{seg.lines.join("\n")}</code>
        </pre>
      );
    // 表格（1.3.0 第 7 期）：格子里的编号照样能点；宽了横着滚
    if (seg.kind === "table")
      return (
        <div key={key} className={`${className} reply-table`} style={style}>
          <table>
            {seg.head && (
              <thead>
                <tr>
                  {seg.head.map((c, i) => (
                    <th key={i}>
                      <Inline text={c} open={open} onRef={onRef} />
                    </th>
                  ))}
                </tr>
              </thead>
            )}
            <tbody>
              {seg.rows.map((r, i) => (
                <tr key={i}>
                  {r.map((c, j) => (
                    <td key={j}>
                      <Inline text={c} open={open} onRef={onRef} />
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      );
    if (seg.kind === "head")
      return (
        <p key={key} className={`${className} pith-h ${seg.level >= 3 ? "is-sub" : ""}`} style={style}>
          <Inline text={seg.text} open={open} onRef={onRef} />
        </p>
      );
    if (seg.kind === "quote")
      return (
        <blockquote key={key} className={`${className} pith-quote`} style={style}>
          {seg.lines.map((l, i) => (
            <Fragment key={i}>
              {i > 0 && <br />}
              <Inline text={l} open={open} onRef={onRef} />
            </Fragment>
          ))}
        </blockquote>
      );
    if (seg.kind === "list") {
      const Tag = seg.ordered ? "ol" : "ul";
      return (
        <Tag key={key} className={`${className} pith-list`} style={style}>
          {seg.items.map((t, i) => (
            <li key={i}>
              <Inline text={t} open={open} onRef={onRef} />
            </li>
          ))}
        </Tag>
      );
    }
    return (
      <p key={key} className={className} style={style}>
        {seg.lines.map((l, i) => (
          <Fragment key={i}>
            {i > 0 && <br />}
            <Inline text={l} open={open} onRef={onRef} />
          </Fragment>
        ))}
      </p>
    );
  };
  if (segs.length === 1) return one(segs[0], 0);
  return <>{segs.map(one)}</>;
}

/** 一小段 Markdown（ASK 卡的预览用；和回答同一套渲染） */
export function Markdown({ text }: { text: string }) {
  return (
    <>
      {paragraphsOf(text).map((p, i) => (
        <Block key={i} text={p} open={null} onRef={() => {}} className="pith-p" />
      ))}
    </>
  );
}
