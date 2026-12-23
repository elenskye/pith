import { useRef, useState, type PointerEvent } from "react";
import { GripVertical, Pencil, Trash2 } from "lucide-react";
import { localDate, localMinute } from "@/shared/format";
import type { MapInfo } from "@/shared/ipc";
import { StructureButtons } from "./MapFormat";
import { moveMap } from "./library";
import type { Structure } from "./xmind";
import { composing } from "@/shared/ime";

type Drag = { pointer: number; from: number; to: number; start: number; delta: number; height: number; centers: number[] };

export function MapLibrary({ maps, busy, open, create, importMaps, rename, remove, order }: {
  maps: MapInfo[]; busy: boolean;
  open(name: string, sheet?: number): void;
  create(structure: Structure): void;
  importMaps(): void;
  rename(from: string, to: string): void;
  remove(name: string): void;
  order(names: string[]): void;
}) {
  const list = useRef<HTMLUListElement>(null);
  const [renaming, setRenaming] = useState<string | null>(null);
  const dragRef = useRef<Drag | null>(null);
  const [drag, setDrag] = useState<Drag | null>(null);
  const names = maps.map(({ name }) => name);
  const today = new Date();
  const yesterday = new Date(today);
  yesterday.setDate(yesterday.getDate() - 1);

  function startDrag(event: PointerEvent<HTMLButtonElement>, from: number) {
    if (busy || renaming !== null || dragRef.current || event.button !== 0 || !list.current) return;
    event.preventDefault();
    const rows = Array.from(list.current.children) as HTMLElement[];
    const row = rows[from];
    const start = event.clientY - list.current.getBoundingClientRect().top;
    const next = { pointer: event.pointerId, from, to: from, start, delta: 0, height: row.offsetHeight,
      centers: rows.map((item) => item.offsetTop + item.offsetHeight / 2) };
    event.currentTarget.setPointerCapture(event.pointerId);
    dragRef.current = next;
    setDrag(next);
  }

  function moveDrag(event: PointerEvent<HTMLButtonElement>) {
    const state = dragRef.current;
    if (!state || state.pointer !== event.pointerId || !list.current) return;
    const delta = event.clientY - list.current.getBoundingClientRect().top - state.start;
    const center = state.centers[state.from] + delta;
    let to = state.from;
    while (to > 0 && center < state.centers[to - 1]) to--;
    while (to < state.centers.length - 1 && center > state.centers[to + 1]) to++;
    const next = { ...state, delta, to };
    dragRef.current = next;
    setDrag(next);
  }

  function finishDrag(event: PointerEvent<HTMLButtonElement>, commit: boolean) {
    const state = dragRef.current;
    if (!state || state.pointer !== event.pointerId) return;
    dragRef.current = null;
    setDrag(null);
    if (commit && state.from !== state.to) order(moveMap(names, state.from, state.to));
  }

  return <section className="page page-enter tm-library" aria-label="导图库">
    <p className="page-count num">{maps.length} 张</p>
    <div className="lib-head">
      <h1 className="page-h1">导图</h1>
      <div className="lib-acts">
        <button className="pith-link" disabled={busy || !!drag} onClick={() => create("right")}>新建</button>
        <button className="pith-link" disabled={busy || !!drag} onClick={importMaps}>导入 .xmind</button>
      </div>
    </div>
    <div className="tm-library-scroll">
      <ul ref={list} className="tm-library-list">
        {maps.map((item, index) => {
          const { name, sheets, modified } = item;
          const editing = renaming === name;
          const dragging = drag?.from === index;
          const offset = !drag ? 0 : dragging ? drag.delta
            : index > drag.from && index <= drag.to ? -drag.height
            : index < drag.from && index >= drag.to ? drag.height : 0;
          const date = localDate(modified);
          const minute = localMinute(modified);
          const time = date === localDate(today.toISOString()) ? `今天 ${minute.slice(-5)}`
            : date === localDate(yesterday.toISOString()) ? "昨天" : minute.slice(0, 5);
          return <li key={name} className={`tm-library-row${dragging ? " is-dragging" : ""}`}
            style={drag ? { transform: `translateY(${offset}px)` } : undefined}
            tabIndex={-1} onClick={() => { if (!busy && !dragRef.current && !editing) open(name); }}
            onKeyDown={(event) => {
              if (busy || dragRef.current || editing || (event.target !== event.currentTarget && !(event.target as Element).matches(".tm-library-name"))) return;
              if (event.key === "F2") setRenaming(name);
              else if (event.key === "Enter") open(name);
              else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
                const to = index + (event.key === "ArrowUp" ? -1 : 1);
                if (event.altKey) {
                  const next = moveMap(names, index, to);
                  if (next !== names) order(next);
                } else list.current?.children[to]?.querySelector<HTMLButtonElement>(".tm-library-name")?.focus();
              } else return;
              event.preventDefault();
            }}>
            <button className="pith-iconbtn tm-library-tool tm-library-grip" aria-label="拖动排序" title="拖动排序" disabled={busy || editing}
              onClick={(event) => event.stopPropagation()} onPointerDown={(event) => startDrag(event, index)}
              onPointerMove={moveDrag} onPointerUp={(event) => { moveDrag(event); finishDrag(event, true); }}
              onPointerCancel={(event) => finishDrag(event, false)} onLostPointerCapture={(event) => finishDrag(event, false)}><GripVertical /></button>
            {editing ? <input className="tm-library-name tm-library-input" aria-label="导图名" defaultValue={name} autoFocus
              onFocus={(event) => event.currentTarget.select()} onClick={(event) => event.stopPropagation()}
              onBlur={(event) => { setRenaming(null); rename(name, event.currentTarget.value); }}
              onKeyDown={(event) => {
                if (composing(event.nativeEvent)) return;
                if (event.key === "Escape") event.currentTarget.value = name;
                else if (event.key !== "Enter") return;
                event.preventDefault();
                event.stopPropagation();
                event.currentTarget.closest("li")?.focus();
              }} /> : <button className="tm-library-name" title={name} aria-disabled={busy || !!drag}
                onClick={(event) => { event.stopPropagation(); if (!busy && !dragRef.current) open(name); }}>{name}</button>}
            <time className="tm-library-time num" dateTime={modified}>{time}</time>
            <button className="pith-iconbtn tm-library-tool" aria-label="改名" title="改名" disabled={busy || !!drag}
              onClick={(event) => { event.stopPropagation(); setRenaming(name); }}><Pencil /></button>
            <button className="pith-iconbtn tm-library-tool" aria-label="删掉" title="删掉" disabled={busy || !!drag}
              onClick={(event) => { event.stopPropagation(); remove(name); }}><Trash2 /></button>
            {sheets.length > 1 && <div className="tm-library-sheets">{sheets.map((title, sheet) =>
              <button key={sheet} title={title} disabled={busy || !!drag}
                onClick={(event) => { event.stopPropagation(); open(name, sheet); }}>{title}</button>)}</div>}
          </li>;
        })}
      </ul>
    </div>
    {!maps.length && !busy && <div className="tm-empty"><StructureButtons choose={create} /></div>}
  </section>;
}
