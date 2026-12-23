// ⌘K：去任何一屏、任何一段对话、任何一本解析过的书、设置的任何一页；换配色、明暗；打两个字以上也搜文献库。Esc 关上。
// 提示词（2.0.0 第 8 期）：选了填进输入框（nav.compose：这一屏没有输入框就开新对话）；条目右边「改」：改名、改正文、删（不为它另开一页设置）。
// 出来从上往下落一点，关上时往上收、淡出（usePresence 留 0.18 秒演退场）。
import { useEffect, useMemo, useRef, useState } from "react";
import { usePresence } from "@/shared/controls";
import { warmWater } from "@/app/water";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { X } from "lucide-react";
import { listen } from "@tauri-apps/api/event";
import { api, type Prompt } from "@/shared/ipc";
import { PALETTES, useLook } from "@/shared/theme";
import { useUi } from "@/shared/ui";
import { ownChat } from "@/note/open";
import { useNav, skillName, when, SET_PAGES } from "@/app/nav";
import { composing } from "@/shared/ime";

type Row = { g: string; k: string; n: string; r?: string; s?: string; found?: boolean; run: (e?: { x: number; y: number }) => void; edit?: () => void };

const STUDIO_GROUPS = { note: "笔记", form: "待办和问卷", chat: "对话", skill: "技能", lab: "实验", report: "报告", deck: "演示" } as const;

export function Palette({ open, onClose }: { open: boolean; onClose: () => void }) {
  const { mounted, leaving } = usePresence(open, 180);
  if (!mounted) return null;
  return <PaletteBox leaving={leaving} onClose={onClose} />;
}

function PaletteBox({ leaving, onClose }: { leaving: boolean; onClose: () => void }) {
  useEffect(warmWater, []);
  const qc = useQueryClient();
  useEffect(() => {
    const off = listen("studio-changed", () => void qc.invalidateQueries({ queryKey: ["palette-studio"] }));
    return () => { void off.then((unlisten) => unlisten()).catch(() => {}); };
  }, [qc]);
  const nav = useNav();
  const [look, setLook] = useLook();
  const [q, setQ] = useState("");
  const [active, setActive] = useState(0);
  const listRef = useRef<HTMLDivElement>(null);
  const inRef = useRef<HTMLInputElement>(null);
  const chats = useQuery({ queryKey: ["chats"], queryFn: api.chatList, staleTime: 0 });
  const texts = useQuery({ queryKey: ["conceptTexts"], queryFn: api.conceptTextsList });
  const prompts = useQuery({ queryKey: ["prompts"], queryFn: api.promptList, staleTime: 0 });
  const [editing, setEditing] = useState<Prompt | null>(null);
  const term = q.trim();
  const items = useQuery({
    queryKey: ["palette-items", term],
    queryFn: () => api.itemsList({ scope: { kind: "all" }, q: term, tags: [], itemType: null, sort: null, desc: false }),
    enabled: term.length >= 2,
  });
  const studio = useQuery({ queryKey: ["palette-studio", term], queryFn: () => api.studioSearch(term), enabled: !!term });

  const rows = useMemo(() => {
    const close = (f: () => void) => () => {
      onClose();
      f();
    };
    const t = term.toLowerCase();
    // Pith 自己的对话进对话页，报告、演示稿开成品，别的在阅读器里读；这段对话已经按标题列出来了就不再列它的文件
    const own = (path: string) => ownChat(path, chats.data);
    const listed = new Set((chats.data ?? []).slice(0, 8).filter((c) => c.title.toLowerCase().includes(t)).map((c) => c.uid));
    const files: Row[] = (studio.data ?? [])
      .filter((r) => !listed.has(own(r.path)?.uid ?? ""))
      .map((r) => ({
        g: STUDIO_GROUPS[r.kind],
        k: STUDIO_GROUPS[r.kind],
        n: r.title,
        r: r.snippet === r.title ? undefined : r.snippet,
        s: r.path,
        found: true,
        run: close(() => {
          const chat = own(r.path);
          if (chat) nav.openChat({ kind: "chat", uid: chat.uid });
          else if (r.kind === "lab") nav.openLab(r.key);
          else if (r.kind === "report") void api.reportsOpenLatest(r.key, r.path).catch((e) => nav.say(String(e)));
          else if (r.kind === "deck") void api.decksOpenLatest(r.key, r.path).catch((e) => nav.say(String(e)));
          // 命中的那一段；只命中题名时片段就是题名，从头读
          else nav.openNote(r.path, r.snippet === r.title ? undefined : r.snippet);
        }),
      }));
    const all: Row[] = [
      ...files.filter((r) => r.g === STUDIO_GROUPS.note || r.g === STUDIO_GROUPS.form),
      { g: "对话", k: "对话", n: "新对话", r: "⌘N", run: close(() => nav.openChat(null)) },
      { g: "对话", k: "对话", n: "以前的对话", r: "⌘\\", run: close(() => (nav.go("chat"), nav.setSide(true))) },
      ...(chats.data ?? []).slice(0, 8).map((c) => ({
        g: "对话",
        k: c.skill ? skillName(c.skill) : "对话",
        n: c.title,
        r: when(c.updatedAt),
        run: close(() => nav.openChat({ kind: "chat", uid: c.uid })),
      })),
      ...files.filter((r) => r.g === STUDIO_GROUPS.chat),
      ...files.filter((r) => r.g === STUDIO_GROUPS.skill),
      ...files.filter((r) => r.g === STUDIO_GROUPS.lab || r.g === STUDIO_GROUPS.report || r.g === STUDIO_GROUPS.deck),
      ...(prompts.data ?? []).map((p) => ({
        g: "提示词",
        k: "提示词",
        n: p.name,
        s: p.body,
        run: close(() => {
          nav.compose({ text: p.body });
          // 不在对话屏（那里没有输入框）：开新对话；在对话里就填进这一段的输入框
          if (nav.screen !== "chat") nav.openChat(null);
        }),
        edit: () => setEditing(p),
      })),
      { g: "去", k: "思维导图", n: "思维导图", run: close(() => nav.go("map")) },
      { g: "去", k: "实验", n: "实验", run: close(() => nav.go("lab")) },
      { g: "去", k: "文献库", n: "文献库", run: close(() => nav.go("lib")) },
      { g: "去", k: "设置", n: "导入文献", r: "Zotero · BibTeX", run: close(() => nav.openSettings("import")) },
      ...SET_PAGES.flatMap((p) => p.parts.map(([s, n]) => ({ g: "去", k: "设置", n: p.parts.length > 1 ? n : p.name, run: close(() => nav.openSettings(s)) }))),
      ...(texts.data ?? [])
        .filter((t) => !t.originalUid)
        .map((t) => ({ g: "书", k: "书", n: t.title || t.itemTitle || "（无标题）", run: close(() => window.dispatchEvent(new CustomEvent("pith:open-concept", { detail: t.uid }))) })),
      ...PALETTES.filter((p) => p.id !== look.palette).map((p) => ({
        g: "外观",
        k: "配色",
        n: `换成${p.name}`,
        run: (e?: { x: number; y: number }) => {
          onClose();
          // 等 ⌘K 退场完再换：水面要拍一张旧样子，别把半透明的 ⌘K 拍进去
          const at = { x: e?.x ?? innerWidth / 2, y: e?.y ?? innerHeight / 3 };
          setTimeout(() => {
            nav.lake(at.x, at.y);
            setLook({ ...look, palette: p.id }, at);
          }, 200);
        },
      })),
      ...(["system", "light", "dark"] as const)
        .filter((t) => t !== look.theme)
        .map((t) => ({
          g: "外观",
          k: "明暗",
          n: { system: "跟随系统", light: "亮", dark: "暗" }[t],
          run: (e?: { x: number; y: number }) => {
            onClose();
            const at = e && e.x > 0 ? e : { x: innerWidth / 2, y: innerHeight / 3 };
            setTimeout(() => {
              nav.lake(at.x, at.y);
              setLook({ ...look, theme: t }, at);
            }, 200);
          },
        })),
      ...(items.data ?? [])
        .filter((r) => r.kind === "item")
        .slice(0, 8)
        .map((r) => ({ g: "文献", k: r.year ? String(r.year) : "文献", n: r.title ?? "（无标题）", r: r.firstCreator ?? "", run: close(() => nav.openItem(r.id)) })),
    ];
    if (!term) return all;
    return all.filter((r) => r.found || r.g === "文献" || `${r.k} ${r.n} ${r.r ?? ""} ${r.s ?? ""}`.toLowerCase().includes(t));
  }, [chats.data, texts.data, prompts.data, items.data, studio.data, look, term, nav, onClose, setLook]);

  useEffect(() => setActive(0), [term]);
  useEffect(() => {
    listRef.current?.querySelector(".is-active")?.scrollIntoView({ block: "nearest" });
  }, [active]);

  const onKey = (e: React.KeyboardEvent) => {
    // 选字的回车、方向键、Esc 归输入法
    if (composing(e.nativeEvent)) return;
    // 在改提示词：列表看不见，搜索框只认 Esc（回到列表）
    if (editing) {
      if (e.key === "Escape") setEditing(null);
      return;
    }
    if (e.key === "Escape") onClose();
    else if (e.key === "e" && e.metaKey && rows[active]?.edit) {
      e.preventDefault();
      rows[active].edit!();
    }
    else if (e.key === "ArrowDown") {
      e.preventDefault();
      setActive((a) => Math.min(Math.max(0, rows.length - 1), a + 1));
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setActive((a) => Math.max(0, a - 1));
    } else if (e.key === "Enter" && rows[active]) {
      e.preventDefault();
      rows[active].run();
    }
  };

  let lastG = "";
  return (
    <>
      <div className={`pal-scrim ${leaving ? "is-out" : ""}`} onClick={onClose} />
      <div className={`palette ${leaving ? "is-out" : ""}`} role="dialog" aria-label="去任何地方">
        <div className="palette-in">
          <input ref={inRef} autoFocus value={q} onChange={(e) => setQ(e.target.value)} onKeyDown={onKey} readOnly={leaving} placeholder="去哪" />
          <kbd>esc</kbd>
        </div>
        {editing ? (
          <PromptEdit
            prompt={editing}
            onDone={() => {
              setEditing(null);
              setTimeout(() => inRef.current?.focus(), 0);
            }}
          />
        ) : (
        <div className="palette-list" ref={listRef}>
          {rows.length === 0 && <p className="empty-note px-2.5 py-2">没有</p>}
          {rows.map((r, i) => {
            const head = r.g !== lastG ? <p className="palette-g">{r.g}</p> : null;
            lastG = r.g;
            return (
              <div key={`${r.g}-${i}`}>
                {head}
                <button className={`palette-row ${i === active ? "is-active" : ""}${r.found && r.r ? " has-snippet" : ""}`} title={r.found ? r.s : undefined} onMouseEnter={() => setActive(i)} onClick={(e) => r.run({ x: e.clientX, y: e.clientY })}>
                  <span className="pk">{r.k}</span>
                  <span className="pn">{r.n}</span>
                  {r.edit ? (
                    <span
                      className="pr pith-link"
                      role="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        r.edit!();
                      }}
                    >
                      改
                    </span>
                  ) : (
                    <span className={r.found ? "pr truncate" : "pr"}>{r.r}</span>
                  )}
                </button>
              </div>
            );
          })}
        </div>
        )}
      </div>
    </>
  );
}

/** ⌘K 里改一条提示词：名字（回车就存）、正文（⌘↵ 存）；删（问一句，删了找不回）；× 或 Esc 不改 */
function PromptEdit({ prompt, onDone }: { prompt: Prompt; onDone: () => void }) {
  const qc = useQueryClient();
  const nav = useNav();
  const ui = useUi();
  const [name, setName] = useState(prompt.name);
  const [body, setBody] = useState(prompt.body);
  // 确认框开着时键盘是它的
  const [asking, setAsking] = useState(false);
  const run = (f: () => Promise<unknown>) =>
    void f()
      .then(() => qc.invalidateQueries({ queryKey: ["prompts"] }))
      .then(onDone)
      .catch((e) => nav.say(String(e)));
  const save = () => body.trim() && run(() => api.promptUpdate(prompt.uid, name, body));
  const remove = async () => {
    (document.activeElement as HTMLElement | null)?.blur();
    setAsking(true);
    const ok = await ui.confirm({ title: `删掉「${prompt.name}」？`, confirm: "删掉", danger: true });
    setAsking(false);
    if (ok) run(() => api.promptDelete(prompt.uid));
  };
  return (
    <div
      className="palette-edit"
      onKeyDown={(e) => {
        if (asking || composing(e.nativeEvent)) return;
        if (e.key === "Escape") {
          e.stopPropagation();
          onDone();
        } else if (e.key === "Enter" && e.metaKey) save();
      }}
    >
      <input autoFocus value={name} onChange={(e) => setName(e.target.value)} onKeyDown={(e) => e.key === "Enter" && !e.metaKey && !composing(e.nativeEvent) && (e.preventDefault(), save())} aria-label="名字" />
      <textarea className="selectable" value={body} onChange={(e) => setBody(e.target.value)} rows={8} aria-label="正文" />
      <div>
        <button className="pith-link danger" onClick={() => void remove()}>
          删
        </button>
        <button className="mdl-x" onClick={onDone} aria-label="不改">
          <X size={14} />
        </button>
        <button className="pith-link act" onClick={save} disabled={!body.trim()}>
          存
        </button>
      </div>
    </div>
  );
}
