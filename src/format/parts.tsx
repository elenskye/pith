// 排版页几处共用的小部件：页面外框、标签、提示框、改完再提交的输入框、很小的 Markdown 渲染。
// 样子在 styles/skill-parts.css（1.2.0 第 6 期照 R1 重画：淡底、衬线、不描边），排版、事实调查、概念研究几页一起用。
import { useEffect, useState } from "react";
import { ChevronRight, TriangleAlert } from "lucide-react";
import "@/styles/skill-parts.css";

/** 技能的一页（放在对话里）：一行小字的路径（最后一项是当前页）和右侧按钮，下面是内容。不自己滚动，跟着对话滚 */
export function Page({ crumbs, actions, children }: { crumbs: { label: string; onClick?: () => void }[]; actions?: React.ReactNode; children: React.ReactNode }) {
  return (
    <section className="skill-page">
      <header className="skill-page-head">
        <h2 className="crumbs">
          {crumbs.map((c, i) => {
            const last = i === crumbs.length - 1;
            return (
              <span key={i} className={`sk-crumb ${last ? "is-tail" : ""}`}>
                {i > 0 && <ChevronRight size={12} />}
                {c.onClick && !last ? (
                  <button onClick={c.onClick} className="sk-crumb-btn">
                    {c.label}
                  </button>
                ) : (
                  <span className={`sk-crumb-t ${last ? "is-last" : ""}`} title={c.label}>
                    {c.label}
                  </span>
                )}
              </span>
            );
          })}
        </h2>
        {actions && <div className="sk-page-acts">{actions}</div>}
      </header>
      <div className="space-y-6">{children}</div>
    </section>
  );
}

type Tone = "plain" | "accent" | "warn" | "danger" | "ok";

const TONES: Record<Tone, string> = {
  plain: "",
  accent: "is-accent",
  warn: "is-warn",
  danger: "is-danger",
  ok: "is-ok",
};

/** 一个软的小胶囊：plain 淡底灰字；accent、ok 海蓝（ok 前面多一个点）；warn 金底；danger 梅红 */
export function Badge({ tone = "plain", title, children }: { tone?: Tone; title?: string; children: React.ReactNode }) {
  return (
    <span title={title} className={`sk-badge ${TONES[tone]}`}>
      {children}
    </span>
  );
}

/** 醒目的提示：淡底的一块，一句衬线的标题，下面可以列几条；提醒、出错的标题前有个三角 */
export function Notice({ tone = "warn", title, items, children }: { tone?: "warn" | "danger" | "info"; title?: React.ReactNode; items?: string[]; children?: React.ReactNode }) {
  return (
    <div className={`sk-notice is-${tone} selectable`}>
      {title && (
        <p className="sk-notice-t">
          {tone !== "info" && <TriangleAlert size={14} />}
          <span>{title}</span>
        </p>
      )}
      {items && items.length > 0 && (
        <ul className="sk-notice-list">
          {items.map((x, i) => (
            <li key={i}>{x}</li>
          ))}
        </ul>
      )}
      {children && <div className="sk-notice-body">{children}</div>}
    </div>
  );
}

export function SectionTitle({ children, right }: { children: React.ReactNode; right?: React.ReactNode }) {
  return (
    <div className="sk-sec">
      <h2 className="sk-sec-t">{children}</h2>
      {right}
    </div>
  );
}

/** 改完（回车或离开）才提交的输入框；值没变不提交。外面的值变了跟着变 */
export function CommitInput({
  value,
  onCommit,
  disabled,
  className = "",
  placeholder,
  inputMode,
}: {
  value: string;
  onCommit: (v: string) => void;
  disabled?: boolean;
  className?: string;
  placeholder?: string;
  inputMode?: "numeric" | "text";
}) {
  const [v, setV] = useState(value);
  useEffect(() => setV(value), [value]);
  const commit = () => {
    if (v.trim() !== value.trim()) onCommit(v.trim());
    else setV(value);
  };
  return (
    <input
      value={v}
      disabled={disabled}
      placeholder={placeholder}
      inputMode={inputMode}
      onChange={(e) => setV(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229) return;
        if (e.key === "Enter") e.currentTarget.blur();
        else if (e.key === "Escape") {
          e.stopPropagation();
          setV(value);
        }
      }}
      className={`sk-input selectable ${className}`}
    />
  );
}

export function Switch({ on, onChange, disabled, title }: { on: boolean; onChange: (v: boolean) => void; disabled?: boolean; title?: string }) {
  return (
    <button
      role="switch"
      aria-checked={on}
      title={title}
      disabled={disabled}
      onClick={() => onChange(!on)}
      className={`sk-switch ${on ? "is-on" : ""}`}
    >
      <span />
    </button>
  );
}

// ---------------- Markdown（只认排版报告用到的：标题、列表、表格、粗体、引用、分隔线） ----------------

/** 一行里的 **粗体** 与 `代码` */
function inline(text: string): React.ReactNode[] {
  return text.split(/(\*\*[^*]+\*\*|`[^`]+`)/g).map((part, i) => {
    if (part.startsWith("**") && part.endsWith("**") && part.length > 4) return <strong key={i}>{part.slice(2, -2)}</strong>;
    if (part.startsWith("`") && part.endsWith("`") && part.length > 2)
      return (
        <code key={i} className="sk-md-code">
          {part.slice(1, -1)}
        </code>
      );
    return part;
  });
}

/** 表格的一行 → 单元格（`\|` 是单元格里的竖线） */
function cells(line: string): string[] {
  const out: string[] = [];
  let cur = "";
  const t = line.trim();
  for (let i = 0; i < t.length; i++) {
    if (t[i] === "\\" && t[i + 1] === "|") {
      cur += "|";
      i++;
    } else if (t[i] === "|") {
      out.push(cur.trim());
      cur = "";
    } else cur += t[i];
  }
  out.push(cur.trim());
  // 行首、行尾的竖线不算单元格
  if (t.startsWith("|")) out.shift();
  if (t.endsWith("|") && !t.endsWith("\\|")) out.pop();
  return out;
}

const isRow = (l: string) => l.trim().startsWith("|");
const isDivider = (l: string) => /^\s*\|?\s*:?-{3,}:?\s*(\|\s*:?-{3,}:?\s*)*\|?\s*$/.test(l);

export function Markdown({ text }: { text: string }) {
  const lines = text.replace(/\r\n/g, "\n").split("\n");
  const out: React.ReactNode[] = [];
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    const key = out.length;
    if (!line.trim()) {
      i++;
      continue;
    }
    const h = /^(#{1,4})\s+(.*)$/.exec(line);
    if (h) {
      const level = h[1].length;
      const cls = level === 1 ? "sk-md-h1" : level === 2 ? "sk-md-h2" : "sk-md-h3";
      out.push(
        <p key={key} role="heading" aria-level={level} className={cls}>
          {inline(h[2])}
        </p>,
      );
      i++;
      continue;
    }
    if (/^\s*-{3,}\s*$/.test(line)) {
      out.push(<hr key={key} className="sk-md-hr" />);
      i++;
      continue;
    }
    if (isRow(line) && i + 1 < lines.length && isDivider(lines[i + 1])) {
      const head = cells(line);
      const body: string[][] = [];
      i += 2;
      while (i < lines.length && isRow(lines[i])) body.push(cells(lines[i++]));
      out.push(
        <div key={key} className="sk-md-tw">
          <table className="sk-md-table">
            <thead>
              <tr>
                {head.map((c, j) => (
                  <th key={j}>{inline(c)}</th>
                ))}
              </tr>
            </thead>
            <tbody>
              {body.map((row, r) => (
                <tr key={r}>
                  {head.map((_, j) => (
                    <td key={j}>
                      {inline(row[j] ?? "")}
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>,
      );
      continue;
    }
    if (/^\s*[-*]\s+/.test(line)) {
      const items: string[] = [];
      while (i < lines.length && /^\s*[-*]\s+/.test(lines[i])) items.push(lines[i++].replace(/^\s*[-*]\s+/, ""));
      out.push(
        <ul key={key} className="sk-md-ul">
          {items.map((x, j) => (
            <li key={j}>{inline(x)}</li>
          ))}
        </ul>,
      );
      continue;
    }
    if (line.startsWith(">")) {
      const quote: string[] = [];
      while (i < lines.length && lines[i].startsWith(">")) quote.push(lines[i++].replace(/^>\s?/, ""));
      out.push(
        <blockquote key={key} className="sk-md-quote">
          {inline(quote.join(" "))}
        </blockquote>,
      );
      continue;
    }
    const para: string[] = [];
    while (i < lines.length && lines[i].trim() && !/^(#{1,4}\s|\s*[-*]\s+|>|\s*-{3,}\s*$)/.test(lines[i]) && !isRow(lines[i])) para.push(lines[i++]);
    // 以 | 开头却不成表格的一行：照普通文字显示，别卡住
    if (para.length === 0) para.push(lines[i++]);
    out.push(
      <p key={key}>{inline(para.join(" "))}</p>,
    );
  }
  return <div className="selectable sk-md">{out}</div>;
}
