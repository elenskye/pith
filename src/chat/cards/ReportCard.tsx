// 报告卡（2.0.0 第 16 期，decisions/0069 §5）：这一回写了、改了报告（body.report）。标题、短答前两句（去掉编号）、第几版；点开是报告页那一版。
import type { ReportCard as ReportCardData } from "@/shared/ipc";
import { KindIcon } from "@/shared/marks";
import { useNav } from "@/app/nav";
import { firstSentences, stripRefs } from "@/report/text";
import "@/styles/report.css";

export function ReportCard({ report: r }: { report: ReportCardData }) {
  const nav = useNav();
  const go = () => nav.openReport(r.uid, r.version);
  return (
    <article className="pith-deliver is-report" role="link" tabIndex={0} onClick={go} onKeyDown={(e) => (e.key === "Enter" || e.key === " ") && (e.preventDefault(), go())} aria-label={r.title}>
      <KindIcon kind="report" />
      <div>
        <b className="pith-deliver-title">{r.title}</b>
        <p className="pith-deliver-desc">{firstSentences(stripRefs(r.short), 2)}</p>
        <p className="pith-deliver-meta num">第 {r.version} 版</p>
      </div>
      <span className="pith-link act" aria-hidden="true">
        打开 →
      </span>
    </article>
  );
}
