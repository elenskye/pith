// 跑模型的代码：只在 Worker 里跑，这里（主线程）没有任何执行它的退路。一问一答，手上只留最新的一问；
// 过了时间没回话就 terminate 重建，连着两回停下等重置。为什么是 Worker 见 docs/decisions/lab.md。
import type { Values } from "./values.ts";
import type { Setup } from "./source.ts";

/** `given` 是站主调的那组（步骤盖住的不写进来），跟着这一问走，画出来时才知道画的是哪一组 */
export type Ask = { values: Values; given: Values; step: number; round: number };
export type Frame = { ask: Ask; round: number; svg: string; bitmap: ImageBitmap | null };
type Hooks = {
  frame(frame: Frame): void;
  /** 这组值算不出（代码抛错） */
  wrong(message: string): void;
  /** 停不下来，已经收掉；`final` 是连着两回，等重置 */
  stuck(final: boolean): void;
  /** Worker 起不来 */
  dead(message: string): void;
};

/** 一问最多等这么久（和检查器一个用例一样），头一回起 Worker 也是 */
const PATIENCE = 3000;
const STRIKES = 2;
export const WIDTH = 720;
export const HEIGHT = 480;

export class Engine {
  private script: (setup: Setup) => string;
  private setup: Setup;
  private scale: () => number;
  private hooks: Hooks;
  private worker: Worker | null = null;
  private url = "";
  private ready = false;
  private everReady = false;
  private seq = 0;
  private asked: Ask | null = null;
  private wanted: Ask | null = null;
  /** 上一帧画的是哪一问，换颜色时照它重画 */
  private shown: Ask | null = null;
  private strikes = 0;
  private stopped = false;
  private timer: ReturnType<typeof setTimeout> | undefined;

  constructor(script: (setup: Setup) => string, setup: Setup, scale: () => number, hooks: Hooks) {
    this.script = script;
    this.setup = setup;
    this.scale = scale;
    this.hooks = hooks;
  }

  /** 要一帧；在忙就记着，前面那帧回来再问最新的 */
  want(ask: Ask) {
    if (this.stopped) return;
    this.wanted = ask;
    if (!this.worker) this.start();
    else this.pump();
  }

  /** 重置：换一个新的 Worker，之前停过也算了 */
  restart() {
    this.kill();
    this.wanted = this.shown = null;
    this.strikes = 0;
    this.stopped = false;
  }

  /** 用完了：收掉，也不再重试 */
  stop() {
    this.kill();
    this.wanted = null;
    this.stopped = true;
  }

  /** 不再往前推：正在算的这一段回来就算完 */
  halt() {
    if (this.wanted) this.wanted = { ...this.wanted, round: this.shown?.round ?? 0 };
    if (this.asked) this.asked = { ...this.asked, round: 0 };
  }

  /** 颜色换了：画笔的颜色在 Worker 里，要重起 */
  recolor(look: Record<string, string>) {
    if (JSON.stringify(look) === JSON.stringify(this.setup.look)) return;
    const again = this.wanted ?? this.asked ?? this.shown;
    this.setup = { ...this.setup, look };
    this.kill();
    if (again) this.want(again);
  }

  get idle() {
    return !this.asked && !this.wanted;
  }

  private start() {
    try {
      this.url = URL.createObjectURL(new Blob([this.script(this.setup)], { type: "text/javascript" }));
      this.worker = new Worker(this.url);
    } catch (e) {
      this.kill();
      this.stopped = true;
      this.hooks.dead(String(e));
      return;
    }
    const mine = this.worker;
    mine.onmessage = ({ data }) => mine === this.worker && this.hear(data);
    mine.onerror = (e) => {
      e.preventDefault();
      if (mine !== this.worker || this.ready) return;
      this.kill();
      this.stopped = true;
      this.hooks.dead(e.message || "起不来");
    };
    this.timer = setTimeout(() => this.late(), PATIENCE);
  }

  private pump() {
    if (!this.worker || !this.ready || this.asked || !this.wanted) return;
    this.asked = this.wanted;
    this.wanted = null;
    const { values, step, round } = this.asked;
    this.worker.postMessage({ seq: ++this.seq, values: JSON.stringify(values), step, round, width: WIDTH, height: HEIGHT, scale: this.scale() });
    this.timer = setTimeout(() => this.late(), PATIENCE);
  }

  private hear(data: { ready?: true; seq?: number; error?: string; round?: number; svg?: string; bitmap?: ImageBitmap | null }) {
    if (data.ready === true && !this.ready) {
      clearTimeout(this.timer);
      this.ready = this.everReady = true;
      return this.pump();
    }
    if (!this.asked || data.seq !== this.seq) return data.bitmap?.close();
    clearTimeout(this.timer);
    const ask = this.asked;
    this.asked = null;
    // 已经问了新的：别的步、推演的、出错的都过时了；同一步里拖着调的照画，不然算得慢时画面一直不动
    const old = this.wanted !== null;
    if (typeof data.svg !== "string" || typeof data.round !== "number") {
      this.strikes = 0;
      if (!old) this.hooks.wrong(String(data.error));
    } else if (old && (this.setup.rounds || this.wanted?.step !== ask.step)) data.bitmap?.close();
    else {
      // 一口气没推到的接着要。推到了才算这一问停得下来：不然每次重建都先交回前几轮，永远攒不到两回
      if (this.setup.rounds && data.round < ask.round) this.wanted = ask;
      else this.strikes = 0;
      this.shown = { ...ask, round: data.round };
      this.hooks.frame({ ask, round: data.round, svg: data.svg, bitmap: data.bitmap ?? null });
    }
    this.pump();
  }

  private late() {
    const again = this.wanted ?? this.asked;
    this.kill();
    if (!this.everReady) {
      this.stopped = true;
      return this.hooks.dead("起不来");
    }
    this.stopped = ++this.strikes >= STRIKES;
    this.wanted = null;
    this.hooks.stuck(this.stopped);
    // 外壳可能已经改问别的了
    if (!this.stopped && again) this.want(this.wanted ?? again);
  }

  private kill() {
    clearTimeout(this.timer);
    this.worker?.terminate();
    // 收掉以后再回收地址，不然还没读完脚本的 Worker 会起不来
    if (this.url) URL.revokeObjectURL(this.url);
    this.worker = null;
    this.url = "";
    this.ready = false;
    this.asked = null;
  }
}
