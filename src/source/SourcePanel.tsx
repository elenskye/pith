// 从引用打开一份原文，可按章阅读、对照译文或回到原件。
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { keepPreviousData, useQuery, useQueryClient } from "@tanstack/react-query";
import { listen } from "@tauri-apps/api/event";
import { ArrowUpRight, ExternalLink, File, Library, LoaderCircle, X } from "lucide-react";
import { useNav } from "@/app/nav";
import { useRead } from "@/reader/useRead";
import { Select } from "@/shared/controls";
import { api } from "@/shared/ipc";
import { sourceFileState, sourcePanelKeys } from "./availability";
import { mdTable } from "./mdTable";
import { latestOnly, splitRefs } from "./refs";

export function SourcePanel({ material, passage, hidden, onClose }: { material: string; passage: number | null; hidden: boolean; onClose: () => void }) {
  const nav = useNav();
  const { read, readFile } = useRead();
  const qc = useQueryClient();
  const [unit, setUnit] = useState<number | null>(null);
  const [pairs, setPairs] = useState(false);
  const [sourceKey, fileKey] = sourcePanelKeys(material);
  const meta = useQuery({ queryKey: sourceKey, queryFn: () => api.kbMaterial(material) });
  const m = meta.data;
  const bookText = m?.bookExists ? m.sourceRef : null;
  const original = useQuery({
    queryKey: ["sourceText", material, unit, unit === null ? passage : null],
    queryFn: () => api.kbRead(material, unit, unit === null ? passage : null),
    placeholderData: keepPreviousData,
  });
  const v = original.data;
  const file = useQuery({
    queryKey: fileKey,
    queryFn: () => api.kbFileInfo(material),
    enabled: m?.sourceKind === "file" || m?.sourceKind === "concept_text",
  });
  useEffect(() => {
    const off = listen("source-layer-synced", () => {
      for (const queryKey of sourcePanelKeys(material)) void qc.invalidateQueries({ queryKey, exact: true });
    });
    return () => { void off.then((f) => f()).catch(() => {}); };
  }, [material, qc]);

  // 原文件不在了：段落照常读，打开原文件、按页跳进本机 PDF 的动作都藏起来
  const { missing, canOpenFile, localPdf } = sourceFileState(m, file.data);
  // 切章还没回来时屏上是上一章：它的页码不能点，免得跳进上一章
  const switching = original.isPlaceholderData;
  const focused = v?.passages.find((p) => p.id === v.focus);
  const pdfPosition = focused ?? (unit !== null ? v?.passages.find((p) => p.pdfPage !== null) : undefined);
  // 「读书」的落点：切过章就是这一章第一段，和 PDF 一样
  const bookPosition = focused ?? (unit !== null ? v?.passages.find((p) => p.role !== "matter") : undefined);
  const attachment = missing ? null : pdfPosition?.attachment ?? (m?.sourceKind === "attachment" && m.sourceRef ? Number(m.sourceRef) : null);
  const picture = v?.picture ?? (m?.picture != null ? { kind: "kb", id: m.picture, caption: "" } : null);
  const hasPairs = !!v && Object.keys(v.pairs).length > 0;

  // 点 [P..] 跳段：只认最后一次点的，面板关了全作废
  const [jumps] = useState(latestOnly);
  useEffect(() => jumps.cancel, [jumps]);

  const close = useRef<HTMLButtonElement>(null);
  const body = useRef<HTMLDivElement>(null);
  const focus = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (!hidden) close.current?.focus({ preventScroll: true });
  }, [hidden]);
  useLayoutEffect(() => {
    if (focus.current) focus.current.scrollIntoView({ block: "center" });
    else if (body.current) body.current.scrollTop = 0;
  }, [v?.unit, v?.focus]);

  return (
    <div className="pith-scrim source-overlay" hidden={hidden} onClick={(e) => e.target === e.currentTarget && onClose()}>
      <section className="source-panel" role="dialog" aria-modal="true" aria-labelledby="source-title">
        <header className="source-header">
          <div className="source-heading">
            <h2 id="source-title" className="selectable">
              {m?.title ?? "原文"}
              {missing && <i className="watch-miss source-miss" role="img" aria-label="不在了" />}
            </h2>
            {m?.sub && <p className="selectable" title={m.sub}>{m.sub}</p>}
          </div>
          <button ref={close} className="source-icon" onClick={onClose} aria-label="关上">
            <X />
          </button>
        </header>
        {m && (attachment !== null || localPdf !== null || m.url || canOpenFile || m.item != null || bookText) && (
          <div className="source-actions">
            {(attachment !== null || localPdf !== null) && (
              <button
                className="pith-link"
                disabled={switching}
                onClick={() => {
                  const page = pdfPosition?.pdfPage ?? undefined;
                  if (attachment !== null) read(attachment, page, focused?.id);
                  else if (localPdf !== null) readFile(localPdf, page, focused?.id);
                }}
              >
                阅读
              </button>
            )}
            {bookText && (
              <button className="pith-link" disabled={switching || (passage !== null && original.isPending)} onClick={async () => {
                if (!bookPosition) {
                  nav.openBook(bookText, m.title);
                  return;
                }
                const mine = jumps.next();
                const at = await api.kbPassageWhere(bookPosition.id).catch(() => null);
                if (!mine()) return;
                if (at?.book) nav.openPassage(at);
                else if (!at) nav.say(`P${bookPosition.id} 不可用`);
                else void qc.invalidateQueries({ queryKey: sourceKey, exact: true });
              }}>
                读书
              </button>
            )}
            {m.url && (
              <button className="source-icon" title="打开网页" aria-label="打开网页" onClick={() => void api.openUrl(m.url!).catch((e) => nav.say(String(e)))}>
                <ExternalLink />
              </button>
            )}
            {canOpenFile && (
              <button className="source-icon" title="打开原文件" aria-label="打开原文件" onClick={() => void api.kbOpenFile(material).catch((e) => nav.say(String(e)))}>
                <File />
              </button>
            )}
            {m.item != null && (
              <button className="source-icon" title="文献库" aria-label="文献库" onClick={() => nav.openItem(m.item!)}>
                <Library />
              </button>
            )}
          </div>
        )}
        {v && (v.units.length > 1 || v.units[0]?.key || v.units[0]?.label || hasPairs) && (
          <div className="source-toc">
            {v.units.length > 1 ? (
              <Select
                value={String(v.unit)}
                onChange={(x) => setUnit(Number(x))}
                title="章"
                className="min-w-0"
                options={v.units.map((u, i) => ({ value: String(i), label: u.key && u.label && u.key !== u.label ? `${u.key}　${u.label}` : u.label || u.key || "正文" }))}
              />
            ) : (
              <span className="source-chapter">{v.units[0]?.label || v.units[0]?.key}</span>
            )}
            {hasPairs && (
              <button className={`pith-link ${pairs ? "is-on" : ""}`} title={v.pairTitle ?? undefined} aria-pressed={pairs} onClick={() => setPairs(!pairs)}>
                对照
              </button>
            )}
          </div>
        )}
        <div className="source-body" ref={body}>
          {(meta.isPending || original.isPending) && <LoaderCircle className="source-loading st-spin" role="status" aria-label="加载" />}
          {(meta.isError || original.isError) && <p className="source-status" role="status">原文不可用</p>}
          {picture && (
            <figure className="source-figure is-main">
              <img src={api.pictureUrl(picture)} alt={picture.caption || m?.title || ""} />
              {picture.caption && <figcaption>{picture.caption}</figcaption>}
            </figure>
          )}
          {v?.passages.map((p) => {
            const isFocus = p.id === v.focus;
            if (p.role === "matter" && !isFocus) return null;
            const loc = p.loc || [p.key, p.page && `第 ${p.page} 页`].filter(Boolean).join(" · ");
            return (
              <div key={p.id} ref={isFocus ? focus : undefined} data-role={p.role} className={`source-p ${isFocus ? "is-focus" : ""}`}>
                {!missing && p.pdfPage !== null && (p.attachment !== null || localPdf !== null) ? (
                  <button
                    className="source-loc source-page-link num"
                    disabled={switching}
                    onClick={() => (p.attachment !== null ? read(p.attachment, p.pdfPage!, p.id) : readFile(localPdf!, p.pdfPage!, p.id))}
                  >
                    {loc || `第 ${p.pdfPage} 页`} <ArrowUpRight aria-hidden="true" />
                  </button>
                ) : loc ? (
                  <span className="source-loc num">{loc}</span>
                ) : null}
                {mdTable(p.text, "source-table") ?? <p className="selectable"><Refs text={p.text} jumps={jumps} /></p>}
                {pairs && v.pairs[String(p.id)] && <p className="source-translation selectable">{v.pairs[String(p.id)]}</p>}
                {v.images?.[String(p.id)]?.map((im) => (
                  <figure key={`${im.kind}-${im.id}`} className="source-figure">
                    <img src={api.pictureUrl(im)} alt={im.caption} loading="lazy" />
                    {im.caption && <figcaption>{im.caption}</figcaption>}
                  </figure>
                ))}
              </div>
            );
          })}
          {v && !v.passages.length && !picture && (m?.body ? (
            <div className="source-p"><p className="selectable"><Refs text={m.body} jumps={jumps} /></p></div>
          ) : (
            <p className="source-status" role="status">无文本</p>
          ))}
        </div>
      </section>
    </div>
  );
}

/** 原文里的 [P123] 直接跳到另一段。 */
function Refs({ text, jumps }: { text: string; jumps: ReturnType<typeof latestOnly> }) {
  const nav = useNav();
  const go = async (id: number) => {
    const mine = jumps.next();
    const at = await api.kbPassageWhere(id).catch(() => null);
    if (!mine()) return;
    if (at) nav.openSource(at.material, at.passage);
    else nav.say(`P${id} 不可用`);
  };
  return splitRefs(text).map((part, i) => typeof part === "string" ? part : (
    <span key={i} className="num">
      [
      {part.map((id, j) => (
        <span key={j}>
          {j > 0 && ", "}
          <button className="source-ref" onClick={() => void go(id)}>P{id}</button>
        </span>
      ))}
      ]
    </span>
  ));
}
