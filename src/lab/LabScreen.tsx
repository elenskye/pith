// 实验页：一览，或打开的一个。打开的那个在沙箱 iframe 里跑（LabFrame），这里只管外面一圈：返回、导出、文件变了换新的。
import { useEffect, useRef, useState } from "react";
import { ArrowLeft, Camera, Download, LoaderCircle, TextQuote } from "lucide-react";
import { listen } from "@tauri-apps/api/event";
import { save } from "@tauri-apps/plugin-dialog";
import { useNav } from "@/app/nav";
import { useRead } from "@/reader/useRead";
import { Menu } from "@/shared/controls";
import { composing } from "@/shared/ime";
import { api, type LabDoc, type LabInfo, type LabSnapshot } from "@/shared/ipc";
import { SaveTick } from "@/shared/SaveTick";
import { latestOnly } from "@/source/refs";
import { coalesce } from "./coalesce";
import { exportHtml } from "./document";
import { LabFrame, type LabHandle, type LabState } from "./LabFrame";
import { LabLibrary } from "./LabLibrary";
import { shoot, type Seen, type Shot } from "./shoot";
import type { Anchor } from "./shell/values";

const lastKey = "pith.lab.last";
/** 别的页点名要开的（App.tsx 的 openLab 写）：只用一次 */
const requestKey = "pith.lab.request";
type LabRequest = { lab: string; shot?: string };

function takeRequest(): LabRequest | null {
  const text = sessionStorage.getItem(requestKey);
  sessionStorage.removeItem(requestKey);
  return text === null ? null : JSON.parse(text) as LabRequest;
}

/** 编号、文件夹名、脉上的 `WonderLab/<名>` 都认 */
const asked = (labs: LabInfo[], lab: string) => labs.find((l) => l.id === lab || l.name === lab || `WonderLab/${l.name}` === lab)?.name ?? null;

/** 没过检查的，后端把这两份交成 null */
const runnable = (doc: LabDoc) => doc.spec !== null && doc.canvas !== null;

/** WonderLab 里有变动（别家 Agent 写了、访达里挪了）就跑一次 work；交回停下的办法 */
function onLabs(work: () => Promise<void>): () => void {
  const off = listen("labs-changed", () => void work());
  return () => void off.then((stop) => stop()).catch(() => {});
}

export default function LabScreen() {
  const nav = useNav();
  const say = useRef(nav.say);
  say.current = nav.say;
  const [labs, setLabs] = useState<LabInfo[]>();
  const [ready, setReady] = useState(false);
  const [name, setName] = useState<string | null>(null);
  const [recall, setRecall] = useState<string>();
  const [busy, setBusy] = useState(false);
  const refresh = useRef<() => Promise<void>>(async () => {});

  useEffect(() => {
    let gone = false;
    let settled = false;
    const load = coalesce(async () => {
      if (gone) return;
      try {
        const list = await api.labsList();
        if (gone) return;
        const has = (name: string | null) => list.some((lab) => lab.name === name);
        setLabs(list);
        const wanted = takeRequest();
        if (wanted) {
          // 点名的不在了（撤了、删了）就停在一览，别拿上次那个顶替
          const found = asked(list, wanted.lab);
          if (found === null) say.current("这个实验不在了。");
          setName(found);
          setRecall(wanted.shot);
        } else if (settled) setName((name) => has(name) ? name : null);
        else {
          const last = localStorage.getItem(lastKey);
          setName(has(last) ? last : null);
        }
        settled = true;
      } catch (error) {
        if (!gone && !settled) say.current(String(error));
      }
      if (!gone) setReady(true);
    });
    refresh.current = load;
    void load();
    const stop = onLabs(load);
    // 已经停在这一页时又被点名
    const again = () => void load();
    window.addEventListener("pith:open-lab", again);
    return () => { gone = true; stop(); window.removeEventListener("pith:open-lab", again); };
  }, []);

  useEffect(() => {
    if (!labs) return;
    if (name) localStorage.setItem(lastKey, name);
    else localStorage.removeItem(lastKey);
  }, [labs, name]);

  async function change(work: () => Promise<unknown>) {
    if (busy) return;
    setBusy(true);
    try {
      await work();
      await refresh.current();
    } catch (error) { say.current(String(error)); }
    setBusy(false);
  }

  if (!ready) return null;
  if (name) return <LabView key={name} name={name} recall={recall} recalled={() => setRecall(undefined)} back={() => setName(null)} />;
  return <LabLibrary labs={labs} busy={busy} open={setName}
    rename={(lab, to) => { if (to.trim() !== lab.name) void change(() => api.labRename(lab.name, to.trim(), lab.mark)); }}
    remove={(lab) => void change(() => api.labDelete(lab.name, lab.mark))} />;
}

function LabView({ name, recall, recalled, back }: { name: string; recall?: string; recalled: () => void; back: () => void }) {
  const nav = useNav();
  const root = useRef<HTMLElement>(null);
  const [doc, setDoc] = useState<LabDoc>();
  const [ready, setReady] = useState<string>();
  const [shots, setShots] = useState<LabSnapshot[]>();
  const [exporting, setExporting] = useState(false);
  const [noting, setNoting] = useState<Shot | null>(null);
  const [kept, setKept] = useState<string>();
  const frame = useRef<LabHandle>(null);
  const state = useRef<LabState>(null);
  /** 磁盘上最新的版本；比画着的那一份（doc）早知道一步 */
  const rev = useRef<string>(undefined);
  const refresh = useRef<() => Promise<void>>(async () => {});
  const events = useRef({ say: nav.say, back });
  events.current = { say: nav.say, back };

  useEffect(() => {
    let gone = false;
    let opened = false;
    let said = "";
    let bad = false;
    // 这一份和它的快照只从这里进来：两种变动、存完快照都叫它
    const read = coalesce(async () => {
      if (gone) return;
      try {
        const next = await api.labRead(name);
        // 没过检查的读不出快照，只显示问题
        bad = !runnable(next);
        const saved = bad ? [] : await api.labSnapshots(name);
        if (gone) return;
        setShots((shots) => JSON.stringify(shots) === JSON.stringify(saved) ? shots : saved);
        opened = true;
        said = "";
        rev.current = next.rev;
        // 没变就留着原来那份，iframe 不重建；没过检查的那份没有 iframe，总换成新的
        setDoc((doc) => doc && doc.rev === next.rev && runnable(doc) ? doc : next);
      } catch (error) {
        if (gone) return;
        const message = String(error);
        if (message !== said) events.current.say(message);
        said = message;
        if (!opened) events.current.back();
      }
    });
    refresh.current = read;
    void read();
    const stop = onLabs(read);
    // 快照笔记在别处改了、删了；没过检查的没有快照，别为它再查一遍
    const off = listen("studio-changed", () => { if (!bad) void read(); });
    return () => { gone = true; stop(); void off.then((stop) => stop()).catch(() => {}); };
  }, [name]);

  const live = doc && runnable(doc) ? doc : undefined;
  const settled = live !== undefined && ready === live.rev;
  useEffect(() => { state.current = null; }, [live]);
  // 从快照笔记点进来的：画出来、快照也交进去了才回得到那一组
  useEffect(() => {
    if (!settled || !shots || !recall) return;
    frame.current?.recall(recall);
    recalled();
  }, [settled, shots, recall, recalled]);
  // 手写的实验第一次存快照会补上编号，文件变了要重建：重建完回到刚存的那一组
  useEffect(() => {
    if (!settled || !kept || !shots?.some((shot) => shot.note === kept)) return;
    frame.current?.recall(kept);
    setKept(undefined);
  }, [settled, shots, kept]);

  // 捕获阶段听：⌘K、弹窗、笔记和原文面板的 Esc 归它们自己，等它们关了再看就分不清了
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || composing(event)) return;
      if (!root.current?.offsetParent || root.current.closest("[inert]") || document.querySelector(".palette, .pith-dialog, .pith-menu, .lab-note, .note-panel")) return;
      event.preventDefault();
      events.current.back();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, []);

  const seen = (): Seen | null => live && state.current ? { rev: live.rev, ...state.current } : null;

  async function snapshot(shot: Shot, insight: string) {
    try {
      const saved = await shoot(shot, {
        rev: () => rev.current, now: seen, reread: () => refresh.current(),
        send: ({ rev, values, step, round }) => api.labSnapshot(name, rev, insight, values, step, round),
      });
      if (live && !(JSON.parse(live.spec!) as { id?: string }).id) setKept(saved.id);
      // 存的工夫可能已经收起、又点开了新的一个：只收自己这个
      setNoting((open) => open === shot ? null : open);
      void refresh.current();
    } catch (error) { nav.say(String(error)); }
  }

  async function exportLab() {
    const from = frame.current;
    if (!live || !from || exporting) return;
    setExporting(true);
    try {
      const html = await exportHtml(live, await from.still());
      // 等图的工夫离开了、换成新的一份了，就不弹存盘
      const path = frame.current === from && await save({ title: "导出", defaultPath: `${name}.html`, filters: [{ name: "HTML", extensions: ["html"] }] });
      if (path) {
        await api.labExport(path, html);
        nav.say("已导出");
      }
    } catch (error) { nav.say(String(error)); }
    setExporting(false);
  }

  return <section ref={root} className="lab-view" aria-label={doc?.title || name} aria-busy={!doc}>
    {!doc ? <LoaderCircle size={18} className="st-spin lab-wait" aria-label="加载" />
      : live ? <LabFrame ref={frame} key={live.rev} doc={live} shots={shots ?? []} onReady={() => setReady(live.rev)} onState={(now) => { state.current = now; }} />
      : <LabProblems doc={doc} />}
    <button className="pith-iconbtn pith-ink lab-btn is-back" aria-label="返回" title="返回" onClick={back}><ArrowLeft size={20} /></button>
    {live && <div className="lab-tools">
      {noting ? <LabNote shot={noting} save={(insight) => snapshot(noting, insight)} close={() => setNoting(null)} /> : <>
        <LabSources key={live.rev} doc={live} refresh={() => void refresh.current()} />
        <button className="pith-iconbtn pith-ink" aria-label="存快照" title="存快照" disabled={!settled} onClick={() => setNoting({ at: seen(), text: "" })}><Camera size={20} /></button>
        <button className="pith-iconbtn pith-ink" aria-label="导出" title="导出" disabled={!settled || exporting} onClick={() => void exportLab()}><Download size={20} /></button>
      </>}
    </div>}
  </section>;
}

/** 存快照：填一句心得，回车或 √ 存好就收起 */
function LabNote({ shot, save, close }: { shot: Shot; save: (insight: string) => Promise<void>; close: () => void }) {
  const [text, setText] = useState(shot.text);
  const [busy, setBusy] = useState(false);
  async function submit() {
    if (!text.trim() || busy) return;
    setBusy(true);
    await save(text.trim());
    setBusy(false);
  }
  return <form className="lab-note" onSubmit={(event) => { event.preventDefault(); void submit(); }}
    onBlur={(event) => { if (!text.trim() && !event.currentTarget.contains(event.relatedTarget)) close(); }}
    onKeyDown={(event) => { if (event.key === "Escape" && !composing(event.nativeEvent)) { event.preventDefault(); event.stopPropagation(); close(); } }}>
    <input className="pith-field" autoFocus aria-label="心得" placeholder="心得" value={text} readOnly={busy} onChange={(event) => setText(shot.text = event.target.value)}
      onKeyDown={(event) => { if (event.key === "Enter" && composing(event.nativeEvent)) event.preventDefault(); }} />
    <SaveTick show={!!text.trim()} pending={busy} onClick={() => void submit()} />
  </form>;
}

/** 双链只留给人看的名字 */
const refName = (ref = "") => ref.replace(/^\[\[(?:[^|]*\|)?(.*)\]\]$/, "$1");

/** 回跳原文：一处直接开，几处的挑一处 */
function LabSources({ doc, refresh }: { doc: LabDoc; refresh: () => void }) {
  const nav = useNav();
  const { read, readFile } = useRead();
  const button = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  const [jumps] = useState(latestOnly);
  useEffect(() => jumps.cancel, [jumps]);
  const anchors = (JSON.parse(doc.spec!) as { anchor?: Anchor[] }).anchor ?? [];
  if (!anchors.length) return null;
  async function jump(index: number) {
    setOpen(false);
    const current = jumps.next();
    try {
      const at = await api.labAnchor(doc.name, doc.rev, index);
      if (!current()) return;
      if (at.kind === "attachment") read(at.attachment, at.page, at.passage ?? undefined);
      else if (at.kind === "file") readFile(at.file, at.page, at.passage ?? undefined);
      else if (at.kind === "note") nav.openNote(at.path, at.heading ?? at.quote ?? undefined);
      else if (at.kind === "material") nav.openPassage(at);
      else await api.openUrl(at.url);
    } catch (error) {
      if (!current()) return;
      nav.say(String(error));
      refresh();
    }
  }
  return <>
    <button ref={button} className="pith-iconbtn pith-ink" aria-label="原文" title="原文" aria-haspopup={anchors.length > 1 ? "menu" : undefined}
      onClick={() => anchors.length > 1 ? setOpen(!open) : void jump(0)}><TextQuote size={20} /></button>
    <Menu open={open} anchor={button} className="lab-sources" onClose={() => setOpen(false)} items={anchors.map((anchor, index) => ({
      key: String(index), label: anchor.quote || refName(anchor.ref) || "原文", hint: anchor.page ? `第 ${anchor.page} 页` : undefined, onPick: () => void jump(index),
    }))} />
  </>;
}

/** 没过检查：题目、目标和哪里不对 */
function LabProblems({ doc }: { doc: LabDoc }) {
  return <div className="lab-problems selectable">
    <div>
      <h1>{doc.title || doc.name}</h1>
      {doc.goal && <p>{doc.goal}</p>}
      <ul>{doc.problems.map(({ file, line, message }, index) => {
        const at = [file, line || ""].filter(Boolean).join(":");
        return <li key={index}>{at && <code>{at}</code>}<span>{message}</span></li>;
      })}</ul>
    </div>
  </div>;
}
