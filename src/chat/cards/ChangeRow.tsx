// 回答里的改动行（2.0.0 第 14 期）：Auto 做的、改库卡确认后做的，一次调用一行「图标 改了 3 条 · 撤销」。
// 正在答的那一回（LiveReply，conv 空）只画图标和几个字，答完才能撤；undoable 是 false 的（没改成什么，如「已经在了」）不画撤销。
// 写成实验的画成一张卡（题目），点了打开实验页；一次回答里同一个写了几遍，只有最后一次没撤的是卡（3.6.0）。
// summary 是后端给的整句，不再拼工具名。在文献库 ⌘Z 撤过的，后端当成已撤、照成功交回，这一行跟着变灰。
// 点撤销 → chat_change_undo；撤了这一行变灰、不能再点；撤不了（之后别处又改过）一句短错（nav.say，和别处的错一样）。
// 撤了以后照文献库的 ⌘Z 刷新全部查询。改文件的那一行（UndoRow）也是这一种行，放在最前面。
import { useState, type ReactNode } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { BookPlus, FolderPlus, Merge, PencilLine, SlidersHorizontal, Tag, Trash2, WandSparkles, type LucideIcon } from "lucide-react";
import { api, type ChatChange } from "@/shared/ipc";
import { toolIcon } from "@/settings/tools";
import { useNav } from "@/app/nav";
import { Mark } from "@/shared/marks";

// 3.4.0 起改库的工具叫 pith_library_*；以前存下的回答里是旧名，照样认
const LIBRARY: Record<string, LucideIcon> = {
  update: PencilLine,
  tag: Tag,
  collect: FolderPlus,
  merge: Merge,
  trash: Trash2,
  complete: WandSparkles,
  add: BookPlus,
};
const ICON: Record<string, LucideIcon> = {
  ...Object.fromEntries(Object.entries(LIBRARY).flatMap(([k, v]) => [[`pith_library_${k}`, v], [`library_${k}`, v]])),
  chat_preset: SlidersHorizontal,
};

/** 一行改动：图标、一句、撤销（撤了变灰、写「已撤销」） */
export function ChangeLine({ icon: Icon, undone, act, children }: { icon: LucideIcon; undone?: boolean; act?: ReactNode; children: ReactNode }) {
  return (
    <div className={`chg-line ${undone ? "is-undone" : ""}`}>
      <Icon size={14} className="chg-icon" />
      <span className="chg-sum">{children}</span>
      {(undone || act) && <span className="chg-dot">·</span>}
      {undone ? <span className="chg-done">已撤销</span> : act}
    </div>
  );
}

export function ChangeRows({ changes, conv, children }: { changes?: ChatChange[]; conv: string; children?: ReactNode }) {
  if (!changes?.length && !children) return null;
  return (
    <div className="chg-rows">
      {children}
      {(changes ?? []).map((c) => (
        <ChangeRow key={c.id} change={c} conv={conv} open={c === [...(changes ?? [])].reverse().find((x) => !x.undone && x.lab?.id === c.lab?.id)} />
      ))}
    </div>
  );
}

/** open：这一行画成点得开的卡 */
function ChangeRow({ change, conv, open }: { change: ChatChange; conv: string; open: boolean }) {
  const nav = useNav();
  const qc = useQueryClient();
  const [working, setWorking] = useState(false);
  const Icon = change.tool === "pith_deck_publish" && change.summary.startsWith("丢草稿") ? Trash2 : (ICON[change.tool] ?? toolIcon(change.tool));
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
  const can = !!conv && change.undoable;
  const { lab } = change;
  if (lab && open) {
    return (
      <div className="chg-lab">
        <button className="lab-open pith-ink" title="打开" onClick={() => nav.openLab(lab.id)}>
          <Mark path="icons/lab" />
          <span>{lab.title}</span>
        </button>
        {can && (
          <button className="pith-link" onClick={() => void undo()} disabled={working}>
            撤销
          </button>
        )}
      </div>
    );
  }
  return (
    <ChangeLine
      icon={Icon}
      undone={change.undone}
      act={
        can && (
          <button className="pith-link" onClick={() => void undo()} disabled={working}>
            撤销
          </button>
        )
      }
    >
      {lab ? `${change.summary}「${lab.title}」` : change.summary}
    </ChangeLine>
  );
}
