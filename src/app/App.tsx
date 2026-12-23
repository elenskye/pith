// 外框：顶栏（Logo + 脉、思维导图、实验、文献库、设置）下面是一屏。
// 打开 Pith 就是对话；对话历史没有按钮，⌘\ 或两指往右滑叫出来（枝桠）；文献库里两指往右滑叫出的是标签树；⌘K 去任何地方。
// 阅读 PDF 时阅读器占满窗口，各屏只是藏起来，返回就回到原样。
import { Component, lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { LoaderCircle, TriangleAlert } from "lucide-react";
import { listen } from "@tauri-apps/api/event";
import { api } from "@/shared/ipc";
import { INK_READY } from "@/shared/theme";
import { AFTER_CHANGE, UiProvider, useUi } from "@/shared/ui";
import { ReadContext, ReadFileContext } from "@/reader/useRead";
import { MetadataProvider } from "@/metadata/MetadataProvider";
import { NavContext, type BookLanding, type ChatTarget, type Draft, type LibRequest, type MaiRequest, type Nav, type Screen, type SetSection } from "@/app/nav";
import { TopBar } from "@/app/TopBar";
import { flushAll } from "@/app/flush";
import { History } from "@/app/History";
import { Palette } from "@/app/Palette";
import { ChatScreen } from "@/chat/ChatScreen";
import { useChatNotices } from "@/chat/notify";
import { SourcePanel } from "@/source/SourcePanel";
import { LibraryScreen } from "@/library/LibraryScreen";
import { SettingsScreen } from "@/settings/SettingsScreen";
import { McpAskCard } from "@/settings/PithToolsPage";
import { MaiScreen } from "@/mai/MaiScreen";
import { composing } from "@/shared/ime";

// 阅读器连同 pdf.js 单独打包，第一次阅读时才加载
const MapScreen = lazy(() => import("@/tmap/MapScreen"));
const LabScreen = lazy(() => import("@/lab/LabScreen"));
const Reader = lazy(() => import("@/reader/Reader"));
// Markdown 阅读器连同解析库、公式库也单独打包
const NotePanel = lazy(() => import("@/note/NotePanel"));

export function App() {
  return (
    <UiProvider>
      <Shell />
    </UiProvider>
  );
}

function Shell() {
  const ui = useUi();
  const { notify } = ui;
  const qc = useQueryClient();
  const [screen, setScreen] = useState<Screen>("chat");
  const [chat, setChat] = useState<ChatTarget>(null);
  const [maiRequest, setMaiRequest] = useState<MaiRequest>();
  const [setSection, setSetSection] = useState<SetSection>("agent");
  // over：在阅读器里打开的（阅读器的 AI 侧栏点了别的原文的编号），盖在阅读器上；别的照旧藏在阅读器后面
  const [source, setSource] = useState<{ material: string; passage: number | null; over?: boolean } | null>(null);
  const sourceTrigger = useRef<HTMLElement | null>(null);
  // 右侧的 Markdown 阅读器：不挡着左边（脉照样能点，点了换一篇）；从它打开的原文盖在上面，关了回到它。over 同上
  const [note, setNote] = useState<{ target: string; quote?: string; n: number; over: boolean } | null>(null);
  const noteTrigger = useRef<HTMLElement | null>(null);
  const noteRequest = useRef(0);
  const bookRequest = useRef(0);
  const [libRequest, setLibRequest] = useState<LibRequest | null>(null);
  const [side, setSide] = useState(false);
  const [tags, setTags] = useState(false);
  const [palette, setPalette] = useState(false);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [reading, setReading] = useState<number | null>(null);
  // 打开到哪一页（搜索命中 PDF 里的字、引用点开时）；null 回到上次读到的地方。passage：亮出原文的这一段（1.2.0 第 3 期）
  const [readPage, setReadPage] = useState<number | null>(null);
  const [readMark, setReadMark] = useState<number | null>(null);
  // 原文层的本机 PDF（1.3.0 第 5 期）：reading 记 0，readFile 记本机文件 id
  const [readFileId, setReadFileId] = useState<number | null>(null);
  const read = useCallback((id: number, page?: number, passage?: number) => {
    setSource((s) => s && { ...s, over: false });
    setNote((n) => n && { ...n, over: false });
    setReadPage(page ?? null);
    setReadMark(passage ?? null);
    setReadFileId(null);
    setReading(id);
  }, []);
  const readFile = useCallback((file: number, page?: number, passage?: number) => {
    setSource((s) => s && { ...s, over: false });
    setNote((n) => n && { ...n, over: false });
    setReadPage(page ?? null);
    setReadMark(passage ?? null);
    setReadFileId(file);
    setReading(0);
  }, []);
  const [lakeAt, setLakeAt] = useState<{ x: number; y: number; n: number; run: boolean } | null>(null);
  const info = useQuery({ queryKey: ["appInfo"], queryFn: api.appInfo });

  const go = useCallback((s: Screen) => {
    setScreen(s);
    setMaiRequest(undefined);
    setSource(null);
    setNote(null);
    setSide(false);
    setTags(false);
  }, []);

  const closeSource = useCallback(() => {
    setSource(null);
    const trigger = sourceTrigger.current;
    sourceTrigger.current = null;
    requestAnimationFrame(() => trigger?.focus({ preventScroll: true }));
  }, []);

  const openNote = useCallback((target: string, quote?: string) => {
    if (!note) noteTrigger.current = document.activeElement as HTMLElement | null;
    setSource(null);
    setNote({ target, quote, n: ++noteRequest.current, over: reading !== null });
  }, [note, reading]);
  const closeNote = useCallback(() => {
    setNote(null);
    const trigger = noteTrigger.current;
    noteTrigger.current = null;
    requestAnimationFrame(() => trigger?.focus({ preventScroll: true }));
  }, []);

  const openBook = useCallback((text: string, title: string, landing?: BookLanding) => {
    setReading(null);
    setChat({ kind: "book", text, title, request: ++bookRequest.current, landing });
    go("chat");
  }, [go]);
  const openSource = useCallback((material: string, passage: number | null = null) => {
    if (!source) sourceTrigger.current = document.activeElement as HTMLElement | null;
    setSource({ material, passage, over: reading !== null });
  }, [source, reading]);

  // 换配色：五圈波纹（2.3 秒）。整页的水面扭曲（SVG 滤镜）在 WebKit 里每帧要 100 毫秒，1.0.3 拿掉了；
  // 颜色从点的地方洇开在 shared/theme 的 saveLook（View Transitions）。波纹先摆好，等洇开真的开始（INK_READY）才漾开
  const lakeN = useRef(0);
  const lake = useCallback((x: number, y: number) => {
    if (matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    const n = ++lakeN.current;
    setLakeAt({ x, y, n, run: false });
    const go = () => {
      setLakeAt((l) => (l && l.n === n ? { ...l, run: true } : l));
      setTimeout(() => setLakeAt((l) => (l && l.n === n ? null : l)), 2400);
    };
    window.addEventListener(INK_READY, go, { once: true });
  }, []);

  const nav: Nav = useMemo(
    () => ({
      screen,
      go,
      chat,
      openChat: (t) => {
        setChat(t);
        setSource(null);
        setNote(null);
        setScreen("chat");
        setSide(false);
      },
      openMai: (request) => {
        go("mai");
        setMaiRequest(request);
      },
      // 导图页进来时先开点名的这张（tmap/source.ts 读 pith.map.request）；真打开了才记成「上次打开的图」
      openMap: (name) => {
        sessionStorage.setItem("pith.map.request", name);
        go("map");
      },
      // 同上，lab/LabScreen.tsx 读；已经停在实验页的靠这个事件知道
      openLab: (lab, shot) => {
        sessionStorage.setItem("pith.lab.request", JSON.stringify({ lab, shot }));
        go("lab");
        window.dispatchEvent(new Event("pith:open-lab"));
      },
      setSection,
      openSettings: (s) => {
        setSetSection(s);
        go("set");
      },
      openSource,
      openNote,
      openBook,
      openPassage: ({ material, passage, book }) => {
        if (!book) openSource(material, passage);
        else if (book.original) {
          openBook(book.original.text, "", { unit: book.original.unit, seq: book.seq, translation: book.text });
        } else openBook(book.text, book.title, { unit: book.unit, seq: book.seq });
      },
      openLibrary: (r) => {
        setLibRequest(r);
        go("lib");
      },
      openItem: (id) => {
        setLibRequest({ kind: "item", id });
        go("lib");
      },
      side,
      setSide,
      tags,
      openPalette: () => setPalette(true),
      lake,
      say: (text) => ui.notify(text),
      draft,
      compose: setDraft,
    }),
    [screen, go, chat, setSection, openSource, openNote, openBook, side, tags, lake, ui, draft],
  );

  // Pith 不在前台时弹了 ASK 卡、长的一回做完：发系统通知，回来时打开那段对话
  const openChatFromNotice = useCallback(
    (uid: string) => {
      setReading(null);
      setChat({ kind: "chat", uid });
      go("chat");
    },
    [go],
  );
  useChatNotices(openChatFromNotice);

  // ⌘K 去任何地方；⌘\ 对话历史；⌘N 新对话；Esc 收起
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (composing(e)) return;
      const mod = e.metaKey || e.ctrlKey;
      if (reading !== null && !source?.over && !note?.over) return;
      if (source) {
        if (e.key === "Escape" && !e.defaultPrevented) closeSource();
        return;
      }
      // ⌘K、弹窗、菜单开着，或正在框里打字：Esc 先归它们
      if (note && e.key === "Escape" && !e.defaultPrevented && !palette && !(e.target as HTMLElement | null)?.closest("input, textarea, .pith-menu, .pith-dialog")) {
        closeNote();
        return;
      }
      if (reading !== null) return;
      if (mod && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setPalette((p) => !p);
      } else if (mod && e.key === "\\") {
        e.preventDefault();
        setScreen("chat");
        setSide((s) => !s);
      } else if (mod && e.key.toLowerCase() === "n" && !e.shiftKey) {
        e.preventDefault();
        nav.openChat(null);
      } else if (e.key === "Escape" && side) {
        setSide(false);
      } else if (e.key === "Escape" && tags && !(e.target as HTMLElement | null)?.closest("input, textarea, .pith-menu")) {
        setTags(false);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [reading, source, closeSource, note, closeNote, palette, side, tags, nav]);

  // 两指横滑：横向比纵向大、累计过 60 才算，一次锁 0.6 秒；手指往右（自然滚动下 deltaX 为负）叫出来，往左收起。
  // 文献库里叫出的是标签树，别处是对话历史。输入框里、能横向滚动的地方（集合那一栏）不算。
  const screenRef = useRef(screen);
  screenRef.current = screen;
  useEffect(() => {
    let acc = 0;
    let locked = 0;
    const onWheel = (e: WheelEvent) => {
      if (reading !== null || source || Math.abs(e.deltaX) <= Math.abs(e.deltaY)) return;
      const t = e.target as HTMLElement | null;
      if (t?.closest("input, textarea, [contenteditable], .tabs, .no-swipe")) return;
      // 只有 auto、scroll 能横滚；clip、hidden 的（.lib 藏着面板，宽过窗口）不算，不然整个文献库都叫不出标签树
      for (let el = t; el && el !== document.body; el = el.parentElement) {
        if (el.scrollWidth > el.clientWidth + 1 && /^(auto|scroll)$/.test(getComputedStyle(el).overflowX)) return;
      }
      const now = Date.now();
      if (now < locked) return;
      acc += e.deltaX;
      if (Math.abs(acc) < 60) return;
      const open = acc < 0;
      acc = 0;
      locked = now + 600;
      if (screenRef.current === "lib") setTags(open);
      else if (open) {
        setScreen("chat");
        setSide(true);
      } else setSide(false);
    };
    window.addEventListener("wheel", onWheel, { passive: true });
    return () => window.removeEventListener("wheel", onWheel);
  }, [reading, source]);

  // 后台入库（盯着的文件夹、原件扫描）随时会改库：在哪一屏都记下，回到文献库看到的是新的
  useEffect(() => {
    const offs = [
      listen("studio-changed", () => void qc.invalidateQueries({ queryKey: ["graph"] })),
      // 原文层对上了 Sources（放进、改过、挪走的原件）：脉页和对话右栏的局部脉重新取
      listen("source-layer-synced", () => void qc.invalidateQueries({ queryKey: ["graph"] })),
      listen("intake-changed", () => void qc.invalidateQueries({ queryKey: ["intake"] })),
      listen("library-changed", () => {
        for (const k of AFTER_CHANGE) void qc.invalidateQueries({ queryKey: [k] });
        void qc.invalidateQueries({ queryKey: ["graph"] });
      }),
    ];
    return () => {
      for (const off of offs) void off.then((f) => f()).catch(() => {});
    };
  }, [qc]);

  // 退出前 Rust 发 app:flush：登记的存盘都跑完再回话
  useEffect(() => {
    const off = listen("app:flush", async () => {
      const ok = await flushAll();
      if (!ok) notify("有内容没存上。");
      try { await api.appFlushed(ok); } catch {}
    });
    return () => void off.then((f) => f()).catch(() => {});
  }, [notify]);

  // 文献库附件上「解析成文本」存好后、点「打开书」、⌘K 里点一本书：打开那本书
  useEffect(() => {
    const open = async (e: Event) => {
      const uid = (e as CustomEvent<string>).detail;
      const t = (await api.conceptTextsList()).find((x) => x.uid === uid);
      openBook(uid, t?.title || t?.itemTitle || "");
    };
    window.addEventListener("pith:open-concept", open);
    return () => window.removeEventListener("pith:open-concept", open);
  }, [openBook]);

  // 库被整个换掉（恢复）：各屏回到起点，留在设置页看结果
  const afterRestore = useCallback(() => {
    setReading(null);
    setChat(null);
    setSource(null);
    setNote(null);
    setLibRequest(null);
    void qc.invalidateQueries();
  }, [qc]);

  // 联网补全一轮结束后「去确认」：文献库里的「待确认的补全」
  const toReview = useCallback(() => {
    setReading(null);
    setLibRequest({ kind: "review" });
    go("lib");
  }, [go]);

  return (
    <NavContext.Provider value={nav}>
      <MetadataProvider onReview={toReview}>
        <ReadContext.Provider value={read}>
          <ReadFileContext.Provider value={readFile}>
            {reading !== null && (
              <div className="flex h-full flex-col">
                <ReaderBoundary key={readFileId !== null ? `kb-${readFileId}` : reading} onClose={() => setReading(null)}>
                  <Suspense fallback={<LoaderCircle size={18} className="st-spin m-auto text-muted-foreground" aria-label="加载" />}>
                    <Reader
                      attachmentId={reading}
                      file={readFileId ?? undefined}
                      page={readPage ?? undefined}
                      passage={readMark ?? undefined}
                      onClose={() => setReading(null)}
                      onShowItem={(id) => {
                        setReading(null);
                        nav.openItem(id);
                      }}
                      onOpenAttachment={(id) => read(id)}
                    />
                  </Suspense>
                </ReaderBoundary>
              </div>
            )}
            <div className={`app ${side && screen === "chat" ? "is-side" : ""}`} style={reading !== null ? { display: "none" } : undefined} inert={!!source}>
              <TopBar />
              {info.data?.startupError && (
                <div className="startup-error">
                  <TriangleAlert size={16} className="mt-0.5 shrink-0" />
                  <span className="selectable">数据库没有打开：{info.data.startupError}</span>
                </div>
              )}
              <main className="screen">
                {screen === "chat" && (
                  <>
                    <ChatScreen />
                    <History />
                  </>
                )}
                {screen === "lib" && <LibraryScreen request={libRequest} onDone={() => setLibRequest(null)} />}
                {screen === "mai" && <MaiScreen request={maiRequest} />}
                {screen === "map" && <Suspense fallback={null}><MapScreen /></Suspense>}
                {screen === "lab" && <Suspense fallback={null}><LabScreen /></Suspense>}
                {screen === "set" && <SettingsScreen onRestored={afterRestore} />}
              </main>
            </div>
            {lakeAt && (
              <div key={lakeAt.n} className="lake-layer">
                <svg className={`pith-lake ${lakeAt.run ? "is-in" : ""}`} style={{ left: lakeAt.x, top: lakeAt.y }} viewBox="-20 -20 40 40" aria-hidden="true">
                  {[1, 2, 3, 4, 5].map((k) => (
                    <g key={k}>
                      <circle className={`rg rg${k}`} r="10" />
                      <circle className={`rh rh${k}`} r="10.6" />
                    </g>
                  ))}
                </svg>
              </div>
            )}
            {note && (
              <Suspense fallback={null}>
                <NotePanel request={note} hidden={reading !== null && !note.over} covered={!!source} onClose={closeNote} />
              </Suspense>
            )}
            {source && (
              <SourcePanel key={JSON.stringify([source.material, source.passage])} material={source.material} passage={source.passage} hidden={reading !== null && !source.over} onClose={closeSource} />
            )}
            {(reading !== null || screen !== "set" || setSection !== "pith-tools") && <McpAskCard floating />}
            <Palette open={palette} onClose={() => setPalette(false)} />
          </ReadFileContext.Provider>
        </ReadContext.Provider>
      </MetadataProvider>
    </NavContext.Provider>
  );
}

/** 阅读器出了意外错误时只关掉阅读器，别的照常（不让整个窗口变空白） */
class ReaderBoundary extends Component<{ onClose: () => void; children: React.ReactNode }, { error: string | null }> {
  state = { error: null as string | null };
  static getDerivedStateFromError(e: unknown) {
    return { error: String((e as Error)?.message ?? e) };
  }
  render() {
    if (this.state.error === null) return this.props.children;
    return (
      <div className="empty">
        <p>阅读器出错了</p>
        <p className="selectable mt-1 t-small">{this.state.error}</p>
        <button onClick={this.props.onClose} className="pith-button pith-button--quiet">
          返回
        </button>
      </div>
    );
  }
}
