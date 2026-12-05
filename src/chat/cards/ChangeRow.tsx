// 回答里的改动行（2.0.0 第 14 期）：Auto 做的、改库卡确认后做的，一次调用一行「图标 改了 3 条 · 撤销」。
// 正在答的那一回（LiveReply，conv 空）只画图标和几个字，答完才能撤；undoable 是 false 的（开调查、开概念研究）不画撤销。
// summary 是后端给的整句，不再拼工具名。在文献库 ⌘Z 撤过的，后端当成已撤、照成功交回，这一行跟着变灰。
// 点撤销 → chat_change_undo；撤了这一行变灰、不能再点；撤不了（之后别处又改过）一句短错（nav.say，和别处的错一样）。
// 撤了以后照文献库的 ⌘Z 刷新全部查询（文献库、知识库那边看得到）。
import { useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { BookOpen, FolderInput, FolderPlus, Leaf, Merge, PencilLine, SlidersHorizontal, Sprout, Tag, Trash2, Undo2, WandSparkles, type LucideIcon } from "lucide-react";
import { api, type ChatChange } from "@/shared/ipc";
import { useNav } from "@/app/nav";

const ICON: Record<string, LucideIcon> = {
  library_update: PencilLine,
  library_tag: Tag,
  library_collect: FolderPlus,
  library_merge: Merge,
  library_trash: Trash2,
  library_complete: WandSparkles,
  kb_add: Sprout,
  kb_place: FolderInput,
  kb_stage: Leaf,
  concept_start: BookOpen,
  chat_preset: SlidersHorizontal,
};

export function ChangeRows({ changes, conv }: { changes?: ChatChange[]; conv: string }) {
  if (!changes?.length) return null;
  return (
    <div className="chg-rows">
      {changes.map((c) => (
        <ChangeRow key={c.id} change={c} conv={conv} />
      ))}
    </div>
  );
}

function ChangeRow({ change, conv }: { change: ChatChange; conv: string }) {
  const nav = useNav();
  const qc = useQueryClient();
  const [working, setWorking] = useState(false);
  const Icon = ICON[change.tool] ?? Undo2;
  const undo = async () => {
    setWorking(true);
    try {
      const next = await api.chatChangeUndo(conv, change.id);
      qc.setQueryData(["chat", conv], next);
      await qc.invalidateQueries();
    } catch (e) {
      nav.say(String(e));
    } finally {
      setWorking(false);
    }
  };
  return (
    <div className={`chg-line ${change.undone ? "is-undone" : ""}`}>
      <Icon size={14} className="chg-icon" />
      <span className="chg-sum">{change.summary}</span>
      {conv && change.undoable && <span className="chg-dot">·</span>}
      {conv &&
        change.undoable &&
        (change.undone ? (
          <span className="chg-done">已撤销</span>
        ) : (
          <button className="pith-link" onClick={() => void undo()} disabled={working}>
            撤销
          </button>
        ))}
    </div>
  );
}
