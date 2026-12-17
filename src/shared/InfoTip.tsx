// 说明的小信息图标（3.4.2）：悬停或键盘聚焦时弹出那行说明；浮层挂到 body 上，用 useAnchoredPop 贴着图标
import { useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Info } from "lucide-react";
import { offStage, useAnchoredPop, usePresence } from "@/shared/controls";

export function InfoTip({ children, text }: { children?: React.ReactNode; text?: React.ReactNode }) {
  const content = children ?? text;
  const [open, setOpen] = useState(false);
  const icon = useRef<HTMLButtonElement>(null);
  const pop = useRef<HTMLDivElement>(null);
  const { mounted, leaving } = usePresence(open, 140);
  const pos = useAnchoredPop({ open: open && mounted, anchor: icon, pop, maxHeight: 220, prefer: "down", gap: 6 });
  if (content === undefined || content === null) return null;
  return (
    <>
      <button
        ref={icon}
        type="button"
        className="info-tip"
        aria-label={typeof content === "string" ? content : "说明"}
        onMouseEnter={() => setOpen(true)}
        onMouseLeave={() => setOpen(false)}
        onFocus={() => setOpen(true)}
        onBlur={() => setOpen(false)}
        onKeyDown={(e) => e.key === "Escape" && setOpen(false)}
      >
        <Info size={13} aria-hidden="true" />
      </button>
      {mounted &&
        createPortal(
          <div
            ref={pop}
            role="tooltip"
            className={`info-tip-pop ${leaving ? "is-out" : ""}`}
            style={pos ? { left: pos.left, top: pos.top, bottom: pos.bottom, width: pos.width, maxHeight: pos.maxHeight } : offStage(220)}
          >
            {content}
          </div>,
          document.body,
        )}
    </>
  );
}
