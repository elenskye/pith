// Studio 日志（技能和笔记共用）。
import type { NotesLogRow } from "@/shared/ipc";

type MockLogRow = NotesLogRow & { undo?: () => void };

const savedNote: NotesLogRow = {
  id: "log-1", at: "2026-12-13T15:30+08:00", action: "save", kind: "note",
  title: "青年失业率的口径变化", path: "Notes/青年失业率的口径变化.md", note: "n-20261213-0001",
  client: "claude-desktop", model: "claude-opus-5-5", can_undo: true, undone: false,
  round: { project: "studio", files: [{ path: "青年失业率的口径变化.md", kind: "create" }], folders: [] },
};
const updatedNote: NotesLogRow = {
  ...savedNote, id: "log-3", at: "2026-12-13T16:02+08:00", action: "update",
  title: "2023 年青年失业率的口径变化", path: "Notes/2023 年青年失业率的口径变化.md",
  client: "pith", can_undo: false, undone: true,
};
const notesLog: MockLogRow[] = [
  { ...updatedNote, id: "log-4", at: "2026-12-13T16:05+08:00", action: "undo", round: undefined, undoes: updatedNote.id, undone: false },
  updatedNote,
  { ...savedNote, id: "log-2", at: "2026-12-13T15:42+08:00", title: "抽样误差的估计", path: "Notes/抽样误差的估计.md",
    note: "n-20261213-0002", client: "codex", model: "gpt-6.2-sol", round: undefined, can_undo: false },
  savedNote,
];

export function recordSkill(name: string, action: "save" | "update" | "delete", undo: () => void) {
  notesLog.unshift({
    id: `log-${notesLog.length + 1}`, at: new Date().toISOString(), action, kind: "skill",
    path: `Skills/${name}/SKILL.md`, title: name, client: "pith", model: "", undone: false,
    deleted: action === "delete", can_undo: true, undo,
    round: { project: "studio", folders: [], files: [{ path: `${name}/SKILL.md`, kind: action === "save" ? "create" : action === "delete" ? "delete" : "modify" }] },
  });
}

export const studioLogHandlers = {
  notes_log: ({ limit, undoKind }: Record<string, unknown>) => {
    const rows = undoKind ? notesLog.filter((row) => row.kind === undoKind && row.can_undo && (undoKind !== "skill" || row.path.endsWith("/SKILL.md"))).slice(0, 1) : notesLog.slice(0, Number(limit ?? 100));
    return rows.map(({ undo: _undo, ...row }) => ({ ...row }));
  },
  notes_log_undo: ({ entry }: Record<string, unknown>) => {
    const row = notesLog.find((row) => row.id === entry);
    if (!row?.can_undo) throw new Error("这条日志撤不了。");
    row.undo?.();
    row.can_undo = false;
    row.undone = true;
    const { undo: _undo, ...rest } = row;
    notesLog.unshift({ ...rest, id: `log-${notesLog.length + 1}`, action: "undo", at: new Date().toISOString(), round: undefined, undoes: row.id, undone: false });
    return null;
  },
};
