// 置顶搜索窗：Word 里点 Add/Edit Citation 时 Pith 打开它；选文献、填页码，回车插入。点已选的那条，填前缀、后缀，勾省作者。
// 窗口由 Rust 创建、显示、藏起；每次打开 Rust 发 picker-open 事件带上这一次（新插入 / 编辑已有引文的预填）。
// 键盘：输入即搜；↑↓ 选、回车加入；搜索框空着时回车 = 插入；⌘回车 = 插入；Esc（或右下的 ×）= 取消。
import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { BookOpen, CornerDownLeft, LoaderCircle, Search, Trash2, X } from "lucide-react";
import { api, type CiteRef, type PickerSession, type PickInfo } from "@/shared/ipc";
import { composing } from "@/shared/ime";

type Chosen = { cite: CiteRef; info: PickInfo };

/** 填了前缀、后缀或勾了省作者：一打开就摊开，不藏着 */
const affixed = (c: CiteRef) => !!(c.prefix || c.suffix || c["suppress-author"]);

function Meta({ info }: { info: PickInfo }) {
  const bits = [info.creators, info.year ? String(info.year) : "", info.container ?? ""].filter(Boolean);
  return <span className="truncate t-small text-muted-foreground">{bits.join(" · ") || "（无作者、年份）"}</span>;
}

export function PickerApp() {
  const [session, setSession] = useState<PickerSession | null>(null);
  const [chosen, setChosen] = useState<Chosen[]>([]);
  const [opened, setOpened] = useState<Set<string>>(new Set());
  const [q, setQ] = useState("");
  const [results, setResults] = useState<PickInfo[]>([]);
  const [active, setActive] = useState(0);
  const [searching, setSearching] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const input = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const seq = useRef(0);

  const start = useCallback((s: PickerSession | null) => {
    setSession(s);
    setChosen(s?.items ?? []);
    setOpened(new Set(s?.items.filter((i) => affixed(i.cite)).map((i) => i.cite.id)));
    setQ("");
    setActive(0);
    setError(null);
    setTimeout(() => input.current?.focus(), 30);
  }, []);

  // 窗口第一次加载：取当前这一次；之后每次打开 Rust 发事件
  useEffect(() => {
    api.pickerSession().then(start, (e) => setError(String(e)));
    const un = listen<PickerSession>("picker-open", (e) => start(e.payload));
    return () => {
      un.then((f) => f());
    };
  }, [start]);

  // 搜索（输入停一下再查；只认最后一次的结果）
  useEffect(() => {
    const n = ++seq.current;
    setSearching(true);
    const t = setTimeout(
      () => {
        api.pickerSearch(q).then(
          (r) => {
            if (n !== seq.current) return;
            setResults(r);
            setActive(0);
            setSearching(false);
          },
          (e) => {
            if (n !== seq.current) return;
            setError(String(e));
            setSearching(false);
          },
        );
      },
      q ? 120 : 0,
    );
    return () => clearTimeout(t);
  }, [q, session?.id]);

  useEffect(() => {
    list.current?.querySelector(`[data-i="${active}"]`)?.scrollIntoView({ block: "nearest" });
  }, [active]);

  const finish = async (done: Parameters<typeof api.pickerDone>[1]) => {
    if (!session) return;
    const id = session.id;
    setSession(null);
    await api.pickerDone(id, done);
  };
  const cancel = () => finish({ kind: "cancel" });
  const insert = () => {
    if (!chosen.length) return;
    finish({ kind: "items", items: chosen.map((c) => tidy(c.cite)) });
  };
  const add = (info: PickInfo | undefined) => {
    if (!info) return;
    setChosen((cs) => (cs.some((c) => c.cite.id === info.uid) ? cs : [...cs, { cite: { id: info.uid }, info }]));
    setQ("");
    input.current?.focus();
  };
  const setCite = (i: number, patch: Partial<CiteRef>) => setChosen((cs) => cs.map((c, k) => (k === i ? { ...c, cite: { ...c.cite, ...patch } } : c)));
  const toggle = (id: string) =>
    setOpened((o) => {
      const next = new Set(o);
      if (!next.delete(id)) next.add(id);
      return next;
    });
  const enterInserts = (e: React.KeyboardEvent) => {
    if (e.key !== "Enter" || composing(e.nativeEvent)) return;
    e.preventDefault();
    insert();
  };
  const remove = (i: number) => setChosen((cs) => cs.filter((_, k) => k !== i));

  const onKey = (e: React.KeyboardEvent) => {
    if (composing(e.nativeEvent)) return;
    if (e.key === "Escape") {
      e.preventDefault();
      cancel();
    } else if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
      e.preventDefault();
      insert();
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      setActive((a) => Math.min(a + 1, results.length - 1));
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setActive((a) => Math.max(a - 1, 0));
    } else if (e.key === "Enter") {
      e.preventDefault();
      if (q.trim() || !chosen.length) add(results[active]);
      else insert();
    }
  };

  if (!session) {
    return (
      <div className="flex h-full items-center justify-center t-small text-muted-foreground">
        {error ?? <LoaderCircle size={16} className="st-spin" />}
      </div>
    );
  }

  const chosenIds = new Set(chosen.map((c) => c.cite.id));

  return (
    <div className="flex h-full flex-col bg-background t-ui text-foreground" onKeyDown={(e) => e.key === "Escape" && !composing(e.nativeEvent) && (e.preventDefault(), cancel())}>
      <div className="flex items-center gap-2 border-b px-3 py-2">
        <Search size={15} className="shrink-0 text-muted-foreground" />
        <input
          ref={input}
          value={q}
          onChange={(e) => setQ(e.target.value)}
          onKeyDown={onKey}
          placeholder="搜索"
          className="selectable min-w-0 flex-1 bg-transparent py-1 t-ui outline-none placeholder:text-muted-foreground"
        />
        {searching && <LoaderCircle size={14} className="shrink-0 st-spin text-muted-foreground" />}
      </div>

      <div ref={list} className="min-h-0 flex-1 overflow-y-auto py-1">
        {results.length === 0 && !searching && <p className="empty-note px-4 py-6 text-center">没有</p>}
        {!q && results.length > 0 && <p className="px-3 pt-1 pb-0.5 t-tiny text-muted-foreground">最近</p>}
        {results.map((r, i) => (
          <button
            key={r.uid}
            data-i={i}
            onMouseMove={() => setActive(i)}
            onClick={() => add(r)}
            className={`flex w-full flex-col items-start px-3 py-1.5 text-left ${i === active ? "bg-accent text-accent-foreground" : ""} ${chosenIds.has(r.uid) ? "opacity-50" : ""}`}
          >
            <span className="w-full truncate">{r.title}</span>
            <Meta info={r} />
          </button>
        ))}
      </div>

      <div className="border-t bg-sidebar px-3 py-2">
        {chosen.length > 0 && (
          <ul className="mb-2 max-h-48 space-y-1 overflow-y-auto">
            {chosen.map((c, i) => (
              <li key={c.cite.id} className="flex flex-wrap items-center gap-2 rounded-md border bg-background px-2 py-1">
                <BookOpen size={13} className="shrink-0 text-muted-foreground" />
                <button onClick={() => toggle(c.cite.id)} aria-expanded={opened.has(c.cite.id)} className="flex min-w-0 flex-1 flex-col text-left">
                  <span className="w-full truncate t-small">{c.info.title}</span>
                  <span className="w-full truncate t-tiny text-muted-foreground">
                    {c.info.inTrash ? "回收站 · " : !c.info.inLibrary ? "不在库里 · " : ""}
                    {[c.info.creators, c.info.year].filter(Boolean).join(" · ")}
                  </span>
                </button>
                <label className="flex shrink-0 items-center gap-1 t-tiny text-muted-foreground">
                  {c.cite.label === "paragraph" ? "段落" : "页码"}
                  <input
                    value={c.cite.locator ?? ""}
                    onChange={(e) => setCite(i, { locator: e.target.value })}
                    onKeyDown={enterInserts}
                    placeholder="如 17"
                    className="selectable w-20 rounded border bg-background px-1.5 py-0.5 t-small text-foreground outline-none focus:border-ring"
                  />
                </label>
                <button onClick={() => remove(i)} aria-label="去掉" className="shrink-0 rounded p-0.5 text-muted-foreground hover:bg-muted">
                  <X size={13} />
                </button>
                {opened.has(c.cite.id) && (
                  <div className="flex w-full items-center gap-3 pl-5 t-tiny text-muted-foreground">
                    {(["prefix", "suffix"] as const).map((k) => (
                      <label key={k} className="flex items-center gap-1">
                        {k === "prefix" ? "前缀" : "后缀"}
                        <input
                          value={c.cite[k] ?? ""}
                          onChange={(e) => setCite(i, { [k]: e.target.value })}
                          onKeyDown={enterInserts}
                          className="selectable w-24 rounded border bg-background px-1.5 py-0.5 t-small text-foreground outline-none focus:border-ring"
                        />
                      </label>
                    ))}
                    <label className="flex items-center gap-1">
                      <input type="checkbox" className="pith-check" checked={!!c.cite["suppress-author"]} onChange={(e) => setCite(i, { "suppress-author": e.target.checked })} />
                      省作者
                    </label>
                  </div>
                )}
              </li>
            ))}
          </ul>
        )}
        <div className="flex items-center gap-2">
          {session.editing && (
            <button onClick={() => finish({ kind: "remove" })} className="flex items-center gap-1 rounded-md px-2 py-1 t-small text-destructive hover:bg-muted">
              <Trash2 size={13} />
              删除
            </button>
          )}
          <span className="flex-1 truncate t-tiny text-muted-foreground">{error}</span>
          <button onClick={cancel} aria-label="取消" className="shrink-0 rounded p-0.5 text-muted-foreground hover:bg-muted">
            <X size={16} />
          </button>
          <button
            onClick={insert}
            disabled={!chosen.length}
            className="flex items-center gap-1 rounded-md bg-primary px-3 py-1 t-small text-primary-foreground disabled:opacity-50"
          >
            {session.editing ? "更新引文" : "插入引文"}
            <CornerDownLeft size={12} />
          </button>
        </div>
      </div>
    </div>
  );
}

/** 交出去的：空着的不带。页码去掉两头的空格，前后缀照打的留着（空格可能是有意的） */
function tidy({ locator, label, prefix, suffix, "suppress-author": suppress, ...rest }: CiteRef): CiteRef {
  const out: CiteRef = { ...rest };
  if (locator?.trim()) {
    out.locator = locator.trim();
    if (label) out.label = label;
  }
  if (prefix?.trim()) out.prefix = prefix;
  if (suffix?.trim()) out.suffix = suffix;
  if (suppress) out["suppress-author"] = true;
  return out;
}
