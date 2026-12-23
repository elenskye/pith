import { useRef, useState } from "react";
import { Pencil, Trash2 } from "lucide-react";
import { localDate, localMinute } from "@/shared/format";
import { composing } from "@/shared/ime";
import type { LabInfo, LabKind } from "@/shared/ipc";
import "@/styles/tmap.css";

const KIND: Record<LabKind, string> = { tune: "调参", steps: "分步", rounds: "推演" };

/** 今天的写时分，昨天写「昨天」，更早的写月日（和导图库一样） */
function timeOf(iso: string): string {
  const today = new Date();
  const yesterday = new Date(today);
  yesterday.setDate(yesterday.getDate() - 1);
  const date = localDate(iso);
  const minute = localMinute(iso);
  return date === localDate(today.toISOString()) ? `今天 ${minute.slice(-5)}`
    : date === localDate(yesterday.toISOString()) ? "昨天" : minute.slice(0, 5);
}

/** 行的样子借导图库的 tm-library-*。labs 没有就是还没读到 */
export function LabLibrary({ labs, busy, open, rename, remove }: {
  labs?: LabInfo[]; busy: boolean;
  open(name: string): void;
  /** 改的是文件夹名。lab 是点下去时列表上的那个 */
  rename(lab: LabInfo, to: string): void;
  remove(lab: LabInfo): void;
}) {
  const list = useRef<HTMLUListElement>(null);
  const [renaming, setRenaming] = useState<LabInfo | null>(null);

  return <section className="page page-enter tm-library lab-library" aria-label="实验">
    <p className="page-count num">{labs ? `${labs.length} 个` : "\u00a0"}</p>
    <div className="lib-head"><h1 className="page-h1">实验</h1></div>
    {!!labs?.length && <div className="tm-library-scroll">
      <ul ref={list} className="tm-library-list">
        {labs.map((lab, index) => {
          const { name, title, kind, modified } = lab;
          const editing = renaming?.name === name;
          return <li key={name} className="tm-library-row" tabIndex={-1} onClick={() => { if (!busy && !editing) open(name); }}
            onKeyDown={(event) => {
              if (busy || editing || (event.target !== event.currentTarget && !(event.target as Element).matches(".tm-library-name"))) return;
              if (event.key === "F2") setRenaming(lab);
              else if (event.key === "Enter") open(name);
              else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
                list.current?.children[index + (event.key === "ArrowUp" ? -1 : 1)]?.querySelector<HTMLButtonElement>(".tm-library-name")?.focus();
              } else return;
              event.preventDefault();
            }}>
            {editing ? <input className="tm-library-name tm-library-input" aria-label="文件夹名" defaultValue={name} autoFocus
              onFocus={(event) => event.currentTarget.select()} onClick={(event) => event.stopPropagation()}
              onBlur={(event) => { setRenaming(null); rename(renaming, event.currentTarget.value); }}
              onKeyDown={(event) => {
                if (composing(event.nativeEvent)) return;
                if (event.key === "Escape") event.currentTarget.value = name;
                else if (event.key !== "Enter") return;
                event.preventDefault();
                event.stopPropagation();
                event.currentTarget.closest("li")?.focus();
              }} /> : <button className="tm-library-name" title={name} aria-disabled={busy}
                onClick={(event) => { event.stopPropagation(); if (!busy) open(name); }}>{title || name}</button>}
            <span className="lab-kind">{kind && KIND[kind]}</span>
            <time className="tm-library-time num" dateTime={modified}>{timeOf(modified)}</time>
            <button className="pith-iconbtn tm-library-tool" aria-label="改名" title="改名" disabled={busy}
              onClick={(event) => { event.stopPropagation(); setRenaming(lab); }}><Pencil /></button>
            <button className="pith-iconbtn tm-library-tool" aria-label="删掉" title="删掉" disabled={busy}
              onClick={(event) => { event.stopPropagation(); remove(lab); }}><Trash2 /></button>
          </li>;
        })}
      </ul>
    </div>}
    {labs && !labs.length && <p className="empty">还没有实验</p>}
  </section>;
}
