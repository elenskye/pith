// 仅开发用：文献入库的假队列和盯着的文件夹。规则在 Rust（import/intake/、import/watch.rs），
// 这里只让 ?mock 看得到样子：行按时间走 queued → reading → completing → done，一行要你看（题名年份撞上已有的），一行出错（点了重试会好），
// 一行停在联网搜（search：还缺题录，OpenAlex 认不上、在付费搜索）。
// 入库好了的条目写进 mockIpc 的同一份假文献库（intakeLib 由 mockIpc 接上）。数据全是合成的。
import { emit } from "@tauri-apps/api/event";
import type { AskAnswer, AskCard, ChangeAnswer, IntakeRow, IntakeStatus, IntakeStep, WatchFolder } from "@/shared/ipc";

type Args = Record<string, unknown>;

/** 文献库那边（mockIpc 接上）：建一条带 PDF 的条目、看题名、挂一个 PDF */
export const intakeLib = {
  create: (_title: string, _creator: string, _year: string, _pdf: string | null, _extra: Record<string, string> = {}): number => 0,
  title: (_id: number): string => "",
  attach: (_id: number, _pdf: string): void => undefined,
  fill: (_id: number, _field: string, _value: string): void => undefined,
};

type Plan = "ok" | "fail" | "dup" | "same" | "search";
type MRow = {
  uid: string;
  label: string;
  kind: string;
  t0: number;
  plan: Plan;
  /** 认出来以后的题名、作者、年份 */
  found: { title: string; creator: string; year: string };
  /** 定下来的状态（要你看、出错、好了、跳过）；没定的按时间算 */
  fixed: IntakeStatus | null;
  reason: IntakeRow["reason"];
  error: string | null;
  itemId: number | null;
  /** 跳过的、重复的：已有的那条 */
  other: number | null;
  doneAt: number | null;
  pdf: string | null;
  updatedAt: string;
  /** 定下来的那一步（停在联网搜的那一行） */
  step?: IntakeStep;
};

const rows: MRow[] = [];
let seq = 0;
let seeded = false;
/** 拖进来过的文件名 → 那一行（同一份再拖一次就是 skipped） */
const uploaded = new Map<string, string>();
const now = () => Date.now();
const iso = () => new Date().toISOString();

function row(label: string, kind: string, plan: Plan, found: MRow["found"], extra: Partial<MRow> = {}): MRow {
  const r: MRow = { uid: `in-${++seq}`, label, kind, t0: now(), plan, found, fixed: null, reason: null, error: null, itemId: null, other: null, doneAt: null, pdf: kind === "pdf" ? label : null, updatedAt: iso(), ...extra };
  rows.push(r);
  return r;
}

/** 照时间往前走一格；定下来的（要你看、出错、好了）在这里写库 */
function advance(r: MRow) {
  if (r.fixed) return;
  const e = now() - r.t0;
  if (r.plan === "same") return void Object.assign(r, { fixed: "skipped", reason: "same_file", itemId: r.other, updatedAt: iso() });
  if (e < 2500) return;
  if (r.plan === "fail") return void Object.assign(r, { fixed: "failed", error: "PDF 打不开（可能坏了）", updatedAt: iso() });
  if (r.plan === "dup") return void Object.assign(r, { fixed: "needs_you", reason: "duplicate", updatedAt: iso() });
  if (r.plan === "search") return void Object.assign(r, { fixed: "completing", step: "search", updatedAt: iso() });
  if (e < 4500) return;
  r.itemId = intakeLib.create(r.found.title, r.found.creator, r.found.year, r.pdf, r.kind === "doi" ? { DOI: r.label } : {});
  Object.assign(r, { fixed: "done", doneAt: now(), updatedAt: iso() });
}

function statusOf(r: MRow): IntakeStatus {
  if (r.fixed) return r.fixed;
  const e = now() - r.t0;
  return e < 700 ? "queued" : e < 2500 ? "reading" : "completing";
}

function stepOf(r: MRow, status: IntakeStatus): IntakeStep {
  if (r.step) return r.step;
  if (status === "queued" || status === "reading") return "recognize";
  if (status === "completing") return "lookup";
  return status === "needs_you" ? "write" : "done";
}

function view(r: MRow): IntakeRow {
  const status = statusOf(r);
  // 在认的前一会儿只有文件名，认出来了换成题名
  const titled = status !== "queued" && (status !== "reading" || now() - r.t0 > 1500);
  return { uid: r.uid, label: r.label, kind: r.kind, status, step: stepOf(r, status), reason: r.reason, error: r.error, note: null, itemId: r.itemId, title: titled && r.plan !== "fail" ? r.found.title : null, updatedAt: r.updatedAt, nextTry: null };
}

const find = (uid: unknown) => rows.find((r) => r.uid === uid) ?? (() => { throw "找不到这一行"; })();
const live = () => rows.filter((r) => r.fixed !== "done" || now() - (r.doneAt ?? 0) < 10_000);

// 有没做完的行时每 0.5 秒看一遍，状态变了发 intake-changed（像 Rust 每改一行发一次）
let ticker: ReturnType<typeof setInterval> | null = null;
let last = "";
function tick() {
  rows.forEach(advance);
  const sig = live().map((r) => `${r.uid}:${statusOf(r)}`).join(",");
  if (sig !== last) {
    last = sig;
    void emit("intake-changed", null);
  }
  if (!rows.some((r) => !r.fixed) && ticker) {
    clearInterval(ticker);
    ticker = null;
  }
}
const wake = () => {
  if (!ticker) ticker = setInterval(tick, 500);
};

function seedIntake() {
  if (seeded) return;
  seeded = true;
  row("Becker 1964 - Human Capital.pdf", "pdf", "ok", { title: "Human Capital: A Theoretical and Empirical Analysis (synthetic)", creator: "Becker", year: "1964" });
  row("10.1000/synthetic.2024.17", "doi", "ok", { title: "城市青年就业的结构变化（合成）", creator: "陈晓", year: "2024" }, { t0: now() + 900 });
  row("效能感 2021.pdf", "pdf", "dup", { title: "公民政治效能感的测量与比较", creator: "张明", year: "2021" }, { other: 1, t0: now() - 2400 });
  row("scan-0042.pdf", "pdf", "fail", { title: "示例市劳动力调查（合成扫描件）", creator: "示例市统计局", year: "2019" }, { t0: now() - 2400 });
  row("working-paper-17.pdf", "pdf", "search", { title: "A Quiet Valley in the Northern Hills (synthetic)", creator: "Doe", year: "" }, { t0: now() - 2400 });
  wake();
}

/** 贴的字：BibTeX、RIS 一条一行；别的一行一个标识，有一个不像就都不收（真的规则在 Rust `queue.rs`） */
function fromText(text: string): MRow[] {
  const bib = [...text.matchAll(/@\w+\s*\{[^,]*,([\s\S]*?)(?=\n@|$)/g)];
  if (bib.length) return bib.map((m, i) => row(`BibTeX · ${i + 1}`, "record", "ok", { title: /title\s*=\s*[{"]([^}"]+)/i.exec(m[1])?.[1] ?? `BibTeX 记录 ${i + 1}`, creator: "", year: /year\s*=\s*[{"]?(\d{4})/i.exec(m[1])?.[1] ?? "" }, { t0: now() + i * 400 }));
  const ris = text.split(/^ER {2}-.*$/m).filter((x) => /^TY {2}- /m.test(x));
  if (ris.length) return ris.map((x, i) => row(`RIS · ${i + 1}`, "record", "ok", { title: /^TI {2}- (.+)$/m.exec(x)?.[1] ?? `RIS 记录 ${i + 1}`, creator: "", year: /^PY {2}- (\d{4})/m.exec(x)?.[1] ?? "" }, { t0: now() + i * 400 }));
  const toks = text.split(/\s+/).filter(Boolean);
  if (!toks.every((t) => /^https?:|10\.\d+\/|arxiv|^\d{4}\.\d{4,5}|^[\dxX-]{10,17}$/i.test(t))) return [];
  return toks.map((tok, i) => {
    const kind = /^https?:/i.test(tok) ? "url" : /10\.\d+\//.test(tok) ? "doi" : /arxiv|^\d{4}\.\d{4,5}/i.test(tok) ? "arxiv" : "isbn";
    const fail = tok.includes("missing");
    return row(tok, kind, fail ? "fail" : "ok", { title: kind === "isbn" ? "联网认出的示例图书（合成）" : `联网认出的示例文章（${tok.slice(0, 24)}）`, creator: "Doe", year: "2022" }, { t0: now() + i * 400 });
  });
}

const watches: WatchFolder[] = [
  { id: 1, path: "/Users/mock/Downloads", enabled: true, missing: false, since: "2026-12-06T08:00:00.000Z" },
  { id: 2, path: "/Volumes/U 盘/论文", enabled: false, missing: true, since: "2026-12-01T08:00:00.000Z" },
];
let watchSeq = 3;

export const intakeHandlers: Record<string, (a: Args) => unknown> = {
  intake_list: () => {
    seedIntake();
    rows.forEach(advance);
    return live().map(view);
  },
  intake_add: ({ paths, text }) => {
    const made: MRow[] = [];
    for (const p of (paths as string[] | null) ?? []) {
      const name = p.split("/").pop() ?? p;
      if (/\.(bib|ris)$/i.test(name)) for (let i = 1; i <= 3; i++) made.push(row(`${name} · ${i}`, "record", "ok", { title: `${name} 里的第 ${i} 条（合成）`, creator: "Doe", year: "2019" }, { t0: now() + made.length * 400 }));
      else if (!name.includes(".")) for (const f of ["a.pdf", "b.pdf"]) made.push(row(`${name}/${f}`, "pdf", "ok", { title: `文件夹里的示例 PDF（${f}）`, creator: "Doe", year: "2020" }, { t0: now() + made.length * 400 }));
      else made.push(row(name, "pdf", "ok", { title: name.replace(/\.[^.]+$/, ""), creator: "Doe", year: "2020" }));
    }
    if (typeof text === "string" && text.trim()) made.push(...fromText(text));
    wake();
    return made.map(view);
  },
  // 原始字节：mockIpc 把头里的名字一起交进来（{ bytes, name }）
  intake_upload: ({ bytes, name }) => {
    const n = String(name || "拖进来的.pdf");
    if ((bytes as Uint8Array | undefined)?.length === 0) throw "空文件";
    const before = uploaded.get(n);
    const had = before ? rows.find((r) => r.uid === before) : null;
    if (had?.itemId) {
      const r = row(n, "pdf", "same", had.found, { other: had.itemId });
      advance(r);
      wake();
      return view(r);
    }
    const r = row(n, "pdf", "ok", { title: n.replace(/\.[^.]+$/, ""), creator: "Doe", year: "2020" });
    uploaded.set(n, r.uid);
    wake();
    return view(r);
  },
  intake_retry: ({ uid }) => {
    const r = find(uid);
    if (r.fixed !== "failed") throw "这一行没出错";
    Object.assign(r, { t0: now(), plan: "ok", fixed: null, error: null, updatedAt: iso() });
    wake();
    return view(r);
  },
  intake_dismiss: ({ uid }) => {
    const r = find(uid);
    if (!["failed", "skipped", "needs_you"].includes(statusOf(r))) throw "还在做，不能收起";
    rows.splice(rows.indexOf(r), 1);
    void emit("intake-changed", null);
    return null;
  },
  intake_card: ({ uid }): AskCard => {
    const r = find(uid);
    if (statusOf(r) !== "needs_you") throw "这一行不用你看";
    const target = intakeLib.title(r.other ?? 1);
    return {
      kind: "change",
      id: `intake-${r.uid}`,
      tool: "intake",
      title: `可能重复 · ${target}`,
      questions: [],
      changes: [
        { id: "pdf", target, field: "PDF", before: null, after: r.label },
        { id: "f:ISSN", target, field: "ISSN", before: null, after: "1000-0000" },
      ],
    };
  },
  // 勾了的：并进已有那条（挂 PDF、补空字段）；全不勾：另起一条
  intake_answer: ({ uid, answer }) => {
    const r = find(uid);
    if (statusOf(r) !== "needs_you") throw "这一行不用你看了";
    const a = answer as ChangeAnswer | AskAnswer;
    const merge = "kind" in a && a.kind === "change" && a.checked.length > 0;
    if (merge) {
      if (a.checked.includes("pdf") && r.pdf) intakeLib.attach(r.other!, r.pdf);
      if (a.checked.includes("f:ISSN")) intakeLib.fill(r.other!, "ISSN", "1000-0000");
      r.itemId = r.other;
    } else r.itemId = intakeLib.create(r.found.title, r.found.creator, r.found.year, r.pdf);
    Object.assign(r, { fixed: "done", reason: null, doneAt: now(), updatedAt: iso() });
    void emit("intake-changed", null);
    return view(r);
  },
  watch_list: () => watches.map((w) => ({ ...w })),
  watch_add: ({ path }) => {
    const p = String(path);
    if (/\/Zotero(\/|$)/.test(p)) throw "不盯 Zotero 的文件夹";
    if (watches.some((w) => w.path === p)) throw "已经在盯了";
    const w: WatchFolder = { id: watchSeq++, path: p, enabled: true, missing: false, since: iso() };
    watches.push(w);
    return { ...w };
  },
  watch_remove: ({ id }) => {
    const k = watches.findIndex((w) => w.id === id);
    if (k >= 0) watches.splice(k, 1);
    return null;
  },
  watch_set: ({ id, enabled }) => {
    const w = watches.find((x) => x.id === id);
    if (w) w.enabled = !!enabled;
    return null;
  },
};
