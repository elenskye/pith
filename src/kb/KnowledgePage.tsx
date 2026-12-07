// 知识库（R1，1.0.3 借文献库的两栏）：第一栏左边是一排知识库，右边是种类和搜索；第二栏是生长阶段；
// 下面是卡片墙（瀑布流，shared/masonry），十种记录各一种样子；标题的字重跟着生长阶段（字会长）。
// 点一张卡，右边滑出面板：正文（书是原文：一章一章读，能对照译文）、从哪来、在哪几个库（一份材料能进几个库），
// 能改、能照料（换阶段）、能打开原处。从对话的页边注点「知识库里」过来时，读到那一段、它亮着。
// 「种进来」：解析好的书（全文）、文献库的 PDF（1.2.0，能搜标题）、概念研究的卡片（概念卡），
// 或者自己写一条笔记、记一条摘抄；1.3.0 起还有本机文件（txt、Markdown、RTF、字幕、存下的网页、Word）和一个网址；2.0.3 起有表格（块画成表格）。
// PDF 的段落带页码，点页码在阅读器里打开那一页、亮出这一段；本机文件、网页的段落带位置（「〈小标题〉第 3 段」「第 120 行」「00:12:30」）。
// 1.3.0 第 5 期：「种进来 › 文件夹…」先列清单再一份一份种（能停），导过的文件夹一键再导；本机 PDF（只看）；卡片能多选，
// 本机 PDF、网页文献页「导入文献库」；原文件不在了的卡片上标出来。
import { useEffect, useMemo, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { listen } from "@tauri-apps/api/event";
import { Check, X } from "lucide-react";
import { api, type KbFilePlanted, type KbFolderProgress, type KbFolderScan, type KnowledgeBase, type Material, type MaterialKind } from "@/shared/ipc";
import { Modal, useUi } from "@/shared/ui";
import { Select, useWheelX } from "@/shared/controls";
import { useMasonry } from "@/shared/masonry";
import { KindIcon, KIND_NAMES, Mark, Stage, STAGE_NAMES } from "@/shared/marks";
import { useNav, dateOf } from "@/app/nav";
import { useRead } from "@/reader/useRead";
import { splitRefs } from "./refs";

/** 书封的颜色：从方案的几种颜色里轮着取（不写死色值） */
// 卡面的底色和字色：墨色的底明暗都深，字用纸色（暗色下 on-accent 是深的，第 7 期在真窗口里看到深底深字）
const COVERS: { bg: string; fg?: string }[] = [
  { bg: "var(--color-accent-text)" },
  { bg: "var(--color-second)" },
  { bg: "var(--color-app-ink)", fg: "var(--color-app-paper)" },
  { bg: "color-mix(in srgb, var(--color-accent-text) 60%, var(--color-second))" },
  { bg: "color-mix(in srgb, var(--color-app-ink) 70%, var(--color-accent))", fg: "var(--color-app-paper)" },
];
const cover = (i: number) => {
  const c = COVERS[i % COVERS.length];
  return { "--cover": c.bg, ...(c.fg && { "--cover-text": c.fg }) } as React.CSSProperties;
};

export function KnowledgePage() {
  const nav = useNav();
  const ui = useUi();
  const qc = useQueryClient();
  const kbs = useQuery({ queryKey: ["kbs"], queryFn: api.kbList });
  const list = kbs.data ?? [];
  const sel = list.find((k) => k.uid === nav.kb.uid) ?? list[0] ?? null;
  const mats = useQuery({ queryKey: ["materials", sel?.uid ?? ""], queryFn: () => api.kbMaterials(sel!.uid), enabled: !!sel });
  const [open, setOpen] = useState<string | null>(nav.kb.material);
  const [planting, setPlanting] = useState(false);
  const tabsRef = useRef<HTMLDivElement>(null);
  useWheelX(tabsRef);
  const [kind, setKind] = useState("");
  const [stage, setStage] = useState(-1);
  const [q, setQ] = useState("");
  // 多选（1.3.0 第 5 期）：「选择」或 ⌘ / ⇧ 点卡片进来，Esc 出去
  const [choosing, setChoosing] = useState(false);
  const [picked, setPicked] = useState<string[]>([]);
  const [importing, setImporting] = useState<string[] | null>(null);
  useEffect(() => setOpen(nav.kb.material), [nav.kb.material]);
  useEffect(() => {
    setKind("");
    setStage(-1);
    setQ("");
    setChoosing(false);
    setPicked([]);
  }, [sel?.uid]);
  useEffect(() => {
    if (!choosing) return;
    const esc = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !importing) {
        setChoosing(false);
        setPicked([]);
      }
    };
    window.addEventListener("keydown", esc);
    return () => window.removeEventListener("keydown", esc);
  }, [choosing, importing]);
  const current = mats.data?.find((m) => m.uid === open) ?? null;
  const all = mats.data ?? [];
  const term = q.trim().toLowerCase();
  const shown = all.filter((m) => (!kind || m.kind === kind) && (stage < 0 || m.stage === stage) && (!term || `${m.title} ${m.body} ${m.sub}`.toLowerCase().includes(term)));
  const kinds = (Object.keys(KIND_NAMES) as MaterialKind[]).filter((k) => all.some((m) => m.kind === k));
  const wallRef = useRef<HTMLDivElement>(null);
  const rulerRef = useRef<HTMLElement>(null);
  useMasonry(wallRef, shown.map((m) => m.uid).join(","), rulerRef);
  // 内容最后有多宽（面板开着、窗口窄会挤；量那把尺，面板滑出来时一下就到最后的宽）：m 搜索框短一点，s 种类和搜索换到标签下面
  const [w, setW] = useState<"l" | "m" | "s">("l");
  useEffect(() => {
    const el = rulerRef.current;
    if (!el) return;
    const ro = new ResizeObserver(([e]) => {
      const x = e.contentRect.width;
      setW(x <= 560 ? "s" : x <= 760 ? "m" : "l");
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  const pick = (uid: string) => {
    setOpen(null);
    setChoosing(true);
    setPicked((p) => (p.includes(uid) ? p.filter((x) => x !== uid) : [...p, uid]));
  };
  const pickedMats = all.filter((m) => picked.includes(m.uid));
  const importable = pickedMats.filter((m) => m.toLibrary);
  const stopChoosing = () => {
    setChoosing(false);
    setPicked([]);
  };
  /** 多选的从这个库里拿掉（只在这个库里的就没了） */
  const removePicked = async () => {
    if (!sel || !pickedMats.length) return;
    const last = pickedMats.filter((m) => m.kbs.length <= 1).length;
    const ok = await ui.confirm({
      title: `从「${sel.name}」里拿掉 ${pickedMats.length} 份？`,
      // 只在这个库里的拿掉就没了（原来的书、文件、对话还在）
      message: last ? "不能撤销" : undefined,
      confirm: "拿掉",
      danger: last > 0,
    });
    if (!ok) return;
    for (const m of pickedMats) await api.kbMaterialDelete(m.uid, sel.uid).catch((e) => ui.notify(String(e), "error"));
    stopChoosing();
    await qc.invalidateQueries({ queryKey: ["materials"] });
    void qc.invalidateQueries({ queryKey: ["kbs"] });
  };

  const create = async () => {
    const name = await ui.prompt({ title: "新建知识库", placeholder: "名字", confirm: "建好" });
    if (!name) return;
    try {
      const uid = await api.kbCreate(name, "");
      await qc.invalidateQueries({ queryKey: ["kbs"] });
      nav.openKb(uid);
    } catch (e) {
      ui.notify(String(e), "error");
    }
  };

  return (
    <div className={current ? "has-panel" : ""}>
      <main className="page kb-page page-enter" data-w={w}>
        <i className="page-ruler" ref={rulerRef} aria-hidden="true" />
        <p className="page-count num">{sel ? (shown.length === all.length ? `${sel.count} 份` : `${shown.length} / ${all.length} 份`) : " "}</p>
        <div className="lib-head">
          <h1 className="page-h1 truncate">{sel?.name ?? "知识库"}</h1>
          <div className="lib-acts">
            {sel && all.length > 0 && (
              <button className={`pith-link ${choosing ? "is-on" : ""}`} onClick={() => (choosing ? stopChoosing() : (setOpen(null), setChoosing(true)))}>
                {choosing ? "不选了" : "选择"}
              </button>
            )}
            {sel && (
              <button className="pith-link" onClick={() => setPlanting(true)}>
                ＋ 种进来
              </button>
            )}
          </div>
        </div>
        {sel?.note && <p className="page-line">{sel.note}</p>}
        <div className="lib-bar">
          <div className="tabs" ref={tabsRef}>
            {list.map((k) => (
              <button key={k.uid} className={k.uid === sel?.uid ? "is-on" : ""} onClick={() => nav.openKb(k.uid)}>
                {k.name}
                <span className="num">{k.count}</span>
              </button>
            ))}
            <button className="tabs-add" onClick={create}>
              ＋ 知识库
            </button>
          </div>
          {sel && all.length > 0 && (
            <div className="lib-find-row">
              <Select value={kind} onChange={setKind} title="种类">
                <option value="">全部种类</option>
                {kinds.map((k) => (
                  <option key={k} value={k}>
                    {KIND_NAMES[k]}
                  </option>
                ))}
              </Select>
              <label className="pith-search">
                <Mark path="icons/search" />
                <input value={q} onChange={(e) => setQ(e.target.value)} onKeyDown={(e) => e.key === "Escape" && setQ("")} placeholder="搜索" className="selectable" />
                {q && (
                  <button onClick={() => setQ("")} aria-label="清空" className="pith-search-x">
                    ×
                  </button>
                )}
              </label>
            </div>
          )}
        </div>
        {sel && all.length > 0 && (
          <div className="lib-cols">
            <div className="pith-strip" role="toolbar" aria-label="生长阶段">
              <button className={`pith-strip-item pith-ink ${stage < 0 ? "is-on" : ""}`} onClick={() => setStage(-1)}>
                全部
              </button>
              {STAGE_NAMES.map((n, i) => {
                const c = all.filter((m) => m.stage === i).length;
                return (
                  <button key={n} className={`pith-strip-item pith-ink kb-stage ${stage === i ? "is-on" : ""}`} onClick={() => setStage(stage === i ? -1 : i)} disabled={c === 0}>
                    <Stage stage={i} />
                    {n}
                    <em className="num">{c}</em>
                  </button>
                );
              })}
            </div>
          </div>
        )}
        <div className="page-body">
          {kbs.data && list.length === 0 ? (
            <div className="empty">
              <button className="pith-button pith-sweep" onClick={create}>
                新建知识库 <i className="ar not-italic">→</i>
              </button>
            </div>
          ) : mats.data && mats.data.length === 0 ? (
            <div className="empty">
              <button className="pith-button pith-sweep" onClick={() => setPlanting(true)}>
                种进来 <i className="ar not-italic">→</i>
              </button>
            </div>
          ) : mats.data && shown.length === 0 ? (
            <div className="empty">
              <p className="empty-note">没有</p>
            </div>
          ) : (
            <div className={`wall ${choosing ? "choosing" : ""}`} ref={wallRef}>
              {shown.map((m, i) => (
                <Card
                  key={m.uid}
                  m={m}
                  i={i}
                  on={m.uid === open}
                  picked={picked.includes(m.uid)}
                  onClick={(e) => (choosing || e.metaKey || e.shiftKey ? pick(m.uid) : isReport(m) && m.sourceRef ? nav.openReport(m.sourceRef) : setOpen(m.uid === open ? null : m.uid))}
                />
              ))}
            </div>
          )}
        </div>
      </main>
      <MaterialPanel m={current} kb={sel} kbs={list} focus={current && current.uid === nav.kb.material ? nav.kb.passage : null} onClose={() => setOpen(null)} onImport={(uid) => setImporting([uid])} />
      {choosing && (
        <div className="kb-pickbar" role="toolbar" aria-label="选中的材料">
          <span className="num">{`选了 ${picked.length} 份`}</span>
          <button className="pith-link" disabled={!importable.length} onClick={() => setImporting(importable.map((m) => m.uid))}>
            导入文献库{importable.length ? `（${importable.length}）` : ""}
          </button>
          <button className="pith-link" disabled={!picked.length} onClick={() => void removePicked()}>
            拿掉
          </button>
          <button className="pith-link" onClick={() => setPicked(picked.length === shown.length ? [] : shown.map((m) => m.uid))}>
            {picked.length === shown.length && shown.length > 0 ? "全不选" : "全选"}
          </button>
          <button className="kb-pickbar-x" onClick={stopChoosing} aria-label="不选了">
            <X size={15} />
          </button>
        </div>
      )}
      {planting && sel && <Plant kb={sel} onClose={() => setPlanting(false)} />}
      {importing && sel && (
        <ToLibrary
          kb={sel}
          mats={all.filter((m) => importing.includes(m.uid))}
          onClose={(done) => {
            setImporting(null);
            if (done) stopChoosing();
          }}
        />
      )}
    </div>
  );
}

/** 一张卡片：按种类换样子 */
function Card({ m, i, on, picked, onClick }: { m: Material; i: number; on: boolean; picked: boolean; onClick: (e: React.MouseEvent) => void }) {
  const lbl = (
    <span className="lbl">
      <KindIcon kind={m.kind} />
      {KIND_NAMES[m.kind]}
      {m.missing && <em className="kc-gone">丢失</em>}
    </span>
  );
  const tt = <span className={`tt w${m.stage}`}>{m.title}</span>;
  const mt = (
    <span className="mt">
      <Stage stage={m.stage} />
      {m.sub ? `${m.sub} · ` : ""}
      {dateOf(m.tendedAt)}
    </span>
  );
  const tx = m.body ? <span className="tx">{clip(m.body, 120)}</span> : null;
  let inner: React.ReactNode;
  switch (m.kind) {
    case "full":
      inner = (
        <>
          <span className="cv" style={cover(i)}>
            <b>{m.title}</b>
            <span>{m.sub.split(" · ")[0]}</span>
          </span>
          <span className="bx">
            {lbl}
            <span className="tx">{m.sub}</span>
            <span className="chip">{m.sourceKind === "attachment" || m.toLibrary === "pdf" ? (m.passages > 0 ? "带页码" : "在读") : "带段落号"}</span>
          </span>
        </>
      );
      break;
    case "excerpt":
      inner = (
        <span className="bx">
          <q>{clip(m.body || m.title, 160)}</q>
          {lbl}
          {mt}
        </span>
      );
      break;
    case "web":
      inner = (
        <>
          <span className="bar">
            <i />
            <i />
            <i />
            <span>{m.sub || "网页"}</span>
          </span>
          <span className="bx">
            {lbl}
            {tt}
            {tx}
            <span className="mt">
              <Stage stage={m.stage} />
              {dateOf(m.tendedAt)}
            </span>
          </span>
        </>
      );
      break;
    case "file": {
      // 种进来的本机文件：副标题是「格式 · 文件名」
      const name = m.sub.split(" · ").pop() || m.title;
      const ext = (name.includes(".") ? name.split(".").pop()! : "FILE").toUpperCase().slice(0, 4);
      inner = (
        <span className="bx">
          <span className="doc">
            <span>{ext}</span>
          </span>
          <span>
            {lbl}
            {tt}
            <span className="path">{m.sub}</span>
            <span className="mt">
              <Stage stage={m.stage} />
              {dateOf(m.tendedAt)}
            </span>
          </span>
        </span>
      );
      break;
    }
    case "image":
      // 图片（1.3.0 第 4 期）：卡片上就是那张图，下面是识别出的字的开头
      inner = (
        <>
          {m.picture ? <img className="kb-pic" src={api.kbImageUrl(m.picture)} alt={m.title} loading="lazy" /> : null}
          <span className="bx">
            {lbl}
            {tt}
            <span className="chip">{m.passages > 0 ? "已识别" : "未识别"}</span>
            {mt}
          </span>
        </>
      );
      break;
    case "scan":
      inner = (
        <>
          <span className="img">
            <i />
            <b>{clip(m.body || m.title, 90)}</b>
            <i />
          </span>
          <span className="bx">
            {lbl}
            {tt}
            <span className="chip">已识别</span>
            {mt}
          </span>
        </>
      );
      break;
    case "concept":
      inner = (
        <span className="bx">
          {lbl}
          {tt}
          {tx}
          <span className="ft">
            <span>{m.sub}</span>
            <span>{dateOf(m.tendedAt)}</span>
          </span>
        </span>
      );
      break;
    case "report":
      inner = (
        <span className="bx">
          {lbl}
          {tt}
          <span className="vd">
            <Check size={13} strokeWidth={2.4} />
            核对过
          </span>
          {tx}
          <span className="ev">
            <i />
            <i />
            <i />
            <i />
          </span>
          {mt}
        </span>
      );
      break;
    case "wonder":
      inner = (
        <>
          <span className="plot">
            <svg viewBox="0 0 240 150" aria-hidden="true">
              {Array.from({ length: 10 }, (_, c) => (
                <rect key={c} x={18 + c * 21} y={118 - (c + 1) * 9} width={7} height={(c + 1) * 9} rx={2} />
              ))}
            </svg>
          </span>
          <span className="bx">
            {lbl}
            {tt}
            {tx}
          </span>
        </>
      );
      break;
    case "answer":
      inner = (
        <span className="bx">
          {lbl}
          <span className="q">{m.title}</span>
          <span className="an">{m.body}</span>
          {mt}
        </span>
      );
      break;
    default:
      inner = (
        <span className="bx">
          {lbl}
          {tt}
          {tx}
          {mt}
        </span>
      );
  }
  return (
    <button className={`kc pith-lift t-${m.kind} ${on ? "is-on" : ""} ${picked ? "is-picked" : ""}`} style={{ "--i": Math.min(i, 16) } as React.CSSProperties} onClick={onClick} aria-pressed={picked || undefined}>
      <i className="kc-pick" aria-hidden="true">
        <Check size={13} strokeWidth={2.5} />
      </i>
      {inner}
    </button>
  );
}

/** 点开是报告页的 */
const isReport = (m: Material) => m.sourceKind === "report";

const clip = (s: string, n: number) => (s.length > n ? `${s.slice(0, n)}……` : s);

/** 右边的面板：一份材料 */
function MaterialPanel({ m, kb, kbs, focus, onClose, onImport }: { m: Material | null; kb: KnowledgeBase | null; kbs: KnowledgeBase[]; focus: number | null; onClose: () => void; onImport: (uid: string) => void }) {
  const nav = useNav();
  const ui = useUi();
  const qc = useQueryClient();
  const [edit, setEdit] = useState(false);
  const [title, setTitle] = useState("");
  const [body, setBody] = useState("");
  useEffect(() => {
    setEdit(false);
    setTitle(m?.title ?? "");
    setBody(m?.body ?? "");
  }, [m?.uid]); // eslint-disable-line react-hooks/exhaustive-deps

  const update = async (t: string, b: string, stage: number) => {
    if (!m) return;
    try {
      await api.kbMaterialUpdate(m.uid, t, b, stage);
      await qc.invalidateQueries({ queryKey: ["materials"] });
      setEdit(false);
    } catch (e) {
      ui.notify(String(e), "error");
    }
  };
  const refresh = async () => {
    await qc.invalidateQueries({ queryKey: ["materials"] });
    void qc.invalidateQueries({ queryKey: ["kbs"] });
  };
  /** 从一个库里拿掉；别的库还有它就只是少一个库 */
  const removeFrom = async (from: KnowledgeBase | null | undefined) => {
    if (!m || !from) return;
    const last = m.kbs.length <= 1;
    const ok = await ui.confirm({
      title: `从「${from.name}」里拿掉？`,
      // 只在这一个库里的拿掉就没了（原来的书、调查、对话还在）
      message: last ? "不能撤销" : undefined,
      confirm: "拿掉",
      danger: last,
    });
    if (!ok) return;
    await api.kbMaterialDelete(m.uid, from.uid).catch((e) => ui.notify(String(e), "error"));
    await refresh();
    if (last || from.uid === kb?.uid) onClose();
  };
  const link = async (to: string) => {
    if (!m || !to) return;
    await api.kbMaterialLink(m.uid, to).catch((e) => ui.notify(String(e), "error"));
    await refresh();
  };
  const others = kbs.filter((k) => !m?.kbs.includes(k.uid));
  const pdf = m?.sourceKind === "attachment" ? Number(m.sourceRef) : null;
  // 有原文的（书、扫描件、网页、本机文件，或者没写正文的）读原文；网页的正文只是开头一段摘录
  const reads = !!m && (m.passages > 0 || m.kind === "image") && (m.kind === "full" || m.kind === "scan" || m.kind === "web" || m.kind === "file" || m.kind === "image" || !m.body.trim());
  const origin = m ? originOf(m) : null;
  // 种进来的本机文件（EPUB 的是它解析成的书）：原文件、打开原文件
  const file = useQuery({ queryKey: ["kbFile", m?.uid], queryFn: () => api.kbFileInfo(m!.uid), enabled: m?.sourceKind === "file" || m?.sourceKind === "concept_text" });
  const local = !!file.data;
  // 种进知识库、还不在文献库的本机 PDF（1.3.0 第 5 期）：阅读器只看
  const localPdf = m?.sourceKind === "file" && file.data?.format === "pdf" ? file.data.id : null;

  const { read, readFile } = useRead();

  return (
    <aside className={`panel ${m ? "is-open" : ""}`} aria-hidden={!m}>
      {m && (
        <>
          <button className="x" onClick={onClose} aria-label="关上">
            <X size={18} />
          </button>
          <p className="k">
            <Stage stage={m.stage} />
            <span>{KIND_NAMES[m.kind]}</span>
          </p>
          {edit ? (
            <input
              className="pith-field kb-title-in"
              value={title}
              onChange={(e) => setTitle(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && !(e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229)) void update(title, body, m.stage);
                else if (e.key === "Escape") setEdit(false);
              }}
            />
          ) : (
            <h2 className={`w${m.stage}`}>{m.title}</h2>
          )}
          {m.sub && <p className="s">{m.sub}</p>}
          {edit ? <textarea className="pith-field" value={body} onChange={(e) => setBody(e.target.value)} onKeyDown={(e) => e.key === "Escape" && setEdit(false)} /> : reads ? <Original m={m} focus={focus} file={localPdf} /> : m.body && (
            <p className="t selectable">
              <Refs text={m.body} />
            </p>
          )}
          {!edit && (pdf !== null || localPdf !== null) && m.passages === 0 && <p className="t kb-waiting">在读</p>}
          <p className="acts">
            {edit ? (
              <>
                <button className="pith-button pith-sweep" onClick={() => void update(title, body, m.stage)}>
                  存好
                </button>
                <button className="pith-link" onClick={() => setEdit(false)} aria-label="不改了">
                  <X size={16} />
                </button>
              </>
            ) : (
              <>
                {/* 只有第一个是主按钮：阅读 › 打开这本书（对话）› 打开原文件 */}
                {pdf !== null && (
                  <button className="pith-button pith-sweep" onClick={() => read(pdf)}>
                    阅读 <i className="ar not-italic">→</i>
                  </button>
                )}
                {localPdf !== null && (
                  <button className="pith-button pith-sweep" onClick={() => readFile(localPdf)}>
                    阅读 <i className="ar not-italic">→</i>
                  </button>
                )}
                {isReport(m) && m.sourceRef && (
                  <button className="pith-button pith-sweep" onClick={() => nav.openReport(m.sourceRef!)}>
                    看报告 <i className="ar not-italic">→</i>
                  </button>
                )}
                {origin && (
                  <button
                    className={`pith-button ${pdf !== null || localPdf !== null || isReport(m) ? "pith-button--quiet" : "pith-sweep"}`}
                    onClick={() => {
                      const { target } = origin;
                      nav.openChat(target);
                    }}
                  >
                    {origin.label} <i className="ar not-italic">→</i>
                  </button>
                )}
                {local && (
                  <button className={`pith-button ${pdf !== null || localPdf !== null || origin ? "pith-button--quiet" : "pith-sweep"}`} onClick={() => void api.kbOpenFile(m.uid).catch((e) => ui.notify(String(e), "error"))}>
                    原文件 <i className="ar not-italic">↗</i>
                  </button>
                )}
                {m.url && (
                  <button className="pith-button pith-button--quiet" onClick={() => void api.openUrl(m.url!).catch((e) => ui.notify(String(e), "error"))}>
                    打开网页
                  </button>
                )}
                {m.toLibrary && (
                  <button className="pith-button pith-button--quiet" onClick={() => onImport(m.uid)}>
                    导入文献库
                  </button>
                )}
                {typeof m.item === "number" && pdf === null && (
                  <button className="pith-button pith-button--quiet" onClick={() => nav.openItem(m.item!)}>
                    文献库
                  </button>
                )}
                <button className="pith-button pith-button--quiet" onClick={() => setEdit(true)}>
                  编辑
                </button>
                <button className="pith-button pith-button--quiet" onClick={() => void removeFrom(kb)}>
                  拿掉
                </button>
              </>
            )}
          </p>
          <dl>
            <dt>生长阶段</dt>
            <dd>
              <span className="seg">
                {STAGE_NAMES.map((n, s) => (
                  <button key={n} className={m.stage === s ? "is-on" : ""} onClick={() => void update(m.title, m.body, s)}>
                    {n}
                  </button>
                ))}
              </span>
            </dd>
            {local && file.data && (
              <>
                <dt>原文件</dt>
                <dd className="kb-file-path selectable" title={file.data.path}>
                  {file.data.path}
                  {m.missing && <span className="kb-file-gone">{dateOf(m.missing)} 丢失</span>}
                </dd>
              </>
            )}
            <dt>种下于</dt>
            <dd>{dateOf(m.createdAt)}</dd>
            <dt>最近照料</dt>
            <dd>{dateOf(m.tendedAt)}</dd>
            <dt>在这些知识库</dt>
            <dd className="kb-in">
              {m.kbs.map((u) => {
                const k = kbs.find((x) => x.uid === u);
                return (
                  k && (
                    <span key={u} className="kb-chip">
                      {k.name}
                      {m.kbs.length > 1 && (
                        <button aria-label={`从「${k.name}」里拿掉`} onClick={() => void removeFrom(k)}>
                          <X size={11} />
                        </button>
                      )}
                    </span>
                  )
                );
              })}
              {others.length > 0 && (
                <Select value="" onChange={(v) => void link(v)} title="放进" render={() => "＋ 放进"}>
                  {others.map((k) => (
                    <option key={k.uid} value={k.uid}>
                      {k.name}
                    </option>
                  ))}
                </Select>
              )}
            </dd>
            {m.passages > 0 && (
              <>
                <dt>检索</dt>
                <dd className="num">{m.passages} 块</dd>
              </>
            )}
          </dl>
        </>
      )}
    </aside>
  );
}

/** 字里的段落编号 [P123]（外面的 Agent 写的报告、存下的回答）画成能点的：开那份材料、跳到那一段 */
function Refs({ text }: { text: string }) {
  const nav = useNav();
  const parts = splitRefs(text);
  if (parts.every((p) => typeof p === "string")) return <>{text}</>;
  const go = async (id: number) => {
    const at = await api.kbPassageWhere(id).catch(() => null);
    if (at) nav.openKb(at.kb, at.material, id);
    else nav.say(`P${id} 不在知识库里了`);
  };
  return (
    <>
      {parts.map((ids, i) => {
        if (typeof ids === "string") return ids;
        return (
          <span key={i} className="num">
            [
            {ids.map((id, j) => (
              <span key={id}>
                {j > 0 && ", "}
                <button className="kb-pref" onClick={() => void go(id)}>
                  P{id}
                </button>
              </span>
            ))}
            ]
          </span>
        );
      })}
    </>
  );
}

/** 原文：一章一章读（书有目录），从页边注过来时读到那一段、它亮着；书有对齐的译本时能对照 */
function Original({ m, focus, file }: { m: Material; focus: number | null; file: number | null }) {
  const [unit, setUnit] = useState<number | null>(null);
  const [pairs, setPairs] = useState(false);
  useEffect(() => setUnit(null), [m.uid, focus]);
  const q = useQuery({ queryKey: ["kbRead", m.uid, unit, unit === null ? focus : null, m.passages], queryFn: () => api.kbRead(m.uid, unit, unit === null ? focus : null) });
  const v = q.data;
  const { read, readFile } = useRead();
  const focusRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    focusRef.current?.scrollIntoView({ block: "center", behavior: "smooth" });
  }, [v?.focus, v?.unit]);
  if (!v || (v.passages.length === 0 && !v.picture)) return null;
  const hasPairs = Object.keys(v.pairs).length > 0;
  const name = (i: number) => {
    const u = v.units[i];
    return u.key && u.label && u.key !== u.label ? `${u.key}　${u.label}` : u.label || u.key || "正文";
  };
  return (
    <section className="kb-read">
      {v.picture && (
        <figure className="kb-read-fig is-main">
          <img src={api.pictureUrl(v.picture)} alt={m.title} />
        </figure>
      )}
      {v.passages.length > 0 && (v.units.length > 1 || hasPairs || name(v.unit) !== "正文") && (
      <div className="kb-read-bar">
        {v.units.length > 1 ? (
          <Select value={String(v.unit)} onChange={(x) => setUnit(Number(x))} title="章" className="min-w-0">
            {v.units.map((u, i) => (
              <option key={`${u.key}-${i}`} value={String(i)}>
                {name(i)}
              </option>
            ))}
          </Select>
        ) : (
          <span className="kb-read-name">{name(v.unit)}</span>
        )}
        {hasPairs && (
          <button className={`pith-link ${pairs ? "is-on" : ""}`} onClick={() => setPairs(!pairs)}>
            {pairs ? "收起对照" : `对照${v.pairTitle ? `《${v.pairTitle}》` : "译本"}`}
          </button>
        )}
      </div>
      )}
      {v.passages.map((p) =>
        p.role === "matter" ? null : p.role === "heading" ? (
          <p key={p.id} className="kb-read-h">
            {p.text}
          </p>
        ) : (
          <div key={p.id} ref={p.id === v.focus ? focusRef : undefined} className={`kb-read-p ${p.id === v.focus ? "is-focus" : ""} ${p.role !== "body" ? "is-aside" : ""}`}>
            {(p.loc || p.key || p.page) &&
              (p.pdfPage !== null && (p.attachment !== null || file !== null) ? (
                <button className="kb-read-loc kb-read-open num" onClick={() => (p.attachment !== null ? read(p.attachment, p.pdfPage!, p.id) : readFile(file!, p.pdfPage!, p.id))}>
                  {p.loc || [p.key, p.page && `第 ${p.page} 页`].filter(Boolean).join(" · ")} <i className="ar not-italic">↗</i>
                </button>
              ) : (
                <span className="kb-read-loc num">{p.loc || [p.key, p.page && `第 ${p.page} 页`].filter(Boolean).join(" · ")}</span>
              ))}
            {table(p.text) ?? (
              <p className="selectable">
                <Refs text={p.text} />
              </p>
            )}
            {pairs && v.pairs[String(p.id)] && <p className="kb-read-zh selectable">{v.pairs[String(p.id)]}</p>}
            {v.images?.[String(p.id)]?.map((im) => (
              <figure key={`${im.kind}-${im.id}`} className="kb-read-fig">
                <img src={api.pictureUrl(im)} alt={im.caption} loading="lazy" />
                {im.caption && <figcaption>{im.caption}</figcaption>}
              </figure>
            ))}
          </div>
        ),
      )}
    </section>
  );
}

/** 整块是一张 Markdown 表格的（种进来的表格按行切的块，2.0.3）画成表格：第一行表头、第二行分隔，「|」隔开格子 */
function table(text: string) {
  const lines = text.split("\n");
  const row = (l: string) => /^\|.*\|$/.test(l.trim());
  if (lines.length < 3 || !lines.every(row) || !/^\|(\s*:?-{3,}:?\s*\|)+$/.test(lines[1].trim())) return null;
  const cells = (l: string) => l.trim().slice(1, -1).split("|").map((c) => c.trim());
  const [head, ...body] = [lines[0], ...lines.slice(2)].map(cells);
  return (
    <div className="reply-table kb-read-table selectable">
      <table>
        <thead>
          <tr>
            {head.map((c, i) => (
              <th key={i}>{c}</th>
            ))}
          </tr>
        </thead>
        <tbody>
          {body.map((r, i) => (
            <tr key={i}>
              {r.map((c, j) => (
                <td key={j} className={j === 0 ? "num" : undefined}>
                  {c}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** 一份材料从哪来、怎么打开（文献库的 PDF 在面板里另有「阅读」） */
function originOf(m: Material): { label: string; target: Parameters<ReturnType<typeof useNav>["openChat"]>[0] } | null {
  const r = m.sourceRef;
  if (m.sourceKind === "concept_text" && r) return { label: "打开书", target: { kind: "book", text: r, title: `读《${m.title}》` } };
  if (m.sourceKind === "concept_card" && r) return { label: "看研究", target: { kind: "ref", skill: "concept", ref: r.split("#")[0], title: m.title } };
  if (m.conversation) return { label: "回对话", target: { kind: "chat", uid: m.conversation } };
  return null;
}

/** 种本机文件没种成的：后台给的原因（种成的不报，卡片墙上已经看得见） */
function failedSummary(got: KbFilePlanted[]): string {
  return got
    .filter((g) => g.status === "failed")
    .map((f) => f.error ?? f.name)
    .join("；");
}

/** 种进来：能种的东西，或者自己写一条 */
function Plant({ kb, onClose }: { kb: KnowledgeBase; onClose: () => void }) {
  const nav = useNav();
  const ui = useUi();
  const qc = useQueryClient();
  const cand = useQuery({ queryKey: ["kbCandidates"], queryFn: api.kbCandidates, staleTime: 0 });
  const have = useQuery({ queryKey: ["materials", kb.uid], queryFn: () => api.kbMaterials(kb.uid) });
  const [write, setWrite] = useState<MaterialKind | null>(null);
  const [title, setTitle] = useState("");
  const [body, setBody] = useState("");
  const [pdfQuery, setPdfQuery] = useState("");
  /** 种一个网址：null 是没在填 */
  const [url, setUrl] = useState<string | null>(null);
  const [busy, setBusy] = useState<"" | "files" | "url" | "folder">("");
  /** 文件夹（1.3.0 第 5 期）：扫过的清单 */
  const [scan, setScan] = useState<KbFolderScan | null>(null);
  const folders = useQuery({ queryKey: ["kbFolders"], queryFn: api.kbFolders, staleTime: 0 });
  /** 文件夹正在种：弹窗不能关（1.3.5 审查：以前 Esc、点外面关了，「停下」跟着没了，停不了，再开还能再种一遍） */
  const [folderRunning, setFolderRunning] = useState(false);
  const planted = useMemo(() => new Set((have.data ?? []).map((m) => `${m.sourceKind}|${m.sourceRef}`)), [have.data]);
  // 子步骤（网址、写一条、文件夹清单）里 Esc 回到选项，先于弹窗自己的 Esc；在种、在取时不动
  const sub = scan !== null || url !== null || write !== null;
  useEffect(() => {
    if (!sub) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.stopPropagation();
      if (folderRunning || busy) return;
      setScan(null);
      setUrl(null);
      setWrite(null);
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [sub, folderRunning, busy]);

  const add = async (m: Partial<Material> & { kind: MaterialKind; title: string }, from?: Element | null) => {
    try {
      await api.kbMaterialAdd({ ...m, kb: kb.uid });
      nav.seed(from ?? null);
      await qc.invalidateQueries({ queryKey: ["materials"] });
      void qc.invalidateQueries({ queryKey: ["kbs"] });
      return true;
    } catch (e) {
      ui.notify(String(e), "error");
      return false;
    }
  };

  const refreshAll = async () => {
    await qc.invalidateQueries({ queryKey: ["materials"] });
    void qc.invalidateQueries({ queryKey: ["kbs"] });
  };
  // 本机文件：一份一份读，读不了的写明为什么，别的照种
  const pickFiles = async (from: Element | null) => {
    const paths = await api.pickKbFiles();
    if (!paths.length) return;
    setBusy("files");
    try {
      const got = await api.kbPlantFiles(kb.uid, paths);
      nav.seed(from);
      await refreshAll();
      const failed = failedSummary(got);
      if (failed) ui.notify(failed, "error");
      else onClose();
    } catch (e) {
      ui.notify(String(e), "error");
    } finally {
      setBusy("");
    }
  };
  // 文件夹：先扫一遍列清单（不读内容），在清单里点「种进」
  const scanFolder = async (folder: string | null) => {
    const f = folder ?? (await api.pickKbFolder());
    if (!f) return;
    setBusy("folder");
    try {
      setScan(await api.kbFolderScan(f));
    } catch (e) {
      ui.notify(String(e), "error");
    } finally {
      setBusy("");
    }
  };
  const plantUrl = async (from: Element | null) => {
    const u = (url ?? "").trim();
    if (!u) return;
    setBusy("url");
    try {
      await api.kbPlantUrl(kb.uid, u);
      nav.seed(from);
      await refreshAll();
      onClose();
    } catch (e) {
      ui.notify(String(e), "error");
    } finally {
      setBusy("");
    }
  };

  // 按来源分组：文献库的 PDF 可能有几百份，能按标题、作者筛
  const groups: [string, string][] = [
    ["concept_text", "解析好的书"],
    ["attachment", "文献库的 PDF"],
    ["concept_card", "概念研究的卡片"],
  ];
  const needle = pdfQuery.trim().toLowerCase();
  return (
    <Modal title={`种进「${kb.name}」`} onClose={() => !folderRunning && onClose()} width="w-[560px]">
      {scan ? (
        <FolderPlant
          kb={kb}
          scan={scan}
          onRunning={setFolderRunning}
          onDone={async (got, from) => {
            nav.seed(from);
            await refreshAll();
            void qc.invalidateQueries({ queryKey: ["kbFolders"] });
            // 种成的、停下的、丢失的都不报（卡片墙、卡片上的「丢失」看得见），没种成的才说
            const failed = failedSummary(got.planted);
            if (failed) ui.notify(failed, "error");
            onClose();
          }}
        />
      ) : url !== null ? (
        <div className="space-y-3">
          <input
            className="pith-field"
            autoFocus
            placeholder="网址"
            value={url}
            onChange={(e) => setUrl(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !busy) void plantUrl(e.currentTarget);
            }}
          />
          <div className="flex justify-end gap-2">
            <button className="pith-button pith-sweep" disabled={!url.trim() || busy === "url"} onClick={(e) => void plantUrl(e.currentTarget)}>
              {busy === "url" ? "在取…" : "种下"}
            </button>
          </div>
        </div>
      ) : write ? (
        <div className="space-y-3">
          <input className="pith-field" autoFocus placeholder={write === "excerpt" ? "出处" : "标题"} value={title} onChange={(e) => setTitle(e.target.value)} />
          <textarea className="pith-field" placeholder={write === "excerpt" ? "原话" : "正文"} value={body} onChange={(e) => setBody(e.target.value)} />
          <div className="flex justify-end gap-2">
            <button
              className="pith-button pith-sweep"
              disabled={!title.trim()}
              onClick={async (e) => {
                // 存不进就留着写的字（1.3.5 审查：以前失败也关上，字没了）
                if (await add({ kind: write, title, body, sub: write === "excerpt" ? "我的摘抄" : "我的笔记" }, e.currentTarget)) onClose();
              }}
            >
              种下
            </button>
          </div>
        </div>
      ) : (
        <div className="space-y-4">
          <div className="flex flex-wrap gap-2">
            <button className="pith-button pith-button--quiet" onClick={() => setWrite("note")}>
              笔记
            </button>
            <button className="pith-button pith-button--quiet" onClick={() => setWrite("excerpt")}>
              摘抄
            </button>
            <button className="pith-button pith-button--quiet" disabled={busy === "files"} onClick={(e) => void pickFiles(e.currentTarget)}>
              {busy === "files" ? "在读…" : "本机文件…"}
            </button>
            <button className="pith-button pith-button--quiet" disabled={busy === "folder"} onClick={() => void scanFolder(null)}>
              {busy === "folder" ? "在看…" : "文件夹…"}
            </button>
            <button className="pith-button pith-button--quiet" onClick={() => setUrl("")}>
              网址…
            </button>
          </div>
          {(folders.data ?? []).length > 0 && (
            <section>
              <p className="set-h3 !mt-2">导过的文件夹</p>
              <div className="qcard-list !mt-0 max-h-40 overflow-y-auto">
                {(folders.data ?? []).map((f) => (
                  <button key={f.path} disabled={!f.exists || busy === "folder"} title={f.path} onClick={() => void scanFolder(f.path)} className={f.exists ? "" : "opacity-50"}>
                    {f.name}
                    <span>{f.exists ? `${f.files} 份${f.missing ? ` · 丢失 ${f.missing}` : ""} · ${dateOf(f.plantedAt ?? f.addedAt)}` : "丢失"}</span>
                  </button>
                ))}
              </div>
            </section>
          )}
          {groups.map(([source, name]) => {
            const all = (cand.data ?? []).filter((c) => c.sourceKind === source);
            const rows = source === "attachment" && needle ? all.filter((c) => `${c.title} ${c.sub}`.toLowerCase().includes(needle)) : all;
            // 这一类一份都没有：整节不出
            if (all.length === 0) return null;
            return (
              <section key={source}>
                <p className="set-h3 !mt-2">
                  {name}
                  {source === "attachment" && all.length > 8 && (
                    <input className="pith-field kb-plant-find" placeholder="搜索" value={pdfQuery} onChange={(e) => setPdfQuery(e.target.value)} />
                  )}
                </p>
                {rows.length === 0 ? (
                  <p className="empty-note">没有</p>
                ) : (
                  <div className="qcard-list !mt-0 max-h-56 overflow-y-auto">
                    {rows.map((c) => {
                      const done = planted.has(`${c.sourceKind}|${c.sourceRef}`);
                      return (
                        <button key={`${c.sourceKind}-${c.sourceRef}`} disabled={done} onClick={(e) => void add(c, e.currentTarget)} className={done ? "opacity-50" : ""}>
                          <KindIcon kind={c.kind} />
                          {c.title}
                          <span>{done ? "已种下" : c.sub}</span>
                        </button>
                      );
                    })}
                  </div>
                )}
              </section>
            );
          })}
        </div>
      )}
    </Modal>
  );
}

/** 文件夹的清单：要读的（新的、改过的）、没改的、每种几份、原文件不在了的、跳过的和为什么；「种进」一份一份种、能停 */
function FolderPlant({ kb, scan, onDone, onRunning }: { kb: KnowledgeBase; scan: KbFolderScan; onDone: (got: Awaited<ReturnType<typeof api.kbFolderPlant>>, from: Element | null) => void; onRunning: (running: boolean) => void }) {
  const ui = useUi();
  const [progress, setProgress] = useState<KbFolderProgress | null>(null);
  const [stopping, setStopping] = useState(false);
  // 种到哪一份，清单就滚到哪一份（清单最高 200，多了看不见亮着的那一行）
  const listRef = useRef<HTMLUListElement>(null);
  useEffect(() => {
    listRef.current?.querySelector(".is-now")?.scrollIntoView({ block: "nearest" });
  }, [progress?.name]);
  useEffect(() => {
    const off = listen<KbFolderProgress>("kb-folder-progress", (e) => {
      if (e.payload.folder === scan.folder) setProgress(e.payload);
    });
    return () => void off.then((f) => f());
  }, [scan.folder]);
  const fresh = scan.todo.filter((t) => t.status === "new").length;
  const changed = scan.todo.length - fresh;
  const running = progress !== null;
  useEffect(() => onRunning(running), [running, onRunning]);
  useEffect(() => () => onRunning(false), [onRunning]);
  const go = async (from: Element | null) => {
    setProgress({ folder: scan.folder, done: 0, total: scan.todo.length, name: "" });
    try {
      onDone(await api.kbFolderPlant(kb.uid, scan.folder, scan.todo.map((t) => t.path)), from);
    } catch (e) {
      ui.notify(String(e), "error");
      setProgress(null);
    }
  };
  const label = scan.todo.length ? `种进 ${scan.todo.length} 份` : scan.missing.length ? "标出丢失" : "都是最新的";
  return (
    <div className="kb-folder">
      <p className="kb-folder-head">{scan.name || scan.folder}</p>
      <p className="kb-folder-path">{scan.folder}</p>
      <p className="kb-folder-sum num">
        {[
          scan.todo.length > 0 && `要读 ${scan.todo.length}`,
          scan.known && scan.todo.length > 0 && `新 ${fresh} · 改 ${changed}`,
          scan.same > 0 && `没改 ${scan.same}`,
          scan.missing.length > 0 && `丢失 ${scan.missing.length}`,
        ]
          .filter(Boolean)
          .join(" · ")}
      </p>
      {/* 每种几份只在第一次导这个文件夹时列（再导时只关心要读的那几份） */}
      {scan.kinds.length > 0 && !scan.known && (
        <p className="kb-folder-kinds">
          {scan.kinds.map((k) => (
            <span key={k.label} className="kb-chip num">
              {k.label} {k.count}
            </span>
          ))}
        </p>
      )}
      {scan.todo.length > 0 && (
        <ul className="kb-folder-list" ref={listRef}>
          {scan.todo.map((t) => (
            <li key={t.path} className={progress && progress.name === t.rel.split("/").pop() ? "is-now" : ""}>
              <span className="truncate">{t.rel}</span>
              <em>{t.status === "changed" ? "改过" : t.format}</em>
            </li>
          ))}
        </ul>
      )}
      {scan.missing.length > 0 && (
        <details className="kb-folder-more">
          <summary>丢失 {scan.missing.length}</summary>
          <ul>
            {scan.missing.map((g) => (
              <li key={g.rel}>
                <span className="truncate">{g.rel}</span>
                <span>{g.title}</span>
              </li>
            ))}
          </ul>
        </details>
      )}
      {scan.skipped.length > 0 && (
        <details className="kb-folder-more">
          <summary>跳过 {scan.skipped.length}</summary>
          <ul>
            {scan.skipped.map((g) => (
              <li key={g.rel}>
                <span className="truncate">{g.rel}</span>
                <span>{g.why}</span>
              </li>
            ))}
          </ul>
        </details>
      )}
      {running && (
        <>
          <span className="prog-bar" aria-hidden="true">
            <i style={{ width: `${progress.total ? (progress.done / progress.total) * 100 : 0}%` }} />
          </span>
          <p className="kb-folder-now num">
            {progress.done} / {progress.total}
            {progress.name && `　${progress.name}`}
          </p>
        </>
      )}
      <div className="mt-4 flex justify-end gap-2">
        {running && (
          <button
            className="pith-button pith-button--quiet"
            disabled={stopping}
            onClick={() => {
              setStopping(true);
              void api.kbFolderStop();
            }}
          >
            {stopping ? "在停…" : "停下"}
          </button>
        )}
        <button className="pith-button pith-sweep" disabled={running || (!scan.todo.length && !scan.missing.length)} onClick={(e) => void go(e.currentTarget)}>
          {running ? "在种…" : label}
        </button>
      </div>
    </div>
  );
}

/** 导入文献库：本机 PDF（认不出 DOI 的让对话的默认模型读第一页）、网页文献页（有 PDF 网址就取回、种进这个库）；新条目可以放进一个集合 */
function ToLibrary({ kb, mats, onClose }: { kb: KnowledgeBase; mats: Material[]; onClose: (done: boolean) => void }) {
  const ui = useUi();
  const qc = useQueryClient();
  const nav = useNav();
  const cols = useQuery({ queryKey: ["collections"], queryFn: api.collectionsList });
  const [collection, setCollection] = useState("");
  const [busy, setBusy] = useState(false);
  const pdfs = mats.filter((m) => m.toLibrary === "pdf");
  const papers = mats.filter((m) => m.toLibrary === "paper");
  const run = async () => {
    setBusy(true);
    try {
      const got = await api.kbToLibrary(kb.uid, [...pdfs, ...papers].map((m) => m.uid), collection ? Number(collection) : null);
      await qc.invalidateQueries({ queryKey: ["materials"] });
      for (const k of ["items", "overview", "collections", "kbs", "item"]) void qc.invalidateQueries({ queryKey: [k] });
      // 导成的不报（卡片上有了「文献库」），没导成的才说后台给的原因
      const failed = got.filter((g) => g.status === "failed");
      const first = got.find((g) => g.item !== null)?.item ?? null;
      if (failed.length) ui.notify(failed.map((f) => f.note ?? f.title).join("；"), "error", first !== null ? { label: "去文献库", onClick: () => nav.openItem(first) } : undefined);
      onClose(true);
    } catch (e) {
      ui.notify(String(e), "error");
      setBusy(false);
    }
  };
  const flat = cols.data ?? [];
  const depth = (id: number | null, d = 0): number => {
    const c = flat.find((x) => x.id === id);
    return c && c.parentId !== null ? depth(c.parentId, d + 1) : d;
  };
  return (
    <Modal title="导入文献库" onClose={() => !busy && onClose(false)} width="w-[520px]">
      <div className="space-y-3">
        <ul className="kb-folder-list">
          {[...pdfs, ...papers].map((m) => (
            <li key={m.uid}>
              <span className="truncate">{m.title}</span>
              <em>{m.toLibrary === "pdf" ? "PDF" : "文献页"}</em>
            </li>
          ))}
        </ul>
        <label className="kb-to-col">
          <span>新条目放进</span>
          <Select value={collection} onChange={setCollection} title="集合">
            <option value="">不放</option>
            {flat.map((c) => (
              <option key={c.id} value={String(c.id)}>
                {"　".repeat(depth(c.id))}
                {c.name}
              </option>
            ))}
          </Select>
        </label>
        <div className="flex justify-end gap-2">
          <button className="pith-button pith-sweep" disabled={busy || !(pdfs.length + papers.length)} onClick={() => void run()}>
            {busy ? "在导…" : `导入 ${pdfs.length + papers.length} 份`}
          </button>
        </div>
      </div>
    </Modal>
  );
}
