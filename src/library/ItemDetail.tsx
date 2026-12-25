import { useQuery } from "@tanstack/react-query";
import {
  api,
  type AttachmentDetail,
  type ChildAttachment,
  type PdfText,
  type CollectionDetail,
  type ItemDetail,
  type NoteDetail,
  type Target,
} from "@/shared/ipc";
import { EditableText, useMutate, useUi } from "@/shared/ui";
import { Select } from "@/shared/controls";
import { Mark } from "@/shared/marks";
import { useRead } from "@/reader/useRead";
import { MetadataBox } from "@/metadata/MetadataBox";
import type { Selection } from "./ItemList";
import { BatchPanel } from "./BatchPanel";
import { CreatorsEditor } from "./CreatorsEditor";
import { Grid, F, Section, useTrashActions, ParentLink, ParseButton, ReadButton, OpenButton, TagEditor, CollectionsEditor, type Props } from "./detailParts";
import {
  ADDABLE_FIELDS,
  ITEM_TYPE_OPTIONS,
  attachmentKindLabel,
  containerLabel,
  contentTypeLabel,
  fieldLabel,
  formatSize,
  itemTypeLabel,
  sourceLabel,
} from "./labels";
import { localMinute } from "@/shared/format";

/** 右侧：一项时显示（并可编辑）详情，多项时显示批量操作。只显示常用字段，其余收在「其他字段」。 */
export function DetailPane({ selection, onSelection, scope }: Props) {
  const one = selection.length === 1 ? selection[0] : null;
  const open = (s: Selection) => onSelection([s]);
  return (
    <div className="pd-wrap">
      {selection.length === 0 ? (
        null
      ) : !one ? (
        <BatchPanel selection={selection} onSelection={onSelection} scope={scope} />
      ) : one.kind === "item" ? (
        <Load key={`i${one.id}`} query={{ queryKey: ["item", one.id], queryFn: () => api.itemsGet(one.id) }} render={(d) => <Item d={d} onSelect={open} onGone={() => onSelection([])} />} />
      ) : one.kind === "attachment" ? (
        <Load
          key={`a${one.id}`}
          query={{ queryKey: ["attachment", one.id], queryFn: () => api.attachmentsGet(one.id) }}
          render={(d) => <Attachment d={d} onSelect={open} onGone={() => onSelection([])} />}
        />
      ) : one.kind === "note" ? (
        <Load key={`n${one.id}`} query={{ queryKey: ["note", one.id], queryFn: () => api.notesGet(one.id) }} render={(d) => <Note d={d} onSelect={open} onGone={() => onSelection([])} />} />
      ) : (
        <Load key={`c${one.id}`} query={{ queryKey: ["collection", one.id], queryFn: () => api.collectionsGet(one.id) }} render={(d) => <Collection d={d} onGone={() => onSelection([])} />} />
      )}
    </div>
  );
}

function Load<T>({ query, render }: { query: { queryKey: unknown[]; queryFn: () => Promise<T> }; render: (d: T) => React.ReactNode }) {
  const q = useQuery(query);
  if (q.error) return <p className="selectable pd-err">{String(q.error)}</p>;
  return q.data ? <div className="selectable pd">{render(q.data)}</div> : null;
}


/** R1：面板头上一个「阅读」（有能读的 PDF 时） */
function ReadItem({ d }: { d: ItemDetail }) {
  const { openItem } = useRead();
  if (!d.attachments.some((a) => a.readable)) return null;
  return (
    <p className="pd-read">
      <button className="pith-button pith-sweep" onClick={() => void openItem(d.id)}>
        阅读 <i className="ar not-italic">→</i>
      </button>
    </p>
  );
}

function Item({ d, onSelect, onGone }: { d: ItemDetail; onSelect: (s: Selection) => void; onGone: () => void }) {
  const ui = useUi();
  const mutate = useMutate();
  const target: Target = { kind: "item", id: d.id };
  const { banner, footer } = useTrashActions(target, d.deletedAt, onGone);
  const locked = d.deletedAt !== null;
  const save = (field: string) => (v: string) => mutate(() => api.itemsUpdate(d.id, { fields: { [field]: v } }));
  const types = ITEM_TYPE_OPTIONS.includes(d.itemType) ? ITEM_TYPE_OPTIONS : [d.itemType, ...ITEM_TYPE_OPTIONS];

  const addField = async (name: string) => {
    const value = await ui.prompt({ title: `添加字段：${fieldLabel(name)}`, confirm: "添加" });
    if (value) await save(name)(value);
  };

  return (
    <>
      {banner}
      <p className="panel-k">
        {itemTypeLabel(d.itemType)}
        {d.year ? ` · ${d.year}` : ""}
      </p>
      <EditableText value={d.title} onSave={save("title")} placeholder="（无标题）" disabled={locked} className="panel-title" />
      <CreatorsEditor d={d} disabled={locked} />
      <ReadItem d={d} />
      <Grid>
        <F label="类型">
          <Select value={d.itemType} disabled={locked} onChange={(v) => mutate(() => api.itemsUpdate(d.id, { itemType: v }))} className="pd-inline-select" menuClassName="pith-menu--tall">
            {types.map((t) => (
              <option key={t} value={t}>
                {itemTypeLabel(t)}
              </option>
            ))}
          </Select>
        </F>
        <F label="日期">
          <EditableText value={d.date} onSave={save("date")} disabled={locked} />
        </F>
        {(d.containerField || d.containerTitle) && (
          <F label={containerLabel(d.containerField)}>
            <EditableText value={d.containerTitle} onSave={save("container")} disabled={locked} />
          </F>
        )}
        <F label="DOI">
          <EditableText value={d.doi} onSave={save("DOI")} disabled={locked} />
        </F>
        <F label="ISBN">
          <EditableText value={d.isbn} onSave={save("ISBN")} disabled={locked} />
        </F>
        <F label="语言">
          <EditableText value={d.language} onSave={save("language")} placeholder="（自动）" disabled={locked} />
        </F>
        <F label="集合">
          <CollectionsEditor collections={d.collections} target={target} disabled={locked} />
        </F>
        {d.source && d.source !== "manual" && <F label="来源">{d.source === "intake" ? sourceLabel(d.source) : `${sourceLabel(d.source)} 导入`}</F>}
      </Grid>
      <TagEditor tags={d.tags} target={target} disabled={locked} />
      <MetadataBox itemId={d.id} hasIdentifier={!!(d.doi || d.isbn)} locked={locked} />

      <Section
        title={`附件（${d.attachments.length}）`}
        action={
          !locked && (
            <button
              onClick={async () => {
                const path = await api.pickAnyFile("添加附件");
                if (path) await mutate(() => api.attachmentsAdd(d.id, path));
              }}
              className="pith-link"
            >
              ＋ 添加附件
            </button>
          )
        }
      >
        {d.attachments.length > 0 && (
          <ul className="pd-files">
            {d.attachments.map((a) => (
              <ChildRow key={a.id} a={a} onSelect={onSelect} />
            ))}
          </ul>
        )}
      </Section>
      {d.notes.length > 0 && (
        <Section title={`笔记（${d.notes.length}）`}>
          <ul className="pd-files">
            {d.notes.map((n) => (
              <li key={n.id}>
                <button onClick={() => onSelect({ kind: "note", id: n.id })} className="pd-note pith-row">
                  <Mark path="types/note" className="tyi" />
                  <span>
                    <b>{n.title || "（无标题笔记）"}</b>
                    {n.preview && <small>{n.preview}</small>}
                  </span>
                </button>
              </li>
            ))}
          </ul>
        </Section>
      )}
      <Section title="摘要">
        <EditableText value={d.abstract} onSave={save("abstractNote")} multiline disabled={locked} className="pd-abstract" />
      </Section>
      <details className="pd-more">
        <summary>其他字段 <span className="num">{d.otherFields.length + (d.extra ? 1 : 0)}</span></summary>
        <Grid>
          {d.otherFields.map((f) => (
            <F key={f.name} label={fieldLabel(f.name)}>
              <EditableText value={f.value} onSave={save(f.name)} disabled={locked} />
            </F>
          ))}
          <F label="其他信息">
            <EditableText value={d.extra} onSave={save("extra")} multiline disabled={locked} />
          </F>
        </Grid>
        {!locked && (
          <Select value="" onChange={(v) => v && addField(v)} placeholder="＋ 添加字段" className="pd-add-field" menuClassName="pith-menu--tall" render={() => "＋ 添加字段"}>
            {ADDABLE_FIELDS.filter((f) => !d.otherFields.some((o) => o.name === f)).map((f) => (
              <option key={f} value={f}>
                {fieldLabel(f)}
              </option>
            ))}
          </Select>
        )}
      </details>
      <p className="pd-time">
        加入于 {localMinute(d.createdAt, true)} · 修改于 {localMinute(d.updatedAt, true)}
      </p>
      {footer}
    </>
  );
}

/** 后台读字读到哪（1.2.0 第 7 期）：读完的全文能搜、能问（各状态什么意思写在文档里，不上界面） */
function pdfTextLabel(t: PdfText | null): { text: string; title?: string; warn?: boolean } | null {
  if (!t) return null;
  switch (t.status) {
    case "done":
      return { text: "全文能搜", title: `${t.pages} 页` };
    case "reading":
      return { text: t.pages ? `在读 ${t.done}/${t.pages} 页` : "在读" };
    case "queued":
      return { text: "排着读" };
    case "locked":
      return { text: "要密码", warn: true };
    default:
      return { text: "读不了", warn: true };
  }
}

function ChildRow({ a, onSelect }: { a: ChildAttachment; onSelect: (s: Selection) => void }) {
  const missing = a.status === "missing";
  return (
    <li className="pd-file">
      <button onClick={() => onSelect({ kind: "attachment", id: a.id })} className="pd-file-name pith-row">
        <Mark path="types/file" className="tyi" />
        <b>{a.title || contentTypeLabel(a.contentType)}</b>
        {a.annotationCount > 0 && <small title="标注数">{a.annotationCount} 处标注</small>}
        {missing ? <small className="is-warn">文件缺失</small> : a.size !== null && <small className="num">{formatSize(a.size)}</small>}
        <PdfTextNote t={a.pdfText} />
      </button>
      <span className="pd-file-acts">
      <ParseButton id={a.id} title={a.title || contentTypeLabel(a.contentType)} contentType={a.contentType} status={a.status} />
      {a.readable ? <ReadButton id={a.id} /> : !missing && <OpenButton id={a.id} label={a.kind === "linked_url" ? "网页" : "打开"} />}
      </span>
    </li>
  );
}

function PdfTextNote({ t }: { t: PdfText | null }) {
  const l = pdfTextLabel(t);
  return l ? <small className={l.warn ? "is-warn" : undefined} title={l.title}>{l.text}</small> : null;
}

function Attachment({ d, onSelect, onGone }: { d: AttachmentDetail; onSelect: (s: Selection) => void; onGone: () => void }) {
  const mutate = useMutate();
  const target: Target = { kind: "attachment", id: d.id };
  const { banner, footer } = useTrashActions(target, d.deletedAt, onGone);
  const missing = d.status === "missing";
  const locked = d.deletedAt !== null;
  return (
    <>
      {banner}
      <p className="panel-k">附件 · {contentTypeLabel(d.contentType)}</p>
      <EditableText value={d.title || d.originalName} onSave={(v) => mutate(() => api.attachmentsRename(d.id, v))} disabled={locked} className="panel-title" />
      <div className="pd-row-acts">
        <ParseButton id={d.id} title={d.title || d.originalName || ""} contentType={d.contentType} status={d.status} />
        {d.readable && <ReadButton id={d.id} primary />}
        {!missing && <OpenButton id={d.id} label={d.kind === "linked_url" ? "网页" : d.readable ? "系统程序" : "打开"} />}
      </div>
      <ParentLink parent={d.parent} onSelect={onSelect} />
      {missing && <p className="pd-banner">文件缺失</p>}
      <Grid>
        <F label="类型">{contentTypeLabel(d.contentType)}</F>
        <F label="存放">{attachmentKindLabel(d.kind)}</F>
        {d.originalName && <F label="原文件名">{d.originalName}</F>}
        {d.size !== null && <F label="大小">{formatSize(d.size)}</F>}
        {d.originalPath && <F label="原位置">{d.originalPath}</F>}
        {d.url && <F label="网址">{d.url}</F>}
        {d.annotationCount > 0 && <F label="标注">{d.annotationCount} 处</F>}
        {d.pdfText && (
          <F label="全文">
            <span title={pdfTextLabel(d.pdfText)?.title}>{pdfTextLabel(d.pdfText)?.text}</span>
          </F>
        )}
        {!d.parent && d.kind !== "embedded_image" && (
          <F label="集合">
            <CollectionsEditor collections={d.collections} target={target} disabled={locked} />
          </F>
        )}
        <F label="加入时间">{localMinute(d.createdAt, true)}</F>
      </Grid>
      <TagEditor tags={d.tags} target={target} disabled={locked} />
      {d.note && (
        <Section title="附件笔记">
          <p className="pd-text">{d.note}</p>
        </Section>
      )}
      {footer}
    </>
  );
}

function Note({ d, onSelect, onGone }: { d: NoteDetail; onSelect: (s: Selection) => void; onGone: () => void }) {
  const target: Target = { kind: "note", id: d.id };
  const { banner, footer } = useTrashActions(target, d.deletedAt, onGone);
  const locked = d.deletedAt !== null;
  return (
    <>
      {banner}
      <p className="panel-k">笔记</p>
      <h2 className="panel-title">{d.title || "（无标题笔记）"}</h2>
      <ParentLink parent={d.parent} onSelect={onSelect} />
      <Grid>
        {!d.parent && (
          <F label="集合">
            <CollectionsEditor collections={d.collections} target={target} disabled={locked} />
          </F>
        )}
        {d.imageCount > 0 && <F label="图片">{d.imageCount} 张</F>}
        <F label="修改时间">{localMinute(d.updatedAt, true)}</F>
      </Grid>
      <TagEditor tags={d.tags} target={target} disabled={locked} />
      <Section title="内容">
        <p className="pd-text">{d.text || <span className="pd-dim">（空）</span>}</p>
      </Section>
      {footer}
    </>
  );
}

function Collection({ d, onGone }: { d: CollectionDetail; onGone: () => void }) {
  const { banner } = useTrashActions({ kind: "collection", id: d.id }, d.deletedAt, onGone);
  return (
    <>
      {banner}
      <p className="panel-k">集合</p>
      <h2 className="panel-title">{d.name}</h2>
      <Grid>
        {d.parentName && <F label="上级集合">{d.parentName}</F>}
        {d.children > 0 && <F label="下级集合">{d.children} 个</F>}
        <F label="直接成员">{d.members} 条</F>
      </Grid>
    </>
  );
}
