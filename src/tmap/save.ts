export const mapSaveConflict = "导图在别处改过，已重新读。";
export type SaveReason = "idle" | "switch" | "leave" | "blur" | "hidden" | "close" | "export";

export function saveDelay(editedAt: number | undefined, now: number, reason: SaveReason) {
  if (editedAt === undefined) return null;
  return reason === "idle" ? Math.max(0, editedAt + 3000 - now) : 0;
}

type SaveOptions = {
  snapshot(): string;
  write(content: string, base: string): Promise<string>;
  reload(): Promise<{ content: string; stamp: string }>;
  say(message: string): void;
};

export class MapSave {
  private saved: string;
  private stamp: string;
  private options: SaveOptions;
  private editedAt?: number;
  private timer?: ReturnType<typeof setTimeout>;
  private writing?: Promise<boolean>;

  constructor(saved: string, stamp: string, options: SaveOptions) {
    this.saved = saved;
    this.stamp = stamp;
    this.options = options;
  }

  changed() {
    this.editedAt = Date.now();
    this.schedule();
  }

  private schedule() {
    clearTimeout(this.timer);
    const delay = saveDelay(this.editedAt, Date.now(), "idle");
    if (delay !== null) this.timer = setTimeout(() => { void this.flush("idle"); }, delay);
  }

  async flush(reason: SaveReason): Promise<boolean> {
    while (this.writing) if (!await this.writing) return false;
    const delay = saveDelay(this.editedAt, Date.now(), reason);
    if (delay === null || delay > 0) return true;
    clearTimeout(this.timer);
    const content = this.options.snapshot();
    this.editedAt = undefined;
    if (content === this.saved) return true;
    const writing = this.persist(content);
    this.writing = writing;
    const ok = await writing;
    if (this.writing === writing) this.writing = undefined;
    return ok && (reason === "idle" || await this.flush(reason));
  }

  private async persist(content: string) {
    try {
      this.stamp = await this.options.write(content, this.stamp);
      this.saved = content;
      return true;
    } catch (error) {
      if (String(error) === mapSaveConflict) {
        try {
          const doc = await this.options.reload();
          this.stamp = doc.stamp;
          this.saved = doc.content;
          this.editedAt = undefined;
          clearTimeout(this.timer);
          this.options.say(mapSaveConflict);
          return true;
        } catch (readError) {
          error = readError;
        }
      }
      this.editedAt ??= Date.now();
      this.options.say(String(error));
      return false;
    }
  }
}
