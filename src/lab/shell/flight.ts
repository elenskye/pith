// 讲解里的点：前后两帧 id 一样的圆，从原来的地方走到新的地方，颜色慢慢变过去；新冒出来的淡进来，带 `lab-late` 的等走完再出来。
// 看的人认得出「还是那一个人」。SVG 每帧全换新，所以每帧把没走完的接着走。

/** 换拍走得从容（前后错开，连错开一起 ≤ 1.4 秒），同一拍里挪一下就快 */
const TURN = { ms: 700, spread: 600 };
const NUDGE = { ms: 320, spread: 0 };
const FADE = 320;
const EASE = "cubic-bezier(.23, 1, .32, 1)";
const SWING = "cubic-bezier(.45, 0, .2, 1)";

type Spot = { x: number; y: number; fill: string; shade: number };
/** 正走着的一个：从哪、到哪、什么时候起步 */
type Trip = { from: Spot; to: Spot; begun: number; wait: number; ms: number };

const number = (el: Element, name: string, or = 0) => {
  const text = el.getAttribute(name);
  return text === null ? or : Number(text);
};
const spot = (el: Element): Spot => ({ x: number(el, "cx"), y: number(el, "cy"), fill: el.getAttribute("fill") ?? "", shade: number(el, "fill-opacity", 1) });
const same = (a: Spot, b: Spot) => a.x === b.x && a.y === b.y && a.fill === b.fill && a.shade === b.shade;

export class Flight {
  private trips = new Map<string, Trip>();

  /** 在换上新的一帧之前叫：记下旧的在哪，把接得上的从旧的里拿掉。换上以后再叫交回的那个，才动起来。最后两个数：旧的、新的 id 前面各加了几个字（stage.ts 加的，免得两帧串） */
  plan(was: SVGSVGElement | null, next: SVGSVGElement, turned: boolean, lively: boolean, [own, other]: [number, number]): () => void {
    const now = performance.now();
    const olds = new Map([...(was?.querySelectorAll("circle[id]") ?? [])].map((el) => [el.id.slice(own), el]));
    const trips = new Map<string, Trip>();
    const movers: [Element, string][] = [];
    for (const el of next.querySelectorAll("circle[id]")) {
      const id = el.id.slice(other);
      const old = olds.get(id);
      if (!old) continue;
      if (lively) {
        const to = spot(el);
        const trip = this.trips.get(id);
        const going = trip && now < trip.begun + trip.wait + trip.ms;
        if (going && same(trip.to, to)) trips.set(id, trip);
        else {
          const from = going ? this.where(old, trip) : spot(old);
          if (!same(from, to)) {
            trips.set(id, { from, to, begun: now, wait: 0, ms: 0 });
            movers.push([el, id]);
          }
        }
      }
      if (turned) old.remove();
    }
    const pace = turned ? TURN : NUDGE;
    movers.forEach(([, id], i) => Object.assign(trips.get(id)!, { ms: pace.ms, wait: (pace.spread * i) / movers.length }));
    this.trips = trips;
    const last = movers.length ? pace.ms + pace.spread * 0.6 : 0;
    return () => {
      if (!lively) return;
      for (const el of next.querySelectorAll("circle[id]")) {
        const trip = trips.get(el.id.slice(other));
        if (!trip) continue;
        const { from, to, begun, wait, ms } = trip;
        const move = el.animate([
          { transform: `translate(${from.x - to.x}px, ${from.y - to.y}px)`, fillOpacity: from.shade, ...(from.fill !== to.fill && { fill: from.fill }) },
          { transform: "translate(0, 0)", fillOpacity: to.shade, ...(from.fill !== to.fill && { fill: to.fill }) },
        ], { duration: ms, delay: wait, easing: SWING, fill: "backwards" });
        move.currentTime = now - begun;
      }
      if (!turned) return;
      for (const el of next.querySelectorAll(":not(svg, g, defs, defs *, title, desc, tspan, .lab-say)")) {
        if (el.id && olds.has(el.id.slice(other))) continue;
        const late = el.classList.contains("lab-late");
        el.animate([{ opacity: 0 }, { opacity: el.getAttribute("opacity") ?? "1" }], { duration: FADE, delay: late ? Math.max(last, FADE) : 0, easing: EASE, fill: "backwards" });
      }
    };
  }

  /** 走到半路的现在在哪 */
  private where(el: Element, { from, to }: Trip): Spot {
    const style = getComputedStyle(el);
    const { e, f } = new DOMMatrixReadOnly(style.transform);
    return { x: to.x + e, y: to.y + f, fill: from.fill, shade: Number(style.fillOpacity) };
  }
}
