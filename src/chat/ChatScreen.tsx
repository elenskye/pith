// 对话屏：首页（叶子），或者一段对话。对话里点名的技能（事实调查、概念研究、排版）跑的还是原来那套流程，
// 那一页放进对话里；以前的调查、研究没有对话，照样能打开，接着问时再建一段对话连上它。
import { Fragment, useCallback, useEffect, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { LoaderCircle } from "lucide-react";
import { api, type AskAnswer, type AskCard, type ChangeAnswer, type Chat, type ChatLive, type Role, type SkillId, type ResearchPlanPreview } from "@/shared/ipc";
import { useUi } from "@/shared/ui";
import { Stage } from "@/shared/marks";
import { useNav, skillName, dateOf, when } from "@/app/nav";
import { Home } from "@/chat/Home";
import { Composer, type Ask } from "@/chat/Composer";
import { BackgroundBar } from "@/chat/Background";
import { AskPanel } from "@/chat/AskPanel";
import { ChangePanel } from "@/chat/ChangePanel";
import { CompactMark, LiveReply, Reply, YouLine } from "@/chat/Reply";
import { BgTaskCard } from "@/chat/cards/BgTaskCard";
import { SidePanel } from "@/chat/SidePanel";
import { UsageLine } from "@/chat/Usage";
import { homePick, presetShown } from "@/chat/preset";
import { RunScreen as ResearchRun } from "@/research/RunScreen";
import { PlanSend } from "@/research/Confirm";
import { ConceptPage, type ConceptAt } from "@/concept/ConceptPage";
import { ConceptSidebar } from "@/concept/ConceptSidebar";
import { FormatPage, type FormatAt } from "@/format/FormatPage";
import { FormatSidebar } from "@/format/FormatSidebar";

export function ChatScreen() {
  const nav = useNav();
  const t = nav.chat;
  // 首页和「在这个项目里开新对话」是同一个（同一个 key）：去掉项目的小标签不重来，打了的字还在
  if (!t || t.kind === "project") return <Home key="home" project={t?.project} />;
  if (t.kind === "ref") return <RefThread key={`${t.skill}-${t.ref}`} skill={t.skill} refUid={t.ref} title={t.title} />;
  if (t.kind === "book") return <BookThread key={t.text} text={t.text} title={t.title} />;
  return <ConvThread key={t.uid} uid={t.uid} />;
}

/** 接着问：点名了技能就开一段新对话，否则在这段里问（回答在后台跑，ConvThread 轮询 chatLive）。
 *  uid 是 null（一本书的页面，还没有对话）：拿这一句开一段新对话（1.3.5 审查：以前先拿书名开一段、书名被当成问题回答，
 *  这一句再发时被「上一句还在回答」拒掉、字也没了）。返回是否发出去了（没发出去输入框留着字） */
/** main：这段对话的主角色（对话开始以后不换，2.0.0 第 15 期）；@ 点的是它就等于没点 */
function useFollowUp(uid: (() => Promise<string>) | null, startRole = "pith", project: string | null = null, main = "pith") {
  const nav = useNav();
  const qc = useQueryClient();
  const [busy, setBusy] = useState(false);
  const send = async (a: Ask) => {
    setBusy(true);
    try {
      if (a.skill || !uid) {
        const chat = await api.chatStart(a.text, a.skill || a.role !== main ? a.role : startRole, a.kbs, a.skill, project, a.command, a.refs);
        qc.setQueryData(["chat", chat.uid], chat);
        nav.openChat({ kind: "chat", uid: chat.uid });
      } else {
        const id = await uid();
        qc.removeQueries({ queryKey: ["chatLive", id] });
        const chat = await api.chatSend(id, a.text, a.role === main ? null : a.role, a.kbs, a.command, a.refs);
        qc.setQueryData(["chat", chat.uid], chat);
        if (nav.chat?.kind !== "chat" || nav.chat.uid !== chat.uid) nav.openChat({ kind: "chat", uid: chat.uid });
      }
      void qc.invalidateQueries({ queryKey: ["chats"] });
      return true;
    } catch (e) {
      nav.say(String(e));
      return false;
    } finally {
      setBusy(false);
    }
  };
  return { busy, send };
}

/** 正在回答：每 0.2 秒问一次到哪了；答完（chatLive 是 null）刷新这段对话、用量、知识库、后台的活和用到的资料 */
function useLive(uid: string, running: boolean) {
  const qc = useQueryClient();
  const live = useQuery({ queryKey: ["chatLive", uid], queryFn: () => api.chatLive(uid), enabled: running, refetchInterval: running ? 200 : false, gcTime: 0 });
  const done = running && live.isFetched && live.data === null;
  // 这一回改了文献库、知识库（Auto、改库卡确认，2.0.0 第 14 期）：答完照 ⌘Z 一样刷新全部查询
  const changed = useRef(false);
  if (live.data?.changes?.length) changed.current = true;
  useEffect(() => {
    if (!done) return;
    if (changed.current) {
      changed.current = false;
      void qc.invalidateQueries();
      return;
    }
    void qc.invalidateQueries({ queryKey: ["chat", uid] });
    void qc.invalidateQueries({ queryKey: ["usage"] });
    void qc.invalidateQueries({ queryKey: ["chatContext", uid] });
    void qc.invalidateQueries({ queryKey: ["chats"] });
    void qc.invalidateQueries({ queryKey: ["chatTasks", uid] });
    void qc.invalidateQueries({ queryKey: ["chatSources", uid] });
    // 这一回可能起了项目（/init）、往知识库里种了东西（/takeover、/organize、存进）、收了暂存箱
    void qc.invalidateQueries({ queryKey: ["projects"] });
    void qc.invalidateQueries({ queryKey: ["kbs"] });
    void qc.invalidateQueries({ queryKey: ["materials"] });
    void qc.invalidateQueries({ queryKey: ["projectInbox"] });
  }, [done, uid, qc]);
  return running ? (live.data ?? null) : null;
}

function ConvThread({ uid }: { uid: string }) {
  const nav = useNav();
  const ui = useUi();
  const qc = useQueryClient();
  const chat = useQuery({ queryKey: ["chat", uid], queryFn: () => api.chatGet(uid) });
  const roles = useQuery({ queryKey: ["roles"], queryFn: api.roleList });
  const kbs = useQuery({ queryKey: ["kbs"], queryFn: api.kbList });
  const projects = useQuery({ queryKey: ["projects"], queryFn: api.projectList });
  const projectUid = chat.data?.project ?? null;
  const project = projects.data?.find((p) => p.uid === projectUid) ?? null;
  const { busy, send } = useFollowUp(async () => uid, "pith", projectUid, chat.data?.role ?? "pith");
  const running = !!chat.data?.running;
  const live = useLive(uid, running);
  const scroller = useRef<HTMLDivElement>(null);
  const count = chat.data?.messages.length ?? 0;
  const liveSize = live ? live.steps.length + live.text.length : 0;
  useEffect(() => {
    const el = scroller.current;
    if (!el || count <= 1) return;
    // 跟着写：离底不远时才跟（往上翻着看的时候不拽回去）
    if (el.scrollHeight - el.scrollTop - el.clientHeight < 320 || liveSize === 0) el.scrollTo({ top: el.scrollHeight, behavior: "smooth" });
  }, [count, liveSize]);
  const stop = () => void api.chatStop(uid).catch((e) => nav.say(String(e)));
  // ASK 卡：正等着的（chatLive）或者点过停、重开过还在等的（pending）；答了接着写。
  // 停在卡上点「停」：这一回收了（chatLive 空了）、对话还没刷新的那一拍照旧画着这张卡（不然输入框闪一下、卡重来、选了的清空）
  const held = useRef<AskCard | null>(null);
  if (live?.ask) held.current = live.ask;
  else if (live || !running) held.current = null;
  const card = live?.ask ?? (running ? held.current : (chat.data?.pending ?? null));
  const [answering, setAnswering] = useState(false);
  const answer = async (a: AskAnswer | ChangeAnswer) => {
    if (!card) return;
    setAnswering(true);
    try {
      if (!live?.ask) qc.removeQueries({ queryKey: ["chatLive", uid] });
      const next = await api.chatAnswer(uid, a, card.id);
      held.current = null;
      // 下一次问到哪了之前先把卡收掉（不然这 0.2 秒里还能再交一次）
      qc.setQueryData<ChatLive | null>(["chatLive", uid], (l) => (l ? { ...l, ask: null } : l));
      qc.setQueryData(["chat", uid], next);
    } catch (e) {
      nav.say(String(e));
    } finally {
      setAnswering(false);
    }
  };
  // ASK 卡比输入框高：正文底下让出卡片那么高，卡片出来时滚到底（不挡住回答）
  const [dock, setDock] = useState(0);
  const dockRef = useRef<ResizeObserver | null>(null);
  // 右侧浮出栏量位置用的整屏、收成圆点时放在输入框旁（2.0.0 第 13 期）
  const [screenEl, setScreenEl] = useState<HTMLDivElement | null>(null);
  const [dockEl, setDockEl] = useState<HTMLDivElement | null>(null);
  const watchDock = useCallback((el: HTMLDivElement | null) => {
    dockRef.current?.disconnect();
    dockRef.current = null;
    setDockEl(el);
    if (!el) return;
    dockRef.current = new ResizeObserver(() => setDock(el.offsetHeight));
    dockRef.current.observe(el);
  }, []);
  const cardKey = card ? JSON.stringify(card) : "";
  useEffect(() => {
    const el = scroller.current;
    if (!el || !cardKey) return;
    const f = requestAnimationFrame(() => el.scrollTo({ top: el.scrollHeight }));
    return () => cancelAnimationFrame(f);
  }, [cardKey, dock, running, count]);

  if (chat.error) return <p className="empty selectable">{String(chat.error)}</p>;
  const c = chat.data;
  if (!c) return null;
  const rs = roles.data ?? [];
  const role = rs.find((r) => r.uid === c.role);
  // 第一句就是标题（技能拿它当问题），不再重复
  const rest = c.messages.slice(c.messages[0]?.author === "you" ? 1 : 0);
  const relink = async (skill: SkillId, ref: string) => {
    await api.chatLink(uid, skill, ref);
    await qc.invalidateQueries({ queryKey: ["chat", uid] });
    void qc.invalidateQueries({ queryKey: ["chats"] });
  };
  const rename = async () => {
    const t = await ui.prompt({ title: "改名", initial: c.title, confirm: "改名" });
    if (!t) return;
    await api.chatRename(uid, t);
    void qc.invalidateQueries({ queryKey: ["chat", uid] });
    void qc.invalidateQueries({ queryKey: ["chats"] });
  };
  // 重答、换着看几版（2.0.0 第 10 期）
  const retry = async (position: number, text: string | null = null) => {
    try {
      qc.removeQueries({ queryKey: ["chatLive", uid] });
      qc.setQueryData(["chat", uid], await api.chatRetry(uid, position, text));
      void qc.invalidateQueries({ queryKey: ["chats"] });
    } catch (e) {
      nav.say(String(e));
    }
  };
  const variant = async (position: number) => {
    try {
      qc.setQueryData(["chat", uid], await api.chatVariant(uid, position));
      void qc.invalidateQueries({ queryKey: ["chatContext", uid] });
    } catch (e) {
      nav.say(String(e));
    }
  };
  // 输入框下面的预设（2.0.0 第 15 期）：只这段对话；null 跟回主角色（挑回主角色自己的也是 null）
  const shown = presetShown({ override: c.preset ?? null, role: role?.model, effective: c.presetEffective });
  const setPreset = async (preset: string | null) => {
    try {
      qc.setQueryData(["chat", uid], await api.chatSetPreset(uid, preset));
      void qc.invalidateQueries({ queryKey: ["chatContext", uid] });
    } catch (e) {
      nav.say(String(e));
    }
  };
  const offset = c.messages.length - rest.length;
  const locked = running || busy || answering;
  const remove = async () => {
    const ok = await ui.confirm({ title: "删掉这段对话？", message: "不能撤销", confirm: "删掉", danger: true });
    if (!ok) return;
    await api.chatDelete(uid);
    void qc.invalidateQueries({ queryKey: ["chats"] });
    nav.openChat(null);
  };

  return (
    <div className="thread-screen" ref={setScreenEl} style={{ "--dock-h": `${dock}px` } as React.CSSProperties}>
      {project && <BackgroundBar project={project.uid} />}
      <div className={`thread ${c.skill ? "is-wide" : ""}`} ref={scroller}>
        <div className="art">
          <Header
            kicker={c.skill ? skillName(c.skill) : "对话"}
            stage={c.stage}
            who={`${role?.name ?? "Picky"} · ${when(c.updatedAt)}`}
            title={c.title}
            tags={c.kbs.map((k) => kbs.data?.find((x) => x.uid === k)?.name).filter((x): x is string => !!x)}
            planted={c.createdAt}
            tended={c.updatedAt}
            actions={
              <>
                <button className="pith-link" onClick={rename}>
                  改名
                </button>
                <button className="pith-link" onClick={remove}>
                  删掉
                </button>
              </>
            }
          />
          {c.skill && (c.refUid ? <SkillSurface skill={c.skill} refUid={c.refUid} onRelink={(r) => void relink(c.skill!, r)} /> : <SkillStart chat={c} onLinked={(r) => void relink(c.skill!, r)} />)}
          {rest.map((m, i) => {
            // 重答挂在站主那句后面的回答上；中间请来说一条的角色跳过（2.0.0 第 12 期）
            // 后台的活交回的任务卡（作者是 task，第 13 期）也跳过
            let k = offset + i - 1;
            while (k >= 0 && (c.messages[k].body.guest || c.messages[k].author === "task")) k--;
            const prev = c.messages[k];
            const you = m.author !== "you" && !m.body.guest && prev?.author === "you" ? prev : null;
            const mark = c.summaries?.find((s) => s.upto === m.position);
            return (
              <Fragment key={m.position}>
                {m.author === "you" ? (
                  <YouLine body={m.body} roles={rs} onEdit={locked ? undefined : (t) => void retry(m.position, t)} />
                ) : m.author === "task" ? (
                  <BgTaskCard msg={m} conv={uid} />
                ) : (
                  <Reply msg={m} conv={uid} roles={rs} first={!c.skill && !m.body.guest && rest.slice(0, i).every((x) => x.body.guest)} retry={you ? { you, busy: locked, onRetry: (p) => void retry(p), onVariant: (p) => void variant(p) } : null} />
                )}
                {mark && <CompactMark mark={mark} />}
              </Fragment>
            );
          })}
          {running && <LiveReply live={live ?? { run: "", author: c.role, steps: [], text: "", startedAt: "" }} roles={rs} onStop={stop} />}
        </div>
      </div>
      <div className="composer-wrap" ref={watchDock}>
        {card && (card.kind === "change" ? <ChangePanel key={JSON.stringify(card)} card={card} onAnswer={(a) => void answer(a)} busy={answering} /> : <AskPanel key={JSON.stringify(card)} card={card} onAnswer={(a) => void answer(a)} busy={answering} />)}
        {/* 正等着的卡替掉输入框；停住的卡（这一回不在跑了）下面照常有输入框：直接发新消息，旧卡收掉 */}
        {(!card || !running) && <Composer placeholder="接着问……" busy={busy || running || answering} onSend={send} defaultKbs={c.kbs} onStop={running ? stop : undefined} project={project} current={uid} baseRole={c.role} />}
        <UsageLine conversation={uid} preset={{ ...shown, onPick: (id) => void setPreset(homePick(id, role?.model)), onReset: () => void setPreset(null) }} running={running} />
      </div>
      <SidePanel uid={uid} answering={running} wide={!!c.skill} screen={screenEl} dock={dockEl} />
    </div>
  );
}

/** 以前的调查、研究（还没有对话）：照样打开；接着问时建一段对话连上它 */
function RefThread({ skill, refUid, title }: { skill: SkillId; refUid: string; title: string }) {
  const { busy, send } = useFollowUp(() => api.chatOpenRef(skill, refUid, title));
  return (
    <div className="thread-screen">
      <div className="thread is-wide">
        <div className="art">
          <Header kicker={skillName(skill)} stage={1} who="以前的" title={title} tags={[]} />
          <SkillSurface skill={skill} refUid={refUid} />
        </div>
      </div>
      <div className="composer-wrap">
        <Composer placeholder="接着问……" busy={busy} onSend={send} />
      </div>
    </div>
  );
}

/** 一本书：书的首页、目录、一章；在书里跑起一次研究时建一段对话连上它 */
function BookThread({ text, title }: { text: string; title: string }) {
  const nav = useNav();
  const qc = useQueryClient();
  const { busy, send } = useFollowUp(null, "companion");
  const onRun = async (run: string) => {
    const chat = await api.chatStart(title, "companion", [], "concept");
    await api.chatLink(chat.uid, "concept", run);
    void qc.invalidateQueries({ queryKey: ["chats"] });
    nav.openChat({ kind: "chat", uid: chat.uid });
  };
  return (
    <div className="thread-screen">
      <div className="thread is-wide">
        <div className="art">
          <Header kicker="概念研究" stage={2} who="伴读" title={title} tags={[]} />
          <ConceptHost initial={{ text, unit: null, run: null, card: null }} onRun={(r) => void onRun(r)} />
        </div>
      </div>
      <div className="composer-wrap">
        <Composer placeholder="问这本书……" busy={busy} onSend={send} />
      </div>
    </div>
  );
}

function Header({ kicker, stage, who, title, tags, planted, tended, actions }: { kicker: string; stage: number; who: string; title: string; tags: string[]; planted?: string; tended?: string; actions?: React.ReactNode }) {
  return (
    <>
      <p className="kick">
        <span className="crim">{kicker}</span>
        <Stage stage={stage} />
        <span>{who}</span>
      </p>
      <h1 className={`art-title selectable w${stage}`}>{title}</h1>
      <div className="art-meta">
        <span className="tags">
          {tags.map((t) => (
            <span key={t}># {t}</span>
          ))}
          {actions}
        </span>
        {planted && (
          <p>
            种下于 {dateOf(planted)}
            <br />
            {tended && `${when(tended)}照料`}
          </p>
        )}
      </div>
    </>
  );
}

// ---------- 技能：开始（还没有那次运行）、跑着或跑完（原来那一页放进对话里） ----------

function SkillStart({ chat, onLinked }: { chat: Chat; onLinked: (ref: string) => void }) {
  const question = chat.messages[0]?.body.text ?? chat.title;
  if (chat.skill === "research") return <ResearchStart question={question} onLinked={onLinked} />;
  if (chat.skill === "concept") return <ConceptHost initial={{ text: null, unit: null, run: null, card: null }} onRun={onLinked} />;
  return <FormatHost initial={{ rulesetId: null, runId: null }} onRun={(rs, run) => onLinked(`${rs}:${run}`)} />;
}

function SkillSurface({ skill, refUid, onRelink }: { skill: SkillId; refUid: string; onRelink?: (ref: string) => void }) {
  const nav = useNav();
  if (skill === "research")
    return (
      <div className="skill-surface">
        <ResearchRun key={refUid} uid={refUid} onRoot={() => nav.openChat(null)} onOpen={(uid) => onRelink?.(uid)} onSettings={() => nav.openSettings("keys")} />
      </div>
    );
  if (skill === "concept") return <ConceptRef run={refUid} />;
  const [rulesetId, runId] = refUid.split(":");
  return <FormatHost initial={{ rulesetId, runId: runId ?? null }} />;
}

/** 事实调查：拿你问的那句当问题，先算要发什么、多少钱（不联网），你确认以后模型拆子问题 */
function ResearchStart({ question, onLinked }: { question: string; onLinked: (ref: string) => void }) {
  const nav = useNav();
  const qc = useQueryClient();
  const status = useQuery({ queryKey: ["researchStatus"], queryFn: api.researchStatus, staleTime: 0 });
  const [preview, setPreview] = useState<ResearchPlanPreview | null>(null);
  const [preparing, setPreparing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const prepare = async () => {
    setError(null);
    setPreparing(true);
    try {
      setPreview(await api.researchPlanPrepare(question));
    } catch (e) {
      setError(String(e));
    } finally {
      setPreparing(false);
    }
  };
  const s = status.data;
  const missing = s ? s.keys.filter((k) => k.needed && !k.has).map((k) => k.label) : [];
  return (
    <div className="tint-card qcard">
      {s?.mock && <p className="mt-2 text-xs text-muted-foreground">模拟</p>}
      {s && !s.mock && missing.length > 0 && (
        <p className="mt-2 text-xs">
          缺密钥 · {missing.join("、")}{" "}
          <button className="pith-link" onClick={() => nav.openSettings("keys")}>
            去填
          </button>
        </p>
      )}
      <div className="opts">
        <button className="pith-button pith-sweep" onClick={prepare} disabled={preparing || !!s?.running}>
          {preparing && <LoaderCircle size={14} className="animate-spin" />}
          开始调查 <i className="ar not-italic">→</i>
        </button>
      </div>
      {s?.running && <p className="mt-2 text-xs text-muted-foreground">另一次在跑</p>}
      {error && <p className="selectable mt-2 text-xs whitespace-pre-wrap text-destructive">{error}</p>}
      {preview && (
        <PlanSend
          preview={preview}
          onSettings={() => nav.openSettings("keys")}
          onClose={() => setPreview(null)}
          onDone={(v) => {
            setPreview(null);
            qc.setQueryData(["researchRun", v.run.uid], v);
            void qc.invalidateQueries({ queryKey: ["researchQuestions"] });
            onLinked(v.run.uid);
          }}
        />
      )}
    </div>
  );
}

/** 概念研究：书架 → 一本书 → 一章 → 研究；左边是这本书的目录（原来的侧栏）。第一次跑起来时把对话连上那次研究 */
function ConceptHost({ initial, onRun }: { initial: ConceptAt; onRun?: (run: string) => void }) {
  const nav = useNav();
  const [at, setAt] = useState<ConceptAt>(initial);
  const linked = useRef(!!initial.run);
  useEffect(() => {
    if (at.run && !linked.current && onRun) {
      linked.current = true;
      onRun(at.run);
    }
  }, [at.run, onRun]);
  // 删掉一本书：回到书架
  useEffect(() => {
    const home = () => setAt({ text: null, unit: null, run: null, card: null });
    window.addEventListener("pith:concept-home", home);
    return () => window.removeEventListener("pith:concept-home", home);
  }, []);
  return (
    <div className={`skill-surface ${at.text ? "has-nav" : ""}`}>
      {at.text && (
        <div className="skill-nav no-swipe">
          <ConceptSidebar at={at} onAt={setAt} />
        </div>
      )}
      <div className="min-w-0">
        <ConceptPage at={at} onAt={setAt} onSettings={() => nav.openSettings("keys")} />
      </div>
    </div>
  );
}

/** 以前的概念研究：先找到它是哪本书的，再打开 */
function ConceptRef({ run }: { run: string }) {
  const view = useQuery({
    queryKey: ["conceptRun", run],
    queryFn: () => api.conceptRunGet(run),
    staleTime: 0,
    refetchInterval: (x) => (x.state.data?.running || x.state.data?.run.status === "running" ? 3000 : false),
  });
  if (view.error) return <p className="selectable mt-6 text-destructive">{String(view.error)}</p>;
  if (!view.data) return null;
  return <ConceptHost initial={{ text: view.data.textUid, unit: null, run, card: null }} />;
}

/** 排版：规范清单 → 一份规范 → 一次排版；左边是规范和排过的（原来的侧栏） */
function FormatHost({ initial, onRun }: { initial: FormatAt; onRun?: (ruleset: string, run: string) => void }) {
  const nav = useNav();
  const [at, setAt] = useState<FormatAt>(initial);
  const linked = useRef(!!initial.runId);
  useEffect(() => {
    if (at.rulesetId && at.runId && !linked.current && onRun) {
      linked.current = true;
      onRun(at.rulesetId, at.runId);
    }
  }, [at, onRun]);
  return (
    <div className="skill-surface has-nav">
      <div className="skill-nav no-swipe">
        <FormatSidebar at={at} onAt={setAt} />
      </div>
      <div className="min-w-0">
        <FormatPage at={at} onAt={setAt} onSettings={() => nav.openSettings("keys")} />
      </div>
    </div>
  );
}

export type { Role };
