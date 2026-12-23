import type { LightReach, MaiEdge, MaiNode } from "./data.ts";

export const clamp = (n: number, min: number, max: number) => Math.max(min, Math.min(n, max));
export const lerp = (a: number, b: number, t: number) => a + (b - a) * t;

function bezier(x1: number, y1: number, x2: number, y2: number) {
  const at = (t: number, a: number, b: number) => 3 * (1 - t) * t * ((1 - t) * a + t * b) + t ** 3;
  const samples = Array.from({ length: 257 }, (_, i) => {
    if (i === 0 || i === 256) return i / 256;
    let lo = 0, hi = 1;
    for (let step = 0; step < 16; step++) {
      const t = (lo + hi) / 2;
      if (at(t, x1, x2) < i / 256) lo = t;
      else hi = t;
    }
    return at((lo + hi) / 2, y1, y2);
  });
  return (t: number) => {
    const i = Math.floor(t * 256);
    return i >= 256 ? 1 : lerp(samples[i], samples[i + 1], t * 256 - i);
  };
}
export const easeOut = bezier(.23, 1, .32, 1);
const spring = bezier(.34, 1.56, .64, 1);
const draw = bezier(.3, .6, .3, 1);

export type Camera = { x: number; y: number; k: number };

type Scene = {
  nodes: MaiNode[]; edges: MaiEdge[]; cam: Camera;
  nodeSize: number; linkWidth: number; arrows: boolean;
  hover: MaiNode | null; selected: MaiNode | null;
  light: Map<MaiNode, LightReach> | undefined; lightTop: MaiNode | undefined;
  now: number; reduced: boolean;
};
type Label = { image: HTMLCanvasElement; width: number; height: number };

function sprite(width: number, height: number) {
  const image = document.createElement("canvas");
  image.width = Math.ceil(width * 2);
  image.height = Math.ceil(height * 2);
  const ctx = image.getContext("2d")!;
  ctx.scale(2, 2);
  return { image, ctx };
}

/** 图表色有几种；点的颜色 0 是不上色，1 到它是各种类，再后面一个是强调色 */
export const CHARTS = 7;
const LIT = CHARTS + 1;

function palette(element: HTMLElement) {
  const css = getComputedStyle(element);
  const color = (name: string) => css.getPropertyValue(`--color-${name}`).trim();
  return {
    node: [color("text-3"), ...Array.from({ length: CHARTS }, (_, i) => color(`chart-${i + 1}`)), color("accent")],
    line: color("line-2"), accent: color("accent"), page: color("page"),
    coral: color("coral"), text: color("text"), text2: color("text-2"),
    serif: css.getPropertyValue("--font-serif").trim(),
  };
}

export class Painter {
  private ctx: CanvasRenderingContext2D;
  private colors: ReturnType<typeof palette>;
  private dots = Array.from({ length: LIT + 1 }, () => new Map<number, HTMLCanvasElement>());
  private labels = new Map<string, Label>();
  private named: MaiNode[] = [];
  private taken = new Map<number, (readonly [number, number, number, number])[]>();
  private ordered: MaiNode[] = [];

  constructor(private canvas: HTMLCanvasElement) {
    this.ctx = canvas.getContext("2d")!;
    this.colors = palette(canvas);
  }

  recolor() {
    this.colors = palette(this.canvas);
    for (const dots of this.dots) dots.clear();
    this.labels.clear();
  }

  clearLabels() { this.labels.clear(); }

  private circle(x: number, y: number, radius: number, color: string) {
    const ctx = this.ctx;
    ctx.fillStyle = color;
    ctx.beginPath();
    ctx.arc(x, y, radius, 0, Math.PI * 2);
    ctx.fill();
  }

  private dot(n: MaiNode, hue: number, opacity: number) {
    if (opacity < .004) return;
    const ctx = this.ctx;
    ctx.globalAlpha = opacity;
    const { sr, sx, sy, blur } = n;
    const color = this.colors.node[hue];
    if (blur <= .15 || !color.startsWith("#") || color.length !== 7) {
      this.circle(sx, sy, sr, color);
      return;
    }
    const layer = Math.round(blur * 8);
    const radius = Math.max(1, Math.round(sr * 2));
    const key = radius * 32 + layer;
    const b = layer / 8, r = radius / 2;
    const outer = r + b * 2.2;
    const cached = this.dots[hue];
    let image = cached.get(key);
    if (!image) {
      const dot = sprite(2 * outer + 2, 2 * outer + 2);
      image = dot.image;
      const center = image.width / 4;
      const g = dot.ctx.createRadialGradient(center, center, Math.max(0, r - b * 1.3), center, center, outer);
      g.addColorStop(0, color);
      g.addColorStop(1, `${color}00`);
      dot.ctx.fillStyle = g;
      dot.ctx.fillRect(0, 0, image.width / 2, image.height / 2);
      cached.set(key, image);
    }
    const span = image.width / 2;
    ctx.drawImage(image, sx - span / 2, sy - span / 2, span, span);
  }

  private line(x: number, y: number, toX: number, toY: number, width: number, opacity: number, color: string) {
    if (opacity < .004) return;
    const ctx = this.ctx;
    ctx.globalAlpha = opacity;
    ctx.strokeStyle = color;
    ctx.lineWidth = width;
    ctx.beginPath();
    ctx.moveTo(x, y);
    ctx.lineTo(toX, toY);
    ctx.stroke();
  }

  private label(title: string, strong: boolean) {
    const key = (strong ? "1" : "0") + title;
    const hit = this.labels.get(key);
    if (hit) return hit;
    const font = `${strong ? 700 : 400} 14px ${this.colors.serif}`;
    this.ctx.font = font;
    const width = Math.ceil(this.ctx.measureText(title).width) + 8;
    const height = 26;
    const { ctx, image } = sprite(width, height);
    ctx.font = font;
    ctx.textAlign = "center";
    ctx.textBaseline = "top";
    ctx.lineJoin = "round";
    ctx.lineWidth = 3;
    ctx.strokeStyle = this.colors.page;
    ctx.fillStyle = strong ? this.colors.text : this.colors.text2;
    ctx.strokeText(title, width / 2, 3);
    ctx.fillText(title, width / 2, 3);
    const label = { image, width, height };
    this.labels.set(key, label);
    return label;
  }

  paint(scene: Scene, width: number, height: number, dpr: number) {
    const { nodes, edges, cam, hover, selected, light, lightTop, now, reduced } = scene;
    const ctx = this.ctx, c = this.colors, { k } = cam;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, width, height);
    ctx.lineCap = ctx.lineJoin = "round";
    const lineWidth = 3 ** (scene.linkWidth - .5) * clamp(Math.sqrt(k), .6, 1.6);
    const accentWidth = lineWidth * 1.5;
    const depthZoom = clamp(k, .6, 2);
    const size = (.5 + scene.nodeSize) * k;
    for (const n of nodes) {
      const pop = reduced ? 1 : clamp((now - n.popAt) / 320, 0, 1);
      let scale = pop < 1 ? lerp(.2, 1, spring(pop)) : 1;
      const reach = light?.get(n);
      const arrival = reach && !reduced ? (now - reach.at) / 320 : 1;
      if (arrival >= 0 && arrival < 1) scale *= lerp(.86, 1, spring(arrival));
      n.sx = width / 2 + (n.x - cam.x) * k;
      n.sy = height / 2 + (n.y - cam.y) * k;
      n.sr = Math.max(.6, n.r0 * size * scale * (1 - .4 * n.z));
      n.opacity = Math.min(1, pop * 2.5) * (n.z < .5 ? 1 - .76 * n.z : .62 - .64 * (n.z - .5));
      n.blur = (n.z < .5 ? .8 * n.z : .4 + 1.8 * (n.z - .5)) * depthZoom;
    }
    const right = width + 40, bottom = height + 40;
    const arrowSize = scene.arrows ? clamp(4.5 * k ** .6, 3, 8) : 0;
    for (const e of edges) {
      const { a, b, ink } = e;
      if ((a.sx < -40 && b.sx < -40) || (a.sx > right && b.sx > right) ||
          (a.sy < -40 && b.sy < -40) || (a.sy > bottom && b.sy > bottom)) continue;
      const base = .8 * Math.min(a.opacity, b.opacity);
      this.line(a.sx, a.sy, b.sx, b.sy, lineWidth + (a.blur + b.blur) * .4, base * (1 - ink), c.line);
      if (!hover && light && !reduced) {
        const to = light.get(a)?.edge === e ? a : light.get(b)?.edge === e ? b : null;
        if (to) {
          const reach = light.get(to)!;
          if (now < reach.at) {
            const from = reach.from!;
            const progress = draw(clamp((now - reach.at + 500) / 500, 0, 1));
            if (progress > 0) this.line(from.sx, from.sy, lerp(from.sx, to.sx, progress), lerp(from.sy, to.sy, progress), accentWidth, 1, c.accent);
            continue;
          }
        }
      }
      if (ink > .02) this.line(a.sx, a.sy, b.sx, b.sy, accentWidth, ink, c.accent);
      if (arrowSize && (base > .004 || ink > .004)) {
        const dx = b.sx - a.sx, dy = b.sy - a.sy;
        const d = Math.hypot(dx, dy) || 1, ux = dx / d, uy = dy / d;
        const x = b.sx - ux * (b.sr + 1.5), y = b.sy - uy * (b.sr + 1.5);
        const bx = x - ux * arrowSize, by = y - uy * arrowSize, half = arrowSize * .5;
        ctx.globalAlpha = Math.max(base, ink);
        ctx.fillStyle = ink > .5 ? c.accent : c.line;
        ctx.beginPath();
        ctx.moveTo(x, y);
        ctx.lineTo(bx - uy * half, by + ux * half);
        ctx.lineTo(bx + uy * half, by - ux * half);
        ctx.fill();
      }
    }

    const order = this.ordered;
    order.length = 0;
    for (const n of nodes) {
      if (n.sx >= -30 && n.sx <= width + 30 && n.sy >= -30 && n.sy <= height + 30) order.push(n);
    }
    order.sort((a, b) => b.z - a.z);
    for (const n of order) {
      this.dot(n, n.color, n.opacity);
      if (n.ink > .02) this.dot(n, LIT, n.ink * n.opacity);
      if ((n === selected || n === lightTop) && n.ink > .3) {
        const x = n.sx + n.sr * .74, y = n.sy - n.sr * .74, r = Math.max(2.4, n.sr * .4);
        ctx.globalAlpha = 1;
        this.circle(x, y, r + 1.3, c.page);
        this.circle(x, y, r, c.coral);
      }
    }
    const fontSize = clamp(11 * k ** .4, 9.5, 15);
    // 名字不叠：亮着的、悬停的先占位，再按点从大到小；和已经画了的名字撞上就不画（几千个点时近层也有几百个名字）
    const named = this.named;
    named.length = 0;
    for (const n of nodes) {
      if (n.label >= .03 && n.sx >= -80 && n.sx <= width + 80 && n.sy >= -30 && n.sy <= height + 30) named.push(n);
    }
    named.sort((a, b) => Number(b === hover) - Number(a === hover) || Number(b.emphasis) - Number(a.emphasis) || b.r0 - a.r0);
    const taken = this.taken;
    taken.clear();
    const CELL = 48;
    for (const n of named) {
      const label = this.label(n === hover ? n.title : n.short, n.emphasis);
      const scale = fontSize * (n === hover ? 1.1 : 1) / 14;
      const w = label.width * scale, h = label.height * scale;
      const x = n.sx - w / 2, y = n.sy + n.sr + 3 - 3 * scale;
      // 字的墨只占图里中间一条（上下各留了描边的余量），按 0.6 高算碰撞
      const box = [x + 4 * scale, y + h * .2, x + w - 4 * scale, y + h * .8] as const;
      let clash = false;
      const cells: number[] = [];
      for (let cx = Math.floor(box[0] / CELL); cx <= Math.floor(box[2] / CELL) && !clash; cx++) {
        for (let cy = Math.floor(box[1] / CELL); cy <= Math.floor(box[3] / CELL) && !clash; cy++) {
          const key = cx * 4096 + cy;
          cells.push(key);
          for (const o of taken.get(key) ?? []) {
            if (o[0] < box[2] && box[0] < o[2] && o[1] < box[3] && box[1] < o[3]) { clash = true; break; }
          }
        }
      }
      if (clash) continue;
      for (const key of cells) {
        const list = taken.get(key);
        if (list) list.push(box); else taken.set(key, [box]);
      }
      ctx.globalAlpha = n.label * (n.emphasis ? 1 : n.opacity);
      ctx.drawImage(label.image, x, y, w, h);
    }
  }
}
