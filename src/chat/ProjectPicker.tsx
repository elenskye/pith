// 输入框下面一行、预设右边的「项目」（3.4.2）：和选预设同一个样子。
// 首页：点开是项目的单子，选一个，新对话就开在它里面；「不用项目」去掉；最后一行「＋」把 /init 填进输入框。
// 已经开始的对话只看不换（站主 12-17 定）：点开直接是这个项目的小浮层。
// 单子里每行右边一个齿轮，点了关掉单子、在按钮上弹出项目的小浮层（app/ProjectPop：改名、换主文件夹、挂文件夹、移除）。
import { useCallback, useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useQuery } from "@tanstack/react-query";
import { Plus, Settings2 } from "lucide-react";
import { api, type Project } from "@/shared/ipc";
import { offStage, useAnchoredPop, usePresence } from "@/shared/controls";
import { ProjectPop, kindTone } from "@/app/ProjectPop";
import { composing } from "@/shared/ime";
import "@/styles/chat-project.css";

const MENU_W = 300;

type Props = {
  /** 选中的项目 uid；null 是没有项目 */
  value: string | null;
  /** 首页给：换项目（null 是不用项目）。对话里不给：只看、点开是小浮层 */
  onPick?: (uid: string | null) => void;
  /** 首页给：起一个新项目（把 /init 填进输入框） */
  onNew?: () => void;
};

export function ProjectPicker({ value, onPick, onNew }: Props) {
  const projects = useQuery({ queryKey: ["projects"], queryFn: api.projectList });
  const setup = useQuery({ queryKey: ["projectSetup"], queryFn: api.projectSetup, staleTime: 60_000 });
  const kinds = setup.data?.kinds ?? [];
  const list = projects.data ?? [];
  const cur = value ? list.find((p) => p.uid === value) : undefined;
  const btn = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  const [hi, setHi] = useState(-1);
  const [pop, setPop] = useState<{ uid: string; open: boolean } | null>(null);
  const presence = usePresence(open, 140);
  const pos = useAnchoredPop({ open: open && presence.mounted, anchor: btn, pop: menuRef, width: MENU_W, maxHeight: 340, gap: 6, measure: list.length });
  const closePop = useCallback(() => setPop((s) => (s ? { ...s, open: false } : null)), []);
  const popP = pop ? list.find((p) => p.uid === pop.uid) : undefined;

  // 单子里能选的：不用项目、各项目、起新项目
  type Row = { key: string; pick: () => void };
  const rows: Row[] = onPick
    ? [
        ...(list.length > 0 ? [{ key: "", pick: () => onPick(null) }] : []),
        ...list.map((p) => ({ key: p.uid, pick: () => onPick(p.uid) })),
        ...(onNew ? [{ key: "+", pick: onNew }] : []),
      ]
    : [];

  useEffect(() => {
    if (!open) return;
    setHi(Math.max(0, rows.findIndex((r) => r.key === (value ?? ""))));
    const down = (e: MouseEvent) => {
      const t = e.target instanceof Node ? e.target : null;
      if (t && (menuRef.current?.contains(t) || btn.current?.contains(t))) return;
      setOpen(false);
    };
    const blur = () => setOpen(false);
    window.addEventListener("mousedown", down, true);
    window.addEventListener("blur", blur);
    return () => {
      window.removeEventListener("mousedown", down, true);
      window.removeEventListener("blur", blur);
    };
  }, [open]); // eslint-disable-line react-hooks/exhaustive-deps
  // 单子画出来、量好位置再拿焦点：方向键、回车、Esc 都在单子上走
  useEffect(() => {
    if (open && pos && !menuRef.current?.contains(document.activeElement)) menuRef.current?.focus({ preventScroll: true });
  }, [open, pos]);

  const close = () => {
    setOpen(false);
    btn.current?.focus({ preventScroll: true });
  };
  const choose = (i: number) => {
    const r = rows[i];
    if (!r) return;
    close();
    r.pick();
  };
  const gear = (uid: string) => {
    setOpen(false);
    setPop({ uid, open: true });
  };
  const onKey = (e: React.KeyboardEvent) => {
    if (composing(e.nativeEvent)) return;
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close();
    } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      setHi((h) => Math.min(rows.length - 1, Math.max(0, h + (e.key === "ArrowDown" ? 1 : -1))));
    } else if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      choose(hi);
    } else if (e.key === "Tab") {
      setOpen(false);
    }
  };

  // 对话里没有项目：不占位置（/init 照旧在「/」单子里）
  if (!onPick && !cur) return null;
  const dot = (p: Project) => {
    const tone = kindTone(kinds, p.kind);
    return <i className="prj-dot" style={tone ? { background: tone } : undefined} />;
  };

  return (
    <>
      <button
        ref={btn}
        type="button"
        className={`pith-select pjk-pick ${cur ? "" : "is-none"} ${open || pop?.open ? "is-open" : ""}`}
        title={cur?.root}
        aria-haspopup={onPick ? "listbox" : "dialog"}
        aria-expanded={open || !!pop?.open}
        onClick={() => (onPick ? setOpen((o) => !o) : cur && setPop(pop?.open ? { uid: cur.uid, open: false } : { uid: cur.uid, open: true }))}
      >
        <span className="pith-select-v">
          {cur && dot(cur)}
          <span className={cur?.missing ? "is-missing" : ""}>{cur ? cur.name : "项目"}</span>
        </span>
      </button>
      {presence.mounted &&
        createPortal(
          <div
            ref={menuRef}
            role="listbox"
            aria-label="项目"
            tabIndex={-1}
            onKeyDown={onKey}
            onMouseDown={(e) => e.stopPropagation()}
            className={`pith-menu pjk-menu ${pos?.up ? "is-up" : ""} ${presence.leaving ? "is-out" : ""}`}
            style={pos ? { left: pos.left, top: pos.top, bottom: pos.bottom, width: pos.width, maxHeight: pos.maxHeight } : offStage(MENU_W)}
          >
            {rows.map((r, i) => {
              const p = list.find((x) => x.uid === r.key);
              const on = r.key === (value ?? "") && r.key !== "+";
              return (
                <div key={r.key || "-"} className="pjk-row">
                  <button
                    type="button"
                    role="option"
                    aria-selected={on}
                    className={`pith-menu-item pith-row ${on ? "is-on" : ""} ${i === hi ? "is-active" : ""} ${r.key === "+" ? "is-new" : ""} ${!p && r.key === "" ? "is-none" : ""}`}
                    onMouseEnter={() => setHi(i)}
                    onClick={() => choose(i)}
                  >
                    {p ? (
                      // 单子里不画类型的圆点：和单子自己悬停、选中的圆点挤在一起
                      <span className={`pjk-name ${p.missing ? "is-missing" : ""}`}>{p.name}</span>
                    ) : r.key === "+" ? (
                      <span className="pjk-name" aria-label="新项目">
                        <Plus size={14} strokeWidth={1.8} aria-hidden="true" />
                      </span>
                    ) : (
                      <span>不用项目</span>
                    )}
                  </button>
                  {p && (
                    <button type="button" className="pjk-gear" aria-label={`${p.name} 设置`} title="设置" onMouseEnter={() => setHi(i)} onClick={() => gear(p.uid)}>
                      <Settings2 size={14} strokeWidth={1.8} aria-hidden="true" />
                    </button>
                  )}
                </div>
              );
            })}
          </div>,
          document.body,
        )}
      {pop && popP && <ProjectPop p={popP} anchor={btn} open={pop.open} onClose={closePop} />}
    </>
  );
}
