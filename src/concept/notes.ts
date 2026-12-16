import type { ConceptPara } from "../shared/ipc.ts";

export function attachedNotes<T extends Pick<ConceptPara, "seq" | "role" | "attached">>(paragraphs: readonly T[]): Map<number, T[]> {
  const body = new Set(paragraphs.filter((p) => p.role === "body").map((p) => p.seq));
  const notes = new Map<number, T[]>();
  for (const p of paragraphs) {
    if ((p.role !== "note" && p.role !== "sidenote") || p.attached === null || !body.has(p.attached)) continue;
    const own = notes.get(p.attached);
    if (own) own.push(p);
    else notes.set(p.attached, [p]);
  }
  return notes;
}
