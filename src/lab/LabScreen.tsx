// 实验页：一览，或打开的一个。打开的那个在沙箱 iframe 里跑（LabFrame），这里只管外面一圈：返回、导出、文件变了换新的。
import { useEffect, useRef, useState } from "react";
import { ArrowLeft, Download, LoaderCircle } from "lucide-react";
import { listen } from "@tauri-apps/api/event";
import { save } from "@tauri-apps/plugin-dialog";
import { useNav } from "@/app/nav";
import { api, type LabDoc, type LabInfo } from "@/shared/ipc";
import { coalesce } from "./coalesce";
import { exportHtml } from "./document";
import { LabFrame } from "./LabFrame";
import { LabLibrary } from "./LabLibrary";

const lastKey = "pith.lab.last";
/** 别的页点名要开的实验编号（App.tsx 的 openLab 写）：只用一次 */
const requestKey = "pith.lab.request";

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
        if (settled) setName((name) => has(name) ? name : null);
        else {
          settled = true;
          const wanted = sessionStorage.getItem(requestKey);
          sessionStorage.removeItem(requestKey);
          // 点名的不在了（撤了、删了）就停在一览，别拿上次那个顶替
          const asked = list.find((lab) => lab.id === wanted)?.name ?? null;
          if (wanted !== null && asked === null) say.current("这个实验不在了。");
          const last = localStorage.getItem(lastKey);
          setName(wanted !== null ? asked : has(last) ? last : null);
        }
      } catch (error) {
        if (!gone && !settled) say.current(String(error));
      }
      if (!gone) setReady(true);
    });
    refresh.current = load;
    void load();
    const stop = onLabs(load);
    return () => { gone = true; stop(); };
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
  if (name) return <LabView key={name} name={name} back={() => setName(null)} />;
  return <LabLibrary labs={labs} busy={busy} open={setName}
    rename={(from, to) => { if (to.trim() !== from) void change(() => api.labRename(from, to.trim())); }}
    remove={(target) => void change(() => api.labDelete(target))} />;
}

function LabView({ name, back }: { name: string; back: () => void }) {
  const nav = useNav();
  const root = useRef<HTMLElement>(null);
  const [doc, setDoc] = useState<LabDoc>();
  const [still, setStill] = useState<{ rev: string; image: string }>();
  const [exporting, setExporting] = useState(false);
  const events = useRef({ say: nav.say, back });
  events.current = { say: nav.say, back };

  useEffect(() => {
    let gone = false;
    let opened = false;
    let said = "";
    const read = coalesce(async () => {
      if (gone) return;
      try {
        const next = await api.labRead(name);
        if (gone) return;
        opened = true;
        said = "";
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
    void read();
    const stop = onLabs(read);
    return () => { gone = true; stop(); };
  }, [name]);

  // 捕获阶段听：⌘K、弹窗、原文面板的 Esc 归它们自己，等它们关了再看就分不清了
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.isComposing) return;
      if (!root.current?.offsetParent || root.current.closest("[inert]") || document.querySelector(".palette, .pith-dialog")) return;
      event.preventDefault();
      events.current.back();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, []);

  const image = doc && still?.rev === doc.rev ? still.image : undefined;
  async function exportLab() {
    if (!doc || image === undefined || exporting) return;
    setExporting(true);
    try {
      const html = await exportHtml(doc, image);
      const path = await save({ title: "导出", defaultPath: `${name}.html`, filters: [{ name: "HTML", extensions: ["html"] }] });
      if (path) {
        await api.labExport(path, html);
        nav.say("已导出");
      }
    } catch (error) { nav.say(String(error)); }
    setExporting(false);
  }

  return <section ref={root} className="lab-view" aria-label={doc?.title || name} aria-busy={!doc}>
    {!doc ? <LoaderCircle size={18} className="st-spin lab-wait" aria-label="加载" />
      : runnable(doc) ? <LabFrame key={doc.rev} doc={doc} onReady={(image) => setStill({ rev: doc.rev, image })} />
      : <LabProblems doc={doc} />}
    <button className="pith-iconbtn pith-ink lab-btn is-back" aria-label="返回" title="返回" onClick={back}><ArrowLeft size={20} /></button>
    {doc && runnable(doc) && <button className="pith-iconbtn pith-ink lab-btn is-export" aria-label="导出" title="导出"
      disabled={image === undefined || exporting} onClick={() => void exportLab()}><Download size={20} /></button>}
  </section>;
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
