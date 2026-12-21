import { useState } from "react";
import { Circle, Highlighter, MousePointer2, MoveUpRight, PenLine, Slash, Square, StickyNote, Strikethrough, Type, Underline } from "lucide-react";
import type { AppMarkTool } from "@elenskye/engine-pdf-web";

export const ZOOMS: { value: string; label: string }[] = [
  { value: "page-width", label: "适合宽度" },
  { value: "page-fit", label: "整页" },
  ...[0.5, 0.75, 1, 1.25, 1.5, 2, 3].map((z) => ({ value: String(z), label: `${z * 100}%` })),
];

type Shape = "rectangle" | "ellipse" | "line" | "arrow";

export const SHAPES: { tool: Shape; label: string; icon: React.ReactNode }[] = [
  { tool: "rectangle", label: "矩形", icon: <Square size={15} /> },
  { tool: "ellipse", label: "椭圆", icon: <Circle size={15} /> },
  { tool: "line", label: "直线", icon: <Slash size={15} /> },
  { tool: "arrow", label: "箭头", icon: <MoveUpRight size={15} /> },
];
export const TOOLS: { tool: AppMarkTool; label: string; icon: React.ReactNode }[] = [
  { tool: "select", label: "选择", icon: <MousePointer2 size={15} /> },
  { tool: "highlight", label: "高亮", icon: <Highlighter size={15} /> },
  { tool: "underline", label: "下划线", icon: <Underline size={15} /> },
  { tool: "strikeout", label: "删除线", icon: <Strikethrough size={15} /> },
  { tool: "note", label: "便签", icon: <StickyNote size={15} /> },
  { tool: "textBox", label: "文本框", icon: <Type size={15} /> },
  { tool: "ink", label: "手绘", icon: <PenLine size={15} /> },
];

export function ToolButton({ onClick, title, children, disabled, active }: { onClick: () => void; title: string; children: React.ReactNode; disabled?: boolean; active?: boolean }) {
  return (
    <button onClick={onClick} title={title} aria-label={title} aria-pressed={active} disabled={disabled} className={`rd-btn ${active ? "is-on" : ""}`}>
      {children}
    </button>
  );
}

export function PageInput({ value, onGo }: { value: string; onGo: (v: string) => boolean }) {
  const [draft, setDraft] = useState(value);
  return (
    <input
      value={draft}
      onChange={(e) => setDraft(e.target.value)}
      onFocus={(e) => e.target.select()}
      onKeyDown={(e) => {
        if (e.key === "Enter" && !onGo(draft)) setDraft(value);
        if (e.key === "Escape") setDraft(value);
      }}
      onBlur={() => setDraft(value)}
      className="selectable rd-page num"
      aria-label="页码"
    />
  );
}

