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
  /** 把磁盘上的版本放进编辑器（同步）；打不开就抛 */
  show(doc: SavedDoc): void;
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
    const last = this.options.snapshot(true);
    if (last !== this.saved) this.editedAt ??= Date.now();
    this.options = { ...this.options, snapshot: () => last, show() {} };
    this.closed = true;
    clearTimeout(this.timer);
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
    const ok = await this.exclusive(async () => {
      const delay = saveDelay(this.editedAt, Date.now(), reason);
      if (delay === null || delay > 0) return true;
      clearTimeout(this.timer);
      const content = this.options.snapshot(reason !== "idle");
      this.editedAt = undefined;
      if (content === this.saved) return true;
      return this.persist(content);
    });
    return ok && (reason === "idle" || !this.dirty || this.flush(reason));
  }

  /** 磁盘上的图变了：没有未存改动就安静地重读，有就走冲突 */
  async check() {
    if (this.closed) return;
    await this.exclusive(async () => {
      let disk: SavedDoc;
      try { disk = await this.options.read(); } catch { return; }
      if (disk.stamp === this.stamp) return;
      if (this.dirty || this.options.snapshot(true) !== this.saved) {
        await this.resolve(disk);
        return;
      }
      try { this.options.show(disk); } catch (error) { this.options.say(String(error)); return; }
      this.stamp = disk.stamp;
      this.saved = disk.content;
    });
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
  private async resolve(disk: SavedDoc) {
    let copy: MapCopy | undefined;
    let kept: string | undefined;
    try {
      for (;;) {
        const content = this.options.snapshot(true);
        if (copy && content === kept) break;
        copy = await this.options.keep(content, copy);
        kept = content;
      }
      this.options.show(disk);
    } catch (error) {
      return this.fail(error);
    }
    clearTimeout(this.timer);
    this.stamp = disk.stamp;
    this.saved = disk.content;
    this.editedAt = undefined;
    this.options.say(conflictNotice(copy.name));
    return false;
  }

  private fail(error: unknown) {
    this.editedAt ??= Date.now();
    this.options.say(String(error));
    return false;
  }
}
