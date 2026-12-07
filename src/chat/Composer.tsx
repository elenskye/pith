// 输入框：/ 点名技能或用命令（/init 起项目，2.0.0；/research 读进深度调研的技能，第 16 期），@ 请一个角色或点名以前的对话、调查报告（2.0.0 第 11 期；打字筛），# 选知识库（选了留成小标签）。等回答时字段里是「在想……」。
// 项目里的对话：字段里头一个是项目的小标签（文件夹不在了是虚的）。
// Enter 发送，Shift+Enter 换行。打 / @ # 作为第一个字也会弹出对应的单子。
// 单子放在 body 上，和别的弹出层同一套定位（useAnchoredPop）：首页往下开、对话里往上开，放不下就翻过去，高出来的自己滚。
import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { FileText, LayoutGrid, MessageCircle, Plus, X } from "lucide-react";
import { offStage, useAnchoredPop, usePresence } from "@/shared/controls";
import { api, type ChatCommand, type ChatRef, type ChatSummary, type Project, type ReportRow, type SkillId } from "@/shared/ipc";
import { Agent, Avatar, Mark, skillMark } from "@/shared/marks";
import { openPlugins } from "@/settings/pluginTarget";
import { SKILLS, roleTone, useNav } from "@/app/nav";

export type Ask = { text: string; role: string; kbs: string[]; skill: SkillId | null; command: ChatCommand | null; refs: ChatRef[] };

/** @ 单子「以前的」里的一条：对话（有 uid 的）；调查报告另从 report_list 来 */
export function refOf(s: ChatSummary): ChatRef | null {
  return s.uid ? { kind: "chat", uid: s.uid, title: s.title } : null;
}

/** 点名的那一段还在不在（删了的小标签画成虚线） */
export function refAlive(r: ChatRef, list: ChatSummary[] | undefined, reports: ReportRow[] | undefined): boolean {
  if (r.kind === "chat") return !list || list.some((s) => s.uid === r.uid);
  return !reports || reports.some((x) => x.uid === r.uid);
}

/** 小标签上的图形：对话、调查报告 */
export function RefMark({ kind }: { kind: ChatRef["kind"] }) {
  return kind === "chat" ? <MessageCircle size={12} strokeWidth={1.8} /> : <FileText size={12} strokeWidth={1.8} />;
}

/** 斜杠命令：`/init` 只在还没有项目的对话里；`/handoff`、`/takeover`、`/organize` 都有（不在项目里时 Pith 说一声） */
const COMMANDS: { id: ChatCommand; cmd: string; name: string; text: string; mark: string }[] = [
  { id: "init", cmd: "/init", name: "起项目", text: "起一个项目", mark: "plugins/project" },
  { id: "handoff", cmd: "/handoff", name: "交出去", text: "交给外面的 Agent", mark: "symbols/mail" },
  { id: "takeover", cmd: "/takeover", name: "接回来", text: "接回交接单", mark: "symbols/flag" },
  { id: "organize", cmd: "/organize", name: "整理暂存箱", text: "整理暂存箱", mark: "icons/inbox" },
];

/** `/` 单子的技能：/research 读进技能 research:survey（深度调研，技能文件里不再列它）；/concept、/format 跑原来的流程 */
const SURVEY = "research:survey";
type Head = { key: string; cmd: string; name: string; skill: SkillId | null; command: ChatCommand | null };
const HEADS: Head[] = [{ key: SURVEY, cmd: "/research", name: "深度调研", skill: null, command: SURVEY }, ...SKILLS.map((s) => ({ key: s.id, cmd: s.cmd, name: s.name, skill: s.id, command: null }))];

type Menu = "/" | "@" | "#" | null;

export function Composer({
  placeholder,
  busy,
  onSend,
  defaultKbs,
  allowSkill = true,
  onTyping,
  onStop,
  project,
  onLeaveProject,
  baseRole = "pith",
  current,
  onRole,
}: {
  placeholder: string;
  busy?: boolean;
  /** 返回 false：没发出去（输入框把字放回去） */
  onSend: (a: Ask) => void | boolean | Promise<void | boolean>;
  defaultKbs?: string[];
  allowSkill?: boolean;
  onTyping?: (typing: boolean) => void;
  /** 正在回答时给一个「停」 */
  onStop?: () => void;
  /** 这段对话（或要开的新对话）属于的项目：字段里一个小标签；在项目里没有 /init */
  project?: Project | null;
  /** 新对话：去掉项目的小标签（开成没有项目的） */
  onLeaveProject?: () => void;
  /** 不点名角色时用谁（Code 类项目的新对话是「编码」，2.0.0 第 7 期） */
  baseRole?: string;
  /** 这段对话自己（@ 单子里不列它） */
  current?: string;
  /** 首页：站主自己换了 @ 的角色说一声（null：没点，用 baseRole），输入框下面的预设跟着换成它的（2.0.0 第 15 期）。
   *  发送时收起小标签、没发出去再放回来不说（不算换角色） */
  onRole?: (picked: string | null) => void;
}) {
  const qc = useQueryClient();
  const nav = useNav();
  const [text, setText] = useState("");
  const [skill, setSkill] = useState<SkillId | null>(null);
  const [command, setCommand] = useState<ChatCommand | null>(null);
  const commands = COMMANDS.filter((c) => c.id !== "init" || !project);
  // 技能文件（2.0.0 第 5 期）：自带插件的、站主的、这个项目的；选了这一回开头先读进来。和内置命令同名的不列（发出去只有一个名字，分不出是哪个）
  const skillFiles = useQuery({ queryKey: ["chatSkills", project?.uid ?? null], queryFn: () => api.chatSkills(project?.uid ?? null), enabled: allowSkill });
  const files = allowSkill ? (skillFiles.data ?? []).filter((f) => f.name !== SURVEY && !COMMANDS.some((c) => c.id === f.name)) : [];
  const fileOf = (name: string | null) => files.find((f) => f.name === name);
  // 「调查」插件关着时 chat_skills 不交回它的技能：/research 跟着不列、贴进来的也不认
  const surveyOn = !skillFiles.data || skillFiles.data.some((f) => f.name === SURVEY);
  const heads = surveyOn ? HEADS : HEADS.filter((h) => h.key !== SURVEY);
  const [role, setRole] = useState<string | null>(null);
  // @ 点名的以前的对话、调查报告（2.0.0 第 11 期）；atFrom：@ 单子开着时，从字段的第几个字起是筛的字
  const [refs, setRefs] = useState<ChatRef[]>([]);
  const [atFrom, setAtFrom] = useState<number | null>(null);
  const [kbs, setKbs] = useState<string[]>(defaultKbs ?? []);
  // 首页去掉、换了项目的小标签：勾的知识库跟着换成那个项目的（打了的字留着）
  const projectUid = project?.uid ?? null;
  const firstProject = useRef(projectUid);
  useEffect(() => {
    if (firstProject.current === projectUid) return;
    firstProject.current = projectUid;
    setKbs(defaultKbs ?? []);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [projectUid]);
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
  const roles = useQuery({ queryKey: ["roles"], queryFn: api.roleList });
  const chats = useQuery({ queryKey: ["chats"], queryFn: api.chatList, enabled: menu === "@" || refs.length > 0 });
  const reports = useQuery({ queryKey: ["reports"], queryFn: api.reportList, enabled: menu === "@" || refs.length > 0 });
  const query = menu === "@" && atFrom !== null ? text.slice(atFrom).trim().toLowerCase() : "";
  const roleOpts = (roles.data ?? []).filter((r) => !query || r.name.toLowerCase().includes(query));
  // 以前的：对话和调查报告（这段对话自己的那份不列）按更新时间排在一起
  const pastOpts = [
    ...(chats.data ?? []).map((s) => ({ r: refOf(s), at: s.updatedAt })),
    ...(reports.data ?? []).filter((x) => !current || x.conversation !== current).map((x) => ({ r: { kind: "research", uid: x.uid, title: x.title } as ChatRef, at: x.updatedAt })),
  ]
    .filter((x): x is { r: ChatRef; at: string } => !!x.r && x.r.uid !== current && !refs.some((y) => y.uid === x.r!.uid))
    .filter((x) => !query || x.r.title.toLowerCase().includes(query))
    .sort((a, b) => b.at.localeCompare(a.at))
    .slice(0, 30);
  useEffect(() => setActive(0), [query]);
  // 提示词（2.0.0 第 8 期）：`/` 单子里命令后面；选了填进输入框。输入框里有字时最后一行「存成提示词」
  const prompts = useQuery({ queryKey: ["prompts"], queryFn: api.promptList, enabled: allowSkill });
  const promptList = allowSkill ? (prompts.data ?? []) : [];
  const canSave = allowSkill && text.trim().length > 0;
  const kbList = useQuery({ queryKey: ["kbs"], queryFn: api.kbList });
  // 项目的暂存箱有东西：输入框上一个小标记（图形加数字），点了填上 /organize。Pith 自己动了暂存箱（撤销、种进来、
  // 这一回走了一步、后台的活做完）当下刷新（invalidate ["projectInbox"]）；外面往 inbox/ 放文件的靠这个慢一点的兜底
  const inbox = useQuery({ queryKey: ["projectInbox", project?.uid], queryFn: () => api.projectInbox(project!.uid), enabled: !!project && !project.missing, refetchInterval: 20_000 });

  useEffect(() => onTyping?.(text.length > 0 || !!skill || !!command), [text, skill, command, onTyping]);
  const pickRole = (uid: string | null) => {
    const next = uid === baseRole ? null : uid;
    setRole(next);
    onRole?.(next);
  };
  // 待填的（nav.draft）：设置 › 角色的「对话」；⌘K 里选了提示词（2.0.0 第 8 期）。拿走就清掉
  const draft = nav.draft;
  useEffect(() => {
    if (!draft) return;
    if (draft.role) pickRole(draft.role);
    if (typeof draft.text === "string") setText(draft.text);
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

  const fixed = heads.length + files.length + commands.length;
  // `/` 单子最下面一行「插件库…」：去设置 › 插件
  const libRow = fixed + promptList.length + (canSave ? 1 : 0);
  const options = menu === "/" ? libRow + 1 : menu === "@" ? roleOpts.length + pastOpts.length : menu === "#" ? (kbList.data?.length ?? 0) : 0;
  const pick = (i: number) => {
    if (menu === "/" && i === libRow) {
      setMenu(null);
      openPlugins(nav);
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
    } else if (menu === "/" && i >= heads.length + files.length) {
      setCommand(commands[i - heads.length - files.length].id);
      setSkill(null);
    } else if (menu === "/" && i >= heads.length) {
      setCommand(files[i - heads.length].name);
      setSkill(null);
    } else if (menu === "/") {
      setSkill(heads[i].skill);
      setCommand(heads[i].command);
    }
    else if (menu === "@") {
      // 筛的字不留在字段里
      if (atFrom !== null) setText((t) => t.slice(0, atFrom));
      if (i < roleOpts.length) pickRole(roleOpts[i].uid);
      else {
        const r = pastOpts[i - roleOpts.length]?.r;
        if (r) setRefs((x) => [...x, r]);
      }
    }
    else if (menu === "#" && kbList.data) {
      const uid = kbList.data[i].uid;
      setKbs((k) => (k.includes(uid) ? k.filter((x) => x !== uid) : [...k, uid]));
      ref.current?.focus(); // 知识库能勾几个，单子不收；光标回字段，接着打字、按 Esc 都行
      return;
    }
    setMenu(null);
    ref.current?.focus();
  };

  const send = () => {
    let t = text.trim();
    if (busy || (!t && !skill && !command)) return;
    const was = { text, skill, role, command, refs };
    // 贴进来的「/research 问题」：当成选了 /research
    let cmd = command;
    const typed = !skill && !command && allowSkill && surveyOn ? /^\/research(\s+|$)/.exec(t) : null;
    if (typed) {
      cmd = SURVEY;
      t = t.slice(typed[0].length).trim();
    }
    setMenu(null);
    setText("");
    setSkill(null);
    setRole(null);
    setCommand(null);
    setRefs([]);
    const fallback = skill ? SKILLS.find((s) => s.id === skill)!.name : (HEADS.find((h) => h.command === cmd)?.name ?? COMMANDS.find((c) => c.id === cmd)?.text ?? fileOf(cmd)?.title ?? "");
    void Promise.resolve(onSend({ text: t || fallback, role: role ?? baseRole, kbs, skill, command: cmd, refs })).then((ok) => {
      if (ok === false) {
        setRefs(was.refs);
        setText(was.text);
        setSkill(was.skill);
        setRole(was.role);
        setCommand(was.command);
      }
    });
  };

  const onKey = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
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
    // 输入法选字的回车：WebKit 先结束组字再发 keydown（isComposing 已经是 false），只能看 keyCode 229
    if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing && e.nativeEvent.keyCode !== 229) {
      e.preventDefault();
      send();
    } else if (e.key === "Backspace" && text === "") {
      if (skill) setSkill(null);
      else if (command) setCommand(null);
      else if (role) pickRole(null);
      else if (refs.length) setRefs((x) => x.slice(0, -1));
    }
  };

  const onChange = (v: string) => {
    // 第一个字打 / @ #：弹出单子，不留在字段里
    if (text === "" && (v === "/" || v === "@" || v === "#") && (v !== "/" || allowSkill)) {
      setMenu(v as Menu);
      setActive(0);
      setAtFrom(0);
      return;
    }
    // `/`、`#` 的单子不按字筛：开着单子接着打字就是不选了，收起（不然回车勾的是单子里那一行，发不出去）
    if (menu === "/" || menu === "#") setMenu(null);
    setText(v);
  };

  const open = (m: Menu) => {
    setMenu(menu === m ? null : m);
    setActive(0);
    setAtFrom(text.length);
    // WKWebView 里点按钮不给焦点：光标放回输入框，方向键、回车、接着打字都从这里走
    ref.current?.focus();
  };
  const roleObj = roles.data?.find((r) => r.uid === role);
  const show = menu ?? shown;
  const ready = !busy && (text.trim().length > 0 || !!skill || !!command);

  return (
    <div className="pith-composer" ref={wrap}>
      <div className="pith-composer-field" onClick={() => ref.current?.focus()}>
        {busy ? (
          <span className="pith-thinking">
            <Agent id="think" className="pith-agent" />
            <span className="pith-shimmer">在想……</span>
          </span>
        ) : (
          <>
            {project && (
              <span className={`pith-chip is-project ${project.missing ? "is-missing" : ""}`} title={project.root}>
                {project.name}
                {onLeaveProject && (
                  <button className="chip-x" onClick={onLeaveProject} aria-label="去掉">
                    <X size={11} strokeWidth={2} />
                  </button>
                )}
              </span>
            )}
            {command && (
              <span className="pith-chip is-skill">
                {(HEADS.find((h) => h.command === command) ?? COMMANDS.find((c) => c.id === command))?.cmd ?? `/${command}`}
                <button className="chip-x" onClick={() => setCommand(null)} aria-label="去掉">
                  <X size={11} strokeWidth={2} />
                </button>
              </span>
            )}
            {skill && (
              <span className="pith-chip is-skill">
                {SKILLS.find((s) => s.id === skill)?.cmd}
                <button className="chip-x" onClick={() => setSkill(null)} aria-label="去掉">
                  <X size={11} strokeWidth={2} />
                </button>
              </span>
            )}
            {roleObj && (
              <span className="pith-chip is-role">
                @{roleObj.name}
                <button className="chip-x" onClick={() => pickRole(null)} aria-label="去掉">
                  <X size={11} strokeWidth={2} />
                </button>
              </span>
            )}
            {refs.map((r) => (
              <span key={r.uid} className={`pith-chip is-ref ${refAlive(r, chats.data, reports.data) ? "" : "is-missing"}`} title={r.title}>
                <RefMark kind={r.kind} />
                <span className="ref-t">{r.title}</span>
                <button className="chip-x" onClick={() => setRefs((x) => x.filter((y) => y.uid !== r.uid))} aria-label="去掉">
                  <X size={11} strokeWidth={2} />
                </button>
              </span>
            ))}
            {kbList.data
              ?.filter((k) => kbs.includes(k.uid))
              .map((k) => (
                <span key={k.uid} className="pith-chip">
                  # {k.name}
                  <button className="chip-x" onClick={() => setKbs((x) => x.filter((u) => u !== k.uid))} aria-label="去掉">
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
          {project && (inbox.data ?? 0) > 0 && (
            <button
              className={`pith-ink comp-inbox ${command === "organize" ? "is-open" : ""}`}
              onClick={() => {
                setCommand("organize");
                setSkill(null);
                ref.current?.focus();
              }}
              aria-label="/organize"
              title="/organize"
            >
              <Mark path="icons/inbox" />
              <span className="num">{inbox.data}</span>
            </button>
          )}
          {allowSkill && (
            <button className={`pith-ink ${menu === "/" ? "is-open" : ""}`} onClick={() => open("/")} aria-label="技能">
              /
            </button>
          )}
          <button className={`pith-ink ${menu === "@" ? "is-open" : ""}`} onClick={() => open("@")} aria-label="角色">
            @
          </button>
          <button className={`pith-ink ${menu === "#" ? "is-open" : ""}`} onClick={() => open("#")} aria-label="知识库">
            #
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
                <p>技能</p>
                {heads.map((s, i) => (
                  <button key={s.key} className={i === active ? "is-active" : ""} onMouseEnter={() => setActive(i)} onClick={() => pick(i)}>
                    <Mark path={s.key === SURVEY ? "plugins/research" : s.key === "concept" ? "symbols/bulb" : "symbols/ruler"} style={{ width: 18, height: 18 }} />
                    <span className="k">{s.cmd}</span>
                    {s.name}
                  </button>
                ))}
                {files.map((f, j) => {
                  const i = heads.length + j;
                  return (
                    <button key={f.name} className={i === active ? "is-active" : ""} onMouseEnter={() => setActive(i)} onClick={() => pick(i)}>
                      <Mark path={skillMark(f)} style={{ width: 18, height: 18 }} />
                      <span className="k is-file">/{f.name}</span>
                      {f.title && f.title !== f.name && <span className="t">{f.title}</span>}
                    </button>
                  );
                })}
                {commands.length > 0 && <p>命令</p>}
                {commands.map((c, j) => {
                  const i = heads.length + files.length + j;
                  return (
                    <button key={c.id} className={i === active ? "is-active" : ""} onMouseEnter={() => setActive(i)} onClick={() => pick(i)}>
                      <Mark path={c.mark} style={{ width: 18, height: 18 }} />
                      <span className="k">{c.cmd}</span>
                      {c.name}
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
                  插件库…
                </button>
              </>
            )}
            {show === "@" && (
              <>
                {roleOpts.length > 0 && <p>角色</p>}
                {roleOpts.map((r, i) => (
                  <button key={r.uid} className={i === active ? "is-active" : ""} onMouseEnter={() => setActive(i)} onClick={() => pick(i)}>
                    <Avatar role={r} tone={roleTone(roles.data?.indexOf(r) ?? i)} />
                    {r.name}
                  </button>
                ))}
                {pastOpts.length > 0 && <p>以前的</p>}
                {pastOpts.map(({ r, at }, j) => {
                  const i = roleOpts.length + j;
                  return (
                    <button key={r.uid} className={`comp-past ${i === active ? "is-active" : ""}`} onMouseEnter={() => setActive(i)} onClick={() => pick(i)} title={r.title}>
                      <span className="k">
                        <RefMark kind={r.kind} />
                      </span>
                      <span className="t">{r.title}</span>
                      <span className="r num">{at.slice(5, 10).replace("-", "/")}</span>
                    </button>
                  );
                })}
              </>
            )}
            {show === "#" && (
              <>
                <p>知识库</p>
                {kbList.data?.length === 0 && <p className="empty-note">没有</p>}
                {kbList.data?.map((k, i) => (
                  <button key={k.uid} className={`${kbs.includes(k.uid) ? "is-on" : ""} ${i === active ? "is-active" : ""}`} onMouseEnter={() => setActive(i)} onClick={() => pick(i)}>
                    <span className="ck" />
                    {k.name}
                    <span className="r num">{k.count}</span>
                  </button>
                ))}
              </>
            )}
          </div>,
          document.body,
        )}
    </div>
  );
}
