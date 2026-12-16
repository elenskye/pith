// 读书：解析过的书 → 一本书（各章、译本）→ 一章（原文，中英并排）。左边是书和它的各章。
// 文本层的规则都在 Rust（crates/concept-engine、src-tauri/src/concept/）；这里只管界面。
import { useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { BookOpenText, LoaderCircle } from "lucide-react";
import { api, type ConceptTextSummary } from "@/shared/ipc";
import { useUi } from "@/shared/ui";
import { NavItem, NavLabel, SideNav } from "@/app/SideNav";
import type { BookLanding, BookTarget } from "@/app/nav";
import { Badge, Notice, Page, SectionTitle } from "@/shared/parts";
import { ParseDialog } from "@/concept/ParseDialog";
import { UnitScreen } from "@/concept/Reader";

/** 看到哪：哪本书、哪一章 */
type BookAt = { text: string | null; unit: number | null; landing?: BookLanding };

const SHELF = { label: "书" };

/** 书和侧栏；删掉一本书回到书架 */
export function BookHost({ book, renderHeader }: { book: BookTarget; renderHeader: (title: string) => React.ReactNode }) {
  const [request, setRequest] = useState(book);
  const [at, setAt] = useState<BookAt>({ text: book.text, unit: book.landing?.unit ?? null, landing: book.landing });
  const texts = useQuery({ queryKey: ["conceptTexts"], queryFn: api.conceptTextsList, staleTime: 0, enabled: !!at.text });
  if (request !== book) {
    setRequest(book);
    setAt({ text: book.text, unit: book.landing?.unit ?? null, landing: book.landing });
  }
  const books = (texts.data ?? []).filter((t) => !t.originalUid || t.uid === at.text);
  const active = books.find((t) => t.uid === at.text);
  const title = active ? bookName(active) : (at.text === book.text && book.title) || SHELF.label;
  const shelf = { ...SHELF, onClick: () => setAt({ text: null, unit: null }) };
  let body: React.ReactNode;
  if (at.text && at.unit !== null) {
    body = <UnitScreen key={JSON.stringify([at.text, at.unit, at.landing?.seq, at.landing?.translation, book.request])}
      textUid={at.text} unit={at.unit} landing={at.landing} crumbs={[shelf]} />;
  } else if (at.text) {
    body = <BookHome uid={at.text} shelf={shelf} onUnit={(unit) => setAt({ text: at.text, unit })} />;
  } else {
    body = <Shelf onOpen={(uid) => setAt({ text: uid, unit: null })} />;
  }
  return (
    <>
      {renderHeader(title)}
      <div className={`skill-surface ${at.text ? "has-nav" : ""}`}>
        {at.text && (
          <div className="skill-nav no-swipe">
            <BookSidebar books={books} error={texts.error} at={at} onAt={setAt} />
          </div>
        )}
        <div className="min-w-0">{body}</div>
      </div>
    </>
  );
}

const bookName = (text: ConceptTextSummary) => text.title || text.itemTitle || "（无标题）";

/** 侧栏：书 → 章。书是解析过的原著（译本挂在原著下面，不单列） */
function BookSidebar({ books, error, at, onAt }: { books: ConceptTextSummary[]; error: Error | null; at: BookAt; onAt: (at: BookAt) => void }) {
  const view = useQuery({ queryKey: ["conceptText", at.text], queryFn: () => api.conceptTextGet(at.text!), enabled: !!at.text });
  const chapters = (view.data?.units ?? []).filter((u) => u.body > 0 || u.index === at.unit);
  return (
    <SideNav title="书">
      <NavItem icon={<BookOpenText size={14} />} label="书" active={!at.text} onClick={() => onAt({ text: null, unit: null })} />
      {error && <p className="selectable px-2 t-small text-destructive">{String(error)}</p>}
      {books.map((b) => (
        <div key={b.uid} className="mt-1">
          <NavItem
            label={bookName(b)}
            sub={[b.language === "zh" ? "中文" : "英文", b.translationUid ? "有中译" : null, b.hasPages ? "有页码" : null].filter(Boolean).join(" · ")}
            active={at.text === b.uid && at.unit === null}
            onClick={() => onAt({ text: b.uid, unit: null })}
          />
          {at.text === b.uid && (
            <>
              <NavLabel>章</NavLabel>
              {chapters.map((u) => (
                <NavItem
                  key={u.index}
                  indent
                  label={`${u.key} ${u.label}`}
                  title={u.label}
                  right={u.aligned === false ? <Badge tone="warn">未对齐</Badge> : u.low ? <Badge tone="warn">对齐存疑</Badge> : undefined}
                  active={at.unit === u.index}
                  onClick={() => onAt({ text: b.uid, unit: u.index })}
                />
              ))}
            </>
          )}
        </div>
      ))}
    </SideNav>
  );
}

/** 没选书：解析过的书 */
function Shelf({ onOpen }: { onOpen: (uid: string) => void }) {
  const texts = useQuery({ queryKey: ["conceptTexts"], queryFn: api.conceptTextsList, staleTime: 0 });
  const books = (texts.data ?? []).filter((t) => !t.originalUid);
  return (
    <Page crumbs={[SHELF]}>
      <section>
        <SectionTitle>解析过的书</SectionTitle>
        {texts.error && <p className="selectable t-small text-destructive">{String(texts.error)}</p>}
        <ul className="space-y-2">
          {books.map((b) => {
            const tr = texts.data?.find((t) => t.uid === b.translationUid);
            return (
              <li key={b.uid}>
                <button onClick={() => onOpen(b.uid)} className="flex w-full items-start gap-3 rounded-lg border bg-card px-3 py-2 text-left hover:bg-muted">
                  <BookOpenText size={16} className="mt-0.5 shrink-0 text-muted-foreground" />
                  <span className="min-w-0 flex-1">
                    <span className="block t-ui font-medium">{b.title || b.itemTitle}</span>
                    <span className="block t-small text-muted-foreground">
                      {[b.format.toUpperCase(), b.language === "zh" ? "中文" : "英文", b.hasPages ? "有页码" : null, b.numbering === "glasgow" ? "篇.章.段" : b.numbering === "chapter" ? "章.段" : "段"].filter(Boolean).join(" · ")}
                    </span>
                    {tr && <span className="block t-small text-muted-foreground">中译：{tr.title || tr.itemTitle}</span>}
                  </span>
                </button>
              </li>
            );
          })}
        </ul>
      </section>
    </Page>
  );
}

/** 一本书：各章（段数、页码、对没对齐）、译本 */
function BookHome({ uid, shelf, onUnit }: { uid: string; shelf: { label: string; onClick: () => void }; onUnit: (unit: number) => void }) {
  const qc = useQueryClient();
  const ui = useUi();
  const v = useQuery({ queryKey: ["conceptText", uid], queryFn: () => api.conceptTextGet(uid) });
  const texts = useQuery({ queryKey: ["conceptTexts"], queryFn: api.conceptTextsList });
  const [reparsing, setReparsing] = useState(false);
  if (v.error) return <p className="selectable m-6 t-small text-destructive">{String(v.error)}</p>;
  if (!v.data) return <LoaderCircle size={16} className="m-6 st-spin text-muted-foreground" />;
  const d = v.data;
  const chapters = d.units.filter((u) => u.body > 0);
  const orphans = (texts.data ?? []).filter((t) => t.uid !== uid && t.language !== d.summary.language && !t.originalUid && !t.translationUid);
  const link = async (translation: string) => {
    try {
      await api.conceptTextLink(translation, uid);
      qc.invalidateQueries({ queryKey: ["conceptText"] });
      qc.invalidateQueries({ queryKey: ["conceptTexts"] });
    } catch (e) {
      ui.notify(String(e), "error");
    }
  };
  const remove = async () => {
    if (!(await ui.confirm({ title: "删除这份文本？", message: "不能撤销", confirm: "删除", danger: true }))) return;
    try {
      await api.conceptTextDelete(uid);
      qc.invalidateQueries({ queryKey: ["conceptTexts"] });
      qc.invalidateQueries({ queryKey: ["source"] });
      shelf.onClick();
    } catch (e) {
      ui.notify(String(e), "error");
    }
  };
  const attachment = d.summary.attachmentId;
  return (
    <Page
      crumbs={[shelf, { label: d.summary.title || d.summary.itemTitle || "书" }]}
      actions={
        <span className="flex gap-2">
          {attachment !== null && (
            <button onClick={() => setReparsing(true)} className="pith-button pith-button--quiet pith-button--s">
              重新解析…
            </button>
          )}
          <button onClick={() => void remove()} className="pith-link is-danger">
            删除…
          </button>
        </span>
      }
    >
      {reparsing && attachment !== null && <ParseDialog attachmentId={attachment} title={d.summary.title || d.summary.itemTitle || "书"} onClose={() => setReparsing(false)} />}
      <div className="t-small text-muted-foreground">
        <p>
          {d.summary.itemTitle && <>{d.summary.itemTitle} · </>}
          {d.summary.format.toUpperCase()} · {d.summary.hasPages ? `页码 · ${d.summary.pageSource}` : "无页码"}
          {d.summary.converter && ` · ${d.summary.converter}`}
        </p>
        {d.translation ? (
          <p className="tabular-nums">
            中译：{d.translation.title || d.translation.itemTitle} · 对齐 {d.alignedUnits} 章
            {d.fittedUnits > 0 && ` · 自动 ${d.fittedUnits}`}
            {d.lowUnits.length > 0 && <span className="text-warn"> · 存疑 {d.lowUnits.length}（{d.lowUnits.slice(0, 8).join("、")}{d.lowUnits.length > 8 ? "…" : ""}）</span>}
            {d.mismatchedUnits.length > 0 && <span className="text-warn"> · 未对齐 {d.mismatchedUnits.length}（{d.mismatchedUnits.slice(0, 8).join("、")}{d.mismatchedUnits.length > 8 ? "…" : ""}）</span>}
          </p>
        ) : (
          orphans.length > 0 && (
            <p className="flex items-center gap-2">
              {orphans.map((o) => (
                <button key={o.uid} onClick={() => void link(o.uid)} className="pith-button pith-button--quiet pith-button--s">
                  关联中译「{o.title || o.itemTitle}」
                </button>
              ))}
            </p>
          )
        )}
        {d.summary.warnings.length > 0 && <Notice title="提示" items={d.summary.warnings} />}
      </div>
      <section>
        <SectionTitle>各章</SectionTitle>
        <table className="w-full text-left t-small">
          <thead className="text-muted-foreground">
            <tr className="border-b">
              <th className="py-1 pr-2 font-normal">段落号</th>
              <th className="py-1 pr-2 font-normal">章</th>
              <th className="py-1 pr-2 text-right font-normal">正文</th>
              <th className="py-1 pr-2 text-right font-normal">旁注 / 注释</th>
              <th className="py-1 pr-2 font-normal">页</th>
              <th className="py-1 font-normal">中译</th>
            </tr>
          </thead>
          <tbody>
            {chapters.map((u) => (
              <tr key={u.index} onClick={() => onUnit(u.index)} className="cursor-pointer border-b border-border/60 hover:bg-muted">
                <td className="py-1 pr-2 font-medium tabular-nums">{u.key}</td>
                <td className="py-1 pr-2">{u.label}</td>
                <td className="py-1 pr-2 text-right tabular-nums">{u.body}</td>
                <td className="py-1 pr-2 text-right text-muted-foreground tabular-nums">{u.sidenotes + u.notes > 0 ? `${u.sidenotes} / ${u.notes}` : ""}</td>
                <td className="py-1 pr-2 text-muted-foreground tabular-nums">{u.pages ? `${u.pages[0]}–${u.pages[1]}` : ""}</td>
                <td className="py-1">
                  {u.aligned === null ? (
                    ""
                  ) : !u.aligned ? (
                    <Badge tone="warn">{`未对齐（${u.otherCount ?? 0} 段）`}</Badge>
                  ) : u.low ? (
                    <Badge tone="warn">{u.method === "fitted" ? `存疑（${u.otherCount ?? 0} 段）` : "对齐存疑"}</Badge>
                  ) : u.method === "fitted" ? (
                    <Badge>{`自动对齐（${u.otherCount ?? 0} 段）`}</Badge>
                  ) : (
                    <Badge tone="ok">对齐</Badge>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </section>
    </Page>
  );
}
