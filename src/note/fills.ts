// 一份待办、问卷的存盘队列：一处一处按次序写。跟着文件走，面板关了、再打开都是同一条。
import type { Fill, NoteDoc } from "../shared/ipc.ts";
import { spots } from "./form.ts";

type Env = {
  write: (path: string, rev: string, op: Fill) => Promise<NoteDoc>;
  read: (path: string) => Promise<NoteDoc>;
  /** 写好了一处，新的那份 */
  done: (doc: NoteDoc) => Promise<unknown>;
  /** 写不进：说一声 */
  fail: (error: unknown) => void;
  /** 停下来了：重读一遍，写的时候别处改的跟上 */
  idle: () => void;
};
type Job = { op: Fill; rev: string; draft?: string; text?: string };
/** 正在打的一段：`sent` 是交出去的那版，`held` 是光标还在里面 */
type Draft = { text: string; sent?: string; saved: boolean; held: boolean; rev: string; op: (text: string) => Fill };

export class FormQueue {
  private jobs: Job[] = [];
  private drafts = new Map<string, Draft>();
  /** 自己写的：旧版本 → 新版本。界面上看着旧版本点的，照这个认到最新；别处改过的接不上，Rust 就不写 */
  private next = new Map<string, string>();
  private heard = new Set<() => void>();
  private timer: ReturnType<typeof setTimeout> | undefined;
  private running: Promise<void> | null = null;
  readonly path: string;
  env: Env;
  version = 0;

  constructor(path: string, env: Env) {
    this.path = path;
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
  type(id: string, text: string, rev: string, op: (text: string) => Fill) {
    this.drafts.set(id, { ...this.drafts.get(id), text, saved: false, held: true, rev, op });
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
      if (d.saved || d.sent === d.text) continue;
      d.sent = d.text;
      this.push({ op: d.op(d.text), rev: d.rev, draft: id, text: d.text });
    }
  }

  /** 读到了新的一份：没存的字照题目重新对上位置再存；那一题没了，字也就不留 */
  sync(doc: NoteDoc) {
    const at = new Map(doc.form ? spots(doc.form).map((s) => [s.id, s.op]) : []);
    let moved = false;
    for (const [id, d] of this.drafts) {
      const op = at.get(id);
      if (!op) this.drafts.delete(id);
      else {
        moved ||= !d.saved && d.rev !== doc.rev;
        Object.assign(d, { op, rev: doc.rev });
      }
    }
    if (moved) this.later();
  }

  private get dirty() {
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
        // 后面排着的是照着这一处写成了点的，一起作罢；打的字留着
        this.jobs = [];
        for (const d of this.drafts.values()) d.sent = undefined;
        this.env.fail(e);
        // 文件没了，字也没处写了
        if (this.dirty) await this.env.read(this.path).then((doc) => this.sync(doc), () => this.drafts.clear());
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
