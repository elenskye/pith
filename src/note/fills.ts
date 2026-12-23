// 一份待办、问卷的存盘队列：一处一处按次序写。认路径加编号，面板关了、再打开都是同一条。
// 只写自己那条路径，而且版本接得上自己写的，或者还是同一个编号、那一格的字也还是动笔时那样，才接着写；别的一律把字留进 `lost`，不去别处找。
import type { Fill, NoteDoc } from "../shared/ipc.ts";
import { spots, where, type Spot } from "./form.ts";

/** `note_read`、`note_fill` 的「找不到」 */
const GONE = "找不到文件。";

type Env = {
  write: (path: string, rev: string, op: Fill) => Promise<NoteDoc>;
  read: (path: string) => Promise<NoteDoc>;
  /** 写好了一处，画面换成新的 */
  show: (doc: NoteDoc) => Promise<unknown>;
  /** 写不进：说一声 */
  fail: (error: unknown) => void;
  /** 停下来了：重读一遍，写的时候别处改的跟上 */
  idle: () => void;
};
/** 正在打的一段：`edit` 是改到第几回，`sent` 是交出去的那一回，`held` 是光标还在里面，`base` 是动笔时（写成过就是上次写成的）文件里那一格的字 */
type Draft = { spot: Spot; text: string; edit: number; sent: number; saved: boolean; held: boolean; rev: string; base: string };
/** 哪一份的，不会变 */
type Of = Pick<NoteDoc, "path" | "id" | "title">;
type Job = { op: Fill; rev: string; draft?: Draft; edit?: number };

export class FormQueue {
  private jobs: Job[] = [];
  /** 正在写的那一处 */
  private writing: Job | null = null;
  private drafts = new Map<string, Draft>();
  /** 认不准该写哪里的字：不再自动写，等站主取走或丢掉 */
  lost: Draft[] = [];
  /** 自己写的：旧版本 → 新版本。界面上看着旧版本点的，照这个认到最新；别处改过的接不上，Rust 就不写 */
  private next = new Map<string, string>();
  /** 有勾选、提交没写进，还没报给退出 */
  private missed = false;
  /** 正在写的时候画面换来的那份，写完再对 */
  private seen: NoteDoc | null = null;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private running: Promise<void> | null = null;
  /** 没写进，重读也读不了：字先借出去给人取，读得到了照样接着写 */
  private stuck = false;
  /** 换了 Studio：再也不写，字只留着取 */
  closed = false;
  readonly of: Of;
  env: Env;
  private changed: () => void;

  constructor(of: Of, env: Env, changed: () => void = () => {}) {
    this.of = of;
    this.env = env;
    this.changed = changed;
  }

  private tip(rev: string): string {
    for (let to = this.next.get(rev); to !== undefined; to = this.next.get(rev)) rev = to;
    return rev;
  }
  /** 两版之间只隔着自己写的 */
  private joined(a: string, b: string) {
    return this.tip(a) === this.tip(b);
  }
  /** 那段字在 `rev` 这一版的同一格里还算数：接得上，或者编号没变、认得准是这一格、那格的字没人动过 */
  private fits(d: Draft, spot: Spot, rev: string) {
    return this.joined(d.rev, rev) || (this.of.id !== null && (spot.alone || spot.sure) && spot.value === d.base);
  }

  /** 还没写好、画面上先垫着的 */
  waiting(rev: string): Fill[] {
    return this.jobs.filter((j) => this.joined(j.rev, rev)).map((j) => j.op);
  }
  draft(spot: Spot, rev: string): string | undefined {
    const d = this.drafts.get(spot.id);
    return d && this.fits(d, spot, rev) ? d.text : undefined;
  }

  fill(rev: string, op: Fill) {
    this.commit();
    if (op.op === "submit" && this.lost.length) return this.env.fail("有段字没存上，取走或丢掉再交。");
    this.push({ op, rev });
  }

  /** 打字：停一下就存 */
  type(spot: Spot, text: string, rev: string) {
    const old = this.drafts.get(spot.id);
    const on = old && this.fits(old, spot, rev);
    // 画面上已经不是那一份了：旧的留着取，新打的另起一段
    if (old && !on) this.lose([old]);
    const d = on ? old : { edit: 0, sent: 0, base: spot.value };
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
  /** 接不上了：不再写，留着取 */
  private lose(ds: Draft[]) {
    const left = ds.filter((d) => !d.saved);
    if (!left.length) return;
    this.lost.push(...left);
    this.env.fail("有段字没存上。");
  }
  /** 认不准的那段不要了 */
  drop(d: Draft) {
    this.lost = this.lost.filter((x) => x !== d);
    if (!d.saved && this.drafts.get(d.spot.id) === d) this.drafts.delete(d.spot.id);
    // 排着还没写的也不写了
    this.jobs = this.jobs.filter((j) => j === this.writing || j.draft !== d);
    this.changed();
  }
  /** 给人取的：认不准的，和眼下读不到文件的 */
  get spare() {
    return this.stuck ? [...this.lost, ...[...this.drafts.values()].filter((d) => !d.saved)] : this.lost;
  }
  private later() {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => this.commit(), 700);
  }
  private commit() {
    clearTimeout(this.timer);
    if (this.closed) return this.place(null);
    for (const d of this.drafts.values()) {
      if (d.saved || d.sent === d.edit) continue;
      d.sent = d.edit;
      this.push({ op: d.spot.op(d.text), rev: d.rev, draft: d, edit: d.edit });
    }
  }

  /** 画面上换了一份（`Queues.find` 认过路径和编号） */
  sync(doc: NoteDoc) {
    if (this.running) return void (this.seen = doc);
    this.place(doc);
    // 没在写却换了版本，是别处改的（撤销会回到旧版本）：旧的接续不能再用
    if (this.tip(doc.rev) !== doc.rev) this.next.clear();
    if ([...this.drafts.values()].some((d) => !d.saved && d.sent !== d.edit)) this.later();
  }

  /** 没存的字接到这一份上，接不上的留进 `lost`；`null` 是原来那份没了 */
  private place(doc: NoteDoc | null) {
    const mine = doc?.path === this.of.path && doc.id === this.of.id ? doc : null;
    const all = mine?.form && this.of.id !== null ? spots(mine.form) : [];
    const old = [...this.drafts.values()];
    const left: Draft[] = [];
    this.seen = null;
    this.stuck = false;
    this.drafts = new Map();
    for (const d of old) {
      // 这份就是自己写成的最新一版，题目没动过；别的（外面改过、退回了旧版）要那一格的字也没动过，不盖掉别人写的
      const at = where(all, d.spot);
      const spot = mine && this.tip(d.rev) === mine.rev ? d.spot : at?.value === d.base ? at : undefined;
      if (mine && spot && !this.drafts.has(spot.id)) {
        // 换到另一格了，光标没跟过去
        if (spot.id !== d.spot.id) d.held = false;
        Object.assign(d, { spot, rev: mine.rev });
        if (!d.saved || d.held) this.drafts.set(spot.id, d);
      } else {
        left.push(d);
      }
    }
    this.lose(left);
    this.changed();
  }

  /** 没写进，原处重读一遍。一时读不了的，字和版本都不动，下回再写 */
  private async reread() {
    try {
      this.place(await this.env.read(this.of.path));
    } catch (e) {
      if (String(e) === GONE) this.place(null);
      else this.stuck = true;
    }
  }

  /** 换 Studio 了 */
  close() {
    this.closed = true;
    this.jobs = [];
    this.commit();
  }

  /** 有没存上的字 */
  get dirty() {
    return this.lost.length > 0 || [...this.drafts.values()].some((d) => !d.saved);
  }

  private push(job: Job) {
    if (this.closed) return;
    this.jobs.push(job);
    this.changed();
    this.running ??= this.run().finally(() => {
      this.running = null;
      if (this.seen && this.tip(this.seen.rev) === this.seen.rev) this.sync(this.seen);
    });
  }
  private async run() {
    while (this.jobs.length) {
      const job = (this.writing = this.jobs[0]);
      const rev = this.tip(job.rev);
      try {
        const doc = await this.env.write(this.of.path, rev, job.op);
        // 先记下接得上，再换画面
        if (doc.rev !== rev) {
          this.next.set(rev, doc.rev);
          this.next.delete(doc.rev);
        }
        await this.env.show(doc);
        // 等新的那份画上去了再撤掉垫着的，免得闪回旧的
        await new Promise((ok) => setTimeout(ok));
        // 只有最新那一回写成了才算存好：中间改过又改回来的，后面还有没写的
        const d = job.draft;
        if (d) d.base = (doc.form && where(spots(doc.form), d.spot)?.value) ?? d.base;
        if (d && d.edit === job.edit) {
          d.saved = true;
          this.lost = this.lost.filter((x) => x !== d);
          if (!d.held && this.drafts.get(d.spot.id) === d) this.drafts.delete(d.spot.id);
        }
        this.jobs.shift();
        this.writing = null;
      } catch (e) {
        // 后面排着的是照着这一处写成了点的，一起作罢；打的字留着
        if (this.jobs.some((j) => !j.draft)) this.missed = true;
        this.jobs = [];
        this.writing = null;
        for (const d of this.drafts.values()) Object.assign(d, { rev: this.tip(d.rev), sent: 0 });
        this.next.clear();
        if (this.drafts.size) await this.reread();
        // 换了版本才再试，免得一直写不进一直试
        if ([...this.drafts.values()].some((d) => d.rev !== rev)) this.later();
        this.env.fail(e);
      }
      this.changed();
    }
    this.env.idle();
  }

  /** 退出前：都写完了才算；有勾选、提交没写进的，报一次 */
  async flush(): Promise<boolean> {
    // 第一遍没写进、重读后对上了的，再写一遍
    for (let i = 0; i < 2 && (i === 0 || this.dirty); i++) {
      this.commit();
      await this.running;
    }
    const ok = !this.dirty && !this.missed;
    this.missed = false;
    return ok;
  }
}

/** 开过的几份 */
export class Queues {
  private all: FormQueue[] = [];
  private heard = new Set<() => void>();
  private version = 0;

  subscribe = (f: () => void) => {
    this.heard.add(f);
    return () => { this.heard.delete(f); };
  };
  snapshot = () => this.version;
  private changed = () => {
    this.version++;
    for (const f of this.heard) f();
  };

  /** 正在换 Studio：这时不开新的 */
  moving = false;

  find(doc: NoteDoc) {
    return this.all.find((q) => !q.closed && q.of.path === doc.path && q.of.id === doc.id);
  }
  open(doc: NoteDoc, env: Env) {
    const queue = new FormQueue(doc, env, this.changed);
    this.all.push(queue);
    return queue;
  }
  /** 哪几份没存上的都列，在哪篇的面板上都取得到 */
  lost() {
    return this.all.flatMap((q) => q.spare.map((d) => ({ name: [q.of.title, d.spot.name].filter(Boolean).join(" · "), text: d.text, drop: () => q.drop(d) })));
  }
  async flush() {
    // 等别的几份时又打了字的，再存一遍
    for (;;) {
      const ok = (await Promise.all(this.all.map((q) => q.flush()))).every(Boolean);
      if (!ok || !this.all.some((q) => q.dirty)) return ok;
    }
  }
  /** 换 Studio：路径、编号在那边可能是另一份，旧的队列到此为止。正在写的等它落在原来那边 */
  async move(go: () => Promise<unknown>) {
    this.moving = true;
    try {
      for (const q of this.all) q.close();
      await this.flush();
      this.all = this.all.filter((q) => q.lost.length);
      await go();
    } finally {
      this.moving = false;
      this.changed();
    }
  }
}
