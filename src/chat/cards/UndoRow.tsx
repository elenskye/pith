// 这一回改的文件，和「撤销」（2.0.0 第 6 期）。后来又改过的先列出来，再点一次才照样撤销（× 或 Esc 收起）。
import { useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { X } from "lucide-react";
import { api, type ChatUndo } from "@/shared/ipc";
import { useNav } from "@/app/nav";

const MARK = { create: "+", modify: "~", delete: "−" } as const;

export function UndoRow({ undo, conv, position }: { undo: ChatUndo; conv: string; position: number }) {
  const nav = useNav();
  const qc = useQueryClient();
  const [changed, setChanged] = useState<string[] | null>(null);
  const [working, setWorking] = useState(false);
  const go = async (force: boolean) => {
    setWorking(true);
    try {
      const r = await api.projectUndo(conv, position, force);
      if (r.done) {
        setChanged(null);
        void qc.invalidateQueries({ queryKey: ["chat", conv] });
      } else setChanged(r.changed);
    } catch (e) {
      nav.say(String(e));
    } finally {
      setWorking(false);
    }
  };
  return (
    <div className={`undo-row ${undo.undone ? "is-undone" : ""}`}>
      <span className="undo-files num">
        {undo.files.slice(0, 6).map((f) => (
          <span key={f.path} className={`undo-file is-${f.kind}`}>
            {MARK[f.kind]} {f.path}
          </span>
        ))}
        {undo.files.length > 6 && <span className="undo-file">… {undo.files.length}</span>}
      </span>
      {undo.undone ? (
        <span className="undo-done">已撤销</span>
      ) : changed ? (
        <span className="undo-ask" onKeyDown={(e) => e.key === "Escape" && setChanged(null)}>
          <span className="num">
            {changed.slice(0, 4).join("、")}
            {changed.length > 4 ? ` … ${changed.length}` : ""} 改过
          </span>
          <button autoFocus className="pith-link act" onClick={() => void go(true)} disabled={working}>
            照样撤销
          </button>
          <button className="mdl-x" onClick={() => setChanged(null)} disabled={working} aria-label="不撤销">
            <X size={14} />
          </button>
        </span>
      ) : (
        <button className="pith-link" onClick={() => void go(false)} disabled={working}>
          撤销
        </button>
      )}
    </div>
  );
}
