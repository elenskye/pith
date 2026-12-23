// 一份待办、问卷的存盘队列：一处一处按次序写。跟着文件走，面板关了、再打开都是同一条。
import type { Fill, NoteDoc } from "../shared/ipc.ts";
import { spots, type Spot } from "./form.ts";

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
type Job = { op: Fill; rev: string; draft?: string; text?: string };
/** 正在打的一段：`sent` 是交出去的那版，`held` 是光标还在里面，`lost` 是认不准原来那处了，留着不写 */
type Draft = { text: string; sent?: string; saved: boolean; held: boolean; lost: boolean; rev: string; mark: string; op: (text: string) => Fill };

export class FormQueue {
  private jobs: Job[] = [];
  private drafts = new Map<string, Draft>();
  /** 自己写的：旧版本 → 新版本。界面上看着旧版本点的，照这个认到最新；别处改过的接不上，Rust 就不写 */
  private next = new Map<string, string>();
  private heard = new Set<() => void>();
  private timer: ReturnType<typeof setTimeout> | undefined;
  private running: Promise<void> | null = null;
  path: string;
  readonly id: string | null;
  /** 编号一样、却是另一份的（访达里复制的） */
  readonly apart = new Set<string>();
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

  /** 还没写好、画面上先垫着的 */
  waiting(rev: string): Fill[] {
    return this.jobs.filter((j) => this.tip(j.rev) === rev).map((j) => j.op);
  }
  draft(id: string): string | undefined {
    return this.drafts.get(id)?.text;
  }

  fill(rev: string, op: Fill) {
    this.commit();
    this.push({ op, rev });
  }

  /** 打字：停一下就存 */
  type({ id, mark, op }: Pick<Spot, "id" | "mark" | "op">, text: string, rev: string) {
    this.drafts.set(id, { ...this.drafts.get(id), text, saved: false, held: true, lost: false, rev, mark, op });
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
  private later() {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => this.commit(), 700);
  }
  private commit() {
    clearTimeout(this.timer);
    for (const [id, d] of this.drafts) {
      if (d.saved || d.lost || d.sent === d.text) continue;
      d.sent = d.text;
      this.push({ op: d.op(d.text), rev: d.rev, draft: id, text: d.text });
    }
  }

  /** 画面上换了一份 */
  sync(doc: NoteDoc) {
    if (doc.path !== this.path) return void this.follow(doc.path);
    // 没在写却换了版本，是别处改的（撤销会回到旧版本）：旧的接续不能再用
    if (!this.running && this.tip(doc.rev) !== doc.rev) this.next.clear();
    this.place(doc);
    if ([...this.drafts.values()].some((d) => !d.saved && !d.lost && d.sent !== d.text)) this.later();
  }

  /** 没存的字照题目重新对上位置；认不准的留着，不写 */
  private place(doc: NoteDoc) {
    const at = new Map(doc.form ? spots(doc.form).map((s) => [s.id, s]) : []);
    let lost = false;
    for (const [id, d] of this.drafts) {
      const spot = at.get(id);
      if (spot?.mark === d.mark) Object.assign(d, { op: spot.op, rev: doc.rev, lost: false });
      else if (d.saved) this.drafts.delete(id);
      else {
        lost ||= !d.lost;
        d.lost = true;
      }
    }
    if (lost) this.env.fail("题目换过，有段字没存上。");
  }

  /** 同一个编号在别的路径上：原来那份没了才是改了名 */
  private async follow(path: string) {
    const gone = await this.env.read(this.path).then((doc) => doc.path !== this.path, (e) => String(e) === GONE);
    if (gone && await this.reread()) this.later();
    else if (!gone) this.apart.add(path);
    this.changed();
  }

  /** 重读一遍，对上没存的字；原来的路径没了就按编号找。读不到交回 false，字都留着 */
  private async reread(): Promise<boolean> {
    try {
      const doc = await this.env.read(this.path).catch((e) => {
        if (this.id && String(e) === GONE) return this.env.read(this.id);
        throw e;
      });
      if (doc.path !== this.path) {
        const from = this.path;
        this.path = doc.path;
        this.env.moved(from, doc);
      }
      this.place(doc);
      return true;
    } catch {
      return false;
    }
  }

  /** 有没存上的字 */
  get dirty() {
    return [...this.drafts.values()].some((d) => !d.saved);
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
        await this.env.done(doc);
        // 等新的那份画上去了再撤掉垫着的，免得闪回旧的
        await new Promise((ok) => setTimeout(ok));
        if (doc.rev !== rev) {
          this.next.set(rev, doc.rev);
          this.next.delete(doc.rev);
        }
        const d = job.draft === undefined ? undefined : this.drafts.get(job.draft);
        if (d && d.text === job.text) {
          d.saved = true;
          if (!d.held) this.drafts.delete(job.draft!);
        }
        this.jobs.shift();
      } catch (e) {
        // 只有字、文件又只是改了名：找到了接着写，不用说
        const quiet = String(e) === GONE && this.jobs.every((j) => j.draft !== undefined);
        // 后面排着的是照着这一处写成了点的，一起作罢；打的字留着
        this.jobs = [];
        this.next.clear();
        const path = this.path;
        const revs = new Map([...this.drafts].map(([id, d]) => [id, d.rev]));
        for (const d of this.drafts.values()) d.sent = undefined;
        if (!quiet) this.env.fail(e);
        const found = this.dirty && await this.reread();
        if (quiet && !found) this.env.fail(e);
        // 换了版本、换了地方才再试，免得一直写不进一直试
        if (found && [...this.drafts].some(([id, d]) => !d.saved && !d.lost && (path !== this.path || d.rev !== revs.get(id)))) this.later();
      }
      this.changed();
    }
    this.env.idle();
  }

  /** 退出前：都写完了才算 */
  async flush(): Promise<boolean> {
    // 第一遍没写进、重读后对上了的，再写一遍
    for (let i = 0; i < 2 && (i === 0 || this.dirty); i++) {
      this.commit();
      await this.running;
    }
    return !this.dirty;
  }
}
