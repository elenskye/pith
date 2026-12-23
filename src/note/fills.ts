// 一份待办、问卷的存盘队列：一处一处按次序写。跟着文件走，面板关了、再打开都是同一条。
import type { Fill, NoteDoc } from "../shared/ipc.ts";
import { spots, where, type Spot } from "./form.ts";

/** `note_read`、`note_fill` 的「找不到」 */
const GONE = "找不到文件。";

type Env = {
  write: (path: string, rev: string, op: Fill) => Promise<NoteDoc>;
  /** 按路径或编号读 */
  read: (target: string) => Promise<NoteDoc>;
  /** 文件改了名：从 `from` 到 `doc.path` */
  moved: (from: string, doc: NoteDoc) => void;
  /** 写好了一处，新的那份 */
  done: (doc: NoteDoc) => Promise<unknown>;
  /** 写不进：说一声 */
  fail: (error: unknown) => void;
  /** 停下来了：重读一遍，写的时候别处改的跟上 */
  idle: () => void;
};
/** 正在打的一段：`edit` 是改到第几回，`sent` 是交出去的那一回，`held` 是光标还在里面 */
type Draft = { spot: Spot; text: string; edit: number; sent: number; saved: boolean; held: boolean; rev: string };
type Job = { op: Fill; rev: string; draft?: Draft; edit?: number };

export class FormQueue {
  private jobs: Job[] = [];
  private drafts = new Map<string, Draft>();
  /** 换了一份以后认不准原来那处的字：留着不写，等站主取走或丢掉 */
  lost: Draft[] = [];
  /** 自己写的：旧版本 → 新版本。界面上看着旧版本点的，照这个认到最新；别处改过的接不上，Rust 就不写 */
  private next = new Map<string, string>();
  /** 刚写好、画面还没换上的那一步 */
  private wrote: [string, string] | null = null;
  /** 这一轮存盘里有勾选、提交没写进 */
  private missed = false;
  private heard = new Set<() => void>();
  private timer: ReturnType<typeof setTimeout> | undefined;
  private running: Promise<void> | null = null;
  path: string;
  readonly id: string | null;
  /** 改名以前的路径：画面还没换过来时照样认得 */
  private was = new Set<string>();
  /** 编号一样、却是另一份的（访达里复制的） */
  private apart = new Set<string>();
  env: Env;
  version = 0;

  constructor(path: string, id: string | null, env: Env) {
    this.path = path;
    this.id = id;
    this.env = env;
  }

  subscribe = (f: () => void) => {
    this.heard.add(f);
    return () => { this.heard.delete(f); };
  };
  snapshot = () => this.version;
  private changed() {
    this.version++;
    for (const f of this.heard) f();
  }

  private tip(rev: string): string {
    for (let to = this.next.get(rev); to !== undefined; to = this.next.get(rev)) rev = to;
    return rev;
  }

  owns({ path, id }: Pick<NoteDoc, "path" | "id">) {
    return id === this.id && (path === this.path || this.was.has(path));
  }

  /** 还没写好、画面上先垫着的 */
  waiting(rev: string): Fill[] {
    return this.jobs.filter((j) => this.tip(j.rev) === rev).map((j) => j.op);
  }
  draft(id: string): string | undefined {
    return this.drafts.get(id)?.text;
  }

  fill(rev: string, op: Fill) {
    this.commit();
    if (op.op === "submit" && this.lost.length) return this.env.fail("有段字没存上，取走或丢掉再交。");
    this.push({ op, rev });
  }

  /** 打字：停一下就存 */
  type(spot: Spot, text: string, rev: string) {
    const d = this.drafts.get(spot.id) ?? { edit: 0, sent: 0 };
    this.drafts.set(spot.id, Object.assign(d, { spot, text, rev, edit: d.edit + 1, saved: false, held: true }));
    this.later();
    this.changed();
  }
  /** 光标离开了这一格 */
  leave(id: string) {
    const d = this.drafts.get(id);
    if (!d) return;
    d.held = false;
    if (d.saved) this.drafts.delete(id);
    else this.commit();
    this.changed();
  }
  /** 认不准的那段不要了 */
  drop(d: Draft) {
    this.lost = this.lost.filter((x) => x !== d);
    this.changed();
  }
  private later() {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => this.commit(), 700);
  }
  private commit() {
    clearTimeout(this.timer);
    for (const d of this.drafts.values()) {
      if (d.saved || d.sent === d.edit) continue;
      d.sent = d.edit;
      this.push({ op: d.spot.op(d.text), rev: d.rev, draft: d, edit: d.edit });
    }
  }

  /** 画面上换了一份 */
  sync(doc: NoteDoc) {
    // 改了名、画面还没换过来的不算
    if (doc.path !== this.path || doc.id !== this.id) return;
    const [from, to] = this.wrote ?? [];
    const own = new Set([...this.drafts.values()].map((d) => d.rev).filter((rev) => rev === doc.rev || this.tip(rev) === doc.rev || (to === doc.rev && this.tip(rev) === from)));
    // 没在写却换了版本，是别处改的（撤销会回到旧版本）：旧的接续不能再用
    if (!this.running && this.tip(doc.rev) !== doc.rev) this.next.clear();
    this.place(doc, own);
    if ([...this.drafts.values()].some((d) => !d.saved && d.sent !== d.edit)) this.later();
  }

  /** 没存的字重新对上位置，认不准的放进 `lost`。`own` 里的版本到这份只隔着自己写的，题目没动过 */
  private place(doc: NoteDoc, own: Set<string>) {
    const all = doc.form ? spots(doc.form) : [];
    const [now, before] = [[...this.drafts.values()], this.lost];
    this.drafts = new Map();
    this.lost = [];
    for (const d of [...now, ...before]) {
      const spot = !before.includes(d) && own.has(d.rev) ? d.spot : where(all, d.spot);
      if (spot && !this.drafts.has(spot.id)) {
        // 换到另一格了，光标没跟过去
        if (spot.id !== d.spot.id) d.held = false;
        Object.assign(d, { spot, rev: doc.rev });
        if (!d.saved || d.held) this.drafts.set(spot.id, d);
      } else if (!d.saved) {
        this.lost.push(Object.assign(d, { sent: 0, held: false }));
      }
    }
    if (this.lost.some((d) => !before.includes(d))) this.env.fail("题目换过，有段字没存上。");
    this.changed();
  }

  /** 同一个编号在别的路径上：原来那份没了才跟过去，还在就是另一份 */
  async claim(doc: NoteDoc): Promise<boolean> {
    if (!this.id || doc.id !== this.id || this.apart.has(doc.path)) return false;
    if (doc.path === this.path) return true;
    const here = await this.env.read(this.path).catch((e) => (String(e) === GONE ? null : undefined));
    if (doc.path === this.path) return true;
    if (here === null || (here && (here.id !== this.id || here.path !== this.path))) {
      this.adopt(doc);
      if (this.dirty) this.later();
      return true;
    }
    // 读不到的说不准：这回先分开
    if (here) this.apart.add(doc.path);
    this.was.delete(doc.path);
    return false;
  }

  private adopt(doc: NoteDoc) {
    if (doc.path !== this.path) {
      const from = this.path;
      this.was.add(from);
      this.was.delete(doc.path);
      this.path = doc.path;
      this.env.moved(from, doc);
    }
    this.place(doc, new Set([doc.rev]));
  }

  /** 重读一遍，对上没存的字。原来的路径没了、被别的占了，就按编号找；找不到交回 false，字都留着 */
  private async reread(): Promise<boolean> {
    const mine = (doc: NoteDoc) => doc.id === this.id && (doc.path === this.path || (!!this.id && !this.apart.has(doc.path)));
    try {
      const here = await this.env.read(this.path).catch((e) => {
        if (this.id && String(e) === GONE) return null;
        throw e;
      });
      const doc = here && mine(here) ? here : this.id ? await this.env.read(this.id) : null;
      if (!doc || !mine(doc)) return false;
      this.adopt(doc);
      return true;
    } catch {
      return false;
    }
  }

  /** 有没存上的字 */
  get dirty() {
    return this.lost.length > 0 || [...this.drafts.values()].some((d) => !d.saved);
  }

  private push(job: Job) {
    this.jobs.push(job);
    this.changed();
    this.running ??= this.run().finally(() => { this.running = null; });
  }
  private async run() {
    while (this.jobs.length) {
      const job = this.jobs[0];
      const rev = this.tip(job.rev);
      try {
        const doc = await this.env.write(this.path, rev, job.op);
        this.wrote = [rev, doc.rev];
        await this.env.done(doc);
        // 等新的那份画上去了再撤掉垫着的，免得闪回旧的
        await new Promise((ok) => setTimeout(ok));
        this.wrote = null;
        if (doc.rev !== rev) {
          this.next.set(rev, doc.rev);
          this.next.delete(doc.rev);
        }
        // 只有最新那一回写成了才算存好：中间改过又改回来的，后面还有没写的
        const d = job.draft;
        if (d && d.edit === job.edit) {
          d.saved = true;
          if (!d.held && this.drafts.get(d.spot.id) === d) this.drafts.delete(d.spot.id);
          this.lost = this.lost.filter((x) => x !== d);
        }
        this.jobs.shift();
      } catch (e) {
        this.wrote = null;
        // 只有字、文件又只是改了名：找到了接着写，不用说
        const quiet = String(e) === GONE && this.jobs.every((j) => j.draft);
        // 后面排着的是照着这一处写成了点的，一起作罢；打的字留着
        if (this.jobs.some((j) => !j.draft)) this.missed = true;
        this.jobs = [];
        const path = this.path;
        const revs = new Map([...this.drafts.values()].map((d) => [Object.assign(d, { rev: this.tip(d.rev), sent: 0 }), d.rev]));
        this.next.clear();
        if (!quiet) this.env.fail(e);
        const found = this.dirty && await this.reread();
        if (quiet && !found) this.env.fail(e);
        // 换了版本、换了地方才再试，免得一直写不进一直试
        if (found && [...this.drafts.values()].some((d) => !d.saved && (path !== this.path || d.rev !== revs.get(d)))) this.later();
      }
      this.changed();
    }
    this.env.idle();
  }

  /** 退出前：都写完了才算；这一轮里勾选、提交没写进的也不算 */
  async flush(): Promise<boolean> {
    this.missed = false;
    // 第一遍没写进、重读后对上了的，再写一遍
    for (let i = 0; i < 2 && (i === 0 || this.dirty); i++) {
      this.commit();
      await this.running;
    }
    return !this.dirty && !this.missed;
  }
}

/** 开过的几份。同一个编号在两条路径上可能是改了名，也可能是复制的：`claim` 认完才能给画面用 */
export class Queues {
  private all: FormQueue[] = [];

  find(doc: NoteDoc) {
    return this.all.find((q) => q.path === doc.path && q.id === doc.id) ?? this.all.find((q) => q.owns(doc));
  }
  add(queue: FormQueue) {
    this.all.push(queue);
    return queue;
  }
  async claim(doc: NoteDoc) {
    if (this.all.some((q) => q.path === doc.path && q.id === doc.id)) return;
    for (const q of this.all) if (await q.claim(doc)) return;
  }
  async flush() {
    return (await Promise.all(this.all.map((q) => q.flush()))).every(Boolean);
  }
}
