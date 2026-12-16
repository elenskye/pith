// 一章的原文（读书页里直接显示，带段落号；不做完整的 EPUB 阅读器）。
// - 段落号在左边；有页码的版本在边上标段落开头的页，段内分页处插一个小标记；
// - 中英并排（可以只看原文或只看中译）；译本的旁注、注释、导读和正文的样子分开，导读收在最上面；
//   中英分段不同的章是自动对齐的：一行是一组，一段原文可以对着几段中译、几段原文可以对着一段中译，没有对应的单独一行。
import { useLayoutEffect, useMemo, useRef, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { LoaderCircle } from "lucide-react";
import { api, type ConceptPara, type ConceptRole, type ConceptUnitView } from "@/shared/ipc";
import { Notice, Page } from "@/shared/parts";
import { useStoredState } from "@/shared/ui";
import type { BookLanding } from "@/app/nav";
import { attachedNotes } from "./notes";

const ROLE: Record<ConceptRole, string> = { body: "正文", heading: "标题", sidenote: "旁注", note: "注释", guide: "导读", matter: "前后附" };

type Mode = "both" | "en" | "zh";

/** 一组对齐的段落：几段原文 ↔ 几段中译（哪一边都可能是空的） */
type Group = { en: ConceptPara[]; zh: ConceptPara[] };

/** 表格段：解析时整张数据表格算一段，一行一行、格之间是制表符 */
function TableText({ text }: { text: string }) {
  return (
    <div className="overflow-x-auto">
      <table className="my-1 font-sans t-small tabular-nums">
        <tbody>
          {text.split("\n").map((row, i) => (
            <tr key={i} className="border-b border-border/40">
              {row.split("\t").map((cell, j) => (
                <td key={j} className="px-2 py-0.5 align-top">
                  {cell}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** 段落文字：段内分页处插标记 */
function Body({ p, pages }: { p: ConceptPara; pages: boolean }) {
  if (p.text.includes("\t")) return <TableText text={p.text} />;
  const chars = Array.from(p.text);
  const cuts = new Set<number>([0, chars.length]);
  for (const b of pages ? p.breaks : []) cuts.add(b.at);
  const points = [...cuts].filter((x) => x >= 0 && x <= chars.length).sort((a, b) => a - b);
  const out: React.ReactNode[] = [];
  for (let i = 0; i < points.length - 1; i++) {
    const [a, b] = [points[i], points[i + 1]];
    const brk = pages ? p.breaks.find((x) => x.at === a) : undefined;
    if (brk) out.push(<span key={`b${a}`} className="mx-0.5 rounded bg-muted px-1 align-[1px] t-tiny text-muted-foreground tabular-nums select-none" title={`第 ${brk.page} 页`}>{`p.${brk.page}`}</span>);
    const piece = chars.slice(a, b).join("");
    out.push(<span key={a}>{piece}</span>);
  }
  return <>{out}</>;
}

function Apparatus({ p, focus }: { p: ConceptPara; focus?: boolean }) {
  const tone = p.role === "sidenote" ? "border-warn bg-warn" : "border-border bg-muted/50";
  return (
    <div data-book-focus={focus || undefined} className={`mt-1 rounded border-l-2 px-2 py-1 t-small leading-relaxed text-muted-foreground ${tone}`}>
      <span className="mr-1 t-tiny font-medium">{ROLE[p.role]}</span>
      <span className="t-tiny tabular-nums">{p.key}</span>
      <p className="selectable">{p.text}</p>
    </div>
  );
}

function Reader({ view, crumbs, landing }: { view: ConceptUnitView; crumbs: { label: string; onClick?: () => void }[]; landing?: BookLanding }) {
  const [storedMode, setMode] = useStoredState<Mode>("concept.mode", "both");
  const [showLanding, setShowLanding] = useState(() =>
    landing?.seq !== undefined ? storedMode === (landing.translation ? "en" : "zh") : !!landing?.translation,
  );
  const mode = showLanding ? "both" : storedMode;
  const passageList = useRef<HTMLDivElement>(null);
  const isTarget = (p: ConceptPara, translation = false) => !!landing && landing.seq === p.seq && !!landing.translation === translation;
  useLayoutEffect(() => {
    if (landing?.seq !== undefined) passageList.current?.querySelector("[data-book-focus]")?.scrollIntoView({ block: "center", inline: "nearest" });
  }, [landing]);
  const zhBySeq = useMemo(() => new Map(view.translation.map((p) => [p.seq, p])), [view.translation]);
  const guides = view.translation.filter((p) => p.role === "guide");
  const body = view.paragraphs.filter((p) => p.role === "body");
  const notes = useMemo(() => attachedNotes(view.paragraphs), [view.paragraphs]);
  const translationNotes = useMemo(() => attachedNotes(view.translation), [view.translation]);
  const hasZh = view.translation.length > 0;
  const showZh = hasZh && mode !== "en";
  const showEn = mode !== "zh" || !hasZh;
  const pages = view.paragraphs.some((p) => p.page);

  const unitLabel = `${view.unit.key} ${view.unit.label}`;

  // 把正文段落排成一组一组：对着同一段中译的几段原文并成一组；中译里没有对应原文的段落按书里的顺序单独成组
  const groups = useMemo(() => {
    const zhBody = view.translation.filter((p) => p.role === "body");
    const out: Group[] = [];
    let next = 0;
    const orphansBefore = (seq: number) => {
      for (; next < zhBody.length && zhBody[next].seq < seq; next++) if (zhBody[next].partners.length === 0) out.push({ en: [], zh: [zhBody[next]] });
    };
    let last: Group | null = null;
    for (const p of view.paragraphs.filter((x) => x.role === "body")) {
      const zs = p.partners.map((s) => zhBySeq.get(s)).filter((z) => z !== undefined);
      if (last && zs.length > 0 && last.zh.length === zs.length && last.zh.every((z, i) => z.seq === zs[i].seq)) {
        last.en.push(p);
        continue;
      }
      if (view.aligned && zs.length > 0) orphansBefore(zs[0].seq);
      last = { en: [p], zh: zs };
      out.push(last);
    }
    if (view.aligned) orphansBefore(Infinity);
    return out;
  }, [view.paragraphs, view.translation, view.aligned, zhBySeq]);
  // 每一组画在它第一段原文的位置上；前面紧挨着的「只有中译」的组跟着它，最后剩下的画在末尾
  const { groupsAt, trailing } = useMemo(() => {
    const groupsAt = new Map<number, Group[]>();
    let pending: Group[] = [];
    for (const g of groups) {
      pending.push(g);
      if (g.en.length > 0) {
        groupsAt.set(g.en[0].seq, pending);
        pending = [];
      }
    }
    return { groupsAt, trailing: pending };
  }, [groups]);

  const row = (g: Group) => {
    const several = g.en.length > 1 || g.zh.length > 1;
    return (
      <div key={g.en.length > 0 ? g.en[0].seq : `zh${g.zh[0].seq}`} className={`grid gap-x-4 border-b border-border/50 py-2 ${showEn && showZh ? "grid-cols-[64px_minmax(0,1fr)_minmax(0,1fr)]" : "grid-cols-[64px_minmax(0,1fr)]"}`}>
        <div className={`grid grid-cols-subgrid content-start gap-y-2 ${showEn ? "col-span-2" : ""}`}>
          {g.en.length === 0 && (
            <>
              <div />
              {showEn && <div className="t-small text-muted-foreground">—</div>}
            </>
          )}
          {g.en.map((p) => {
            const ownNotes = notes.get(p.seq) ?? [];
            return (
              <div key={p.seq} data-book-focus={isTarget(p) || undefined} className="col-span-full grid grid-cols-subgrid rounded">
                <div className="pt-0.5 text-right">
                  <span className="px-1 t-tiny font-medium text-muted-foreground tabular-nums">{p.key}</span>
                  {pages && p.page && <div className="mt-0.5 t-tiny text-muted-foreground tabular-nums">p.{p.page}</div>}
                </div>
                {showEn && (
                  <div className="selectable font-serif t-item leading-relaxed">
                    <Body p={p} pages={pages} />
                    {ownNotes.map((n) => (
                      <Apparatus key={n.seq} p={n} focus={isTarget(n)} />
                    ))}
                  </div>
                )}
              </div>
            );
          })}
        </div>
        {showZh && (
          <div className="space-y-2 t-item leading-relaxed">
            {several && (
              <div className="t-tiny text-muted-foreground tabular-nums select-none">
                {g.en.length} ↔ {g.zh.length}
              </div>
            )}
            {g.zh.length === 0 && <span className="t-small text-muted-foreground">—</span>}
            {g.zh.map((zh) => (
              <div key={zh.seq} data-book-focus={isTarget(zh, true) || undefined} className="selectable rounded">
                <Body p={zh} pages={false} />
                {translationNotes.get(zh.seq)?.map((n) => (
                  <Apparatus key={n.seq} p={n} focus={isTarget(n, true)} />
                ))}
              </div>
            ))}
          </div>
        )}
      </div>
    );
  };

  return (
    <Page
      crumbs={[...crumbs, { label: unitLabel }]}
      actions={
        <>
          {hasZh && (
            <div className="flex overflow-hidden rounded-md border t-small">
              {(["both", "en", "zh"] as Mode[]).map((m) => (
                <button key={m} onClick={() => { setMode(m); setShowLanding(false); }} className={`px-2 py-1 ${mode === m ? "bg-accent text-accent-foreground" : "hover:bg-muted"}`}>
                  {m === "both" ? "中英并排" : m === "en" ? "原文" : "中译"}
                </button>
              ))}
            </div>
          )}
        </>
      }
    >
      <p className="t-small text-muted-foreground tabular-nums">
        {body.length} 段{view.unit.sidenotes + view.unit.notes > 0 ? ` · 旁注 ${view.unit.sidenotes} · 注释 ${view.unit.notes}` : ""}
        {pages && view.unit.pages ? ` · p.${view.unit.pages[0]}–${view.unit.pages[1]}` : ""}
      </p>
      {hasZh && !view.aligned && <Notice title={`未对齐 · ${body.length} / ${view.unit.otherCount ?? "?"} 段`} />}
      {hasZh && view.aligned && view.unit.low && (
        <Notice
          title={`对齐存疑 · ${body.length} / ${view.unit.otherCount ?? "?"} 段${view.unit.method === "fitted" ? ` · ${Math.round((view.unit.confidence ?? 0) * 100)}%` : ""}`}
        />
      )}
      {hasZh && view.aligned && !view.unit.low && view.unit.method === "fitted" && (
        <p className="t-small text-muted-foreground tabular-nums">
          自动对齐 · {body.length} / {view.unit.otherCount ?? "?"} 段
          {view.merged > 0 ? ` · 一对多 ${view.merged}` : ""}
          {view.unmatched > 0 ? ` · 无对应 ${view.unmatched}` : ""}
        </p>
      )}
      {showZh && guides.length > 0 && (
        <details className="rounded-md border border-border bg-muted/40 px-3 py-2 t-small">
          <summary className="cursor-pointer font-medium">
            导读（{guides.length} 段）
          </summary>
          <div className="selectable mt-2 space-y-1.5 leading-relaxed text-muted-foreground">
            {guides.map((g) => (
              <p key={g.seq}>
                <span className="mr-1 t-tiny tabular-nums">{g.key}</span>
                {g.text}
              </p>
            ))}
          </div>
        </details>
      )}

      <div ref={passageList}>
        {mode === "zh" && hasZh && !view.aligned
          ? view.translation
              .filter((p) => p.role === "body")
              .map((p) => (
                <div key={p.seq} data-book-focus={isTarget(p, true) || undefined} className="grid grid-cols-[64px_minmax(0,1fr)] gap-x-4 border-b border-border/50 py-2">
                  <span className="pt-0.5 text-right t-tiny text-muted-foreground tabular-nums">{p.key}</span>
                  <div className="selectable t-item leading-relaxed">
                    {p.text}
                    {translationNotes.get(p.seq)?.map((n) => (
                      <Apparatus key={n.seq} p={n} focus={isTarget(n, true)} />
                    ))}
                  </div>
                </div>
              ))
          : view.paragraphs.map((p) =>
              p.role === "heading" ? (
                <h2 key={p.seq} data-book-focus={isTarget(p) || undefined} className="mt-4 mb-1 rounded text-center t-ui font-semibold tracking-wide whitespace-pre-line">
                  {p.text}
                </h2>
              ) : p.role === "body" ? (
                (groupsAt.get(p.seq) ?? []).map(row)
              ) : p.attached === null && (p.role === "note" || p.role === "sidenote") ? (
                <div key={p.seq} className="ml-[80px]">
                  <Apparatus p={p} focus={isTarget(p)} />
                </div>
              ) : isTarget(p) && !(showEn && p.attached !== null && notes.get(p.attached)?.includes(p))
                ? <Apparatus key={p.seq} p={p} focus /> : null,
            )}
        {!(mode === "zh" && hasZh && !view.aligned) && trailing.map(row)}
      </div>

    </Page>
  );
}

/** 读一章（加载中、出错的外壳） */
export function UnitScreen({ textUid, unit, crumbs, landing }: { textUid: string; unit: number; crumbs: { label: string; onClick?: () => void }[]; landing?: BookLanding }) {
  const translation = landing?.translation;
  const q = useQuery({ queryKey: ["conceptUnit", textUid, unit, translation], queryFn: () => api.conceptUnitGet(textUid, unit, translation) });
  if (q.error) return <p className="selectable m-6 t-small text-destructive">{String(q.error)}</p>;
  if (!q.data) return <LoaderCircle size={16} className="m-6 st-spin text-muted-foreground" />;
  return <Reader view={q.data} crumbs={crumbs} landing={landing} />;
}
