import type { MaiRequest } from "../app/nav.tsx";
import type { Graph, GraphKind } from "../shared/ipc.ts";
import { graphData, keepLight, KINDS, lightAnimation, matches, visibleGraph, type MaiNode, type Neighbor } from "./data.ts";
import { fitPadding } from "./fit.ts";
import { clamp, easeOut, lerp, Painter, type Camera } from "./paint.ts";
import { DEFAULT_FORCES, Simulation, type Forces } from "./sim.ts";
import { sleepOffset } from "./timing.ts";

export const GRAPH_QUERY = ["graph"] as const;
export const GRAPH_STALE_TIME = 5 * 60_000;

type Group = { id: number; query: string; color: number };
export type Adjustment = Forces & {
  search: string; kinds: Record<GraphKind, boolean>; orphans: boolean;
  byKind: boolean; groups: Group[]; arrows: boolean; names: boolean; textFade: number; linkWidth: number;
};
export const DEFAULT_ADJUSTMENT: Adjustment = {
  ...DEFAULT_FORCES, search: "", kinds: { note: true, source: true, report: true, chat: true, map: true, deck: true, lab: true },
  orphans: true, byKind: false, groups: [], arrows: false, names: true, textFade: .5, linkWidth: .5,
};

type Point = { x: number; y: number };
type Gesture = { start: Point; previous: Point; at: number; node: MaiNode | null; moved: boolean };
/** hits：点亮时命中的点的键，刷新后按它找回 */
type Light = ReturnType<typeof lightAnimation> & { top: MaiNode; hits: string[] };
export type GraphStatus = {
  selected: MaiNode | null; neighbors: Neighbor[]; nodes: number; edges: number;
  local: boolean; depth: number; light: string; replaying: boolean; ready: boolean;
};
export const EMPTY_STATUS: GraphStatus = {
  selected: null, neighbors: [], nodes: 0, edges: 0, local: false, depth: 1, light: "", replaying: false, ready: false,
};

type FrameSample = { frameMs: number; workMs: number; simMs: number; paintMs: number };
declare global {
  interface Window {
    __maiPerf?: { fps: number; ms: number; frames: FrameSample[] };
  }
}

const REPLAY_MS = 5200;
const CAMERA_MS = 520;
const LIGHT_VALUES = [1, .62, .34];
export class GraphView {
  private painter: Painter;
  private sim = new Simulation(DEFAULT_FORCES);
  private adjustment = DEFAULT_ADJUSTMENT;
  private data = graphData({ nodes: [], edges: [] });
  private visible = visibleGraph(this.data, DEFAULT_ADJUSTMENT.kinds, "", true, Infinity, null, 1);
  private cam: Camera = { x: 0, y: 0, k: 1 };
  private cameraMove: { from: Camera; to: Camera; at: number } | null = null;
  private width = 0;
  private height = 0;
  private dpr = 1;
  private selected: MaiNode | null = null;
  private hover: MaiNode | null = null;
  private light: Light | null = null;
  private pendingLight: { center: MaiNode; hits: string[] } | null = null;
  private local = false;
  private depth = 1;
  private replay: { at: number; count: number; reported: number } | null = null;
  private motion = matchMedia("(prefers-reduced-motion: reduce)");
  private raf = 0;
  private lastFrame = 0;
  private warmTicks = 0;
  private fitAfterWarm: "initial" | "animate" | null = null;
  /** 第一次打开：模拟冷下来以后再看全一次（预热后图还会往外长）；站主动过镜头就不了 */
  private refitOnSettle = false;
  private minK = .25;
  private loaded = false;
  private ready = false;
  private localCenter: MaiNode | null = null;
  private request?: MaiRequest;
  private pointers = new Map<number, Point>();
  private gesture: Gesture | null = null;
  private resizeObserver: ResizeObserver;
  private themeObserver: MutationObserver;
  private events = new AbortController();
  private samples: FrameSample[] = [];
  private dirtyFocus = true;
  private focus = new Map<MaiNode, number>();
  private focusCenter: MaiNode | null = null;
  private lightFocus = false;
  /** 画布尺寸为零或窗口藏起来的那一刻；醒来时把动画的起点往后挪这么久 */
  private sleptAt: number | null = null;

  constructor(
    private canvas: HTMLCanvasElement,
    private publish: (status: GraphStatus) => void,
    private publishAdjustment: (adjustment: Adjustment) => void,
    private perf: HTMLOutputElement | null,
  ) {
    this.painter = new Painter(canvas);
    this.resizeObserver = new ResizeObserver(this.resize);
    this.resizeObserver.observe(canvas);
    this.themeObserver = new MutationObserver(() => {
      this.painter.recolor();
      this.kick();
    });
    this.themeObserver.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme", "data-palette"] });
    const { signal } = this.events;
    canvas.addEventListener("pointerdown", this.down, { signal });
    canvas.addEventListener("pointermove", this.move, { signal });
    canvas.addEventListener("pointerup", this.up, { signal });
    canvas.addEventListener("pointercancel", this.up, { signal });
    canvas.addEventListener("lostpointercapture", this.up, { signal });
    canvas.addEventListener("pointerleave", this.leave, { signal });
    canvas.addEventListener("wheel", this.wheel, { passive: false, signal });
    canvas.addEventListener("keydown", this.key, { signal });
    this.motion.addEventListener("change", this.motionChanged, { signal });
    document.fonts.addEventListener("loadingdone", () => {
      this.painter.clearLabels();
      this.kick();
    }, { signal });
    window.addEventListener("resize", this.resize, { signal });
    document.addEventListener("visibilitychange", this.visibility, { signal });
    this.resize();
  }

  destroy() {
    this.events.abort();
    this.resizeObserver.disconnect();
    this.themeObserver.disconnect();
    cancelAnimationFrame(this.raf);
  }

  setGraph(graph: Graph, request?: MaiRequest) {
    const first = !this.loaded;
    this.loaded = true;
    const entry = request !== this.request;
    this.request = request;
    const previous = this.data;
    // Studio 更新带来的刷新：点亮按键找回；换了入口请求的照新请求来
    const lit = entry ? null
      : this.light ? { top: this.light.top.key, hits: this.light.hits, now: true }
      : this.pendingLight ? { top: this.pendingLight.center.key, hits: this.pendingLight.hits, now: false } : null;
    this.releaseNode();
    this.setHover(null);
    this.light = this.pendingLight = this.replay = null;
    this.sim.alphaTarget = 0;

    // 尚未索引的对话也能从右栏聚焦。保留右栏补到的引用边，合并同向同种的边。
    if (request?.local) {
      const local = request.local;
      const keys = new Set(graph.nodes.map((n) => n.key));
      const edges = new Set(graph.edges.map((e) => JSON.stringify([e.from, e.to, e.kind])));
      graph = {
        nodes: [...graph.nodes, ...local.nodes.filter((n) => !keys.has(n.key))],
        edges: [...graph.edges, ...local.edges.filter((e) => !edges.has(JSON.stringify([e.from, e.to, e.kind])))],
      };
    }

    this.data = graphData(graph);
    if (!first) {
      for (const n of this.data.nodes) {
        const old = previous.byKey.get(n.key);
        if (!old) continue;
        n.x = old.x; n.y = old.y; n.vx = old.vx; n.vy = old.vy;
        n.z = old.z; n.ink = old.ink; n.label = old.label;
      }
      this.painter.clearLabels();
    }
    this.selected = this.selected ? this.data.byKey.get(this.selected.key) ?? null : null;
    this.localCenter = this.localCenter ? this.data.byKey.get(this.localCenter.key) ?? null : null;
    if (!this.localCenter) this.local = false;

    const center = request?.focus ? this.data.byKey.get(request.focus) : undefined;
    if (entry && center) {
      this.selected = center;
      this.local = true;
      this.localCenter = center;
      this.depth = 1;
      this.enableKind(center.kind);
    }
    this.visible = { nodes: [], edges: [], adj: new Map() };
    this.refilter(false);
    if (first || (entry && center)) {
      this.warm(first ? (this.motion.matches ? 400 : 90) : 60, first ? "initial" : "animate");
    }
    if (entry && request?.lit?.length) {
      const top = center ?? request.lit.map((key) => this.data.byKey.get(key)).find((n) => n && this.visible.adj.has(n));
      if (top) this.pendingLight = { center: top, hits: [top.key, ...request.lit] };
    }
    const kept = lit && keepLight(lit.top, lit.hits, this.data.byKey, this.visible.adj);
    if (kept && lit.now) this.startLight(kept.center, kept.hits, true);
    else if (kept) this.pendingLight = kept;
    this.report();
    this.kick();
  }

  setAdjustment(next: Adjustment) {
    const old = this.adjustment;
    this.adjustment = next;
    this.publishAdjustment(next);
    if (old.center !== next.center || old.repel !== next.repel || old.linkForce !== next.linkForce ||
        old.linkDist !== next.linkDist || old.nodeSize !== next.nodeSize) this.sim.setForces(next);
    if (old.kinds !== next.kinds || old.search !== next.search || old.orphans !== next.orphans) {
      if ((this.selected && !next.kinds[this.selected.kind]) || (this.localCenter && !next.kinds[this.localCenter.kind])) {
        const refit = this.local;
        this.selected = this.localCenter = null;
        this.local = false;
        if (refit) this.warm(40, "animate");
      }
      this.refilter();
      this.report();
    }
    if (old.groups !== next.groups || old.byKind !== next.byKind) this.assignColors();
    this.kick();
  }

  select(node: MaiNode | null) {
    if (!this.ready) return;
    if (node) node = this.data.byKey.get(node.key) ?? null;
    this.clearLight(false);
    const refit = this.local;
    this.selected = node;
    this.setHover(null);
    if (!node) { this.local = false; this.localCenter = null; }
    if (refit || (node && !this.visible.adj.has(node))) {
      // 全图的邻居清单也能跳到被筛掉的点。
      if (node && !this.visible.adj.has(node)) {
        this.enableKind(node.kind);
        this.local = true;
      }
      this.localCenter = this.local ? node : null;
      this.refilter();
      this.warm(40, "animate");
    }
    this.dirtyFocus = true;
    this.report();
    this.kick();
  }

  private enableKind(kind: GraphKind) {
    if (this.adjustment.kinds[kind]) return;
    this.adjustment = { ...this.adjustment, kinds: { ...this.adjustment.kinds, [kind]: true } };
    this.publishAdjustment(this.adjustment);
  }

  toggleLocal() {
    if (!this.selected) return;
    this.local = !this.local;
    this.localCenter = this.local ? this.selected : null;
    this.setHover(null);
    this.refilter();
    this.warm(60, "animate");
    this.report();
    this.kick();
  }

  setDepth(depth: number) {
    this.depth = depth;
    this.setHover(null);
    this.refilter();
    this.warm(60, "animate");
    this.report();
    this.kick();
  }

  lightSelected() {
    const node = this.selected;
    if (!node) return;
    this.selected = null;
    // 保留局部片段的中心，卡片收起；点空白时再回全图。
    this.startLight(node, [node.key]);
    this.report();
    this.kick();
  }

  clearLight(report = true) {
    this.light = this.pendingLight = null;
    this.dirtyFocus = true;
    if (report) { this.report(); this.kick(); }
  }

  play() {
    if (!this.ready) return;
    this.selected = this.localCenter = null;
    this.local = false;
    this.setHover(null);
    this.clearLight(false);
    this.replay = this.motion.matches ? null : { at: performance.now(), count: 0, reported: 0 };
    this.sim.alphaTarget = this.replay ? .2 : 0;
    this.warmTicks = 0;
    this.fitAfterWarm = null;
    this.refilter(false);
    this.report();
    this.kick();
  }

  fit(instant = false) {
    if (!this.width || !this.height || !this.visible.nodes.length) return;
    let left = Infinity, top = Infinity, right = -Infinity, bottom = -Infinity;
    for (const n of this.visible.nodes) {
      left = Math.min(left, n.x - n.r0);
      right = Math.max(right, n.x + n.r0);
      top = Math.min(top, n.y - n.r0);
      bottom = Math.max(bottom, n.y + n.r0 + 14);
    }
    const stage = this.canvas.parentElement!;
    const css = getComputedStyle(stage);
    const base = { left: parseFloat(css.scrollPaddingLeft), top: parseFloat(css.scrollPaddingTop), bottom: parseFloat(css.scrollPaddingBottom) };
    const panel = stage.querySelector(".mai-panel")?.getBoundingClientRect();
    const foot = stage.querySelector(".mai-foot")?.getBoundingClientRect();
    const pad = fitPadding(this.canvas.getBoundingClientRect(), base, panel, foot);
    const k = clamp(Math.min(
      (this.width - pad.left - pad.right) / Math.max(60, right - left),
      (this.height - pad.top - pad.bottom) / Math.max(60, bottom - top),
    ), .02, 1.8);
    // 缩放下限平常是 0.25；图大到 0.25 也装不下时，放宽到刚好看全
    this.minK = Math.min(.25, k);
    const to = { x: (left + right) / 2 + (pad.right - pad.left) / (2 * k), y: (top + bottom) / 2 + (pad.bottom - pad.top) / (2 * k), k };
    if (instant || this.motion.matches) { this.cam = to; this.cameraMove = null; }
    else this.cameraMove = { from: { ...this.cam }, to, at: performance.now() };
    this.kick();
  }

  zoom(factor: number, x = this.width / 2, y = this.height / 2) {
    const before = this.world(x, y);
    this.manualCamera();
    this.cam.k = clamp(this.cam.k * factor, this.minK, 4);
    this.cam.x = before.x - (x - this.width / 2) / this.cam.k;
    this.cam.y = before.y - (y - this.height / 2) / this.cam.k;
    this.kick();
  }

  private report() {
    const neighbors: Neighbor[] = [];
    if (this.selected) {
      const seen = new Set<MaiNode>();
      for (const next of this.data.adj.get(this.selected)!) {
        if (seen.has(next.node)) continue;
        seen.add(next.node);
        neighbors.push(next);
      }
    }
    this.publish({
      selected: this.selected, neighbors,
      nodes: this.visible.nodes.length, edges: this.visible.edges.length, local: this.local, depth: this.depth,
      light: this.light?.top.title ?? "", replaying: !!this.replay, ready: this.ready,
    });
  }

  private refilter(animate = true) {
    const { kinds, orphans, search } = this.adjustment;
    const before = this.visible.adj;
    const center = this.local ? this.localCenter : null;
    this.visible = visibleGraph(this.data, kinds, search.trim().toLowerCase(), orphans, this.replay?.count ?? Infinity, center, this.depth);
    if (this.hover && !this.visible.adj.has(this.hover)) this.setHover(null);
    if (this.selected && !this.visible.adj.has(this.selected)) this.selected = null;
    if (this.light && !this.visible.adj.has(this.light.top)) this.light = null;
    if (animate && !this.motion.matches) {
      const now = performance.now();
      for (const n of this.visible.nodes) {
        if (before.has(n)) continue;
        const source = this.visible.adj.get(n)!.find(({ node }) => before.has(node))?.node;
        const angle = n.index * 2.4;
        if (source) {
          n.x = source.x + 14 * Math.cos(angle);
          n.y = source.y + 14 * Math.sin(angle);
          n.vx = n.vy = 0;
        }
        n.popAt = now;
      }
    }
    this.sim.setGraph(this.visible.nodes, this.visible.edges);
    this.dirtyFocus = true;
    this.assignColors();
  }

  private assignColors() {
    const { groups, byKind } = this.adjustment;
    const terms = groups.map((g) => ({ ...g, query: g.query.trim().toLowerCase() })).filter((g) => g.query);
    for (const n of this.visible.nodes) n.color = terms.find((g) => matches(n, g.query))?.color ?? (byKind ? KINDS[n.kind].color : 0);
  }

  /** instant：刷新后找回的点亮直接到终态，不再放一遍 */
  private startLight(top: MaiNode, hits: string[], instant = false) {
    const visible = hits.map((key) => this.data.byKey.get(key)).filter((n): n is MaiNode => !!n && this.visible.adj.has(n));
    const animation = lightAnimation([...new Set(visible)], this.visible.adj, performance.now(), instant || this.motion.matches);
    if (animation.reaches.size) this.light = { top, hits, ...animation };
    this.setHover(null);
    this.dirtyFocus = true;
  }

  private warm(ticks: number, fit: "initial" | "animate") {
    this.warmTicks = ticks;
    this.fitAfterWarm = fit;
  }

  private resize = () => {
    const { clientWidth, clientHeight } = this.canvas;
    const dpr = Math.min(devicePixelRatio, 2);
    if (this.width === clientWidth && this.height === clientHeight && this.dpr === dpr) return;
    this.width = clientWidth;
    this.height = clientHeight;
    this.dpr = dpr;
    this.canvas.width = Math.round(this.width * dpr);
    this.canvas.height = Math.round(this.height * dpr);
    if (this.width && this.height) this.wake();
    else this.sleep();
  };

  private visibility = () => {
    if (document.hidden) this.sleep();
    else this.wake();
  };

  /** 看不见了：停帧，放掉拖拽和拖点时的升温 */
  private sleep() {
    cancelAnimationFrame(this.raf);
    this.raf = 0;
    this.sleptAt ??= performance.now();
    for (const id of this.pointers.keys()) {
      if (this.canvas.hasPointerCapture(id)) this.canvas.releasePointerCapture(id);
    }
    this.pointers.clear();
    this.releaseNode();
    this.gesture = null;
    this.canvas.style.cursor = "";
  }

  /** 又看得见了：重放、镜头、点亮的起点往后挪过睡着的时长，再续帧 */
  private wake() {
    if (!this.width || !this.height || document.hidden) return;
    if (this.sleptAt !== null) {
      const sleptAt = this.sleptAt, now = performance.now();
      this.sleptAt = null;
      const { replay, cameraMove, light } = this;
      if (replay) replay.at += sleepOffset(replay.at, replay.at + REPLAY_MS, sleptAt, now);
      if (cameraMove) cameraMove.at += sleepOffset(cameraMove.at, cameraMove.at + CAMERA_MS, sleptAt, now);
      if (light) {
        const offset = sleepOffset(light.at, light.end, sleptAt, now);
        if (offset) {
          for (const reach of light.reaches.values()) reach.at += offset;
          light.at += offset;
          light.end += offset;
        }
      }
    }
    this.kick();
  }

  private motionChanged = () => {
    if (this.motion.matches) {
      if (this.replay) this.play();
      if (this.light) {
        for (const reach of this.light.reaches.values()) reach.at = -Infinity;
        this.light.end = 0;
        this.dirtyFocus = true;
      }
      if (this.sim.alphaTarget === 0) this.warmTicks = Math.max(this.warmTicks, 400);
    }
    this.kick();
  };

  private kick() {
    if (!this.raf && this.width && this.height && !document.hidden) {
      this.lastFrame = 0;
      this.raf = requestAnimationFrame(this.frame);
    }
  }

  private frame = (now: number) => {
    const began = performance.now();
    const delta = this.lastFrame ? now - this.lastFrame : 0;
    const dt = clamp(delta || 16.7, 0, 64);
    this.lastFrame = now;
    let busy = false;
    const reduced = this.motion.matches;

    if (this.replay) {
      const replay = this.replay;
      const progress = clamp((now - replay.at) / REPLAY_MS, 0, 1);
      const count = Math.ceil(progress * this.data.nodes.length);
      if (count !== replay.count) {
        replay.count = count;
        this.refilter();
      }
      if (progress >= 1) {
        this.replay = null;
        this.sim.alphaTarget = 0;
        this.report();
      } else if (now - replay.reported >= 100) {
        replay.reported = now;
        this.report();
      }
      busy = true;
    }

    const settle = reduced && this.sim.alphaTarget === 0;
    if (this.warmTicks > 0 || (settle && this.sim.active)) {
      // 大图预热分帧，给输入事件留出时间。
      do {
        if (!this.sim.active) { this.warmTicks = 0; break; }
        this.sim.tick();
        if (this.warmTicks > 0) this.warmTicks--;
      } while ((this.warmTicks > 0 || (settle && this.sim.active)) && performance.now() - began < 8);
      if (this.warmTicks > 0 || (settle && this.sim.active)) {
        this.raf = requestAnimationFrame(this.frame);
        return;
      }
    } else if (this.sim.active) {
      this.sim.tick();
      busy = this.sim.active || busy;
    }
    if (this.fitAfterWarm) {
      if (this.fitAfterWarm === "initial") this.refitOnSettle = true;
      this.fit(this.fitAfterWarm === "initial");
      this.fitAfterWarm = null;
      busy ||= this.sim.active;
    }
    if (this.refitOnSettle && !this.sim.active) {
      this.refitOnSettle = false;
      this.fit();
      busy = true;
    }
    if (this.pendingLight) {
      const { center, hits } = this.pendingLight;
      this.pendingLight = null;
      this.startLight(center, hits);
      this.report();
    }
    if (!this.ready && this.loaded) {
      this.ready = true;
      this.report();
    }
    const afterSim = performance.now();

    if (this.cameraMove) {
      const { from, to, at } = this.cameraMove;
      const t = reduced ? 1 : clamp((now - at) / CAMERA_MS, 0, 1);
      const e = easeOut(t);
      this.cam = { x: lerp(from.x, to.x, e), y: lerp(from.y, to.y, e), k: lerp(from.k, to.k, e) };
      if (t === 1) this.cameraMove = null;
      else busy = true;
    }

    const lightBusy = !!this.light && now < this.light.end;
    if (this.dirtyFocus || this.light?.end) this.updateFocus(now);
    if (this.light && !lightBusy) this.light.end = 0;
    busy = this.fade(dt, now, reduced) || busy || lightBusy || !!this.gesture?.moved;
    this.painter.paint({
      nodes: this.visible.nodes, edges: this.visible.edges, cam: this.cam,
      nodeSize: this.adjustment.nodeSize, linkWidth: this.adjustment.linkWidth, arrows: this.adjustment.arrows,
      selected: this.selected, hover: this.hover, light: this.light?.reaches, lightTop: this.light?.top, now, reduced,
    }, this.width, this.height, this.dpr);
    if (this.perf) this.recordPerf(delta, began, afterSim);
    this.raf = busy ? requestAnimationFrame(this.frame) : 0;
  };

  private updateFocus(now: number) {
    this.dirtyFocus = false;
    this.focus.clear();
    this.focusCenter = this.hover ?? (this.light ? null : this.selected);
    this.lightFocus = !this.hover && !!this.light;
    if (this.focusCenter) {
      this.focus.set(this.focusCenter, 1);
      for (const { node } of this.visible.adj.get(this.focusCenter) ?? []) this.focus.set(node, 1);
    } else if (this.lightFocus) {
      for (const [node, reach] of this.light!.reaches) {
        if (now >= reach.at && this.visible.adj.has(node)) this.focus.set(node, LIGHT_VALUES[reach.ring]);
      }
    }
  }

  private fade(dt: number, now: number, reduced: boolean) {
    let busy = false;
    const active = !!this.focusCenter || this.lightFocus;
    const inkStep = reduced ? 1 : 1 - Math.exp(-dt / 55);
    const depthStep = reduced ? 1 : 1 - Math.exp(-dt / 90);
    const labelStep = reduced ? 1 : .22;
    const os = 1.25 * 3 ** ((this.adjustment.textFade - .5) * 2);
    const zoomA = clamp((this.cam.k * os - 1) / 3.75, 0, 1);
    const advance = (value: number, target: number, amount: number, epsilon = .004) => {
      if (reduced || Math.abs(value - target) < epsilon) return target;
      busy = true;
      return lerp(value, target, amount);
    };
    for (const n of this.visible.nodes) {
      const focus = this.focus.get(n) ?? 0;
      const ink = n === this.selected || n === this.focusCenter ? 1 : this.lightFocus ? focus : 0;
      // 名字关掉时只留悬停或选中的那一个点的
      const target = !this.adjustment.names ? Number(n === this.focusCenter)
        : active ? (focus ? 1 : 0) : n.z0 === 0 ? Math.max(zoomA, .92) : n.z0 === .5 ? zoomA : 0;
      n.ink = advance(n.ink, ink, inkStep);
      n.z = advance(n.z, active ? (focus ? 0 : 1) : n.z0, depthStep);
      n.label = advance(n.label, target, labelStep, .01);
      n.emphasis = !!focus || n === this.selected;
      if (!reduced && now - n.popAt < 320) busy = true;
    }
    for (const edge of this.visible.edges) {
      const strength = Math.min(this.focus.get(edge.a) ?? 0, this.focus.get(edge.b) ?? 0);
      const ink = this.lightFocus ? (strength > .5 ? 1 : strength ? .55 : 0) : edge.a === this.focusCenter || edge.b === this.focusCenter ? 1 : 0;
      edge.ink = advance(edge.ink, ink, inkStep);
    }
    return busy;
  }

  private recordPerf(delta: number, began: number, afterSim: number) {
    if (!delta) {
      this.samples.length = 0;
      return;
    }
    const end = performance.now();
    this.samples.push({ frameMs: delta, workMs: end - began, simMs: afterSim - began, paintMs: end - afterSim });
    if (this.samples.length > 120) this.samples.shift();
    const recent = this.samples.slice(-30);
    const ms = recent.reduce((sum, s) => sum + s.frameMs, 0) / recent.length;
    const fps = 1000 / ms;
    window.__maiPerf = { fps, ms, frames: this.samples };
    this.perf!.textContent = `${fps.toFixed(0)} fps · ${ms.toFixed(1)} ms`;
  }

  private at(e: MouseEvent): Point {
    const bounds = this.canvas.getBoundingClientRect();
    return { x: e.clientX - bounds.left, y: e.clientY - bounds.top };
  }

  private world(x: number, y: number): Point {
    return { x: this.cam.x + (x - this.width / 2) / this.cam.k, y: this.cam.y + (y - this.height / 2) / this.cam.k };
  }

  private pick(point: Point, slop: number) {
    const p = this.world(point.x, point.y);
    let winner: MaiNode | null = null, closest = Infinity;
    for (const n of this.visible.nodes) {
      const dx = n.x - p.x, dy = n.y - p.y;
      const d2 = dx * dx + dy * dy;
      const r = n.r0 * (.5 + this.adjustment.nodeSize) + slop / this.cam.k;
      if (d2 <= r * r && d2 < closest) { winner = n; closest = d2; }
    }
    return winner;
  }

  private setHover(node: MaiNode | null) {
    if (this.hover === node) return;
    this.hover = node;
    this.dirtyFocus = true;
    if (!this.gesture?.moved) this.canvas.style.cursor = node ? "pointer" : "";
    this.kick();
  }

  /** 站主自己动了镜头：正在走的、等着做的自动看全都作废 */
  private manualCamera() {
    this.cameraMove = this.fitAfterWarm = null;
    this.refitOnSettle = false;
  }

  private pan(x: number, y: number) {
    this.manualCamera();
    this.cam.x += x / this.cam.k;
    this.cam.y += y / this.cam.k;
    this.kick();
  }

  private down = (e: PointerEvent) => {
    if (e.button !== 0 || !this.ready || this.pointers.size >= 2) return;
    const point = this.at(e);
    this.pointers.set(e.pointerId, point);
    this.canvas.setPointerCapture(e.pointerId);
    this.canvas.focus({ preventScroll: true });
    this.manualCamera();
    if (this.pointers.size === 2) {
      this.releaseNode();
      this.gesture = null;
      this.setHover(null);
      this.canvas.style.cursor = "grabbing";
    } else {
      this.gesture = { start: point, previous: point, at: performance.now(), node: this.pick(point, e.pointerType === "mouse" ? 5 : 14), moved: false };
    }
  };

  private move = (e: PointerEvent) => {
    const point = this.at(e);
    if (!this.pointers.has(e.pointerId)) {
      if (!this.pointers.size && e.pointerType === "mouse" && e.buttons === 0 && this.ready) this.setHover(this.pick(point, 5));
      return;
    }
    const old = this.pointers.get(e.pointerId)!;
    this.pointers.set(e.pointerId, point);
    if (this.pointers.size === 2) {
      const other = [...this.pointers].find(([id]) => id !== e.pointerId)![1];
      const previousDist = Math.hypot(old.x - other.x, old.y - other.y);
      const distance = Math.hypot(point.x - other.x, point.y - other.y);
      this.pan((old.x - point.x) / 2, (old.y - point.y) / 2);
      this.zoom(distance / Math.max(1, previousDist), (point.x + other.x) / 2, (point.y + other.y) / 2);
      return;
    }
    const gesture = this.gesture;
    if (!gesture) return;
    if (!gesture.moved) {
      if (Math.hypot(point.x - gesture.start.x, point.y - gesture.start.y) <= 5) return;
      gesture.moved = true;
      this.canvas.style.cursor = "grabbing";
      if (gesture.node) {
        this.setHover(gesture.node);
        this.sim.alphaTarget = .3;
        this.sim.reheat(.3);
      } else this.setHover(null);
    }
    if (gesture.node) {
      const p = this.world(point.x, point.y);
      gesture.node.fx = p.x;
      gesture.node.fy = p.y;
      this.kick();
    } else this.pan(gesture.previous.x - point.x, gesture.previous.y - point.y);
    gesture.previous = point;
  };

  private releaseNode() {
    if (this.gesture?.node) {
      this.gesture.node.fx = this.gesture.node.fy = null;
      this.sim.alphaTarget = this.replay ? .2 : 0;
      this.gesture.node = null;
    }
  }

  private up = (e: PointerEvent) => {
    if (!this.pointers.delete(e.pointerId)) return;
    if (this.pointers.size) {
      const point = this.pointers.values().next().value!;
      this.gesture = { start: point, previous: point, at: 0, node: null, moved: true };
      return;
    }
    const gesture = this.gesture;
    const picked = gesture?.node ?? null;
    this.releaseNode();
    this.gesture = null;
    if (e.type === "pointerup" && gesture && !gesture.moved && performance.now() - gesture.at < 500) this.select(picked);
    else if (e.pointerType !== "mouse" || e.type !== "pointerup") this.setHover(null);
    this.canvas.style.cursor = this.hover ? "pointer" : "";
    this.kick();
  };

  private leave = () => { if (!this.gesture) this.setHover(null); };

  private wheel = (e: WheelEvent) => {
    if (!this.ready) return;
    e.preventDefault();
    const point = this.at(e);
    const delta = e.deltaY * (e.deltaMode === 1 ? 30 : 1);
    this.zoom(Math.exp(-delta * (e.ctrlKey ? .012 : .0016)), point.x, point.y);
    if (this.hover) this.setHover(this.pick(point, 5));
  };

  private key = (e: KeyboardEvent) => {
    if (!this.ready || e.metaKey || e.ctrlKey || e.altKey) return;
    switch (e.key) {
      case "+": case "=": this.zoom(1.25); break;
      case "-": case "_": this.zoom(.8); break;
      case "0": this.fit(); break;
      case "ArrowLeft": this.pan(-60, 0); break;
      case "ArrowRight": this.pan(60, 0); break;
      case "ArrowUp": this.pan(0, -60); break;
      case "ArrowDown": this.pan(0, 60); break;
      case "Escape": this.select(null); break;
      default: return;
    }
    e.preventDefault();
  };
}
