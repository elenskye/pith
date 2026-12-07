import { AFTER_CHANGE } from "@/shared/ui";
// 文献入库：文献库整页接拖放、⌘V 贴标识；入库中的行在表格最上面，一个圆点 + 名字。
// 圆点：在认、在补、好了（停 2 秒淡出，正式条目接上）、要你看（点开是改库卡，答了就收）、出错（悬停看那句错，点一下重试，× 收起）；
// 同一份文件的闪一下就收，点它跳到已有那条。不写说明文字（规则 0）。
// 原生拖放关着（tauri.conf.json dragDropEnabled false，阅读器里的 HTML5 拖动要用）：拖进来的文件没有路径，字节经原始字节 IPC 送进 Rust。
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { listen } from "@tauri-apps/api/event";
import { X } from "lucide-react";
import { api, type AskAnswer, type ChangeAnswer, type IntakeRow } from "@/shared/ipc";
import { useNav } from "@/app/nav";
import { ChangePanel } from "@/chat/ChangePanel";
import { AskPanel } from "@/chat/AskPanel";
import { MAX_UPLOAD, acceptName, capRows, dotOf, intakeText, markSeen, mergeOrder, needsPoll, nextTick, shownRows, stuck, walkEntries, type EntryLike, type LocalRow, type ShownRow } from "./intake";

let localSeq = 0;
const localRow = (label: string, error: string): LocalRow => ({ uid: `local-${++localSeq}`, label, kind: "pdf", status: "failed", reason: null, error, note: null, itemId: null, title: null, updatedAt: new Date().toISOString(), nextTry: null, local: true });

export type Intake = {
  shown: ShownRow[];
  upload: (files: File[]) => Promise<void>;
  /** 贴的、拖进来的字：像标识才进队列；交回进没进 */
  addText: (raw: string) => Promise<boolean>;
  /** 放下：文件一个个送，文件夹往下走，字走 addText（要在 drop 事件里同步调，DataTransfer 过后就空了） */
  drop: (dt: DataTransfer) => void;
  retry: (r: ShownRow) => void;
  dismiss: (r: ShownRow) => void;
  answered: () => void;
};

/** 队列的行、拖进来和贴的入口（LibraryScreen 用一份，行交给 ItemList 画在最上面） */
export function useIntake(): Intake {
  const qc = useQueryClient();
  const nav = useNav();
  const q = useQuery({
    queryKey: ["intake"],
    queryFn: api.intakeList,
    // 有没做完的行时每 2 秒拉一次兜底（Rust 每改一行也发 intake-changed）；断网在等很久以后再试的不拉，等再试时的事件
    refetchInterval: (x) => (needsPoll(x.state.data ?? [], Date.now()) ? 2000 : false),
  });
  const refresh = useCallback(() => void qc.invalidateQueries({ queryKey: ["intake"] }), [qc]);
  useEffect(() => {
    const off = listen("intake-changed", refresh);
    return () => void off.then((f) => f());
  }, [refresh]);
  // 后台入库建了、补了条目（盯着的文件夹也走这里）：文献库的列表、侧栏跟着刷新
  useEffect(() => {
    const off = listen("library-changed", () => {
      for (const k of AFTER_CHANGE) void qc.invalidateQueries({ queryKey: [k] });
    });
    return () => void off.then((f) => f());
  }, [qc]);

  const [local, setLocal] = useState<LocalRow[]>([]);
  const [hidden, setHidden] = useState<ReadonlySet<string>>(new Set());
  const rows = useMemo<(IntakeRow & { local?: boolean })[]>(() => [...(q.data ?? []), ...local], [q.data, local]);
  const [view, setView] = useState({ order: [] as string[], seen: new Map<string, number>() as ReadonlyMap<string, number>, now: Date.now() });

  // 行变了：记顺序、记好了的第一次看到的时间
  useEffect(() => {
    const now = Date.now();
    setView((v) => ({ order: mergeOrder(v.order, rows), seen: markSeen(v.seen, rows, now), now }));
    setHidden((h) => (h.size ? new Set([...h].filter((u) => rows.some((r) => r.uid === u))) : h));
  }, [rows]);
  // 有新好了的：文献库表格跟着刷新（正式条目接上）
  const doneKey = rows
    .filter((r) => r.status === "done")
    .map((r) => r.uid)
    .join(",");
  useEffect(() => {
    if (!doneKey) return;
    void qc.invalidateQueries({ queryKey: ["items"] });
    void qc.invalidateQueries({ queryKey: ["overview"] });
  }, [doneKey, qc]);

  // 好了的、跳过的到点淡出、收掉
  useEffect(() => {
    const at = nextTick(rows, view.seen, view.now);
    if (at === null) return;
    const t = setTimeout(() => setView((v) => ({ ...v, now: Date.now() })), Math.max(16, at - Date.now()));
    return () => clearTimeout(t);
  }, [rows, view]);

  const shown = useMemo(() => shownRows(rows, view.order, view.seen, hidden, view.now), [rows, view, hidden]);

  const upload = useCallback(
    async (files: File[]) => {
      for (const f of files) {
        if (!acceptName(f.name)) {
          setLocal((l) => [...l, localRow(f.name, "只收 PDF、BibTeX、RIS")]);
          continue;
        }
        if (f.size > MAX_UPLOAD) {
          setLocal((l) => [...l, localRow(f.name, "超过 200 MB")]);
          continue;
        }
        try {
          await api.intakeUpload(f.name, new Uint8Array(await f.arrayBuffer()));
        } catch (e) {
          setLocal((l) => [...l, localRow(f.name, String(e))]);
        }
        refresh();
      }
    },
    [refresh],
  );

  const addText = useCallback(
    async (raw: string) => {
      const text = intakeText(raw);
      if (!text) return false;
      try {
        await api.intakeAdd({ text });
      } catch (e) {
        nav.say(String(e));
      }
      refresh();
      return true;
    },
    [nav, refresh],
  );

  const drop = useCallback(
    (dt: DataTransfer) => {
      // 同步拿全：webkitGetAsEntry、getAsFile 过了这个事件就拿不到了
      const picked = [...dt.items].filter((i) => i.kind === "file").map((i) => ({ entry: (i.webkitGetAsEntry?.() ?? null) as EntryLike<File> | null, file: i.getAsFile() }));
      const text = picked.length ? "" : dt.getData("text/uri-list") || dt.getData("text/plain");
      void (async () => {
        if (!picked.length) {
          if (text && !(await addText(text))) nav.say("认不出");
          return;
        }
        const files: File[] = [];
        for (const p of picked) {
          if (p.entry?.isDirectory) files.push(...(await walkEntries([p.entry])));
          else if (p.file) files.push(p.file);
        }
        await upload(files);
      })();
    },
    [addText, upload, nav],
  );

  const retry = useCallback(
    (r: ShownRow) => {
      if (r.local) return;
      api.intakeRetry(r.uid).then(refresh, (e) => nav.say(String(e)));
    },
    [nav, refresh],
  );
  const dismiss = useCallback(
    (r: ShownRow) => {
      if (r.local) {
        setLocal((l) => l.filter((x) => x.uid !== r.uid));
        return;
      }
      setHidden((h) => new Set([...h, r.uid]));
      api.intakeDismiss(r.uid).then(refresh, (e) => nav.say(String(e)));
    },
    [nav, refresh],
  );
  const answered = useCallback(() => {
    refresh();
    void qc.invalidateQueries({ queryKey: ["items"] });
    void qc.invalidateQueries({ queryKey: ["overview"] });
  }, [qc, refresh]);

  return useMemo(() => ({ shown, upload, addText, drop, retry, dismiss, answered }), [shown, upload, addText, drop, retry, dismiss, answered]);
}

/** 文献库整页接拖放：拖进来时整页一层淡淡的框；页面自己拖出来的（选中的字）不管 */
export function useIntakeDrop(intake: Intake) {
  const [over, setOver] = useState(false);
  const depth = useRef(0);
  const inside = useRef(false);
  useEffect(() => {
    const start = () => (inside.current = true);
    const end = () => (inside.current = false);
    window.addEventListener("dragstart", start);
    window.addEventListener("dragend", end);
    return () => {
      window.removeEventListener("dragstart", start);
      window.removeEventListener("dragend", end);
    };
  }, []);
  const ours = (e: React.DragEvent) => !inside.current && ["Files", "text/uri-list", "text/plain"].some((t) => e.dataTransfer.types.includes(t));
  return {
    over,
    props: {
      onDragEnter: (e: React.DragEvent) => {
        if (!ours(e)) return;
        e.preventDefault();
        depth.current++;
        setOver(true);
      },
      onDragOver: (e: React.DragEvent) => {
        if (!ours(e)) return;
        e.preventDefault();
        e.dataTransfer.dropEffect = "copy";
      },
      onDragLeave: (e: React.DragEvent) => {
        if (!ours(e)) return;
        depth.current = Math.max(0, depth.current - 1);
        if (depth.current === 0) setOver(false);
      },
      onDrop: (e: React.DragEvent) => {
        if (!ours(e)) return;
        e.preventDefault();
        depth.current = 0;
        setOver(false);
        intake.drop(e.dataTransfer);
      },
    },
  };
}

/** 在文献库按 ⌘V：输入框里有焦点、开着弹窗、在读 PDF 时不抢；贴的是文件就送文件，是字就看像不像标识 */
export function useIntakePaste({ upload, addText }: Intake) {
  useEffect(() => {
    const onPaste = (e: ClipboardEvent) => {
      if (!document.querySelector(".app")?.getClientRects().length) return;
      const el = document.activeElement as HTMLElement | null;
      if (el && (el.tagName === "INPUT" || el.tagName === "TEXTAREA" || el.tagName === "SELECT" || el.isContentEditable)) return;
      if (document.querySelector("dialog[open], [role=dialog]")) return;
      const files = [...(e.clipboardData?.files ?? [])];
      if (files.length) {
        e.preventDefault();
        void upload(files);
        return;
      }
      const text = e.clipboardData?.getData("text/plain") ?? "";
      if (intakeText(text)) {
        e.preventDefault();
        void addText(text);
      }
    };
    document.addEventListener("paste", onPaste);
    return () => document.removeEventListener("paste", onPaste);
  }, [upload, addText]);
}

/** 表格最上面的几行（ItemList 的 tbody 里） */
export function IntakeRows({ intake, cols = 4 }: { intake: Intake; cols?: number }) {
  const nav = useNav();
  const [open, setOpen] = useState<string | null>(null);
  const shown = intake.shown;
  // 一次进很多行：只露前几行，其余并成一行数字
  const { rows, more } = capRows(shown);
  // 开着的那一行不再要你看了（别处答了、收起了）：卡收起
  useEffect(() => {
    if (open && !shown.some((r) => r.uid === open && r.status === "needs_you")) setOpen(null);
  }, [open, shown]);

  const click = (r: ShownRow) => {
    if (r.status === "failed") intake.retry(r);
    else if (r.status === "needs_you") setOpen(open === r.uid ? null : r.uid);
    else if ((r.status === "skipped" || r.status === "done") && r.itemId !== null) nav.openItem(r.itemId);
  };
  return (
    <>
      {rows.map((r) => {
        const dot = stuck(r) ? "fail" : dotOf(r.status);
        const closable = stuck(r) || r.status === "needs_you";
        // 本机挡下的、带错跳过的点了也没有什么可做（不能重试）
        const live = (r.status === "failed" && !r.local) || r.status === "needs_you" || ((r.status === "done" || (r.status === "skipped" && !stuck(r))) && r.itemId !== null);
        return (
          <IntakeLine key={r.uid} r={r} dot={dot} live={live} closable={closable} open={open === r.uid} onClick={() => click(r)} onDismiss={() => intake.dismiss(r)} cols={cols}>
            {open === r.uid && (
              <IntakeCard
                uid={r.uid}
                onClose={() => setOpen(null)}
                onDone={() => {
                  setOpen(null);
                  intake.answered();
                }}
              />
            )}
          </IntakeLine>
        );
      })}
      {more > 0 && (
        <tr className="intake-row is-more">
          <td colSpan={cols} className="ti">
            <div className="intake-line">
              <i className="st-dot" aria-hidden="true" />
              <b>＋{more}</b>
            </div>
          </td>
        </tr>
      )}
    </>
  );
}

/** 认、补、好了、要你看、出错、跳过 → 状态圆点 */
const DOT: Record<string, string> = { read: "is-run", fill: "is-fill", done: "is-done", you: "is-you", fail: "is-fail", skip: "is-wait" };

function IntakeLine({ r, dot, live, closable, open, onClick, onDismiss, cols, children }: { r: ShownRow; dot: string; live: boolean; closable: boolean; open: boolean; onClick: () => void; onDismiss: () => void; cols: number; children?: React.ReactNode }) {
  return (
    <>
      <tr className={`intake-row is-${dot} ${r.fading ? "is-fading" : ""} ${live ? "is-live" : ""} ${open ? "is-open" : ""}`} title={(stuck(r) ? r.error : r.note) ?? undefined} onClick={live ? onClick : undefined}>
        <td colSpan={cols} className="ti">
          <div className="intake-line">
            <i className={`st-dot ${DOT[dot] ?? ""}`} aria-hidden="true" />
            <b className="truncate">{r.title || r.label}</b>
            {closable && (
              <button
                className="intake-x"
                aria-label="收起"
                onClick={(e) => {
                  e.stopPropagation();
                  onDismiss();
                }}
              >
                <X size={13} />
              </button>
            )}
          </div>
        </td>
      </tr>
      {children && (
        <tr className="intake-card">
          <td colSpan={cols}>{children}</td>
        </tr>
      )}
    </>
  );
}

/** 要你看的那张卡：和改库卡同一个样子（ChangePanel）；后端给的是问题卡（认不出题名、要你写）就用 AskPanel */
function IntakeCard({ uid, onClose, onDone }: { uid: string; onClose: () => void; onDone: () => void }) {
  const nav = useNav();
  const card = useQuery({ queryKey: ["intakeCard", uid], queryFn: () => api.intakeCard(uid), staleTime: Infinity, gcTime: 0 });
  const [busy, setBusy] = useState(false);
  const answer = async (a: ChangeAnswer | AskAnswer) => {
    setBusy(true);
    try {
      await api.intakeAnswer(uid, a);
      onDone();
    } catch (e) {
      nav.say(String(e));
    } finally {
      setBusy(false);
    }
  };
  if (card.error) {
    return <p className="intake-err selectable">{String(card.error)}</p>;
  }
  const c = card.data;
  if (!c) return null;
  return (
    <div className="intake-ask" onKeyDown={(e) => e.key === "Escape" && onClose()} onClick={(e) => e.stopPropagation()}>
      {c.kind === "change" ? <ChangePanel card={c} onAnswer={(a) => void answer(a)} busy={busy} /> : <AskPanel card={c} onAnswer={(a) => void answer(a)} busy={busy} />}
    </div>
  );
}
