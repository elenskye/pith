// Pith 的控件（方案 pith 的 Select、Menu；样式在 vendor/pith/bundle.css 的 pith-select、pith-menu）：
// 系统的 <select> 在 macOS 上弹出的是原生菜单，改不了样子，所以自己画；勾选框、单选框只靠样式（pith-check、pith-radio）。
import { Children, isValidElement, useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { composing } from "./ime";

/** 出场、退场：open 变 false 后再留 ms 毫秒（加 .is-out 演退场），然后卸掉 */
export function usePresence(open: boolean, ms = 160) {
  const [mounted, setMounted] = useState(open);
  const [leaving, setLeaving] = useState(false);
  useEffect(() => {
    if (open) {
      setMounted(true);
      setLeaving(false);
      return;
    }
    if (!mounted) return;
    if (matchMedia("(prefers-reduced-motion: reduce)").matches) {
      setMounted(false);
      return;
    }
    setLeaving(true);
    const t = setTimeout(() => {
      setMounted(false);
      setLeaving(false);
    }, ms);
    return () => clearTimeout(t);
  }, [open, ms]); // eslint-disable-line react-hooks/exhaustive-deps
  return { mounted, leaving };
}

type PopPos = { left: number; top?: number; bottom?: number; width: number; maxHeight: number; up: boolean };

/**
 * 弹出层的一套定位（1.2.0 第 6 期统一：下拉、菜单、右键菜单、`/@#` 菜单、选模型、用量都用它）。放在 body 上、position: fixed。
 * 贴着 anchor（按钮、输入框）或 at（右键的那一点）。打开时先量出本来多高、多宽（第一次还没有位置，调用方照 offStage
 * 在窗口外画），再定方向：prefer 那边放得下就放那边，放不下而另一边更宽就翻过去；宽、高都收在窗口里，高出来的让内容自己滚。
 * 只在打开时量一次：开着的时候内容变了（换一家模型）也不跳；窗口变了重新放。
 * width：给了就用它；不给就照内容本来的宽（至少 minWidth，菜单是按钮那么宽）。align：start 左边对齐，end 右边对齐。
 */
export function useAnchoredPop({
  open,
  anchor,
  at,
  pop,
  width,
  minWidth = 0,
  maxHeight,
  prefer = "down",
  align = "start",
  gap = 6,
  measure,
}: {
  /** 打开、而且弹出层已经挂上了（open && presence.mounted） */
  open: boolean;
  anchor?: React.RefObject<HTMLElement | null>;
  /** 没有 anchor 时贴着这一点（右键菜单） */
  at?: { x: number; y: number };
  pop: React.RefObject<HTMLElement | null>;
  width?: number;
  minWidth?: number;
  maxHeight: number;
  prefer?: "down" | "up";
  align?: "start" | "end";
  gap?: number;
  /** 开着的时候换了内容（`/` 的单子换成 `@` 的）：变了就重新量 */
  measure?: unknown;
}) {
  const [pos, setPos] = useState<PopPos | null>(null);
  const natural = useRef({ w: 0, h: 0 });
  useLayoutEffect(() => {
    if (!open || (!anchor?.current && !at)) return;
    // 关上时留着上次的位置（退场在原处演）；再打开时先撤掉上限量一次本来多高、多宽
    const el = pop.current;
    if (el) {
      const prev = { mh: el.style.maxHeight, w: el.style.width };
      el.style.maxHeight = "none";
      if (width === undefined) el.style.width = "max-content";
      // 量排版的宽（getComputedStyle），不用 getBoundingClientRect：出场动画缩着一点，量出来会短几个像素
      natural.current = { w: Math.ceil(parseFloat(getComputedStyle(el).width) || el.offsetWidth), h: el.scrollHeight };
      el.style.maxHeight = prev.mh;
      el.style.width = prev.w;
    } else natural.current = { w: width ?? minWidth, h: maxHeight };
    const place = () => {
      const r = anchor?.current?.getBoundingClientRect() ?? (at ? new DOMRect(at.x, at.y, 0, 0) : null);
      if (!r) return;
      const w = Math.min(width ?? Math.max(minWidth, natural.current.w), innerWidth - 16);
      const g = anchor ? gap : 2;
      const below = innerHeight - r.bottom - g - 8;
      const above = r.top - g - 8;
      const need = Math.min(maxHeight, natural.current.h);
      const first = prefer === "down" ? below : above;
      const other = prefer === "down" ? above : below;
      const flip = first < need && other > first;
      const up = prefer === "down" ? flip : !flip;
      const mh = Math.max(Math.min(120, need), Math.min(maxHeight, up ? above : below));
      const x = align === "end" ? r.right - w : r.left;
      const left = Math.max(8, Math.min(x, innerWidth - w - 8));
      setPos(up ? { left, bottom: innerHeight - r.top + g, width: w, maxHeight: mh, up } : { left, top: r.bottom + g, width: w, maxHeight: mh, up });
    };
    place();
    addEventListener("resize", place);
    return () => removeEventListener("resize", place);
  }, [open, width, minWidth, maxHeight, prefer, align, gap, at?.x, at?.y, measure]); // eslint-disable-line react-hooks/exhaustive-deps
  return pos;
}

/** 还没定位置时：在窗口外照同样的宽度画一遍，好量出本来多高 */
export const offStage = (width: number): React.CSSProperties => ({ left: -9999, top: 0, width, visibility: "hidden" });

/** 一栏横着放不下的（集合、范围）：鼠标滚轮竖着滚也能左右走（触控板两指横滑本来就行） */
export function useWheelX(ref: React.RefObject<HTMLElement | null>) {
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const wheel = (e: WheelEvent) => {
      if (Math.abs(e.deltaY) <= Math.abs(e.deltaX) || el.scrollWidth <= el.clientWidth) return;
      e.preventDefault();
      el.scrollLeft += e.deltaY;
    };
    el.addEventListener("wheel", wheel, { passive: false });
    return () => el.removeEventListener("wheel", wheel);
  }, [ref]);
}

export type Option = { value: string; label: React.ReactNode; hint?: React.ReactNode; disabled?: boolean };

/** 从 <option> 子元素读出选项（这样换掉 <select> 时选项照原样写） */
function optionsOf(children: React.ReactNode): Option[] {
  const out: Option[] = [];
  Children.forEach(children, (c) => {
    if (!isValidElement(c)) return;
    const p = c.props as { value?: string | number; children?: React.ReactNode; disabled?: boolean };
    if (c.type === "option") out.push({ value: String(p.value ?? ""), label: p.children, disabled: p.disabled });
    else out.push(...optionsOf(p.children));
  });
  return out;
}

/**
 * 下拉框：按钮 + 弹出的列表（放在 body 上，面板、表格里不会被裁掉）。
 * ↑↓ 移动、Enter / 空格选、Esc 收起、打字跳到开头对得上的那项。
 * variant：quiet 是工具栏里的一行字（默认），field 是表单里有框的。
 */
export function Select({
  value,
  onChange,
  options,
  children,
  placeholder,
  disabled,
  title,
  variant = "quiet",
  className = "",
  menuClassName = "",
  render,
}: {
  value: string;
  onChange: (v: string) => void;
  options?: Option[];
  children?: React.ReactNode;
  placeholder?: React.ReactNode;
  disabled?: boolean;
  title?: string;
  variant?: "quiet" | "field";
  className?: string;
  menuClassName?: string;
  /** 按钮上怎么写选中的那项（默认写它的 label） */
  render?: (o: Option | undefined) => React.ReactNode;
}) {
  const opts = options ?? optionsOf(children);
  const cur = opts.find((o) => o.value === value);
  const [open, setOpen] = useState(false);
  const btn = useRef<HTMLButtonElement>(null);
  return (
    <>
      <button
        ref={btn}
        type="button"
        disabled={disabled}
        title={title}
        aria-haspopup="listbox"
        aria-expanded={open}
        className={`pith-select ${variant === "field" ? "pith-select--field" : ""} ${open ? "is-open" : ""} ${className}`}
        onClick={() => setOpen((o) => !o)}
        onKeyDown={(e) => {
          if (e.key === "ArrowDown" || e.key === "ArrowUp") {
            e.preventDefault();
            setOpen(true);
          }
        }}
      >
        <span className="pith-select-v">{render ? render(cur) : (cur?.label ?? <span className="pith-select-ph">{placeholder ?? "选择…"}</span>)}</span>
      </button>
      <Menu
        open={open}
        anchor={btn}
        items={opts.map((o) => ({ key: o.value, label: o.label, hint: o.hint, on: o.value === value, disabled: o.disabled, onPick: () => onChange(o.value) }))}
        onClose={() => {
          setOpen(false);
          btn.current?.focus({ preventScroll: true });
        }}
        role="listbox"
        className={menuClassName}
      />
    </>
  );
}

export type MenuEntry =
  | { key: string; label: React.ReactNode; hint?: React.ReactNode; on?: boolean; danger?: boolean; disabled?: boolean; onPick: () => void }
  | { key: string; sep: true }
  | { key: string; group: React.ReactNode };

/**
 * 弹出的列表（下拉框、右键菜单、「新建」都用它）：贴着 anchor 的下沿（放不下就翻到上面），或者在 at 那个点。
 * 出来是从上往下展开一点，收起时淡出（pith-menu 的 .is-out）。
 */
export function Menu({
  open,
  anchor,
  at,
  items,
  onClose,
  role = "menu",
  className = "",
}: {
  open: boolean;
  anchor?: React.RefObject<HTMLElement | null>;
  at?: { x: number; y: number };
  items: MenuEntry[];
  onClose: () => void;
  role?: "menu" | "listbox";
  className?: string;
}) {
  const { mounted, leaving } = usePresence(open, 140);
  const ref = useRef<HTMLDivElement>(null);
  const [anchorW, setAnchorW] = useState(0);
  const tall = className.includes("pith-menu--tall");
  useLayoutEffect(() => {
    if (open) setAnchorW(anchor?.current?.getBoundingClientRect().width ?? 0);
  }, [open]); // eslint-disable-line react-hooks/exhaustive-deps
  // 位置：一套定位（useAnchoredPop），每次打开量一次；至少和按钮一样宽
  const pos = useAnchoredPop({ open: open && mounted, anchor, at, pop: ref, minWidth: Math.max(180, anchorW), maxHeight: tall ? 460 : 340, gap: 6 });
  const picks = items.map((it, i) => ("onPick" in it && !it.disabled ? i : -1)).filter((i) => i >= 0);
  const [hi, setHi] = useState(-1);
  const typed = useRef({ s: "", t: 0 });

  useLayoutEffect(() => {
    if (!open) return;
    const on = items.findIndex((it) => "onPick" in it && it.on);
    setHi(on >= 0 ? on : -1);
  }, [open, mounted]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    if (!open) return;
    ref.current?.querySelector(".is-on")?.scrollIntoView({ block: "nearest" });
    ref.current?.focus({ preventScroll: true });
  }, [open, pos]);

  const pick = useCallback(
    (i: number) => {
      const it = items[i];
      if (!it || !("onPick" in it) || it.disabled) return;
      onClose();
      it.onPick();
    },
    [items, onClose],
  );

  // 点外面、窗口失焦、滚动别处时收起
  useEffect(() => {
    if (!open) return;
    const down = (e: MouseEvent) => {
      const t = e.target instanceof Node ? e.target : null;
      if (t && (ref.current?.contains(t) || anchor?.current?.contains(t))) return;
      onClose();
    };
    const blur = () => onClose();
    window.addEventListener("mousedown", down, true);
    window.addEventListener("blur", blur);
    return () => {
      window.removeEventListener("mousedown", down, true);
      window.removeEventListener("blur", blur);
    };
  }, [open, onClose, anchor]);

  useEffect(() => {
    if (open) ref.current?.querySelector(`[data-i="${hi}"]`)?.scrollIntoView({ block: "nearest" });
  }, [hi, open]);

  const onKey = (e: React.KeyboardEvent) => {
    if (composing(e.nativeEvent)) return;
    const k = picks.indexOf(hi);
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onClose();
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      setHi(picks[Math.min(picks.length - 1, k + 1)] ?? -1);
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setHi(picks[Math.max(0, k - 1)] ?? -1);
    } else if (e.key === "Home" || e.key === "End") {
      e.preventDefault();
      setHi(e.key === "Home" ? picks[0] : picks[picks.length - 1]);
    } else if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      pick(hi);
    } else if (e.key === "Tab") {
      onClose();
    } else if (e.key.length === 1 && !e.metaKey && !e.ctrlKey) {
      const now = Date.now();
      typed.current = { s: (now - typed.current.t < 700 ? typed.current.s : "") + e.key.toLowerCase(), t: now };
      const hit = picks.find((i) => {
        const it = items[i];
        return "onPick" in it && textOf(it.label).toLowerCase().startsWith(typed.current.s);
      });
      if (hit !== undefined) setHi(hit);
    }
  };

  if (!mounted) return null;
  return createPortal(
    <div
      ref={ref}
      role={role}
      tabIndex={-1}
      onKeyDown={onKey}
      onMouseDown={(e) => e.stopPropagation()}
      className={`pith-menu ${pos?.up ? "is-up" : ""} ${leaving ? "is-out" : ""} ${className}`}
      style={pos ? { left: pos.left, top: pos.top, bottom: pos.bottom, width: pos.width, maxHeight: pos.maxHeight } : { left: -9999, top: 0, visibility: "hidden" }}
    >
      {items.map((it, i) => {
        if ("sep" in it) return <hr key={it.key} className="pith-menu-sep" />;
        if ("group" in it)
          return (
            <p key={it.key} className="pith-menu-group">
              {it.group}
            </p>
          );
        return (
          <button
            key={it.key}
            type="button"
            data-i={i}
            role={role === "listbox" ? "option" : "menuitem"}
            aria-selected={role === "listbox" ? !!it.on : undefined}
            disabled={it.disabled}
            className={`pith-menu-item pith-row ${it.on ? "is-on" : ""} ${i === hi ? "is-active" : ""} ${it.danger ? "is-danger" : ""}`}
            onMouseEnter={() => setHi(i)}
            onClick={() => pick(i)}
          >
            <span>{it.label}</span>
            {it.hint !== undefined && <em>{it.hint}</em>}
          </button>
        );
      })}
    </div>,
    document.body,
  );
}

function textOf(n: React.ReactNode): string {
  if (typeof n === "string" || typeof n === "number") return String(n);
  if (Array.isArray(n)) return n.map(textOf).join("");
  if (isValidElement(n)) return textOf((n.props as { children?: React.ReactNode }).children);
  return "";
}

/** 开关 */
export function Switch({ on, onChange, disabled, title, label }: { on: boolean; onChange: (v: boolean) => void; disabled?: boolean; title?: string; label?: string }) {
  return (
    <button role="switch" aria-checked={on} aria-label={label} title={title} disabled={disabled} onClick={() => onChange(!on)} className={`sk-switch ${on ? "is-on" : ""}`}>
      <span />
    </button>
  );
}
