import { useEffect, useRef, useState } from "react";
import { Strikethrough, Underline } from "lucide-react";
import { Mark } from "@/shared/marks";
import { COLORS } from "./colors";

/** 选中字以后的浮动工具条：点颜色是高亮；下划线、删除线用现在的颜色；复制带页码；三角开一段新对话，把这段做成实验 */
export function SelectionPopup({ at, readonly, color, onMark, onCopy, onLab }: { at: { x: number; y: number }; readonly: string | null; color: string; onMark: (kind: "highlight" | "underline" | "strikeout", c: string) => void; onCopy: () => void; onLab: () => void }) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ left: at.x, top: at.y + 6 });
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const w = el.offsetWidth;
    const h = el.offsetHeight;
    const top = at.y + h + 12 > window.innerHeight ? at.y - h - 28 : at.y + 8;
    setPos({ left: Math.max(8, Math.min(at.x - w / 2, window.innerWidth - w - 8)), top: Math.max(8, Math.min(top, window.innerHeight - h - 8)) });
  }, [at]);
  return (
    // 不抢选区：按下时不让浏览器把焦点和选区移走
    <div ref={ref} onMouseDown={(e) => e.preventDefault()} style={{ left: pos.left, top: pos.top }} className="rd-pop">
      {!readonly && (
        <>
          {COLORS.slice(0, 5).map((c) => (
            <button key={c.value} onClick={() => onMark("highlight", c.value)} title={`${c.label}色高亮`} aria-label={`${c.label}色高亮`} className={`rd-swatch ${c.value === color ? "is-on" : ""}`} style={{ "--sw": c.value } as React.CSSProperties} />
          ))}
          <span className="rd-sep" />
          <button onClick={() => onMark("underline", color)} title="下划线" aria-label="下划线" className="rd-btn">
            <Underline size={14} />
          </button>
          <button onClick={() => onMark("strikeout", color)} title="删除线" aria-label="删除线" className="rd-btn">
            <Strikethrough size={14} />
          </button>
        </>
      )}
      <button onClick={onCopy} className="rd-btn rd-copy">
        复制
      </button>
      <button onClick={onLab} title="做成实验" aria-label="做成实验" className="rd-btn pith-ink">
        <Mark path="icons/lab" className="rd-mark" />
      </button>
      {readonly && <span className="rd-ro">只读</span>}
    </div>
  );
}
