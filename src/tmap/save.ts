import type { MapAiWrites } from "@/shared/ipc";

export const mapSaveConflict = "导图在别处改过，已重新读。";
export const conflictNotice = (name: string) => `冲突，另存为 ${name}`;
export type SaveReason = "idle" | "switch" | "leave" | "blur" | "hidden" | "close" | "export";
export type SavedDoc = { content: string; stamp: string };
export type MapCopy = { name: string; stamp: string };

export function saveDelay(editedAt: number | undefined, now: number, reason: SaveReason) {
  if (editedAt === undefined) return null;
  return reason === "idle" ? Math.max(0, editedAt + 3000 - now) : 0;
}

type SaveOptions = {
  /** 当前的整份正本；draft 为真时带上正在原位改、还没提交的字 */
  snapshot(draft: boolean): string;
  write(content: string, base: string): Promise<string>;
  read(): Promise<SavedDoc>;
  /** 把磁盘版本放进编辑器。round 只在安静接收本回写出的正本时有值。 */
  show(doc: SavedDoc, round?: string): void;
  /** 冲突时把本地稿另存成一张新图；给了 copy 就更新那一张 */
  keep(content: string, copy?: MapCopy): Promise<MapCopy>;
  say(message: string): void;
};

export class MapSave {
  private saved: string;
  private stamp: string;
  private options: SaveOptions;
  private editedAt?: number;
  private timer?: ReturnType<typeof setTimeout>;
  private lock?: Promise<unknown>;
  private closed = false;
  private fieldOpen = false;
  private checkPending = false;
  private aiSeen = new Map<string, number>();
  private aiPending: { stamp: string; round: string }[] = [];
  readAiWrites?: () => Promise<MapAiWrites[]>;
  private resolving = false;
  private conflictVersion = 0;
  private deferredCopy?: { copy: MapCopy; content: string };

  constructor(saved: string, stamp: string, options: SaveOptions) {
    this.saved = saved;
    this.stamp = stamp;
    this.options = options;
  }

  /** 还有没写进磁盘的改动 */
  get dirty() { return this.editedAt !== undefined; }

  changed() {
    if (this.closed) return;
    this.editedAt = Date.now();
    this.schedule();
  }

  /** 会话结束：定住最后的内容、停掉定时器；之后只有显式的 flush 会写 */
  close() {
    if (this.closed) return;
    this.closed = true;
    this.fieldOpen = false;
    clearTimeout(this.timer);
    let snapshot: SaveOptions["snapshot"];
    try {
      const last = this.options.snapshot(true);
      if (last !== this.saved) this.editedAt ??= Date.now();
      snapshot = () => last;
    } catch (error) {
      this.editedAt ??= Date.now();
      snapshot = () => { throw error; };
    }
    this.options = { ...this.options, snapshot, show() {} };
  }

  private schedule() {
    clearTimeout(this.timer);
    const delay = saveDelay(this.editedAt, Date.now(), "idle");
    if (delay !== null) this.timer = setTimeout(() => { void this.flush("idle"); }, delay);
  }

  private async exclusive<T>(work: () => Promise<T>): Promise<T> {
    while (this.lock) await this.lock.catch(() => {});
    const running = work();
    this.lock = running;
    try { return await running; } finally { if (this.lock === running) this.lock = undefined; }
  }

  async flush(reason: SaveReason): Promise<boolean> {
    if (this.closed && reason === "idle") return true;
    const { resolving, conflictVersion } = this;
    const ok = await this.exclusive(async () => {
      if (reason !== "idle" && (resolving || conflictVersion !== this.conflictVersion)) return false;
      if (this.closed && reason === "idle") return true;
      const delay = saveDelay(this.editedAt, Date.now(), reason);
      if (delay === null || delay > 0) return true;
      clearTimeout(this.timer);
      let content: string;
      try { content = this.options.snapshot(reason !== "idle"); } catch (error) { return this.fail(error); }
      this.editedAt = undefined;
      if (content === this.saved) return true;
      return this.persist(content);
    });
    return ok && (reason === "idle" || !this.dirty || this.flush(reason));
  }

  /** 小窗里的字提交后才进树；关窗后补查刚才跳过的戳 */
  setFieldOpen(open: boolean) {
    this.fieldOpen = open;
    if (!open && this.checkPending) {
      this.checkPending = false;
      return this.check();
    }
  }

  private deferCheck() {
    if (!this.fieldOpen) return false;
    this.checkPending = true;
    return true;
  }

  /** 轮询和关窗都会交来版本戳，字段面板推迟查戳时留到补查。 */
  receiveAiWrites(writes: MapAiWrites[]) {
    for (const { round, stamps } of writes) {
      if (!stamps.length) continue;
      const seen = this.aiSeen.get(round) ?? 0;
      this.aiPending.push(...stamps.slice(seen).map((stamp) => ({ round, stamp })));
      if (stamps.length > seen) this.aiSeen.set(round, stamps.length);
    }
  }

  /** 磁盘上的图变了：没有未存改动就安静地重读，有就走冲突 */
  async check() {
    if (this.closed || this.deferCheck()) return;
    await this.exclusive(async () => {
      if (this.closed || this.deferCheck()) return;
      const known = this.aiPending.at(-1);
      let disk: SavedDoc;
      try { disk = await this.options.read(); } catch { return; }
      if (this.closed || disk.stamp === this.stamp || this.deferCheck()) return;
      // Studio 的通知可能比小窗轮询先到，读到戳以后再问后端。
      const writes = await this.readAiWrites?.();
      if (writes) this.receiveAiWrites(writes);
      if (this.closed || this.deferCheck()) return;
      let match = this.aiPending.length - 1;
      while (match >= 0 && this.aiPending[match].stamp !== disk.stamp) match--;
      const through = match >= 0 ? match : known ? this.aiPending.indexOf(known) : -1;
      try {
        if (this.dirty || this.options.snapshot(true) !== this.saved) await this.resolve(disk, through);
        else this.acceptDisk(disk, through, this.aiPending[match]?.round);
      } catch (error) {
        this.options.say(String(error));
      }
    });
  }

  private acceptDisk(disk: SavedDoc, through: number, round?: string) {
    this.options.show(disk, round);
    this.aiPending.splice(0, through + 1);
    this.saved = this.closed ? disk.content : this.options.snapshot(false);
    this.stamp = disk.stamp;
  }

  private async persist(content: string) {
    try {
      this.stamp = await this.options.write(content, this.stamp);
      this.saved = content;
      return true;
    } catch (error) {
      if (String(error) !== mapSaveConflict) return this.fail(error);
      try { return await this.resolve(await this.options.read()); } catch (readError) { return this.fail(readError); }
    }
  }

  /** 本地稿另存成冲突稿（等待期间新打的字也带上），再换成磁盘版；交回 false，切图、导出不往下走 */
  private async resolve(disk: SavedDoc, through = this.aiPending.length - 1) {
    this.resolving = true;
    this.conflictVersion++;
    let kept = this.deferredCopy;
    try {
      for (;;) {
        if (this.deferCheck()) {
          this.deferredCopy = kept;
          this.editedAt ??= Date.now();
          return false;
        }
        const content = this.options.snapshot(true);
        if (kept && content === kept.content) break;
        kept = { copy: await this.options.keep(content, kept?.copy), content };
      }
      this.acceptDisk(disk, through);
    } catch (error) {
      return this.fail(error);
    } finally {
      this.resolving = false;
    }
    this.deferredCopy = undefined;
    clearTimeout(this.timer);
    this.editedAt = undefined;
    this.options.say(conflictNotice(kept.copy.name));
    return false;
  }

  private fail(error: unknown) {
    this.editedAt ??= Date.now();
    this.options.say(String(error));
    return false;
  }
}
