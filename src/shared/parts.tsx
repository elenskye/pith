// 读书页共用的小部件：页面外框、标签、提示框、小标题。
// 样子在 styles/skill-parts.css（1.2.0 第 6 期照 R1 重画：淡底、衬线、不描边）。
import { ChevronRight, TriangleAlert } from "lucide-react";
import "@/styles/skill-parts.css";

/** 一页的外框：一行小字的路径（最后一项是当前页）和右侧按钮，下面是内容。不自己滚动，跟着对话滚 */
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
