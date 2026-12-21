import { useState } from "react";
import { useMutation, useQuery } from "@tanstack/react-query";
import { api, type NamedRef, type Parent, type Target } from "@/shared/ipc";
import { TagInput, useMutate, useUi } from "@/shared/ui";
import { useRead } from "@/reader/useRead";
import { ParseDialog } from "@/concept/ParseDialog";
import { localMinute } from "@/shared/format";
import type { Selection } from "./ItemList";
import type { Scope } from "./scope";

export type Props = { selection: Selection[]; onSelection: (s: Selection[]) => void; scope: Scope };

export function Grid({ children }: { children: React.ReactNode }) {
  return <dl className="pd-grid">{children}</dl>;
}

export function F({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div className="contents">
      <dt>{label}</dt>
      <dd>{children}</dd>
    </div>
  );
}

export function Section({ title, children, action }: { title: string; children: React.ReactNode; action?: React.ReactNode }) {
  return (
    <section className="pd-sec">
      <header>
        <h3>{title}</h3>
        {action}
      </header>
      {children}
    </section>
  );
}

export function SmallButton({ onClick, children, danger, title }: { onClick: () => void; children: React.ReactNode; danger?: boolean; title?: string }) {
  return (
    <button onClick={onClick} title={title} className={`pd-btn ${danger ? "is-danger" : ""}`}>
      {children}
    </button>
  );
}

/** 在回收站时的提示条 + 恢复 / 永久删除；不在时返回「移到回收站」按钮放在底部 */
export function useTrashActions(target: Target, deletedAt: string | null, onGone: () => void) {
  const ui = useUi();
  const mutate = useMutate();
  const banner = deletedAt ? (
    <div className="pd-banner">
      <span>回收站 · {localMinute(deletedAt, true)}</span>
      <SmallButton onClick={() => mutate(() => api.trashRestore([target]))}>恢复</SmallButton>
      <SmallButton
        danger
        onClick={async () => {
          const ok = await ui.confirm({ title: "永久删除？", confirm: "永久删除", danger: true });
          if (ok && (await mutate(() => api.trashDelete([target])))) onGone();
        }}
      >
        永久删除
      </SmallButton>
    </div>
  ) : null;
  const footer = deletedAt ? null : (
    <div className="pd-foot">
      <button className="pith-link is-danger" onClick={() => mutate(() => api.trashMove([target])).then((r) => r !== undefined && onGone())}>
        移到回收站
      </button>
    </div>
  );
  return { banner, footer };
}

export function ParentLink({ parent, onSelect }: { parent: Parent | null; onSelect: (s: Selection) => void }) {
  if (!parent) return null;
  return (
    <button onClick={() => onSelect({ kind: parent.kind, id: parent.id })} className="pd-parent pith-link">
      所属{parent.kind === "item" ? "文献" : "笔记"}：{parent.title || "（无标题）"}
    </button>
  );
}

/** EPUB / PDF 附件：解析成文本；解析过的显示「打开书」和「重新解析」 */
export function ParseButton({ id, title, contentType, status }: { id: number; title: string; contentType: string | null; status: string }) {
  const [open, setOpen] = useState(false);
  const ok = status !== "missing" && (contentType === "application/epub+zip" || contentType === "application/pdf");
  const parsed = useQuery({ queryKey: ["conceptAttachment", id], queryFn: () => api.conceptAttachmentText(id), enabled: ok, staleTime: 0 });
  if (!ok) return null;
  const go = (uid: string) => window.dispatchEvent(new CustomEvent("pith:open-concept", { detail: uid }));
  return (
    <>
      {parsed.data ? (
        <>
          <button onClick={() => go(parsed.data!)} className="pd-btn">
            打开书
          </button>
          <button onClick={() => setOpen(true)} className="pd-btn">
            重新解析
          </button>
        </>
      ) : (
        <button onClick={() => setOpen(true)} className="pd-btn">
          解析成文本
        </button>
      )}
      {open && <ParseDialog attachmentId={id} title={title} onClose={() => setOpen(false)} onSaved={go} />}
    </>
  );
}

export function ReadButton({ id, primary }: { id: number; primary?: boolean }) {
  const { read } = useRead();
  return (
    <button
      onClick={(e) => {
        e.stopPropagation();
        read(id);
      }}
      className={`pd-btn ${primary ? "is-primary" : ""}`}
    >
      阅读
    </button>
  );
}

export function OpenButton({ id, label = "打开" }: { id: number; label?: string }) {
  const open = useMutation({ mutationFn: () => api.attachmentsOpen(id) });
  return (
    <span className="pd-open">
      <button
        onClick={(e) => {
          e.stopPropagation();
          open.mutate();
        }}
        className="pd-btn"
      >
        {label}
      </button>
      {open.error && <span className="pd-err-s">{String(open.error)}</span>}
    </span>
  );
}

/** 标签：× 去掉，输入框回车添加（有已有标签的提示） */
export function TagEditor({ tags, target, disabled }: { tags: string[]; target: Target; disabled?: boolean }) {
  const mutate = useMutate();
  const [draft, setDraft] = useState("");
  const add = async (raw: string = draft) => {
    const name = raw.trim();
    if (!name) return;
    if ((await mutate(() => api.tagsAdd([target], name))) !== undefined) setDraft("");
  };
  return (
    <div className="pd-tags">
      {tags.map((t) => (
        <span key={t} className="pith-tag">
          {t}
          {!disabled && (
            <button onClick={() => mutate(() => api.tagsRemove([target], t))} className="pith-tag-x" aria-label={`去掉 ${t}`}>
              ×
            </button>
          )}
        </span>
      ))}
      {!disabled && (
        <TagInput
          value={draft}
          onChange={setDraft}
          onEnter={(v) => void add(v)}
          onPick={(name) => void add(name)}
          onBlur={() => draft.trim() && void add()}
          exclude={tags}
          placeholder="＋ 标签"
          className="selectable pith-tag-add"
        />
      )}
    </div>
  );
}

/** 所在集合：× 移出，＋ 加入 */
export function CollectionsEditor({ collections, target, disabled }: { collections: NamedRef[]; target: Target; disabled?: boolean }) {
  const ui = useUi();
  const mutate = useMutate();
  return (
    <span className="pd-tags is-inline">
      {collections.length === 0 && <span className="pd-dim">未分类</span>}
      {collections.map((c) => (
        <span key={c.id} className="pith-tag is-col">
          {c.name}
          {!disabled && (
            <button onClick={() => mutate(() => api.collectionsRemove(c.id, [target]))} className="pith-tag-x" aria-label={`移出 ${c.name}`}>
              ×
            </button>
          )}
        </span>
      ))}
      {!disabled && (
        <button
          onClick={async () => {
            const cid = await ui.pickCollection({ title: "添加到集合", confirm: "添加" });
            if (cid) await mutate(() => api.collectionsAdd(cid, [target]));
          }}
          className="pith-tag-add is-btn"
          title="添加到集合"
        >
          ＋
        </button>
      )}
    </span>
  );
}
