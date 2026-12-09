// 报告页：报告卡点开、知识库里点调查报告都到这一页。
// 最上面短答（大一号）；正文是块（字块照回答那一套 Markdown 画，图是 chart.ts 画的 SVG）；编号点开在页边出旁注（和回答同一个 Sidenote），
// 图上的点也一样；最后来源按等级排、每条一句理由，有没查到的写一小段。标题旁是版本 ‹ 2 / 3 ›，「⋯」里导出和回到对话。界面不写说明文字（规则 0）。
import { useLayoutEffect, useMemo, useRef, useState } from "react";
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { Ellipsis, LoaderCircle } from "lucide-react";
import { api, type ChatCite, type ReportBlock, type ReportFigure, type ReportFormat, type ReportView } from "@/shared/ipc";
import { dateOf, useNav } from "@/app/nav";
import { useUi } from "@/shared/ui";
import { Menu, type MenuEntry } from "@/shared/controls";
import { Stage } from "@/shared/marks";
import { Block } from "@/chat/MarkdownView";
import { Sidenote } from "@/chat/Sidenote";
import { CHART_CSS, chartSvg, resolvePalette } from "@/report/chart";
import { reportHtml, resolvePage } from "@/report/exportHtml";
import { figurePngs } from "@/report/figurePng";
import { blockMarkdown, sortSources, sourceWhy, TIER_NAME, webUrl } from "@/report/text";
import "@/styles/report.css";

/** 开着的旁注：哪个号、挨着哪一块（块的 id，短答是 short，来源是 src:<ref>）、对齐到块里哪一行 */
type Note = { n: number; at: string; top: number };

export function ReportPage({ uid, version: first }: { uid: string; version: number | null }) {
  const [version, setVersion] = useState<number | null>(first);
  const q = useQuery({ queryKey: ["report", uid, version], queryFn: () => api.reportGet(uid, version), placeholderData: keepPreviousData, staleTime: 0 });
  const v = q.data;
  return (
    <div className="thread-screen rp-screen">
      <style>{CHART_CSS}</style>
      <div className="thread rp-thread">
        <div className="art rp">
          {v ? (
            <Report key={`${v.uid}#${v.version}`} view={v} onVersion={setVersion} />
          ) : q.error ? (
            <p className="rp-wait st-err selectable">{String(q.error)}</p>
          ) : (
            <p className="rp-wait">
              <LoaderCircle size={16} className="st-spin" />
            </p>
          )}
        </div>
      </div>
    </div>
  );
}

function Report({ view: v, onVersion }: { view: ReportView; onVersion: (n: number) => void }) {
  const nav = useNav();
  const { notify } = useUi();
  const d = v.doc;
  const [note, setNote] = useState<Note | null>(null);
  const [menu, setMenu] = useState(false);
  const more = useRef<HTMLButtonElement>(null);
  // 计算的旁注（kind = calc）在页边写「计算」
  const cites = useMemo(() => new Map((v.cites ?? []).map((c) => [c.n, c.kind === "calc" ? { ...c, kind: "计算" } : c] as [number, ChatCite])), [v.cites]);
  const sources = useMemo(() => sortSources(v.sources?.length ? v.sources : d.sources), [v.sources, d.sources]);
  const versions = useMemo(() => [...v.versions].sort((a, b) => a.version - b.version), [v.versions]);
  const at = versions.findIndex((x) => x.version === v.version);
  const created = versions[at]?.createdAt ?? versions[versions.length - 1]?.createdAt ?? "";

  /** 点了块 at 里的编号 n（el 是点的那个字或点）：再点一下收起 */
  const onRef = (block: string) => (n: number, el?: Element) => {
    if (!cites.has(n)) return;
    const box = el?.closest(".pith-block");
    const top = el && box ? Math.max(0, Math.round(el.getBoundingClientRect().top - box.getBoundingClientRect().top - 6)) : 0;
    setNote((o) => (o && o.n === n && o.at === block ? null : { n, at: block, top }));
  };
  const side = (block: string) => {
    const c = note && note.at === block ? cites.get(note.n) : undefined;
    return c ? <Sidenote key={`${block}-${c.n}`} cite={c} conv={v.conversation ?? ""} kb={null} top={note!.top} /> : null;
  };
  const open = note?.n ?? null;

  const pick = async () => api.pickFolder("导出到");
  const exportAs = async (format: ReportFormat) => {
    const dir = await pick();
    if (!dir) return;
    try {
      const figures = format === "docx" ? await figurePngs(d.blocks) : [];
      const path = await api.reportExport(v.uid, v.version, format, dir, figures);
      void api.reportReveal(path).catch(() => {});
    } catch (e) {
      notify(String(e), "error");
    }
  };
  const saveHtml = async () => {
    const dir = await pick();
    if (!dir) return;
    try {
      const css = getComputedStyle(document.documentElement);
      const get = (name: string) => css.getPropertyValue(name);
      const path = await api.reportSaveHtml(v.uid, v.version, reportHtml(v, resolvePalette(get), resolvePage(get)), dir);
      void api.reportReveal(path).catch(() => {});
    } catch (e) {
      notify(String(e), "error");
    }
  };
  const items: MenuEntry[] = [
    { key: "md", label: "Markdown", onPick: () => void exportAs("markdown") },
    { key: "docx", label: "Word", onPick: () => void exportAs("docx") },
    { key: "html", label: "HTML", onPick: () => void saveHtml() },
    { key: "sep", sep: true },
    { key: "chat", label: "回到对话", disabled: !v.conversation, onPick: () => v.conversation && nav.openChat({ kind: "chat", uid: v.conversation }) },
  ];

  return (
    <>
      <p className="kick">
        <span className="crim">调查</span>
        <Stage stage={1} />
        <span>{dateOf(created)}</span>
      </p>
      <div className="rp-head">
        <h1 className="art-title selectable w1">{d.title || v.title}</h1>
        <span className="rp-head-acts">
          {versions.length > 1 && (
            <span className="reply-pager num rp-pager">
              <button aria-label="上一版" disabled={at <= 0} onClick={() => onVersion(versions[at - 1].version)}>
                ‹
              </button>
              {at + 1} / {versions.length}
              <button aria-label="下一版" disabled={at < 0 || at >= versions.length - 1} onClick={() => onVersion(versions[at + 1].version)}>
                ›
              </button>
            </span>
          )}
          <button ref={more} className="rp-more pith-ink" aria-label="更多" aria-expanded={menu} onClick={() => setMenu((m) => !m)}>
            <Ellipsis size={18} />
          </button>
          <Menu open={menu} anchor={more} items={items} onClose={() => setMenu(false)} />
        </span>
      </div>

      {d.short && (
        <div className="pith-block rp-short">
          <Block text={d.short} open={open} onRef={onRef("short")} className="pith-p selectable" />
          {side("short")}
        </div>
      )}

      {d.blocks.map((b) => (
        <div key={b.id} className={`pith-block rp-b is-${b.type}`}>
          {b.type === "figure" ? <Figure fig={b} onRef={onRef(b.id)} /> : <TextBlock b={b} open={open} onRef={onRef(b.id)} />}
          {side(b.id)}
        </div>
      ))}

      {sources.length > 0 && (
        <section className="rp-sec rp-src" aria-label="来源">
          <p className="rp-lbl">来源</p>
          {sources.map((s, i) => {
            // report_get 的来源没有原编号：用旁注的号，没号的用位置
            const key = `src:${s.n ?? s.ref ?? `i${i}`}`;
            return (
              <div key={key} className="pith-block rp-src-row">
                <span className={`rp-tier is-${s.tier}`} title={TIER_NAME[s.tier]} aria-label={TIER_NAME[s.tier]}>
                  <i />
                  <i />
                  <i />
                </span>
                <div className="rp-src-body">
                  <p className="rp-src-t">
                    {typeof s.n === "number" && (
                      <b className={`pith-ref ${open === s.n && note?.at === key ? "is-on" : ""}`} role="button" aria-label={`引用 ${s.n}`} onClick={(e) => onRef(key)(s.n!, e.currentTarget)}>
                        {s.n}
                      </b>
                    )}
                    {webUrl(s.url) ? (
                      <a className="pith-inline-link" href={webUrl(s.url)!} onClick={(e) => (e.preventDefault(), void api.openUrl(webUrl(s.url)!).catch((err) => notify(String(err), "error")))}>
                        {s.title}
                      </a>
                    ) : (
                      <span>{s.title}</span>
                    )}
                  </p>
                  {sourceWhy(s) && <p className="rp-src-why">{sourceWhy(s)}</p>}
                </div>
                {side(key)}
              </div>
            );
          })}
        </section>
      )}

      {d.gaps?.trim() && (
        <section className="rp-sec rp-gaps" aria-label="没查到">
          <p className="rp-lbl">没查到</p>
          <div className="pith-block">
            <Block text={d.gaps} open={open} onRef={onRef("gaps")} className="pith-p selectable" />
            {side("gaps")}
          </div>
        </section>
      )}
    </>
  );
}

/** 字块：标题、段落、引文、列表、表格都写成回答那一套 Markdown 再画 */
function TextBlock({ b, open, onRef }: { b: Exclude<ReportBlock, ReportFigure>; open: number | null; onRef: (n: number, at?: HTMLElement) => void }) {
  return <Block text={blockMarkdown(b)} open={open} onRef={onRef} className="pith-p selectable" />;
}

/** 图：量着宽度画（字号不跟着缩）；点上的编号点了出旁注，回车也行 */
function Figure({ fig, onRef }: { fig: ReportFigure; onRef: (n: number, at?: Element) => void }) {
  const box = useRef<HTMLDivElement>(null);
  const [w, setW] = useState(0);
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    // 宽度按 8px 一档取，拖窗口时少重画几次
    const set = (x: number) => setW(Math.max(280, Math.round(x / 8) * 8));
    set(el.clientWidth || 640);
    const ro = new ResizeObserver(([e]) => set(e.contentRect.width));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  const svg = useMemo(() => (w ? chartSvg(fig, { width: w }) : ""), [fig, w]);
  const hit = (t: EventTarget | null) => {
    const el = t instanceof Element ? t.closest("[data-ref]") : null;
    const r = el?.getAttribute("data-ref") ?? "";
    if (el && /^\d+$/.test(r)) onRef(Number(r), el);
  };
  return (
    <figure className="rp-fig">
      <figcaption>
        {fig.title}
        {fig.unit && fig.kind !== "compare" && <span className="num">{fig.unit}</span>}
      </figcaption>
      <div
        ref={box}
        className="rp-chart"
        onClick={(e) => hit(e.target)}
        onKeyDown={(e) => (e.key === "Enter" || e.key === " ") && (e.preventDefault(), hit(e.target))}
        dangerouslySetInnerHTML={{ __html: svg }}
      />
      {fig.note && <p className="rp-fig-note">{fig.note}</p>}
    </figure>
  );
}
