// 这一回改的文件，和「撤销」（2.0.0 第 6 期）。后来又改过的先列出来，再点一次才照样撤销（× 或 Esc 收起）；和改库的同一种行（`ChangeLine`）。
import { useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { FilePen, X } from "lucide-react";
import { api, type ChatUndo } from "@/shared/ipc";
import { useNav } from "@/app/nav";
import { ChangeLine } from "@/chat/cards/ChangeRow";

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
        // 撤的可能是从暂存箱挪走的文件：输入框上的数字当下变
        void qc.invalidateQueries({ queryKey: ["projectInbox"] });
      } else setChanged(r.changed);
    } catch (e) {
      nav.say(String(e));
    } finally {
      setWorking(false);
    }
  };
  const act = changed ? (
    <span className="undo-ask" onKeyDown={(e) => e.key === "Escape" && setChanged(null)}>
      <span className="num">
        {changed.slice(0, 4).join("、")}
        {changed.length > 4 ? ` … ${changed.length}` : ""} 改过
      </span>
      <button autoFocus className="pith-link act" onClick={() => void go(true)} disabled={working}>
        照样撤销
      </button>
      <button className="pith-link icon-link" onClick={() => setChanged(null)} disabled={working} aria-label="不撤销">
        <X size={13} />
      </button>
    </span>
  ) : (
    <button className="pith-link" onClick={() => void go(false)} disabled={working}>
      撤销
    </button>
  );
  return (
    <ChangeLine icon={FilePen} undone={undo.undone} act={act}>
      <span className="undo-files num">
        {undo.files.slice(0, 6).map((f) => (
          <span key={f.path} className={`undo-file is-${f.kind}`}>
            {MARK[f.kind]} {f.path}
          </span>
        ))}
        {undo.files.length > 6 && <span className="undo-file">… {undo.files.length}</span>}
      </span>
    </ChangeLine>
  );
}
