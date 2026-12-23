import { useState } from "react";
import { X } from "lucide-react";
import { api, type CreatorInput, type ItemDetail } from "@/shared/ipc";
import { useMutate } from "@/shared/ui";
import { Select } from "@/shared/controls";
import { SaveTick } from "@/shared/SaveTick";
import { composing } from "@/shared/ime";
import { ROLE_OPTIONS, roleLabel } from "./labels";

type Draft = { role: string; single: boolean; family: string; given: string; literal: string };

/** 作者多于这个数时折叠（有的论文几十位作者，会占满详情栏） */
const AUTHORS_SHOWN = 10;

const draftFrom = (d: ItemDetail): Draft[] =>
  d.creators.length > 0
    ? d.creators.map((c) => ({ role: c.role, single: c.literal !== null, family: c.family ?? "", given: c.given ?? "", literal: c.literal ?? "" }))
    : [{ role: "author", single: false, family: "", given: "", literal: "" }];
const sameDrafts = (a: Draft[], b: Draft[]) =>
  a.length === b.length && a.every((r, i) => r.role === b[i].role && r.single === b[i].single && r.family === b[i].family && r.given === b[i].given && r.literal === b[i].literal);

export function CreatorsEditor({ d, disabled }: { d: ItemDetail; disabled: boolean }) {
  const mutate = useMutate();
  const [rows, setRows] = useState<Draft[] | null>(null);
  const [base, setBase] = useState<Draft[]>([]);
  const [busy, setBusy] = useState(false);
  const [showAll, setShowAll] = useState(false);
  const start = () => {
    const init = draftFrom(d);
    setBase(init);
    setRows(init.map((r) => ({ ...r })));
  };
  const dirty = rows !== null && !sameDrafts(rows, base);
  if (!rows) {
    return (
      <div className="pd-creators">
        <p>
          {d.creators.length === 0 && <span className="pd-dim">没有作者</span>}
          {(showAll ? d.creators : d.creators.slice(0, AUTHORS_SHOWN)).map((c, i) => (
            <span key={i}>
              {i > 0 && "；"}
              {c.name}
              {c.role !== "author" && <small>（{roleLabel(c.role)}）</small>}
            </span>
          ))}
          {d.creators.length > AUTHORS_SHOWN && (
            <button onClick={() => setShowAll(!showAll)} className="pith-link pd-more-link">
              {showAll ? "收起" : `… 等 ${d.creators.length} 人`}
            </button>
          )}
        </p>
        {!disabled && (
          <button onClick={start} className="pith-link">
            编辑作者
          </button>
        )}
      </div>
    );
  }
  const set = (i: number, patch: Partial<Draft>) => setRows(rows.map((r, j) => (j === i ? { ...r, ...patch } : r)));
  const move = (i: number, by: number) => {
    const j = i + by;
    if (j < 0 || j >= rows.length) return;
    const next = [...rows];
    [next[i], next[j]] = [next[j], next[i]];
    setRows(next);
  };
  const save = async () => {
    if (!rows || busy) return;
    const creators: CreatorInput[] = rows.map((r) => (r.single ? { role: r.role, literal: r.literal } : { role: r.role, family: r.family, given: r.given }));
    setBusy(true);
    const r = await mutate(() => api.itemsUpdate(d.id, { creators }));
    setBusy(false);
    if (r !== undefined) setRows(null);
  };
  const roles = Array.from(new Set([...ROLE_OPTIONS, ...rows.map((r) => r.role)]));
  const input = "selectable pith-field pith-field--s";
  // Esc 不改了（下拉框开着时 Esc 只收下拉框）；输入框回车存
  const onKey = (e: React.KeyboardEvent) => {
    if (composing(e.nativeEvent)) return;
    if (e.key === "Escape") {
      if (!(e.target as HTMLElement).closest(".pith-menu")) setRows(null);
    } else if (e.key === "Enter" && e.target instanceof HTMLInputElement) {
      e.preventDefault();
      if (dirty && !busy) void save();
    }
  };
  return (
    <div className="pd-box pd-crows" onKeyDown={onKey}>
      {rows.map((r, i) => (
        <div key={i} className="pd-crow">
          <Select variant="field" className="pd-role" value={r.role} onChange={(v) => set(i, { role: v })}>
            {roles.map((x) => (
              <option key={x} value={x}>
                {roleLabel(x)}
              </option>
            ))}
          </Select>
          {r.single ? (
            <input value={r.literal} onChange={(e) => set(i, { literal: e.target.value })} placeholder="全名" className={input} />
          ) : (
            <>
              <input value={r.family} onChange={(e) => set(i, { family: e.target.value })} placeholder="姓" className={input} />
              <input value={r.given} onChange={(e) => set(i, { given: e.target.value })} placeholder="名" className={input} />
            </>
          )}
          <button
            onClick={() => set(i, r.single ? { single: false, family: r.literal, literal: "" } : { single: true, literal: [r.family, r.given].filter(Boolean).join(" "), family: "", given: "" })}
            className="pd-btn pd-btn--s"
          >
            {r.single ? "两栏" : "单栏"}
          </button>
          <button onClick={() => move(i, -1)} className="pd-icon" title="上移" aria-label="上移">
            ↑
          </button>
          <button onClick={() => move(i, 1)} className="pd-icon" title="下移" aria-label="下移">
            ↓
          </button>
          <button onClick={() => setRows(rows.filter((_, j) => j !== i))} className="pd-icon is-danger" title="删掉" aria-label="删掉">
            ×
          </button>
        </div>
      ))}
      <div className="pd-box-acts">
        <button onClick={() => setRows([...rows, { role: "author", single: false, family: "", given: "", literal: "" }])} className="pith-link">
          ＋ 添加作者
        </button>
        <span className="flex-1" />
        <SaveTick show={dirty} onClick={() => void save()} pending={busy} />
        <button onClick={() => setRows(null)} className="pd-icon" aria-label="不改了">
          <X size={16} />
        </button>
      </div>
    </div>
  );
}
