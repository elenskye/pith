// 外壳：目标、参数、分步、推演、依据都在这里，模型只画中间那一块。App 里是沙箱 iframe 的 srcdoc，导出就是同一份文档存成文件，
// 所以只用浏览器自带的东西，不依赖 React。数据封在 #lab-data 里（../document.ts）。
import runner from "../runner.js?raw";
import prelude from "./worker.js?raw";
import { workerSource, type Setup } from "./source";
import { h, icon, iconButton } from "./dom";
import { control } from "./controls";
import { Drawer } from "./drawer";
import { Engine, WIDTH } from "./engine";
import { Stage } from "./stage";
import { still } from "./still";
import { dwell, frameAt, isNext, roundAt, sweep, TELLING, walk, type Path } from "./motion";
import { acceptAll, defaults, isAt, sameValues, type Scalar, type Shot, type Spec, type Values } from "./values";
import type { ShellData } from "../document";

const data = JSON.parse(document.getElementById("lab-data")?.textContent ?? "{}") as ShellData;
const { spec, canvas, session } = data as ShellData & { spec: Spec };
const root = document.documentElement;
const system = matchMedia("(prefers-color-scheme: dark)");
const calm = matchMedia("(prefers-reduced-motion: reduce)");

/** 只有四种话会说给父页面：就绪、画出来的那一帧的参数、出错、问了才给的静态图（../messages.ts 核对）。导出件没有父页面 */
function tell(message: { type: "ready" } | { type: "still"; id: number; svg: string; under: string } | { type: "values"; values: Values; step: number; round: number } | { type: "fault"; message: string }) {
  if (session) parent.postMessage({ lab: session, ...message }, "*");
}

// ---- 颜色 ----
const INKS = ["1", "2", "3", "4", "5", "6", "text", "muted", "grid", "axis", "bg", "accent", "sans"];
let { palette, theme } = data;
function dress() {
  root.dataset.palette = palette;
  root.dataset.theme = theme === "system" ? (system.matches ? "dark" : "light") : theme;
}
function look(): Record<string, string> {
  const style = getComputedStyle(root);
  return Object.fromEntries(INKS.map((n) => [`--lab-${n}`, style.getPropertyValue(`--lab-${n}`).trim()]));
}
dress();
for (const { family, weight, file } of data.fonts) {
  // 从字节里载入，不算取资源，CSP 不用开口子
  const face = new FontFace(family, Uint8Array.from(atob(file), (c) => c.charCodeAt(0)), { weight });
  document.fonts.add(face);
}

// ---- 现在的样子 ----
const { params, steps = [], presets = [] } = spec;
const rounds = spec.kind === "rounds" ? spec.rounds! : null;
/** 讲解：分步型的画布里留了放话的地方（`lab-say`）。一拍一拍自己演，话贴着图，不摆参数区，能动的都在图上。只认这几个字，不执行 */
const tale = spec.kind === "steps" && /\blab-say\b/.test(canvas);
const fresh = defaults(params);
/** 站主调的（步骤盖住的不写进来） */
let given: Values = { ...fresh };
let step = 0;
/** 推演型：画出来的是第几轮、要推到第几轮（换了参数从头重推，追上之前两个不一样）、跑到第几轮停 */
let round = 0;
let aim = 0;
let until = 0;
let running = false;
let hints = 0;
let broken = false;
/** 头一问有了回话（画出来、算不出都算），才接着问 */
let greeted = false;
/** 真画出过一帧，说过就绪了 */
let settled = false;

const over = (): Values => steps[step]?.values ?? {};
const covered = (id: string) => Object.hasOwn(over(), id);
const values = (): Values => ({ ...given, ...over() });
/** 画着的那组：走档、开场的路上和 `values()` 不一样 */
let drawn = values();
/** 画出来的是第几步 */
let shown = 0;

const script = (setup: Setup) => workerSource(prelude, runner, canvas, setup);
const setup = (): Setup => ({ seed: spec.seed ?? 1, rounds: !!rounds, look: look(), bitmaps: !!h("canvas").getContext("bitmaprenderer") });
const engine = new Engine(script, setup(), () => {
  const scale = (stage.width * stage.zoom * devicePixelRatio) / WIDTH;
  return Math.min(3, Math.max(1, Math.ceil(scale * 4) / 4));
}, {
  frame({ ask, round: at, svg, bitmap }) {
    try {
      if (tale) stage.caption = steps[ask.step].text;
      stage.draw(svg, bitmap, ask.step !== shown && !quiet(), !quiet());
    } catch {
      return this.wrong("画不出");
    }
    shown = ask.step;
    if (playing && !moving) hold();
    if (rounds) {
      round = at;
      if (engine.idle) aim = round;
      if (running && round >= until) {
        running = false;
        acting(false);
      }
      paint();
    }
    // 路上的不说：快照存的是停稳的那一帧
    if (!moving && sameValues(ask.values, { ...ask.given, ...steps[ask.step]?.values })) tell({ type: "values", values: ask.given, step: ask.step, round: at });
    if (settled) {
      slow = performance.now() - asked > SLOW ? slow + 1 : 0;
      if (moving?.since && slow > 1) land();
      return;
    }
    greeted = settled = true;
    tell({ type: "ready" });
    // 头一帧总是默认参数、第一步、没开始的样子，这时调的先记着
    if (step !== ask.step || !sameValues(ask.values, values())) want();
    else if (untouched) perform();
  },
  wrong(message) {
    rest();
    greeted = true;
    untouched = false;
    // 路上的一组算不出，不碍终点的事
    if (moving) return land();
    acting(false);
    running = false;
    aim = round;
    stage.say("这组值算不出");
    paintRounds();
    tell({ type: "fault", message });
  },
  stuck(final) {
    rest();
    untouched = false;
    if (moving) land();
    else if (hush()) paint();
    if (!final) return;
    running = false;
    broken = true;
    stage.say("停不下来，已停");
    paint();
    tell({ type: "fault", message: "停不下来" });
  },
  dead(message) {
    rest();
    untouched = running = false;
    moving = null;
    acting(false);
    broken = true;
    document.body.classList.add("is-still");
    // 演不了，话都列出来
    if (tale) {
      lines.replaceChildren(...steps.map((s) => h("p", {}, s.text)));
      goal.hidden = false;
    }
    // 起不来的浏览器里只有导出时存下的那张
    try {
      if (data.still.svg) stage.show(data.still);
    } catch {
      // 没有图也还有目标和依据
    }
    tell({ type: "fault", message });
  },
});

const ask = () => {
  asked = performance.now();
  engine.want({ values: drawn, given, step, round: aim });
};
const want = () => greeted && ask();

// ---- 走档和开场（取值在 motion.ts） ----
/** 接连两帧都慢过这么多毫秒就不走了，直接到终点；偶尔卡一下不算 */
const SLOW = 100;
let slow = 0;
let asked = 0;
/** 正走着的；`since` 是起步的时刻，头一帧画出来才算起步 */
let moving: (Path & { since: number }) | null = null;
/** 还没动过，头一帧画出来就开场 */
let untouched = true;
/** 正在开场 */
let opening = false;
/** 按在「暂停」上停了开场的那一下，后面跟来的 click 不再开跑 */
let spent = false;
/** 不演的时候：减弱动效、页面藏着 */
const quiet = () => calm.matches || document.hidden;

function acting(on: boolean) {
  opening = on;
  document.body.classList.toggle("is-opening", on);
}

/** 不走了，直接画终点 */
function land() {
  moving = null;
  acting(false);
  drawn = values();
  paint();
  want();
}

/** 值换了。`far`：从画着的值沿档位走过去；不然（跟手的、差一档的）直接换，正走着的也断掉 */
function changed(far = false) {
  untouched = false;
  hush();
  const path = far && settled && !quiet() ? walk(params, drawn, values(), tale ? TELLING : undefined) : null;
  moving = path && { ...path, since: 0 };
  drawn = path ? path.frames[0] : values();
  paint();
  want();
  loop();
}

function perform() {
  untouched = false;
  if (rounds) {
    until = rounds.default;
    if (calm.matches) {
      aim = until;
      return void want();
    }
    last = 0;
    running = true;
  } else {
    const path = spec.kind === "tune" && !calm.matches && sweep(params, spec.intent?.vars ?? [], fresh);
    if (!path) return;
    moving = { ...path, since: 0 };
  }
  acting(true);
  paint();
  loop();
}

/** 开场停下，推演的停在这一轮。交回刚才是不是在演 */
function hush(): boolean {
  if (!opening) return false;
  acting(false);
  if (running) engine.halt();
  running = false;
  return true;
}

/** 手碰到了：开场不演了，调参的马上回默认 */
function touched(e: Event) {
  untouched = false;
  const was = hush();
  // 空格按在别的按钮上，跟来的 click 不是「暂停」的
  const target = e.target as Element;
  spent = was && (play.contains(target) || ((e as KeyboardEvent).key === " " && !target.closest?.("input, select, button")));
  if (was && moving) land();
  else if (was) paint();
}
for (const name of ["pointerdown", "keydown", "wheel"]) addEventListener(name, touched, { capture: true, passive: true });

/** 半路藏起来了、改成减弱动效了 */
function hurry() {
  if (!quiet()) return;
  if (opening && running) {
    hush();
    aim = until;
    paint();
    want();
  } else if (moving) land();
}
calm.addEventListener("change", hurry);
document.addEventListener("visibilitychange", hurry);

let looping = false;
function loop() {
  if (looping || (!moving && !running)) return;
  looping = true;
  requestAnimationFrame(pace);
}
/** 每一帧看一眼：上一问回来了，才照走过的时间问下一问 */
function pace(now: number) {
  looping = false;
  loop();
  if (!engine.idle) return;
  let due = false;
  if (moving) {
    moving.since ||= now;
    const to = frameAt(moving, now - moving.since);
    const next = moving.frames[to];
    if (to === moving.frames.length - 1 || (!opening && sameValues(next, values()))) return land();
    if (!sameValues(drawn, next)) {
      drawn = next;
      paint();
      due = true;
    }
  }
  if (running && opening) {
    last ||= now;
    const to = roundAt(until, now - last);
    if (to > round) {
      aim = to;
      due = true;
    }
  } else if (running && now - last >= beat) {
    last = now;
    aim = round + 1;
    due = true;
  }
  if (due) want();
}

function set(id: string, value: Scalar, held = false) {
  if (broken || covered(id)) return;
  // 开演前点了图上的一处：选好了，接着演；和上回选的一样也算
  if (tale && step === 0 && !held) {
    given = { ...given, [id]: value };
    return begin();
  }
  if (given[id] === value) return;
  const near = isNext(params.find((p) => p.id === id)!, given[id], value);
  given = { ...given, [id]: value };
  changed(!held && !near);
}

function reset() {
  rest();
  // 停在算不动的那组上的，路上还会撞见它
  const far = !broken;
  hush();
  engine.restart();
  broken = running = false;
  given = { ...fresh };
  step = round = aim = until = 0;
  hints = 0;
  stage.shrink();
  stage.say("");
  changed(far);
  ask();
}

/** 自己翻的：不再接着演 */
function turnTo(to: number) {
  rest();
  paint();
  go(to);
}

function go(to: number) {
  if (broken || to < 0 || to >= steps.length || to === step) return;
  step = to;
  hints = 0;
  changed(true);
}

// ---- 讲解：按拍演 ----
let playing = false;
/** 这一拍停够了就翻；头一拍（重放时）也停 */
let waiting: ReturnType<typeof setTimeout> | undefined;
/** 正停着计时的是第几拍，没在计时是 −1 */
let held = -1;
function unhold() {
  clearTimeout(waiting);
  held = -1;
}
function hold() {
  // 同一拍重画（换颜色）不重新计时
  if (held === step) return;
  if (step >= steps.length - 1) return void rest();
  const ms = dwell(steps[step].text);
  held = step;
  beats[step].style.animationDuration = `${ms}ms`;
  paintReel();
  waiting = setTimeout(() => {
    unhold();
    go(step + 1);
  }, ms);
}
/** 停下，停在这一拍 */
function rest() {
  unhold();
  playing = false;
  if (tale) paintReel();
}
/** 从头一拍往下演；减弱动效时只翻一拍，往后自己翻 */
function begin() {
  unhold();
  playing = !calm.matches;
  go(step + 1);
}
function toggle() {
  if (broken || calm.matches) return;
  if (playing) return rest();
  if (step === 0) return begin();
  playing = true;
  if (step < steps.length - 1) return hold();
  // 重放：猜的留着，挪过的放回去
  given = { ...given, ...Object.fromEntries(params.filter((p) => "min" in p).map((p) => [p.id, p.default])) };
  go(0);
}
document.addEventListener("visibilitychange", () => document.hidden && playing && rest());
calm.addEventListener("change", () => {
  rest();
  paint();
});

// ---- 推演 ----
const beat = rounds ? Math.min(400, Math.max(33, 6000 / rounds.default)) : 0;
let last = 0;
function run() {
  if (!rounds || broken) return;
  if (spent || hush()) {
    spent = false;
    return paintRounds();
  }
  running = !running;
  if (running) {
    if (aim >= rounds.max) return void (running = false);
    // 停在半路的先跑完这一段
    until = Math.min(rounds.max, (Math.floor(aim / rounds.default) + 1) * rounds.default);
    loop();
  } else engine.halt();
  paintRounds();
}
function once() {
  if (!rounds || broken || aim >= rounds.max) return;
  hush();
  running = false;
  aim++;
  want();
  paintRounds();
}

// ---- 摆出来 ----
const stage = new Stage(spec.title, params, {
  set,
  read: (id) => ({ value: drawn[id], goal: values()[id], locked: broken || covered(id) }),
  // 讲解：点图暂停、接着演；没开演的点选项才开，演完的不重来
  tap: () => tale ? step > 0 && step < steps.length - 1 && toggle() : drawer.set(false),
  // 位图要照新的大小重画
  zoomed: () => stage.painted && !running && want(),
});
const dials = params.map((param) => ({ param, ...control(param, (v, held) => set(param.id, v, held)) }));
const picks = presets.map((preset) => {
  const to = { ...fresh, ...preset.values };
  const el = h("button", { type: "button", class: "preset", click: () => {
    if (broken) return;
    given = { ...to };
    changed(true);
  } }, preset.label);
  return { el, to };
});
/** 存过的快照（App 里才有）：接在预设后面，点了回到那一组、那一步、那一轮 */
let shots: { el: HTMLButtonElement; shot: Shot }[] = [];
const shelf = h("div", { class: "presets", hidden: presets.length === 0 }, ...picks.map((p) => p.el));
function shelve(list: unknown) {
  if (!Array.isArray(list)) return;
  for (const { el } of shots) el.remove();
  shots = (list as Shot[]).flatMap((shot) => {
    const values = acceptAll(params, shot.values);
    if (!values) return [];
    const mine = { ...shot, values };
    return [{ shot: mine, el: h("button", { type: "button", class: "preset shot", title: shot.claim, click: () => recall(mine) }, h("span", {}, shot.claim)) }];
  });
  shelf.append(...shots.map((s) => s.el));
  const was = shelf.hidden;
  shelf.hidden = !shelf.children.length;
  // 抽屉收着露的是预设还是头一个参数，看有没有预设、快照。没变就不动，重摆会丢焦点
  if (narrow.matches && was !== shelf.hidden) arrange();
  paint();
}
function recall(shot: Shot) {
  if (broken) return;
  rest();
  hush();
  running = false;
  given = { ...shot.values };
  const to = shot.step ?? 0;
  if (steps[to] && step !== to) {
    step = to;
    hints = 0;
  }
  aim = rounds ? Math.min(rounds.max, shot.round ?? 0) : 0;
  changed(true);
}
const again = iconButton("reset", "重置", reset);

const words = h("p", { class: "step-text", "aria-live": "polite" });
const told = h("ol", { class: "hints" });
const count = h("span", { class: "num count" });
const back = iconButton("back", "上一步", () => turnTo(step - 1));
const next = iconButton("next", "下一步", () => turnTo(step + 1));
const hint = h("button", { type: "button", class: "hint", click: () => { hints++; paint(); } }, icon("hint"), h("span", {}, "提示"), h("span", { class: "num" }));
const turns = h("div", { class: "row" }, back, count, next);
const guide = steps.length > 0 && h("section", { class: "guide" });

const play = h("button", { type: "button", class: "tool tool--main", click: () => tale ? toggle() : run() });
const oneMore = iconButton("once", "走一轮", once);
const turn = h("span", { class: "num count" });
const track = h("i");
const machine = rounds && h("section", { class: "machine" }, h("div", { class: "row" }, play, oneMore, turn), h("div", { class: "track", "aria-hidden": "true" }, track));

function label(name: string, drawn: "pause" | "play" | "reset") {
  if (play.title === name) return;
  play.replaceChildren(icon(drawn));
  play.title = name;
  play.setAttribute("aria-label", name);
}

/** 每拍一小段，演到哪一段就满到哪 */
const beats = tale ? steps.map(() => h("i")) : [];
const reel = h("div", { class: "reel" });
const lines = h("div", { class: "lines" });
function paintReel() {
  const end = step === steps.length - 1;
  if (playing) label("暂停", "pause");
  else if (end) label("重放", "reset");
  else label("播放", "play");
  play.disabled = broken;
  play.hidden = calm.matches;
  reel.classList.toggle("is-playing", playing);
  beats.forEach((el, i) => el.setAttribute("class", i < step || (i === step && !playing) ? "is-past" : i === held ? "is-now" : ""));
  goal.hidden = !end && !document.body.classList.contains("is-still");
}

function paintRounds() {
  if (!rounds) return;
  label(running ? "暂停" : "运行", running ? "pause" : "play");
  play.disabled = broken || (!running && round >= rounds.max);
  oneMore.disabled = broken || round >= rounds.max;
  turn.textContent = `${round} / ${rounds.max}`;
  track.style.width = `${(round / rounds.max) * 100}%`;
}

function paint() {
  const goal = values();
  for (const { param, show } of dials) show(drawn[param.id], goal[param.id], broken || covered(param.id));
  for (const { el, to } of picks) {
    el.setAttribute("aria-pressed", String(sameValues(given, to)));
    el.disabled = broken;
  }
  for (const { el, shot } of shots) {
    el.setAttribute("aria-pressed", String(isAt(shot, given, step, aim)));
    el.disabled = broken;
  }
  again.classList.toggle("is-wanted", broken);
  const at = steps[step];
  if (at) {
    if (words.textContent !== at.text) words.replaceChildren(at.text);
    count.textContent = `${step + 1} / ${steps.length}`;
    back.disabled = broken || step === 0;
    next.disabled = broken || step === steps.length - 1;
    const all = at.hints ?? [];
    while (told.children.length > hints) told.lastChild?.remove();
    for (const text of all.slice(told.children.length, hints)) told.append(h("li", {}, text));
    hint.hidden = hints >= all.length;
    (hint.lastChild as HTMLElement).textContent = `${hints} / ${all.length}`;
    stage.focus(at.marks ?? []);
  }
  if (tale) paintReel();
  stage.sync();
  paintRounds();
}

const quotes = (spec.anchor ?? []).map((a) => a.quote).filter(Boolean) as string[];
const from = (kind: string) => spec.assumptions.filter((a) => a.from === kind).map((a) => h("li", {}, a.text));
const source = from("source");
const simplified = from("simplified");

const goal = h("p", { class: "goal" }, spec.goal);
const intro = [
  h("div", { class: "head" }, h("h1", {}, spec.title), again),
  ...(spec.scene ? [h("p", { class: "scene" }, spec.scene)] : []),
  goal,
];
const basis = h("section", { class: "basis" },
  (source.length > 0 || quotes.length > 0) && h("div", {}, h("h2", {}, "依据"), h("ul", {}, ...source), ...quotes.map((q) => h("blockquote", {}, q))),
  simplified.length > 0 && h("div", {}, h("h2", {}, tale && !source.length ? "出处和简化" : "简化"), h("ul", {}, ...simplified)));
const box = h("section", { class: "dials" });
const side = h("aside", { class: "side" });
const drawer = new Drawer(() => scrollTo({ top: 0, behavior: calm.matches ? "auto" : "smooth" }));
const lede = h("header", { class: "lede" });
if (tale) {
  document.body.classList.add("is-tale");
  reel.append(h("div", { class: "row" }, back, play, next, h("div", { class: "beats", "aria-hidden": "true" }, ...beats), count));
}
document.body.append(...(tale ? [lede] : []), h("main", { class: "stage" }, stage.el, ...(tale ? [reel] : [])), side);
document.body.classList.toggle("is-alone", !session);

/** 窄的（手机竖着、小窗口）参数收进抽屉，字顺着滚；别的都在右栏。同一批元素挪来挪去，样子由 shell.css 同一个条件管 */
const narrow = matchMedia("(max-width: 559px), (max-width: 760px) and (min-height: 501px)");
function arrange() {
  if (tale) {
    // 没有参数区。窄的题目和场景在图上面：先知道问什么，再看图
    const [head, ...rest] = intro;
    const top = [head, ...rest.filter((el) => el !== goal)];
    lede.hidden = !narrow.matches;
    (narrow.matches ? lede : side).replaceChildren(...top);
    const below = [goal, lines, shelf, basis];
    if (narrow.matches) side.replaceChildren(...below);
    else side.append(...below);
    return;
  }
  const rows = dials.map((d) => d.el);
  const all = [shelf, ...rows];
  drawer.el.remove();
  if (narrow.matches) {
    guide && guide.replaceChildren(words, told, hint);
    side.replaceChildren(...intro, ...(guide ? [guide] : []), basis);
    if (guide) drawer.fill(turns, all);
    else if (machine) drawer.fill(machine, all);
    else if (shelf.hidden) drawer.fill(rows[0], rows.slice(1));
    else drawer.fill(shelf, rows);
    document.body.append(drawer.el);
    return;
  }
  drawer.set(false);
  guide && guide.replaceChildren(turns, words, told, hint);
  box.replaceChildren(...all);
  side.replaceChildren(...intro, ...(guide ? [guide] : []), ...(machine ? [machine] : []), box, basis);
}
arrange();
narrow.addEventListener("change", arrange);
paint();
ask();

// ---- 外面的变化 ----
function redress() {
  dress();
  engine.recolor(look());
}
system.addEventListener("change", () => theme === "system" && redress());
if (session) {
  addEventListener("message", ({ source: who, data: said }) => {
    if (who !== parent || said?.lab !== session) return;
    if (said.type === "look") {
      ({ palette, theme } = said);
      redress();
    } else if (said.type === "shots") shelve(said.shots);
    else if (said.type === "recall") {
      const found = shots.find((s) => s.shot.note === said.note);
      if (found) recall(found.shot);
    } else if (said.type === "still") {
      // 讲解的放最后一拍：图上是结果，正好配结论
      const at = tale ? steps.length - 1 : 0;
      const ask = { values: { ...fresh, ...steps[at]?.values }, given: fresh, step: at, round: rounds?.default ?? 0 };
      still(script, setup(), ask).then((image) => tell({ type: "still", id: said.id, ...image }));
    }
  });
}
let resizing = 0;
new ResizeObserver(() => {
  clearTimeout(resizing);
  // 位图要照新的大小重画；只有 SVG 的自己会放大
  resizing = window.setTimeout(() => stage.painted && !running && want(), 150);
}).observe(stage.el);
addEventListener("keydown", (e) => {
  if (e.key === "Escape" && drawer.open) return drawer.set(false);
  if (e.defaultPrevented || e.metaKey || e.ctrlKey || e.altKey || (e.target as Element).closest?.("input, select, button")) return;
  if (e.key === "ArrowRight" && steps.length) turnTo(step + 1);
  else if (e.key === "ArrowLeft" && steps.length) turnTo(step - 1);
  else if (e.key === " " && rounds) run();
  else if (e.key === " " && tale && !(e.target as Element).closest?.("[role=slider]")) toggle();
  else return;
  e.preventDefault();
});
