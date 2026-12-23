// 输入框：/ 点名技能或用命令（/init 起项目，2.0.0），@ 点名以前的对话（2.0.0 第 11 期；打字筛）。等回答时字段里是「在想……」。
// 曲别针选本机文件（和拖进来一样）。Enter 发送，Shift+Enter 换行。打 / 或 @ 作为第一个字也会弹出对应的单子。
// 单子放在 body 上，和别的弹出层同一套定位（useAnchoredPop）：首页往下开、对话里往上开，放不下就翻过去，高出来的自己滚。
import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { FileHeadphone, FileImage, FilePlay, FileSpreadsheet, FileText, FileType, LayoutGrid, MessageCircle, Paperclip, Presentation, Plus, X } from "lucide-react";
import { offStage, useAnchoredPop, usePresence } from "@/shared/controls";
import { api, type ChatCommand, type ChatRef, type ChatSummary, type Project } from "@/shared/ipc";
import { Agent, Mark, skillMark } from "@/shared/marks";
import { useNav } from "@/app/nav";
import { composing } from "@/shared/ime";
import { fileDrag, mediaOf, mergeAttachments, refAlive } from "./attachments";
import { draftOf, giveBack, keepDraft, openBox, type Ask } from "./drafts";

export type { Ask };

/** @ 单子「以前的」里的一条：对话 */
function refOf(s: ChatSummary): ChatRef {
  return { kind: "chat", uid: s.uid, title: s.title };
}

/** 附件的原件还在不在，切回窗口时重新查。 */
export function useAttachmentStatus(refs: ChatRef[]) {
  const paths = refs.flatMap((r) => r.kind === "file" ? [r.path] : []);
  const files = useQuery({ queryKey: ["chatAttachments", paths], queryFn: () => api.chatAttachExists(paths), enabled: paths.length > 0, refetchOnMount: "always" });
  const { refetch } = files;
  useEffect(() => {
    if (!paths.length) return;
    const refresh = () => { void refetch(); };
    window.addEventListener("focus", refresh);
    return () => window.removeEventListener("focus", refresh);
  }, [refetch, paths.length]);
  return { paths, exists: files.data };
}

/** 小标签上的图形 */
export function RefMark({ item }: { item?: ChatRef }) {
  if (item?.kind === "file") {
    const ext = item.title.split(".").pop()?.toLowerCase() ?? "";
    const media = mediaOf(item.title);
    const Icon = media === "image" ? FileImage : media === "audio" ? FileHeadphone : media === "video" ? FilePlay
      : /^(xlsx?|xlsm|xlsb|xltx|csv|tsv|ods|numbers)$/.test(ext) ? FileSpreadsheet : /^(pptx|pptm|potx|ppsx|ppt|key)$/.test(ext) ? Presentation : ext === "pdf" ? FileType : FileText;
    return <Icon size={12} strokeWidth={1.8} />;
  }
  return <MessageCircle size={12} strokeWidth={1.8} />;
}

/** 斜杠命令：`/init` 只在还没有项目的对话里 */
const COMMANDS: { id: ChatCommand; cmd: string; name: string; text: string; mark: string }[] = [
  { id: "init", cmd: "/init", name: "起项目", text: "起一个项目", mark: "plugins/project" },
];

type Menu = "/" | "@" | null;

export function Composer({
  placeholder,
  busy,
  onSend,
  allowSkill = true,
  onTyping,
  onStop,
  project,
  current,
}: {
  placeholder: string;
  busy?: boolean;
  /** 返回 false：没发出去（输入框把字放回去） */
  onSend: (a: Ask) => void | boolean | Promise<void | boolean>;
  allowSkill?: boolean;
  onTyping?: (typing: boolean) => void;
  /** 正在回答时给一个「停」 */
  onStop?: () => void;
  /** 这段对话（或要开的新对话）属于的项目：在项目里没有 /init（项目本身显示在输入框下面一行，chat/ProjectPicker） */
  project?: Project | null;
  /** 这段对话自己（@ 单子里不列它） */
  current?: string;
}) {
  const qc = useQueryClient();
  const nav = useNav();
  const box = current ?? "";
  const kept = draftOf(box);
  const [text, setText] = useState(kept?.text ?? "");
  const [command, setCommand] = useState<ChatCommand | null>(kept?.command ?? null);
  // 技能文件（2.0.0 第 5 期）：Studio 的；选了这一回开头先读进来。和内置命令同名的不列（发出去只有一个名字，分不出是哪个）
  const skillFiles = useQuery({ queryKey: ["chatSkills"], queryFn: api.chatSkills, enabled: allowSkill });
  const commands = !project && skillFiles.data?.projectInit ? COMMANDS : [];
  const files = allowSkill ? (skillFiles.data?.skills ?? []).filter((f) => !COMMANDS.some((c) => c.id === f.name)) : [];
  const fileOf = (name: string | null) => files.find((f) => f.name === name);
  // @ 点名的以前的对话（2.0.0 第 11 期）；atFrom：@ 单子开着时，从字段的第几个字起是筛的字
  const [refs, setRefs] = useState<ChatRef[]>(kept?.refs ?? []);
  useEffect(() => keepDraft(box, { text, command, refs }), [text, command, refs, box]);
  useEffect(() => openBox(box, (a) => {
    setRefs(a.refs);
    setText(a.text);
    setCommand(a.command);
  }), [box]);
  const { paths, exists } = useAttachmentStatus(refs);
  const latestRefs = useRef(refs);
  latestRefs.current = refs;
  const [dragging, setDragging] = useState(false);
  const [dropping, setDropping] = useState(false);
  const locked = useRef(false);
  locked.current = !!busy;
  const dropFiles = async (e: React.DragEvent) => {
    if (!fileDrag(e.dataTransfer.types)) return;
    e.preventDefault();
    setDragging(false);
    if (busy || dropping) return;
    const names = Array.from(e.dataTransfer.files, (f) => f.name);
    if (!names.length) { nav.say("拿不到本机文件路径。"); return; }
    await attach(() => api.chatAttachDrop(names));
  };
  /** 拖进来的、按钮选的都走这里；取消了什么也不动 */
  const attach = async (from: () => ReturnType<typeof api.chatAttachPick>) => {
    setMenu(null);
    setDropping(true);
    try {
      const result = await from();
      if (!result || locked.current) return;
      const merged = mergeAttachments(latestRefs.current, result.files);
      setRefs(merged.refs);
      const reason = result.errors[0] ?? merged.error;
      if (reason) nav.say(reason);
      ref.current?.focus();
    } catch (err) { nav.say(String(err)); }
    finally { setDropping(false); }
  };
  const [atFrom, setAtFrom] = useState<number | null>(null);
  const [menu, setMenu] = useState<Menu>(null);
  const [active, setActive] = useState(0);
  const ref = useRef<HTMLTextAreaElement>(null);
  const wrap = useRef<HTMLDivElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const presence = usePresence(!!menu, 140);
  // 收起时照旧画着上一张单子（退场在原处演）
  const [shown, setShown] = useState<Menu>(null);
  useEffect(() => {
    if (menu) setShown(menu);
  }, [menu]);
  const prefer = wrap.current?.closest(".home") ? "down" : "up";
  const pos = useAnchoredPop({ open: !!menu && presence.mounted, anchor: wrap, pop: menuRef, minWidth: 280, maxHeight: 340, prefer, align: "end", gap: 8, measure: menu });
  const chats = useQuery({ queryKey: ["chats"], queryFn: api.chatList, enabled: menu === "@" || refs.length > 0 });
  const query = menu === "@" && atFrom !== null ? text.slice(atFrom).trim().toLowerCase() : "";
  // 以前的对话，按更新时间排
  const pastOpts = (chats.data ?? [])
    .map((s) => ({ r: refOf(s), at: s.updatedAt }))
    .filter((x) => x.r.uid !== current && !refs.some((y) => y.uid === x.r.uid))
    .filter((x) => !query || x.r.title.toLowerCase().includes(query))
    .sort((a, b) => b.at.localeCompare(a.at))
    .slice(0, 30);
  useEffect(() => setActive(0), [query]);
  // 提示词（2.0.0 第 8 期）：`/` 单子里命令、技能后面；选了填进输入框。输入框里有字时最后一行「存成提示词」
  const prompts = useQuery({ queryKey: ["prompts"], queryFn: api.promptList, enabled: allowSkill });
  const promptList = allowSkill ? (prompts.data ?? []) : [];
  const canSave = allowSkill && text.trim().length > 0;

  useEffect(() => onTyping?.(text.length > 0 || !!command), [text, command, onTyping]);
  // 待填的（nav.draft）：⌘K 里选了提示词（2.0.0 第 8 期）。拿走就清掉
  const draft = nav.draft;
  useEffect(() => {
    if (!draft) return;
    if (typeof draft.text === "string") setText(draft.text);
    if (draft.command) setCommand(draft.command);
    nav.compose(null);
    requestAnimationFrame(() => ref.current?.focus());
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [draft]);
  // 点外面收起单子
  useEffect(() => {
    if (!menu) return;
    const off = (e: MouseEvent) => !wrap.current?.contains(e.target as Node) && !menuRef.current?.contains(e.target as Node) && setMenu(null);
    window.addEventListener("mousedown", off);
    return () => window.removeEventListener("mousedown", off);
  }, [menu]);

  const fixed = files.length + commands.length;
  // `/` 单子最下面一行「技能」：去设置 › 技能
  const libRow = fixed + promptList.length + (canSave ? 1 : 0);
  const options = menu === "/" ? libRow + 1 : menu === "@" ? pastOpts.length : 0;
  const pick = (i: number) => {
    if (menu === "/" && i === libRow) {
      setMenu(null);
      nav.openSettings("skills");
      return;
    }
    if (menu === "/" && i >= fixed + promptList.length) {
      void api
        .promptSave("", text)
        .then(() => qc.invalidateQueries({ queryKey: ["prompts"] }))
        .catch((e) => nav.say(String(e)));
    } else if (menu === "/" && i >= fixed) {
      // 接在已经打的字后面（不盖掉）
      const body = promptList[i - fixed].body;
      setText((t) => (t.trim() ? `${t.replace(/\s+$/, "")}\n${body}` : body));
    } else if (menu === "/" && i >= commands.length) {
      setCommand(files[i - commands.length].name);
    } else if (menu === "/") {
      setCommand(commands[i].id);
    }
    else if (menu === "@") {
      // 筛的字不留在字段里
      if (atFrom !== null) setText((t) => t.slice(0, atFrom));
      const r = pastOpts[i]?.r;
      if (r) setRefs((x) => [...x, r]);
    }
    setMenu(null);
    ref.current?.focus();
  };

  const send = () => {
    const t = text.trim();
    if (busy || dropping || (!t && !command)) return;
    const was = { text, command, refs };
    const cmd = command;
    setMenu(null);
    setText("");
    setCommand(null);
    setRefs([]);
    keepDraft(box, { text: "", command: null, refs: [] });
    const fallback = COMMANDS.find((c) => c.id === cmd)?.text ?? fileOf(cmd)?.title ?? "";
    void Promise.resolve(onSend({ text: t || fallback, command: cmd, refs })).then((ok) => {
      if (ok !== false) return;
      const left = giveBack(box, was);
      if (left.length) nav.say(`没放回：${left.join("、")}`);
    });
  };

  const onKey = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if (composing(e.nativeEvent)) return;
    if (menu && options > 0) {
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        setActive((a) => (a + (e.key === "ArrowDown" ? 1 : options - 1)) % options);
        return;
      }
      if (e.key === "Enter") {
        e.preventDefault();
        pick(active);
        return;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        setMenu(null);
        return;
      }
    }
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      send();
    } else if (e.key === "Backspace" && text === "") {
      if (command) setCommand(null);
      else if (refs.length) setRefs((x) => x.slice(0, -1));
    }
  };

  const onChange = (v: string) => {
    // 第一个字打 / 或 @：弹出单子，不留在字段里
    if (text === "" && (v === "/" || v === "@") && (v !== "/" || allowSkill)) {
      setMenu(v as Menu);
      setActive(0);
      setAtFrom(0);
      return;
    }
    // `/` 的单子不按字筛：开着单子接着打字就是不选了，收起（不然回车勾的是单子里那一行，发不出去）
    if (menu === "/") setMenu(null);
    setText(v);
  };

  const open = (m: Menu) => {
    setMenu(menu === m ? null : m);
    setActive(0);
    setAtFrom(text.length);
    // WKWebView 里点按钮不给焦点：光标放回输入框，方向键、回车、接着打字都从这里走
    ref.current?.focus();
  };
  const show = menu ?? shown;
  const ready = !busy && !dropping && (text.trim().length > 0 || !!command);

  return (
    <div className={`pith-composer ${dragging && !busy ? "is-dragging-file" : ""}`} ref={wrap}
      onDragOver={(e) => {
        if (!fileDrag(e.dataTransfer.types)) return;
        e.preventDefault();
        e.dataTransfer.dropEffect = busy ? "none" : "copy";
        setDragging(!busy);
      }}
      onDragLeave={(e) => { if (!(e.relatedTarget instanceof Node && e.currentTarget.contains(e.relatedTarget))) setDragging(false); }}
      onDrop={(e) => void dropFiles(e)}>
      <div className="pith-composer-field" onClick={() => ref.current?.focus()}>
        {busy ? (
          <span className="pith-thinking">
            <Agent id="think" className="pith-agent" />
            <span className="pith-shimmer">在想……</span>
          </span>
        ) : (
          <>
            {command && (
              <span className="pith-chip is-skill">
                {COMMANDS.find((c) => c.id === command)?.cmd ?? `/${command}`}
                <button className="chip-x" onClick={() => setCommand(null)} aria-label="去掉">
                  <X size={11} strokeWidth={2} />
                </button>
              </span>
            )}
            {refs.map((r) => (
              <span key={r.uid} className={`pith-chip is-ref ${refAlive(r, chats.data, paths, exists) ? "" : "is-missing"}`} title={r.title}>
                <RefMark item={r} />
                <span className="ref-t">{r.title}</span>
                <button className="chip-x" onClick={() => setRefs((x) => x.filter((y) => y.uid !== r.uid))} aria-label="去掉">
                  <X size={11} strokeWidth={2} />
                </button>
              </span>
            ))}
            <textarea ref={ref} rows={1} value={text} onChange={(e) => onChange(e.target.value)} onKeyDown={onKey} placeholder={placeholder} className="selectable" />
          </>
        )}
      </div>
      {!busy && (
        <div className="pith-sig">
          {allowSkill && (
            <button className={`pith-ink ${menu === "/" ? "is-open" : ""}`} onClick={() => open("/")} aria-label="技能">
              /
            </button>
          )}
          <button className={`pith-ink ${menu === "@" ? "is-open" : ""}`} onClick={() => open("@")} aria-label="以前的">
            @
          </button>
          <button className="pith-ink" onClick={() => void attach(api.chatAttachPick)} disabled={dropping} aria-label="附件" title="附件">
            <Paperclip size={15} strokeWidth={1.8} />
          </button>
        </div>
      )}
      {busy && onStop ? (
        <button className="pith-send comp-stop" onClick={onStop} aria-label="停下" title="停下">
          <i />
        </button>
      ) : (
        <button className="pith-send pith-sweep" onClick={send} disabled={!ready} aria-label="发送">
          <Mark path="icons/send" />
        </button>
      )}
      {presence.mounted &&
        createPortal(
          <div
            ref={menuRef}
            className={`comp-menu ${pos?.up ? "is-up" : ""} ${presence.leaving ? "is-out" : ""}`}
            style={pos ? { left: pos.left, top: pos.top, bottom: pos.bottom, width: pos.width, maxHeight: pos.maxHeight } : offStage(280)}
            onMouseDown={(e) => e.preventDefault()}
          >
            {show === "/" && (
              <>
                {commands.length > 0 && <p>命令</p>}
                {commands.map((c, j) => {
                  const i = j;
                  return (
                    <button key={c.id} className={i === active ? "is-active" : ""} onMouseEnter={() => setActive(i)} onClick={() => pick(i)}>
                      <Mark path={c.mark} style={{ width: 18, height: 18 }} />
                      <span className="k">{c.cmd}</span>
                      {c.name}
                    </button>
                  );
                })}
                {files.length > 0 && <p>技能</p>}
                {files.map((f, j) => {
                  const i = commands.length + j;
                  return (
                    <button key={f.name} className={i === active ? "is-active" : ""} onMouseEnter={() => setActive(i)} onClick={() => pick(i)}>
                      <Mark path={skillMark(f)} style={{ width: 18, height: 18 }} />
                      <span className="k is-file">/{f.name}</span>
                      {f.title && f.title !== f.name && <span className="t">{f.title}</span>}
                    </button>
                  );
                })}
                {(promptList.length > 0 || canSave) && <p>提示词</p>}
                {promptList.map((p, j) => {
                  const i = fixed + j;
                  return (
                    <button key={p.uid} className={i === active ? "is-active" : ""} onMouseEnter={() => setActive(i)} onClick={() => pick(i)} title={p.body}>
                      <span className="comp-ic" />
                      <span className="t">{p.name}</span>
                    </button>
                  );
                })}
                {canSave && (
                  <button className={fixed + promptList.length === active ? "is-active" : ""} onMouseEnter={() => setActive(fixed + promptList.length)} onClick={() => pick(fixed + promptList.length)}>
                    <span className="comp-ic">
                      <Plus size={14} strokeWidth={2} />
                    </span>
                    存成提示词
                  </button>
                )}
                <hr className="pith-menu-sep" />
                <button className={`comp-lib ${libRow === active ? "is-active" : ""}`} onMouseEnter={() => setActive(libRow)} onClick={() => pick(libRow)}>
                  <span className="comp-ic">
                    <LayoutGrid size={15} strokeWidth={1.8} />
                  </span>
                  技能
                </button>
              </>
            )}
            {show === "@" && (
              <>
                {pastOpts.length > 0 && <p>以前的</p>}
                {pastOpts.map(({ r, at }, i) => {
                  return (
                    <button key={r.uid} className={`comp-past ${i === active ? "is-active" : ""}`} onMouseEnter={() => setActive(i)} onClick={() => pick(i)} title={r.title}>
                      <span className="k">
                        <RefMark />
                      </span>
                      <span className="t">{r.title}</span>
                      <span className="r num">{at.slice(5, 10).replace("-", "/")}</span>
                    </button>
                  );
                })}
              </>
            )}
          </div>,
          document.body,
        )}
    </div>
  );
}
