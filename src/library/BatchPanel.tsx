import { useState } from "react";
import { useQueries } from "@tanstack/react-query";
import { api, type ItemDetail } from "@/shared/ipc";
import { TagInput, useMutate, useUi } from "@/shared/ui";
import { Select } from "@/shared/controls";
import { useMetadata } from "@/metadata/MetadataProvider";
import { targetsOf } from "./ItemList";
import { ITEM_TYPE_OPTIONS, itemTypeLabel } from "./labels";
import { Section, SmallButton, type Props } from "./detailParts";

const BATCH_FIELDS: { field: string; label: string; options?: string[] }[] = [
  { field: "itemType", label: "类型", options: ITEM_TYPE_OPTIONS },
  { field: "language", label: "语言" },
  { field: "date", label: "日期" },
  { field: "container", label: "期刊 / 书名" },
  { field: "publisher", label: "出版者" },
  { field: "place", label: "出版地" },
];

export function BatchPanel({ selection, onSelection, scope }: Props) {
  const ui = useUi();
  const mutate = useMutate();
  const metadata = useMetadata();
  const [tag, setTag] = useState("");
  const [field, setField] = useState(BATCH_FIELDS[0].field);
  const [value, setValue] = useState("");
  const trash = scope.kind === "trash";
  const items = selection.filter((s) => s.kind === "item");
  const taggable = selection.filter((s) => s.kind !== "collection");
  const count = (k: string) => selection.filter((s) => s.kind === k).length;
  const parts = [["item", "文献"], ["attachment", "附件"], ["note", "笔记"], ["collection", "集合"]]
    .map(([k, l]) => (count(k) ? `${l} ${count(k)}` : ""))
    .filter(Boolean)
    .join("、");
  const def = BATCH_FIELDS.find((f) => f.field === field)!;

  if (trash) {
    return (
      <div className="pd">
        <p className="panel-k">回收站</p>
        <h2 className="panel-title">已选 {selection.length} 项</h2>
        <p className="pd-sub">{parts}</p>
        <div className="pd-row-acts">
          <SmallButton onClick={() => mutate(() => api.trashRestore(targetsOf(selection))).then((r) => r !== undefined && onSelection([]))}>恢复</SmallButton>
          <SmallButton
            danger
            onClick={async () => {
              const ok = await ui.confirm({ title: `永久删除 ${selection.length} 项？`, confirm: "永久删除", danger: true });
              if (ok && (await mutate(() => api.trashDelete(targetsOf(selection))))) onSelection([]);
            }}
          >
            永久删除
          </SmallButton>
        </div>
      </div>
    );
  }

  return (
    <div className="pd">
      <p className="panel-k">一起改</p>
      <h2 className="panel-title">已选 {selection.length} 项</h2>
      <p className="pd-sub">{parts}</p>

      {items.length >= 2 && <MergeBox ids={items.map((s) => s.id)} duplicates={scope.kind === "duplicates"} onDone={(master) => onSelection([{ kind: "item", id: master }])} />}

      <Section title="标签">
        <div className="pd-line">
          <TagInput value={tag} onChange={setTag} onEnter={() => {}} boxClassName="flex-1" placeholder="标签名" className="selectable pith-field pith-field--s w-full" />
          {/* 成了就清空输入框，不弹通知 */}
          <SmallButton onClick={() => tag.trim() && mutate(() => api.tagsAdd(targetsOf(taggable), tag)).then((r) => r !== undefined && setTag(""))}>添加</SmallButton>
          <SmallButton onClick={() => tag.trim() && mutate(() => api.tagsRemove(targetsOf(taggable), tag.trim())).then((r) => r !== undefined && setTag(""))}>去掉</SmallButton>
        </div>
      </Section>

      <Section title="集合">
        <div className="pd-line">
          <SmallButton
            onClick={async () => {
              const cid = await ui.pickCollection({ title: `把 ${selection.length} 项添加到集合`, confirm: "添加" });
              if (cid) await mutate(() => api.collectionsAdd(cid, targetsOf(selection)));
            }}
          >
            添加到集合…
          </SmallButton>
          {scope.kind === "collection" && (
            <SmallButton onClick={() => mutate(() => api.collectionsRemove(scope.id, targetsOf(selection)))}>
              从「{scope.name}」移出
            </SmallButton>
          )}
        </div>
      </Section>

      {items.length > 0 && (
        <Section title="联网补全">
          <SmallButton onClick={() => void metadata.lookup(items.map((s) => s.id))}>联网补全 {items.length} 条</SmallButton>
        </Section>
      )}

      {items.length > 0 && (
        <Section title={`修改字段（${items.length}）`}>
          <div className="pd-line">
            <Select
              variant="field"
              value={field}
              onChange={(v) => {
                setField(v);
                setValue("");
              }}
            >
              {BATCH_FIELDS.map((f) => (
                <option key={f.field} value={f.field}>
                  {f.label}
                </option>
              ))}
            </Select>
            {def.options ? (
              <Select variant="field" className="flex-1" value={value} onChange={setValue} placeholder="选择…" menuClassName="pith-menu--tall">
                {def.options.map((o) => (
                  <option key={o} value={o}>
                    {itemTypeLabel(o)}
                  </option>
                ))}
              </Select>
            ) : (
              <input value={value} onChange={(e) => setValue(e.target.value)} placeholder="新值" className="selectable pith-field pith-field--s flex-1" />
            )}
            <SmallButton
              onClick={async () => {
                if (def.options && !value) return;
                const ok = await ui.confirm({ title: `把 ${items.length} 条文献的「${def.label}」改成「${def.options ? itemTypeLabel(value) : value || "（空）"}」？` });
                if (ok) await mutate(() => api.itemsSetField(items.map((s) => s.id), field, value)).then((r) => r !== undefined && setValue(""));
              }}
            >
              应用
            </SmallButton>
          </div>
        </Section>
      )}

      <div className="pd-foot">
        <button className="pith-link is-danger" onClick={() => mutate(() => api.trashMove(targetsOf(selection))).then((r) => r !== undefined && onSelection([]))}>
          移到回收站
        </button>
      </div>
    </div>
  );
}

/** 合并：选一条保留，其余的附件、笔记、标签、集合并过去，缺的字段补上，然后进回收站 */
function MergeBox({ ids, duplicates, onDone }: { ids: number[]; duplicates: boolean; onDone: (master: number) => void }) {
  const ui = useUi();
  const mutate = useMutate();
  const details = useQueries({ queries: ids.map((id) => ({ queryKey: ["item", id], queryFn: () => api.itemsGet(id) })) });
  const [master, setMaster] = useState(ids[0]);
  const loaded = details.map((d) => d.data).filter((d): d is ItemDetail => !!d);
  return (
    <Section title="合并为一条">
      <ul className="pd-box pd-merge">
        {loaded.map((d) => (
          <li key={d.id}>
            <label>
              <input type="radio" className="pith-radio" checked={master === d.id} onChange={() => setMaster(d.id)} />
              <span>
                <b>{d.title || "（无标题）"}</b>
                <small>
                  {[d.year, itemTypeLabel(d.itemType), `${d.attachments.length} 个附件`, d.doi].filter(Boolean).join(" · ")}
                </small>
              </span>
            </label>
          </li>
        ))}
      </ul>
      <div className="pd-line">
        <SmallButton
          onClick={async () => {
            const ok = await ui.confirm({ title: `把 ${ids.length} 条合并成一条？` });
            if (ok && (await mutate(() => api.itemsMerge(master, ids.filter((i) => i !== master)))) !== undefined) onDone(master);
          }}
        >
          合并
        </SmallButton>
        {duplicates && <SmallButton onClick={() => mutate(() => api.duplicatesDismiss(ids))}>不是重复</SmallButton>}
      </div>
    </Section>
  );
}
