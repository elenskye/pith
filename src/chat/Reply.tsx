// 一条消息：你说的；Pith（或点名的角色）的——一行状态行（每一步一个 Agent 图标，子代理的步骤收在派它的那一格下面）、
// 正文（轻量的 Markdown：段落、列表、加粗、小标题；[n] 是编号，点开在右边展开页边注：那一段原文、段落号和页码、对照译文，
// 一步到知识库里那一段、文献库里那本书；网页是那一块、网站和日子，能打开网页、存进知识库）、问过的 ASK 卡（一行淡字，点开看全部；
// 2.0.0 以前的问题卡照旧画，点选项就当你这样回答）、提议写的项目技能（「存」才写进项目）、
// 交付卡（「存进……」把它种进知识库，种子落到顶栏的知识库图标）、交接单的卡（交出去：编号、文件夹；接回来：报告在哪个库、
// 交回的文件各一个「种进来」），和这一回怎么结束的（停了、月上限、拒答……）。
// 正在回答的那一回（LiveReply）：状态行一格格长出来，正文一边写一边出来。
import { Fragment, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api, type ChatAsk, type ChatAsked, type ChatBoardItem, type ChatBody, type ChatCite, type ChatLive, type ChatMessage, type ChatSkillCard, type ChatStep, type ChatTask, type ChatUndo, type Role } from "@/shared/ipc";
import { tilde } from "@/settings/ProjectSettings";
import { Agent, Stage } from "@/shared/marks";
import { useNav, roleTone } from "@/app/nav";
import { money } from "@/research/labels";
import { paragraphsOf, segments, type Seg } from "@/chat/markdown";
import { useRead } from "@/reader/useRead";

/** 一行里的 **加粗**、*斜体*、`代码`、[n] 编号、[文字](网址)（网址在系统浏览器里打开） */
function Inline({ text, open, onRef }: { text: string; open: number | null; onRef: (n: number, at?: HTMLElement) => void }) {
  const nav = useNav();
  const parts = text.split(/(`[^`]+`|\[\d+\]|\*\*[^*]+\*\*|\[[^\]]+\]\(https?:\/\/[^\s)]+\)|(?<![*\w])\*[^*\s][^*]*\*(?![*\w]))/g);
  return (
    <>
      {parts.map((p, i) => {
        const link = /^\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)$/.exec(p);
        if (link)
          return (
            <a key={i} className="pith-inline-link" href={link[2]} onClick={(e) => (e.preventDefault(), void api.openUrl(link[2]).catch((err) => nav.say(String(err))))}>
              {link[1]}
            </a>
          );
        const code = /^`([^`]+)`$/.exec(p);
        if (code) return <code key={i} className="pith-code">{code[1]}</code>;
        const em = /^\*([^*]+)\*$/.exec(p);
        if (em) return <em key={i}>{em[1]}</em>;
        const ref = /^\[(\d+)\]$/.exec(p);
        if (ref) {
          const n = Number(ref[1]);
          return (
            <b key={i} className={`pith-ref ${open === n ? "is-on" : ""}`} onClick={(e) => onRef(n, e.currentTarget)} role="button" aria-label={`引用 ${n}`}>
              {n}
            </b>
          );
        }
        const bold = /^\*\*([^*]+)\*\*$/.exec(p);
        if (bold) return <strong key={i}>{bold[1]}</strong>;
        return <Fragment key={i}>{p}</Fragment>;
      })}
    </>
  );
}

/** 一段：小标题、列表、段落按原来的顺序排 */
function Block({ text, open, onRef, className, style }: { text: string; open: number | null; onRef: (n: number, at?: HTMLElement) => void; className: string; style?: React.CSSProperties }) {
  const segs = segments(text);
  // 首字下沉只给第一截
  const cls = (key: number) => (key === 0 ? className : className.replace(/\bcap\b/, ""));
  const one = (seg: Seg, key: number) => {
    const className = cls(key);
    if (seg.kind === "rule") return <hr key={key} className="pith-rule" style={style} />;
    if (seg.kind === "code")
      return (
        <pre key={key} className={`${className.replace(/\bcap\b/, "")} pith-pre`} style={style} data-lang={seg.lang || undefined}>
          <code>{seg.lines.join("\n")}</code>
        </pre>
      );
    // 表格（1.3.0 第 7 期）：格子里的编号照样能点；宽了横着滚
    if (seg.kind === "table")
      return (
        <div key={key} className={`${className} reply-table`} style={style}>
          <table>
            {seg.head && (
              <thead>
                <tr>
                  {seg.head.map((c, i) => (
                    <th key={i}>
                      <Inline text={c} open={open} onRef={onRef} />
                    </th>
                  ))}
                </tr>
              </thead>
            )}
            <tbody>
              {seg.rows.map((r, i) => (
                <tr key={i}>
                  {r.map((c, j) => (
                    <td key={j}>
                      <Inline text={c} open={open} onRef={onRef} />
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      );
    if (seg.kind === "head")
      return (
        <p key={key} className={`${className} pith-h ${seg.level >= 3 ? "is-sub" : ""}`} style={style}>
          <Inline text={seg.text} open={open} onRef={onRef} />
        </p>
      );
    if (seg.kind === "quote")
      return (
        <blockquote key={key} className={`${className} pith-quote`} style={style}>
          {seg.lines.map((l, i) => (
            <Fragment key={i}>
              {i > 0 && <br />}
              <Inline text={l} open={open} onRef={onRef} />
            </Fragment>
          ))}
        </blockquote>
      );
    if (seg.kind === "list") {
      const Tag = seg.ordered ? "ol" : "ul";
      return (
        <Tag key={key} className={`${className} pith-list`} style={style}>
          {seg.items.map((t, i) => (
            <li key={i}>
              <Inline text={t} open={open} onRef={onRef} />
            </li>
          ))}
        </Tag>
      );
    }
    return (
      <p key={key} className={className} style={style}>
        {seg.lines.map((l, i) => (
          <Fragment key={i}>
            {i > 0 && <br />}
            <Inline text={l} open={open} onRef={onRef} />
          </Fragment>
        ))}
      </p>
    );
  };
  if (segs.length === 1) return one(segs[0], 0);
  return <>{segs.map(one)}</>;
}

/** 页边注里的网页：存进知识库（存过了就是「知识库里」，点了去看） */
function WebSave({ cite, conv, kb }: { cite: ChatCite; conv: string; kb: string | null }) {
  const nav = useNav();
  const qc = useQueryClient();
  const ref = useRef<HTMLButtonElement>(null);
  const [busy, setBusy] = useState(false);
  const saved = useQuery({ queryKey: ["materials", null], queryFn: () => api.kbMaterials(null), select: (ms) => ms.find((m) => m.sourceKind === "web_page" && m.sourceRef === String(cite.webPage)) ?? null });
  if (saved.data)
    return (
      <button className="pith-link" onClick={() => nav.openKb(saved.data!.kb, saved.data!.uid)}>
        知识库里
      </button>
    );
  return (
    <button
      ref={ref}
      className="pith-link"
      disabled={busy}
      onClick={async () => {
        setBusy(true);
        try {
          await api.kbSaveWeb(cite.webPage!, kb, conv);
          nav.seed(ref.current);
          await qc.invalidateQueries({ queryKey: ["materials"] });
          void qc.invalidateQueries({ queryKey: ["kbs"] });
        } catch (e) {
          nav.say(String(e));
        } finally {
          setBusy(false);
        }
      }}
    >
      存进知识库
    </button>
  );
}

export function YouLine({ body, roles }: { body: ChatBody; roles: Role[] }) {
  const r = roles.find((x) => x.uid === body.role);
  return (
    <p className="you selectable">
      你：{r && r.uid !== "pith" && <b>@{r.name} </b>}
      {body.text}
    </p>
  );
}

function Who({ author, roles }: { author: string; roles: Role[] }) {
  const role = roles.find((r) => r.uid === author);
  const i = roles.findIndex((r) => r.uid === author);
  if (!role || role.uid === "pith") return null;
  return (
    <div className="who">
      <i className="av" style={{ background: `color-mix(in srgb, ${roleTone(i)} 26%, var(--color-page))` }}>
        {role.mark}
      </i>
      <b>{role.name}</b>
    </div>
  );
}

/** 状态行：主线的格子一格格排开；子代理的步骤收在派它的那一格后面，小一号。live 时最后一格在走 */
function Status({ steps, live }: { steps: ChatStep[]; live?: boolean }) {
  if (steps.length === 0) return null;
  const last = steps.length - 1;
  return (
    <p className="pith-status">
      {steps.map((s, i) => (
        <span key={i} className={`pith-status-step ${s.sub ? "is-sub" : ""} ${live && i === last ? "is-run" : "is-done"}`}>
          <Agent id={s.agent} className="pith-agent" />
          <span className={live && i === last ? "pith-shimmer" : ""}>{s.text}</span>
        </span>
      ))}
    </p>
  );
}

/** 任务板（2.0.0 第 7 期）：这一回派的「工」「审」，一行一个：圆点是状态，后面是划给它的文件 */
function Board({ items }: { items?: ChatBoardItem[] }) {
  if (!items?.length) return null;
  return (
    <ul className="board">
      {items.map((b) => (
        <li key={b.id} className={`board-item is-${b.status}`}>
          <i className="board-dot" aria-label={BOARD_STATUS[b.status]} />
          <b>{b.kind === "work" ? "工" : "审"}</b>
          <span className="board-title">{b.title}</span>
          {!!b.paths?.length && <span className="board-paths">{b.paths.join("  ")}</span>}
        </li>
      ))}
    </ul>
  );
}

const BOARD_STATUS: Record<ChatBoardItem["status"], string> = { waiting: "排着", running: "在做", done: "做完", failed: "没做成" };

const ENDING: Partial<Record<NonNullable<ChatBody["ending"]>, string>> = {
  stopped: "停了",
  budget: "月上限",
  refusal: "拒答",
  truncated: "截断",
  error: "出错",
  limit: "先停",
  looping: "先停",
};

/** 一小段 Markdown（ASK 卡的预览用；和回答同一套渲染） */
export function Markdown({ text }: { text: string }) {
  return (
    <>
      {paragraphsOf(text).map((p, i) => (
        <Block key={i} text={p} open={null} onRef={() => {}} className="pith-p" />
      ))}
    </>
  );
}

const RECOMMENDED = /\s*(（推荐）|\(Recommended\))$/;

/** 问过的 ASK 卡：一行淡字「问了你：范围 → 16–24 岁 · 口径 → …」，点开看全部 */
function AskedLine({ asked }: { asked: ChatAsked }) {
  const [open, setOpen] = useState(false);
  const rows = asked.card.questions.map((q, i) => {
    const p = asked.answer?.items?.[i];
    const said = [...(p?.picked ?? []).map((l) => l.replace(RECOMMENDED, "")), ...(p?.other ? [p.other] : [])];
    return { head: q.header || q.question, question: q.question, said: asked.answer?.skipped ? "跳过了" : asked.retired ? "没回答" : said.length ? said.join("、") : "—", note: p?.note ?? "" };
  });
  if (!asked.answer && !asked.retired) return null;
  return (
    <div className={`asked-line ${open ? "is-open" : ""}`}>
      <button className="asked-sum" onClick={() => setOpen((o) => !o)}>
        <Agent id="ask" className="pith-agent" once />
        <span>
          问了你：{asked.answer?.skipped || asked.retired ? `${rows.map((r) => r.head).join("、")} → ${rows[0]?.said}` : rows.map((r) => `${r.head} → ${r.said}`).join(" · ")}
        </span>
      </button>
      {open && (
        <dl className="asked-all">
          {rows.map((r, i) => (
            <Fragment key={i}>
              <dt>{r.question}</dt>
              <dd>
                {r.said}
                {r.note && <span className="asked-note">{r.note}</span>}
              </dd>
            </Fragment>
          ))}
        </dl>
      )}
    </div>
  );
}

/** 提议写的项目技能：名字、一句话、全文；「存」才写进项目 */
function SkillCard({ skill, conv, position }: { skill: ChatSkillCard; conv: string; position: number }) {
  const nav = useNav();
  const qc = useQueryClient();
  const [open, setOpen] = useState(false);
  const [saving, setSaving] = useState(false);
  const save = async () => {
    setSaving(true);
    try {
      const chat = await api.chatSkillSave(conv, position);
      qc.setQueryData(["chat", conv], chat);
      void qc.invalidateQueries({ queryKey: ["chatSkills"] });
    } catch (e) {
      nav.say(String(e));
    } finally {
      setSaving(false);
    }
  };
  return (
    <article className={`skill-card ${skill.saved ? "is-saved" : ""}`}>
      <div className="skill-head">
        <b className="skill-name num">/{skill.name}</b>
        <span className="skill-path num">{skill.saved ?? skill.path}</span>
        {skill.replaces && !skill.saved && <span className="skill-tag">换掉</span>}
      </div>
      <p className="skill-desc">{skill.description}</p>
      {open && (
        <div className="skill-body">
          <Markdown text={skill.body} />
        </div>
      )}
      <div className="skill-acts">
        <button className="pith-link" onClick={() => setOpen((o) => !o)}>
          {open ? "收起" : "全文"}
        </button>
        {skill.saved ? (
          <span className="skill-ok">
            <Agent id="save" className="pith-agent" once />
            存了
          </span>
        ) : (
          <button className="pith-link act" onClick={() => void save()} disabled={saving}>
            存 →
          </button>
        )}
      </div>
    </article>
  );
}

/** 这一回改的文件，和「撤销」（2.0.0 第 6 期）。后来又改过的先列出来，再点一次才照样撤销 */
function UndoRow({ undo, conv, position }: { undo: ChatUndo; conv: string; position: number }) {
  const nav = useNav();
  const qc = useQueryClient();
  const [changed, setChanged] = useState<string[] | null>(null);
  const [working, setWorking] = useState(false);
  const go = async (force: boolean) => {
    setWorking(true);
    try {
      const r = await api.projectUndo(conv, position, force);
      if (r.done) {
        setChanged(null);
        void qc.invalidateQueries({ queryKey: ["chat", conv] });
      } else setChanged(r.changed);
    } catch (e) {
      nav.say(String(e));
    } finally {
      setWorking(false);
    }
  };
  const mark = { create: "+", modify: "~", delete: "−" } as const;
  return (
    <div className={`undo-row ${undo.undone ? "is-undone" : ""}`}>
      <span className="undo-files num">
        {undo.files.slice(0, 6).map((f) => (
          <span key={f.path} className={`undo-file is-${f.kind}`}>
            {mark[f.kind]} {f.path}
          </span>
        ))}
        {undo.files.length > 6 && <span className="undo-file">… {undo.files.length}</span>}
      </span>
      {undo.undone ? (
        <span className="undo-done">已撤销</span>
      ) : changed ? (
        <span className="undo-ask">
          <span className="num">{changed.slice(0, 4).join("、")}{changed.length > 4 ? ` … ${changed.length}` : ""} 后来改过</span>
          <button className="pith-link act" onClick={() => void go(true)} disabled={working}>
            照样撤销
          </button>
          <button className="pith-link" onClick={() => setChanged(null)} disabled={working}>
            不撤销
          </button>
        </span>
      ) : (
        <button className="pith-link" onClick={() => void go(false)} disabled={working}>
          撤销
        </button>
      )}
    </div>
  );
}

function AskCard({ ask, onAnswer, answered }: { ask: ChatAsk; onAnswer?: (text: string) => void; answered: boolean }) {
  if (typeof ask === "string") return <p className="ask-back">{ask}</p>;
  return (
    <div className={`ask-card ${answered ? "is-answered" : ""}`}>
      <Agent id="ask" className="pith-agent" once />
      <div>
        <p className="ask-q">{ask.question}</p>
        {ask.options.length > 0 && (
          <div className="ask-opts">
            {ask.options.map((o) => (
              <button key={o} className="ask-opt" disabled={answered || !onAnswer} onClick={() => onAnswer?.(o)}>
                {o}
              </button>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}

/** 交接单的卡：交出去（复制路径、在访达里显示）；接回来（报告去看，交回的文件种进来） */
function TaskCard({ task }: { task: ChatTask }) {
  const nav = useNav();
  const qc = useQueryClient();
  const [planted, setPlanted] = useState<Record<string, string>>({});
  const reveal = (path: string) => void api.projectReveal(task.project, path).catch((e) => nav.say(String(e)));
  const plant = async (o: { name: string; path: string }, at: HTMLElement) => {
    try {
      const [got] = await api.kbPlantFiles(task.report?.kbUid ?? null, [o.path]);
      if (!got?.material) throw got?.error ?? "没种进去";
      setPlanted((p) => ({ ...p, [o.path]: got.material!.uid }));
      nav.seed(at);
      void qc.invalidateQueries({ queryKey: ["materials"] });
    } catch (e) {
      nav.say(String(e));
    }
  };
  const no = String(task.number).padStart(3, "0");
  return (
    <article className="task-card">
      <span className="task-no num">{no}</span>
      <div className="task-body">
        <b>{task.title}</b>
        <span className="task-path num selectable">{tilde(task.path)}</span>
        {task.kind === "handoff" ? (
          <span className="task-acts">
            <button className="pith-link" onClick={() => void navigator.clipboard.writeText(task.path).then(() => nav.say("路径复制好了"))}>
              复制路径
            </button>
            <button className="pith-link" onClick={() => reveal(task.path)}>
              在访达里显示
            </button>
          </span>
        ) : (
          <>
            {task.report && (
              <span className="task-acts">
                <span>REPORT.md · {task.report.kb}</span>
                {task.report.material && (
                  <button className="pith-link" onClick={() => nav.openKb(task.report!.kbUid, task.report!.material)}>
                    去看
                  </button>
                )}
              </span>
            )}
            {(task.outputs ?? []).map((o) => (
              <span key={o.path} className="task-out">
                <button className="pith-link num" onClick={() => reveal(o.path)}>
                  {o.name.split("/").pop()}
                </button>
                {planted[o.path] ? (
                  <button className="pith-link" onClick={() => nav.openKb(task.report?.kbUid ?? null, planted[o.path])}>
                    知识库里
                  </button>
                ) : (
                  <button className="pith-link act" onClick={(e) => void plant(o, e.currentTarget)}>
                    种进来
                  </button>
                )}
              </span>
            ))}
          </>
        )}
      </div>
    </article>
  );
}

export function Reply({ msg, conv, roles, fresh, first, last, onAnswer }: { msg: ChatMessage; conv: string; roles: Role[]; fresh: boolean; first: boolean; last: boolean; onAnswer?: (text: string) => void }) {
  const nav = useNav();
  const { read, readFile } = useRead();
  const qc = useQueryClient();
  const b = msg.body;
  const [open, setOpen] = useState<number | null>(null);
  const deliverRef = useRef<HTMLButtonElement>(null);
  const role = roles.find((r) => r.uid === msg.author);
  const sourceRef = `${conv}#${msg.position}`;
  const saved = useQuery({ queryKey: ["materials", null], queryFn: () => api.kbMaterials(null), select: (ms) => ms.find((m) => m.sourceKind === "conversation" && m.sourceRef === sourceRef) ?? null });
  const [saving, setSaving] = useState(false);
  // 页边注对齐点的那个编号所在的行（以前总在这一截的顶上：长的一截、表格里点下面的编号，页边注在屏幕外面）
  // 同一个编号在几段里都有时，只在点的那一段旁边出（以前每一段都出一份）
  const [noteAt, setNoteAt] = useState<{ block: number; top: number } | null>(null);
  const onRefIn = (i: number) => (n: number, at?: HTMLElement) => {
    setOpen((o) => (o === n ? null : n));
    const block = at?.closest(".pith-block");
    setNoteAt(at && block ? { block: i, top: Math.max(0, Math.round(at.getBoundingClientRect().top - block.getBoundingClientRect().top - 6)) } : null);
  };

  const save = async () => {
    const d = b.delivery;
    if (!d || saving) return;
    setSaving(true);
    try {
      const kind = (["answer", "note", "concept", "excerpt"].includes(d.kind) ? d.kind : "answer") as "answer";
      await api.kbMaterialAdd({ kb: d.kb?.uid ?? "", kind, title: d.title, sub: role ? role.name : "Pith", body: d.body?.trim() ? d.body : (b.paragraphs ?? []).join("\n\n"), sourceKind: "conversation", sourceRef, conversation: conv });
      nav.seed(deliverRef.current);
      await qc.invalidateQueries({ queryKey: ["materials"] });
    } catch (e) {
      nav.say(String(e));
    } finally {
      setSaving(false);
    }
  };

  const kbName = saved.data ? undefined : b.delivery?.kb?.name;
  const cite = (c: ChatCite) => (
    <span key={c.n} className="side-note pith-sidenote" style={noteAt ? { top: noteAt.top } : undefined}>
      <span className="pith-sidenote-head">
        <i>{c.n}</i>
        {c.kind}
      </span>
      <b>{c.src}</b>
      {c.loc && <span className="loc num">{c.loc}</span>}
      <q className="selectable">{c.text}</q>
      {!!c.images?.length && (
        <span className="side-note-figs">
          {c.images.map((im) => (
            <figure key={im.id}>
              <img src={api.pictureUrl(im)} alt={im.caption} loading="lazy" />
              {im.caption && <figcaption>{im.caption}</figcaption>}
            </figure>
          ))}
        </span>
      )}
      {c.translation && (
        <span className="side-note-zh">
          {c.translationLoc && <span className="loc num">对照 · {c.translationLoc}</span>}
          <q className="selectable">{c.translation}</q>
        </span>
      )}
      <span className="pith-sidenote-go">
        {c.material ? (
          <button className="pith-link" onClick={() => nav.openKb(c.kb ?? null, c.material, c.passage ?? null)}>
            知识库里
          </button>
        ) : (
          typeof c.webPage === "number" && <WebSave cite={c} conv={conv} kb={b.delivery?.kb?.uid ?? null} />
        )}
        {c.url && (
          <button className="pith-link" onClick={() => void api.openUrl(c.url!).catch((e) => nav.say(String(e)))}>
            打开网页
          </button>
        )}
        {typeof c.attachment === "number" && (
          <button className="pith-link" onClick={() => read(c.attachment!, c.pdfPage ?? undefined, c.passage ?? undefined)}>
            阅读
          </button>
        )}
        {typeof c.file === "number" && typeof c.attachment !== "number" && (
          <button className="pith-link" onClick={() => readFile(c.file!, c.pdfPage ?? undefined, c.passage ?? undefined)}>
            阅读
          </button>
        )}
        {c.openFile && c.material && (
          <button className="pith-link" onClick={() => void api.kbOpenFile(c.material!).catch((e) => nav.say(String(e)))}>
            打开原文件
          </button>
        )}
        {typeof c.item === "number" && (
          <button className="pith-link" onClick={() => nav.openItem(c.item!)}>
            文献库
          </button>
        )}
      </span>
    </span>
  );
  const ending = b.ending && ENDING[b.ending];
  return (
    <div className="msg">
      <Who author={msg.author} roles={roles} />
      <Status steps={b.steps ?? []} />
      <Board items={b.board} />
      {(b.paragraphs ?? []).map((p, i) => (
        <div key={i} className="pith-block">
          <Block text={p} open={open} onRef={onRefIn(i)} className={`pith-p selectable ${fresh ? "unfold" : ""} ${first && i === 0 ? "cap" : ""}`} style={fresh ? { animationDelay: `${i * 0.18}s` } : undefined} />
          {b.cites?.filter((c) => open === c.n && p.includes(`[${c.n}]`) && (noteAt ? noteAt.block === i : (b.paragraphs ?? []).findIndex((x) => x.includes(`[${c.n}]`)) === i)).map(cite)}
        </div>
      ))}
      {b.ask && <AskCard ask={b.ask} onAnswer={onAnswer} answered={!last} />}
      {(b.asks ?? []).map((a) => (
        <AskedLine key={a.callId} asked={a} />
      ))}
      {(ending || b.note) && (
        <p className={`reply-note ${b.ending === "done" || b.ending === "asked" ? "" : `is-${b.ending}`}`}>
          {ending && <b>{ending}</b>}
          {b.note}
        </p>
      )}
      {b.mock && <span className="mock-note">模拟</span>}
      {b.delivery?.kind === "page" && b.delivery.url && (
        <article className="pith-deliver is-page">
          <div>
            <b className="pith-deliver-title">{b.delivery.title}</b>
            <p className="pith-deliver-desc">{b.delivery.desc}</p>
            <p className="pith-deliver-meta num">{b.delivery.url}</p>
          </div>
          <button className="pith-link act" onClick={() => void api.previewOpen(b.delivery!.url!).catch((e) => nav.say(String(e)))}>
            预览 →
          </button>
        </article>
      )}
      {b.delivery && b.delivery.kind !== "page" && (
        <article className={`pith-deliver ${saved.data ? "is-saved" : ""}`}>
          <span className="deliver-grow">
            <Stage stage={0} className="g1" />
            <Stage stage={1} className="g2" />
          </span>
          <div>
            <b className="pith-deliver-title" style={{ fontWeight: saved.data ? 520 : 300 }}>
              {b.delivery.title}
            </b>
            <p className="pith-deliver-desc">{b.delivery.desc}</p>
            <p className="pith-deliver-meta">{b.delivery.meta}</p>
          </div>
          {saved.data ? (
            <span className="pith-deliver-ok">
              <Agent id="save" className="pith-agent" once />
              <span>
                已种下
                <br />
                <button className="pith-link" onClick={() => nav.openKb(saved.data!.kb, saved.data!.uid)}>
                  去看
                </button>
              </span>
            </span>
          ) : (
            <button ref={deliverRef} className="pith-link act" onClick={save} disabled={saving}>
              {kbName ? `存进「${kbName}」` : "存进知识库"} →
            </button>
          )}
        </article>
      )}
      {b.task && <TaskCard task={b.task} />}
      {b.skill && <SkillCard skill={b.skill} conv={conv} position={msg.position} />}
      {b.undo && b.undo.files.length > 0 && <UndoRow undo={b.undo} conv={conv} position={msg.position} />}
      {b.model && (
        <p className="reply-meta">
          {b.model}
          {typeof b.costUsd === "number" && b.costUsd > 0 && <span className="num"> · {money(b.costUsd)}</span>}
        </p>
      )}
    </div>
  );
}

/** 正在回答的那一回 */
export function LiveReply({ live, roles, onStop }: { live: ChatLive; roles: Role[]; onStop: () => void }) {
  const steps: ChatStep[] = live.steps.length ? live.steps : [{ agent: "think", text: "在想" }];
  const paragraphs = paragraphsOf(live.text);
  const writing = paragraphs.length > 0;
  const shown: ChatStep[] = writing ? [...steps, { agent: "write", text: "在写" }] : steps;
  return (
    <div className="msg is-live">
      <Who author={live.author} roles={roles} />
      <Status steps={shown} live />
      <Board items={live.board} />
      {paragraphs.map((p, i) => (
        <div key={i} className="pith-block">
          <Block text={p} open={null} onRef={() => {}} className={`pith-p selectable ${i === paragraphs.length - 1 ? "is-writing" : ""}`} />
        </div>
      ))}
      <button className="pith-link live-stop" onClick={onStop}>
        停
      </button>
    </div>
  );
}
