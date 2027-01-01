// 小实验的浏览器回归：在 `?mock` 里照 App 那条路导出，再把导出件在 Chromium 和 WebKit 里走一遍，量数、截图、出结果。
//
//   pnpm lab:e2e                     全跑（不进 pnpm check：要 Playwright 和它的浏览器）
//   pnpm lab:e2e --only chromium     只跑一家（webkit 同理）
//   pnpm lab:e2e --update            照这次的结果重写基线 scripts/lab-e2e.baseline.json（要两家都跑齐）
//
// 结果在 local/lab-e2e/（不进 Git）：result.md、result.json、index.html（截图一览）、shots/、export/。
// 基线记着现在就不过的项。多出一项不过、桌面版面变了、有东西没跑成，退出码 1；基线里的变好了只说一声，用 --update 拿掉。
// 用环境里装好的 Playwright，不写进 package.json。WebKit 没装就跳过并写明，装法见 docs/testing.md。
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer as createHttp } from "node:http";
import { createRequire } from "node:module";
import { join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { createServer as createVite } from "vite";
import { acceptAll, defaults, sameValues } from "../src/lab/shell/values.ts";

const ROOT = fileURLToPath(new URL("..", import.meta.url));
const OUT = join(ROOT, "local/lab-e2e");
const BASELINE = join(ROOT, "scripts/lab-e2e.baseline.json");
const args = process.argv.slice(2);
const update = args.includes("--update");
const only = args.includes("--only") ? args[args.indexOf("--only") + 1] : null;
if (only && !["chromium", "webkit"].includes(only)) throw new Error("--only 后面写 chromium 或 webkit");
if (only && update) throw new Error("--update 要两家都跑，别和 --only 一起用");

function playwright() {
  const require = createRequire(import.meta.url);
  try {
    return require("playwright");
  } catch {
    return require(join(execFileSync("npm", ["root", "-g"], { encoding: "utf8" }).trim(), "playwright"));
  }
}

// ---- 看什么 ----
const SAMPLES = { simpson: "Simpson Paradox", bayes: "Bayes Update", prisoner: "Repeated Prisoner" };
/** App 里列着的：辛普森换成了讲解型的伯克利。辛普森照旧要测，导出件用同一份外壳拼出来（`simpson()`） */
const LISTED = { berkeley: "Berkeley 1973", bayes: SAMPLES.bayes, prisoner: SAMPLES.prisoner };
const RUNAWAY = "Runaway";
/** 重画过的两份：横轴、竖轴写的是什么 */
const AXES = { bayes: [/来看病的人|第一次阳性的人/, /查 出 阳 性/], prisoner: [/\d 天/, /一共赚了（元）/] };
/** phone：手机，按触摸屏算；wide：横过来的，图要整个在屏里 */
const SCREENS = {
  "390x844": { width: 390, height: 844, phone: true },
  // iPhone 上 Safari 的地址栏、工具栏都在时剩下的
  "390x664": { width: 390, height: 664, phone: true },
  "844x390": { width: 844, height: 390, phone: true, wide: true },
  // 横屏时浏览器自己的栏占掉一截以后剩下的
  "750x340": { width: 750, height: 340, phone: true, wide: true },
  "768x1024": { width: 768, height: 1024 },
  "1280x800": { width: 1280, height: 800 },
};
const TARGET = 44;
/** 手机上图里的字最小几个像素（简报第七节第 2 期） */
const LETTER = 11;
/** 调滑块时图至少露出多少 */
const SHOWN = 0.9;

// ---- 记结果 ----
const results = [];
const shots = [];
/** ok 过、fail 不过、note 只记数、skip 没测、broken 脚本自己没跑成 */
const add = (id, status, detail = "") => results.push({ id, status, detail: String(detail) });
const check = (id, good, detail) => add(id, good ? "ok" : "fail", detail);
/** 一段跑崩了别拖垮别的 */
async function part(id, work) {
  try {
    await work();
  } catch (e) {
    add(id, "broken", String(e?.message ?? e).split("\n")[0].slice(0, 300));
  }
}

// ---- 导出件的服务：只给登记过的几份，别的要什么都记下来 ----
const pages = new Map();
const strays = [];
const http = createHttp((req, res) => {
  const name = decodeURIComponent(req.url.slice(1));
  if (pages.has(name)) return res.writeHead(200, { "Content-Type": "text/html; charset=utf-8" }).end(pages.get(name));
  if (name !== "favicon.ico") strays.push(req.url);
  res.writeHead(404).end();
});
await new Promise((resolve) => http.listen(0, "127.0.0.1", resolve));
const base = `http://127.0.0.1:${http.address().port}`;

// ---- 导出件里的数据 ----
const DATA = /(<script type="application\/json" id="lab-data">)([^]*?)(<\/script>)/;
const swapData = (html, text) => html.replace(DATA, (_, a, __, c) => a + text + c);
function tamper(html, change) {
  const data = JSON.parse(DATA.exec(html)[2]);
  change(data);
  return swapData(html, JSON.stringify(data).replace(/</g, "\\u003c"));
}

// ---- 在页面里量（整个函数送进浏览器，不能用外面的东西） ----

/** 参数区现在的值：题目 → 值 */
const readParams = () => Object.fromEntries([...document.querySelectorAll(".param")].map((el) => {
  const input = el.querySelector("input, select");
  const name = input?.getAttribute("aria-label") ?? el.querySelector("span")?.textContent;
  return [name, input?.type === "checkbox" ? String(input.checked) : input?.value ?? el.querySelector("output, [aria-pressed=true]")?.textContent];
}));

/** 图里字的像素高、出屏的字、图的大小 */
const measureFigure = () => {
  const texts = [...document.querySelectorAll(".over text")].map((el) => {
    const box = el.getBoundingClientRect();
    const m = el.getScreenCTM();
    return { text: el.textContent, px: parseFloat(getComputedStyle(el).fontSize) * Math.hypot(m.b, m.d), out: box.left < -0.5 || box.right > innerWidth + 0.5 };
  });
  const frame = document.querySelector(".frame").getBoundingClientRect();
  return {
    said: texts.map((t) => t.text).join(" "),
    // 图形和字占到画面多高：没有大片空白的步和轮
    tall: (() => {
      const boxes = [...document.querySelectorAll(".over :is(rect, line, circle, polyline, text)")].map((el) => el.getBoundingClientRect());
      return boxes.length ? (Math.max(...boxes.map((b) => b.bottom)) - Math.min(...boxes.map((b) => b.top))) / frame.height : 0;
    })(),
    letter: texts.length ? Math.min(...texts.map((t) => t.px)) : null,
    out: texts.filter((t) => t.out).map((t) => t.text),
    frame: { top: frame.top + scrollY, bottom: frame.bottom + scrollY, width: frame.width, height: frame.height },
    overflow: document.documentElement.scrollWidth - innerWidth,
  };
};

/** 命中区：从中心往四边一像素一像素探，点下去还落在它身上的都算（伪元素撑大的、盖住的都量得准） */
const measureTargets = ([selector, folded]) => {
  // 里面还有能点的，点到那个不算它的
  const mine = (el, x, y) => {
    const at = document.elementFromPoint(x, y);
    return !!at && (el.contains(at) || (el.closest("label")?.contains(at) ?? false));
  };
  return [...document.querySelectorAll(selector)].filter((el) => el.getClientRects().length && !!el.closest(".fold") === folded).map((el) => {
    el.scrollIntoView({ block: "center", behavior: "instant" });
    const box = el.getBoundingClientRect();
    const [x, y] = [box.left + box.width / 2, box.top + box.height / 2];
    const reach = (dx, dy) => {
      let n = 0;
      while (n < 400 && mine(el, x + dx * (n + 1), y + dy * (n + 1))) n++;
      return n;
    };
    const size = mine(el, x, y) ? [reach(-1, 0) + reach(1, 0) + 1, reach(0, -1) + reach(0, 1) + 1] : [0, 0];
    return { name: el.getAttribute("aria-label") ?? (el.textContent.trim() || el.getAttribute("data-drag") || el.tagName), width: size[0], height: size[1] };
  });
};

/** 每个滑块滚到刚好看得见，图还露多少（盖在上面的也算挡住） */
const measureShown = () => [...document.querySelectorAll(".param input[type=range]")].map((el) => {
  scrollTo({ top: 0, behavior: "instant" });
  el.closest(".param").scrollIntoView({ block: "nearest", behavior: "instant" });
  const frame = document.querySelector(".frame");
  const box = frame.getBoundingClientRect();
  const parts = 20;
  let seen = 0;
  for (let i = 0; i < parts; i++) {
    for (let j = 0; j < parts; j++) {
      if (frame.contains(document.elementFromPoint(box.left + ((i + 0.5) / parts) * box.width, box.top + ((j + 0.5) / parts) * box.height))) seen++;
    }
  }
  const shown = seen / parts ** 2;
  scrollTo({ top: 0, behavior: "instant" });
  return { name: el.getAttribute("aria-label"), shown };
});

/** 版面：几块的位置，桌面的拿来和基线比 */
const measureLayout = () => Object.fromEntries([[".frame", "图"], [".side", "右栏"], ["h1", "题目"], [".dials", "参数"], [".guide", "分步"], [".machine", "推演"]].flatMap(([selector, name]) => {
  const box = document.querySelector(selector)?.getBoundingClientRect();
  return box ? [[name, [box.x, box.y, box.width, box.height].map(Math.round)]] : [];
}));

// ---- 开页面 ----

/** 开一份，等画出来（或放上静态图）、开场演完。交回页面、听到的请求和报错 */
async function open(context, url, { wait = true } = {}) {
  const page = await context.newPage();
  const mine = new URL(url).href;
  const asked = [];
  const errors = [];
  page.on("request", (r) => {
    if (r.url() !== mine && !/^(?:blob|data):/.test(r.url()) && !r.url().endsWith("/favicon.ico")) asked.push(r.url());
  });
  page.on("pageerror", (e) => errors.push(e.message));
  await page.goto(url);
  if (wait) {
    await page.waitForSelector(".over svg", { timeout: 15_000 });
    await page.waitForSelector("body:not(.is-opening)", { timeout: 15_000 });
  }
  return { page, asked, errors };
}

const contextOf = (browser, screen, more = {}) =>
  browser.newContext({ viewport: { width: screen.width, height: screen.height }, deviceScaleFactor: 2, isMobile: !!screen.phone, hasTouch: !!screen.phone, ...more });

async function shoot(page, name, options = {}) {
  await page.waitForTimeout(250);
  await page.screenshot({ path: join(OUT, "shots", `${name}.png`), ...options });
  shots.push(name);
}

/** 等走档、淡入、抽屉都停了：图不再换新，抽屉不再挪。忙的时候帧来得慢，也数几帧 */
const rest = (page) => page.evaluate(() => new Promise((done) => {
  let was = [];
  let since = 0;
  let frames = 0;
  const look = () => {
    const now = [document.querySelector(".over svg"), document.querySelector(".past svg"), document.querySelector(".drawer")?.getBoundingClientRect().top];
    if (now[1] || document.getAnimations().some((a) => a.playState === "running") || now.some((v, i) => v !== was[i])) [was, since, frames] = [now, performance.now(), 0];
    if (++frames > 5 && performance.now() - since > 150) done();
    else requestAnimationFrame(look);
  };
  look();
}));
const counted = (page) => page.locator(".count").first().textContent();
/** 手机上参数在抽屉里：开、合，等它走完。没有抽屉的版面什么都不做 */
async function dials(page, open = true) {
  const toggle = page.getByRole("button", { name: "参数", exact: true });
  if (!(await toggle.isVisible()) || ((await toggle.getAttribute("aria-expanded")) === "true") === open) return;
  await toggle.click();
  await page.waitForTimeout(500);
}
/** 分步型翻到第几步（从 0 起） */
async function toStep(page, step) {
  while (Number((await counted(page)).split("/")[0]) - 1 < step) {
    const before = await counted(page);
    await page.getByRole("button", { name: "下一步" }).click();
    await page.waitForFunction((was) => document.querySelector(".count").textContent !== was, before);
  }
  await rest(page);
}

// ---- 一、App 里（?mock）：桌面版面，照 App 的路导出 ----
async function app(browser, who, mock, layouts) {
  const files = {};
  for (const theme of ["light", "dark"]) {
    // 开场在后面单看，这里直接到终点
    const context = await browser.newContext({ viewport: { width: 1280, height: 800 }, colorScheme: theme, acceptDownloads: true, reducedMotion: "reduce" });
    const page = await context.newPage();
    await page.goto(mock);
    await page.getByRole("button", { name: "实验", exact: true }).click();
    for (const [key, name] of [...Object.entries(LISTED), ...(theme === "light" ? [["runaway", RUNAWAY]] : [])]) {
      await part(`${who} App ${theme} ${key}`, async () => {
        await page.locator(`.tm-library-name[title="${name}"]`).click();
        const export_ = page.getByRole("button", { name: "导出" });
        await page.waitForFunction(() => document.querySelector('[aria-label="导出"]')?.disabled === false, null, { timeout: 20_000 });
        const frame = await (await page.waitForSelector("iframe.lab-sandbox")).contentFrame();
        if (key !== "runaway") {
          await shoot(page, `${who}-app-1280x800-${theme}-${key}`);
          if (theme === "light") layouts[`${who} ${key}`] = await frame.evaluate(measureLayout);
        }
        if (theme === "light") {
          const [download] = await Promise.all([page.waitForEvent("download", { timeout: 20_000 }), export_.click()]);
          const file = join(OUT, "export", `${who}-${key}.html`);
          await download.saveAs(file);
          files[key] = file;
          const { still } = JSON.parse(DATA.exec(readFileSync(file, "utf8"))[2]);
          check(`${who} 导出 ${key} 带静态图`, !!still.svg && (key !== "prisoner" || !!still.under), `SVG ${still.svg.length} 字，位图 ${still.under.length} 字`);
        }
      });
      await page.getByRole("button", { name: "返回" }).click();
    }
    await context.close();
  }
  return files;
}

/** 辛普森的导出件：拿贝叶斯那份，换上辛普森的声明、画布和静态图 */
function simpson(html) {
  const read = (file) => readFileSync(join(ROOT, "src/lab/samples/simpson-paradox", file), "utf8");
  const spec = JSON.parse(read("spec.json"));
  const canvas = read("canvas.js");
  const { compute, draw } = new Function(`${canvas}\nreturn { compute, draw };`)();
  return tamper(html, (d) => Object.assign(d, { spec, canvas, still: { svg: draw(compute(defaults(spec.params)), { width: 720, height: 480 }), under: "" } }));
}

// ---- 讲解型：按拍播放、话贴着图、没有参数区 ----
async function tale(browser, who, files) {
  const url = `${base}/${who}-berkeley.html`;
  const id = `${who} 讲解`;
  const spec = JSON.parse(DATA.exec(readFileSync(files.berkeley, "utf8"))[2]).spec;
  const last = spec.steps.length;
  const beat = (page) => page.evaluate(() => Number(document.querySelector(".count").textContent.split("/")[0]));
  const button = (page, name) => page.getByRole("button", { name, exact: true });
  const turn = async (page) => { await button(page, "下一步").click(); await rest(page); };
  /** 话：在图里、不溢出留给它的地方、不压着图里的字 */
  const words = (page) => page.evaluate(() => {
    const [say, spot, frame] = [".say", ".lab-say", ".frame"].map((s) => document.querySelector(s).getBoundingClientRect());
    const range = document.createRange();
    range.selectNodeContents(document.querySelector(".say"));
    const text = range.getBoundingClientRect();
    const hit = [...document.querySelectorAll(".over text")].filter((t) => { const b = t.getBoundingClientRect(); return b.left < text.right && b.right > text.left && b.top < text.bottom - 4 && b.bottom > text.top + 4; });
    return { text: document.querySelector(".say").textContent, in: text.left >= frame.left - 1 && text.right <= frame.right + 1 && say.height <= spot.height + 2, hit: hit.map((t) => t.textContent) };
  });
  await Promise.all(Object.entries(SCREENS).map(([size, screen]) => part(`${id} ${size}`, async () => {
    const context = await contextOf(browser, screen, { colorScheme: size === "844x390" ? "dark" : "light" });
    const { page, errors } = await open(context, url);
    const at = `${id} ${size}`;
    const seen = [];
    for (let i = 1; i <= last; i++) {
      if (i > 1) await turn(page);
      seen.push({ ...(await page.evaluate(measureFigure)), ...(await words(page)), reel: await page.evaluate(() => document.querySelector(".reel").getBoundingClientRect().bottom + scrollY) });
      if (i === 2 || i === last || size === "390x844") await shoot(page, `${who}-${size}-berkeley-${i}`);
    }
    check(`${at} 没有参数区、抽屉`, (await page.locator(".param, .drawer").count()) === 0);
    check(`${at} 每拍的话是这一步的，在图里，不溢出、不压字`, seen.every((s, i) => s.text === spec.steps[i].text && s.in && !s.hit.length), seen.map((s, i) => s.in && !s.hit.length ? "" : `第 ${i + 1} 拍 ${s.hit}`).filter(Boolean).join("；"));
    check(`${at} 每拍都不留大片空白、字不出屏、不横着滚`, seen.every((s) => s.tall > 0.7 && !s.out.length && s.overflow <= 0), seen.map((s) => s.tall.toFixed(2)).join("、"));
    const letter = Math.min(...seen.map((s) => s.letter));
    if (size.startsWith("390x")) check(`${at} 图里的字不小于 ${LETTER}px`, letter >= LETTER, `${letter.toFixed(1)}px`);
    check(`${at} 图和按钮一屏看得全`, seen.every((s) => s.frame.top >= 0 && s.reel <= screen.height), `按钮底边 ${Math.round(seen[0].reel)}，屏高 ${screen.height}`);
    check(`${at} 不报错`, !errors.length, errors.join("；"));
    if (screen.phone) for (const selector of [".reel .tool", ".grip"]) {
      const all = await page.evaluate(measureTargets, [selector, false]);
      check(`${at} ${selector} 命中区不小于 ${TARGET}px`, all.length > 0 && all.every((t) => t.width >= TARGET && t.height >= TARGET), all.map((t) => `${t.width}×${t.height}`).join("、"));
    }
    await context.close();
  })));
  const context = await contextOf(browser, SCREENS["390x844"]);
  await Promise.all([
    part(`${id} 演`, async () => {
      const { page } = await open(context, url);
      check(`${id} 打开停在头一拍，结论不露`, (await beat(page)) === 1 && !(await page.locator(".goal").isVisible()));
      const pick = page.locator('[data-set="guess=5"]');
      const box = await pick.boundingBox();
      check(`${id} 选项不小于 32px、隔开 44px`, box.width >= 31, `${box.width.toFixed(1)}`);
      await page.touchscreen.tap(box.x + box.width / 2, box.y + box.height / 2);
      await page.waitForFunction(() => document.querySelector(".count").textContent.startsWith("2 /"), null, { timeout: 2000 });
      // 进度条一直在走，不能用 rest 等
      await page.waitForTimeout(900);
      check(`${id} 点了猜的就开演，猜的和实际的画在一起`, /你猜 5 个系 其实 2 个系/.test((await page.evaluate(measureFigure)).said));
      await page.waitForFunction(() => document.querySelector(".count").textContent.startsWith("3 /"), null, { timeout: 15_000 });
      // 点图停、再点接着
      const frame = await page.locator(".frame").boundingBox();
      await page.touchscreen.tap(frame.x + 200, frame.y + 150);
      await page.waitForTimeout(600);
      check(`${id} 点图暂停`, await button(page, "播放").isVisible());
      await button(page, "播放").click();
      check(`${id} 接着演`, await button(page, "暂停").isVisible());
      await page.close();
    }),
    part(`${id} 走动`, async () => {
      const { page } = await open(context, url);
      for (let i = 0; i < 4; i++) await turn(page);
      // 换拍走到半路：点在旧的和新的中间，不是直接跳过去
      await button(page, "下一步").click();
      await page.waitForFunction(() => document.querySelector(".count").textContent.startsWith("6 /"));
      const mid = await page.evaluate(() => new Promise((done) => {
        const from = performance.now();
        const look = () => {
          const flying = document.querySelectorAll(".over circle[id]").length && [...document.querySelectorAll(".over circle[id]")].filter((c) => c.getAnimations().length).length;
          if (flying || performance.now() - from > 1500) done(flying);
          else requestAnimationFrame(look);
        };
        look();
      }));
      check(`${id} 录取的一个个亮起来`, mid > 50, `${mid} 个在变`);
      await rest(page);
      await button(page, "下一步").click();
      const rows = await page.evaluate(() => new Promise((done) => {
        const all = new Set();
        const from = performance.now();
        const look = () => {
          const said = [...document.querySelectorAll(".over text")].map((t) => t.textContent).filter((t) => /^录取/.test(t)).at(-1);
          if (said) all.add(said);
          if (performance.now() - from > 2200) done([...all]);
          else requestAnimationFrame(look);
        };
        look();
      }));
      check(`${id} 女生挪过去时录取数跟着涨`, rows.length > 6 && rows.at(-1) === "录取 54 个", rows.join("、"));
      await turn(page);
      check(`${id} 结论在最后一拍，手机上不用滚就看得见`, await page.evaluate(() => { const b = document.querySelector(".goal").getBoundingClientRect(); return b.height > 0 && b.bottom <= innerHeight; }));
      const grip = page.locator(".grip");
      const before = await page.evaluate(() => [...document.querySelectorAll(".over text")].map((t) => t.textContent).join(" "));
      const b = await grip.boundingBox();
      const to = b.x + b.width / 2 + (27 * 6 * (await page.locator(".frame").boundingBox()).width) / 720;
      await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2);
      await page.mouse.down();
      await page.mouse.move(to, b.y + b.height / 2, { steps: 12 });
      await page.mouse.up();
      await rest(page);
      const after = (await page.evaluate(measureFigure)).said;
      check(`${id} 竖线拖得到打平`, before.includes("比男生少 15 个") && after.includes("和男生打平"), after.slice(0, 200));
      await shoot(page, `${who}-390x844-berkeley-tie`);
      await button(page, "重放").click();
      await page.waitForFunction(() => document.querySelector(".count").textContent.startsWith("1 /"));
      await page.close();
    }),
    part(`${id} 回头再猜`, async () => {
      const { page } = await open(context, url);
      const pick = page.locator('[data-set="guess=3"]');
      await pick.click();
      await page.waitForFunction(() => document.querySelector(".count").textContent.startsWith("2 /"));
      await button(page, "上一步").click();
      await rest(page);
      await pick.click();
      check(`${id} 退回去点同一个也开演`, await page.waitForFunction(() => document.querySelector(".count").textContent.startsWith("2 /"), null, { timeout: 2000 }).then(() => true, () => false));
      // 双击放大不改演着、停着
      await button(page, "暂停").click();
      await rest(page);
      const box = await page.locator(".frame").boundingBox();
      await page.mouse.dblclick(box.x + 180, box.y + 150);
      await page.waitForTimeout(400);
      check(`${id} 暂停着双击只放大`, (await button(page, "播放").isVisible()) && (await page.evaluate(() => document.querySelector(".frame").classList.contains("is-zoomed"))));
      await page.close();
    }),
    part(`${id} 减弱动效`, async () => {
      const calm = await contextOf(browser, SCREENS["390x844"], { reducedMotion: "reduce" });
      const { page } = await open(calm, url);
      check(`${id} 减弱动效时没有播放钮`, !(await page.locator(".tool--main").isVisible()));
      await page.locator('[data-set="guess=3"]').click();
      await page.waitForFunction(() => document.querySelector(".count").textContent.startsWith("2 /"));
      await page.waitForTimeout(800);
      check(`${id} 减弱动效时不自己往下演，也没有走着的`, (await beat(page)) === 2 && (await page.evaluate(() => document.getAnimations().length)) === 0);
      await calm.close();
    }),
    part(`${id} 键盘`, async () => {
      const { page } = await open(context, url);
      await page.keyboard.press("ArrowRight");
      await page.waitForTimeout(200);
      await page.keyboard.press("Space");
      check(`${id} 方向键翻、空格演`, (await beat(page)) === 2 && (await button(page, "暂停").isVisible()));
      await page.keyboard.press("Space");
      for (let i = 2; i < last; i++) { await page.keyboard.press("ArrowRight"); await page.waitForTimeout(60); }
      await rest(page);
      await page.locator(".grip").focus();
      await page.keyboard.press("ArrowRight");
      await rest(page);
      check(`${id} 竖线能用方向键挪`, (await page.evaluate(measureFigure)).said.includes("好进的 8 个"));
      await page.close();
    }),
    part(`${id} file 和起不来`, async () => {
      const { page, asked, errors } = await open(context, pathToFileURL(files.berkeley).href);
      await turn(page);
      check(`${id} file 下能开、能翻、没有外部请求`, (await beat(page)) === 2 && !asked.length && !errors.length, [...asked, ...errors].join("；"));
      const dead = await contextOf(browser, SCREENS["390x844"]);
      await dead.addInitScript(() => { window.Worker = class { constructor() { throw new Error("不给起"); } }; });
      const { page: still } = await open(dead, url);
      const said = await still.evaluate(() => ({ text: document.body.innerText, buttons: [...document.querySelectorAll("button")].filter((b) => b.getClientRects().length).length }));
      check(`${id} Worker 起不来时图、每拍的话、结论都在`, said.buttons === 0 && said.text.includes(spec.goal) && spec.steps.every((s) => said.text.includes(s.text)));
      await shoot(still, `${who}-390x844-berkeley-still`);
      await dead.close();
    }),
  ]);
  await context.close();
}

// ---- 二、各种屏：截图、量数 ----
async function screens(browser, who) {
  // 亮的要量数、分两条线，暗的只截图、一条线，并着走
  const all = Object.entries(SCREENS);
  await Promise.all([["light", all.filter((_, i) => i % 2)], ["light", all.filter((_, i) => i % 2 === 0)], ["dark", all]].map(async ([theme, some]) => {
    for (const [size, screen] of some) {
      const context = await contextOf(browser, screen, { colorScheme: theme });
      await Promise.all(Object.keys(SAMPLES).map((key) => part(`${who} ${size} ${theme} ${key}`, async () => {
        const { page } = await open(context, `${base}/${who}-${key}.html`);
        const at = `${who} ${size} ${key}`;
        // 推演型的开场自己跑到默认那一轮
        if (key === "prisoner") check(`${at} ${theme} 打开就跑到 30 轮`, (await counted(page)).startsWith("30 /"), await counted(page));
        const name = `${who}-${size}-${theme}-${key}`;
        if (key === "bayes" && theme === "light" && screen.phone) await shoot(page, `${name}-step1`);
        // 每一步都量，取最小的字
        const seen = [await page.evaluate(measureFigure)];
        if (key === "bayes") {
          for (let step = 1; step < 4; step++) {
            await toStep(page, step);
            seen.push(await page.evaluate(measureFigure));
          }
        }
        await page.evaluate(() => scrollTo({ top: 0, behavior: "instant" }));
        await shoot(page, name);
        if (key === "prisoner" && theme === "light") {
          // 没开始的、只走了一轮的
          for (const button of ["重置", "走一轮"]) {
            await page.getByRole("button", { name: button }).click();
            await rest(page);
            seen.push(await page.evaluate(measureFigure));
          }
          check(`${at} 重置后停在没开始、走一轮是第 1 轮`, (await counted(page)).startsWith("1 /"), await counted(page));
        }
        if (theme === "dark") {
          check(`${at} 跟着系统变暗`, (await page.evaluate(() => document.documentElement.dataset.theme)) === "dark");
          return;
        }
        const { frame, overflow } = seen[0];
        const letter = Math.min(...seen.map((s) => s.letter));
        const out = [...new Set(seen.flatMap((s) => s.out))];
        if (size.startsWith("390x")) check(`${at} 图里的字不小于 ${LETTER}px`, letter >= LETTER, `最小 ${letter.toFixed(1)}px`);
        else add(`${at} 图里最小的字`, "note", `${letter.toFixed(1)}px`);
        if (AXES[key]) {
          const lost = seen.flatMap((s, i) => AXES[key].filter((axis) => !axis.test(s.said)).map((axis) => `第 ${i + 1} 帧 ${axis}`));
          // 分步的头一步还没查，竖轴量的那样东西还没有
          check(`${at} 每一帧都写着两根轴、不留大片空白`, lost.length <= (key === "bayes" ? 1 : 0) && seen.every((s) => s.tall > 0.7), `${lost.join("、")}；占高 ${seen.map((s) => s.tall.toFixed(2)).join("、")}`);
        }
        check(`${at} 字不出屏`, out.length === 0, out.join("、"));
        check(`${at} 不横着滚`, overflow <= 0, `多出 ${overflow}px`);
        if (screen.wide) check(`${at} 图不出屏`, frame.top >= 0 && frame.bottom <= screen.height, `图高 ${Math.round(frame.height)}，底边在 ${Math.round(frame.bottom)}，屏高 ${screen.height}`);
        if (!screen.phone) return;
        if (!screen.wide) await drawer(page, at, key, screen);
        await dials(page);
        if (!screen.wide) await shoot(page, `${name}-open`);
        const shown = await page.evaluate(measureShown);
        const worst = shown.reduce((a, b) => (b.shown < a.shown ? b : a));
        check(`${at} 调滑块时看得见图`, worst.shown >= SHOWN, shown.map((s) => `${s.name} ${Math.round(s.shown * 100)}%`).join("、"));
        for (const [kind, selector] of Object.entries({ 图标钮: ".tool", 提示: ".hint", 预设: ".preset", 滑块: "input[type=range]", 下拉: "select", 拖柄: ".grip" })) {
          await dials(page);
          const inside = await page.evaluate(measureTargets, [selector, true]);
          await dials(page, false);
          const all = [...inside, ...(await page.evaluate(measureTargets, [selector, false]))];
          if (!all.length) continue;
          const small = all.filter((t) => t.width < TARGET || t.height < TARGET);
          const least = all.reduce((a, b) => (Math.min(b.width, b.height) < Math.min(a.width, a.height) ? b : a));
          check(`${at} ${kind}命中区不小于 ${TARGET}px`, small.length === 0, `${small.length}/${all.length} 个不够，最小 ${least.width} × ${least.height}（${least.name}）`);
        }
      })));
      await context.close();
    }
  }));
}

/** 抽屉：收着露主操作，展开最多半屏、图整个露着，点图、Esc 收起 */
async function drawer(page, at, key, screen) {
  const look = () => page.evaluate(() => {
    const box = document.querySelector(".drawer").getBoundingClientRect();
    const frame = document.querySelector(".frame").getBoundingClientRect();
    const main = [...document.querySelectorAll(".lead button:not([aria-label=参数]), .lead input")].filter((el) => { const b = el.getBoundingClientRect(); return b.width && b.bottom <= innerHeight; });
    return { top: box.top, height: box.height, bottom: box.bottom, main: main.map((el) => el.title || el.textContent || el.ariaLabel), frame: [frame.top, frame.bottom], scroll: scrollY, open: document.querySelector(".drawer").classList.contains("is-open") };
  });
  const want = { simpson: ["占比一样", "全反过来"], bayes: ["上一步", "下一步"], prisoner: ["运行", "走一轮"] }[key];
  await page.evaluate(() => scrollTo({ top: 1e4, behavior: "instant" }));
  const shut = await look();
  const clear = await page.evaluate(() => document.querySelector(".basis").getBoundingClientRect().bottom <= document.querySelector(".drawer").getBoundingClientRect().top + 1);
  check(`${at} 抽屉收着露主操作`, want.every((w) => shut.main.includes(w)) && shut.bottom <= screen.height + 1 && shut.height < 120, `${shut.main.join("、")}，高 ${Math.round(shut.height)}`);
  check(`${at} 滚到底依据不被抽屉挡住`, clear);
  await dials(page);
  await page.waitForTimeout(400);
  const open = await look();
  const dialsAll = await page.evaluate(() => document.querySelectorAll(".drawer .param").length === document.querySelectorAll(".param").length);
  check(`${at} 抽屉展开最多半屏、参数全在、图滚回眼前`, open.open && dialsAll && open.height <= screen.height / 2 + 1 && open.frame[0] >= 0 && open.frame[1] <= open.top, `高 ${Math.round(open.height)}，图 ${open.frame.map(Math.round)}，抽屉顶 ${Math.round(open.top)}`);
  await page.locator(".frame").click({ position: { x: 5, y: 5 } });
  const tapped = (await look()).open;
  await dials(page);
  await page.keyboard.press("Escape");
  check(`${at} 点图、Esc 收起抽屉`, !tapped && !(await look()).open);
}

// ---- 三、触摸（Chromium 用 CDP 发真的触摸，走浏览器自己的手势判断） ----
async function touch(browser, who) {
  if (who !== "chromium") return add(`${who} 触摸`, "skip", "Playwright 没有给 WebKit 发连续触摸的口子，留给真机");
  // 矮的这一种页面滚得动，才看得出划一下是滚页面还是调参数
  const screen = SCREENS["390x664"];
  const context = await contextOf(browser, screen);
  const swipe = async (page, from, to, { moves = 14, hold = 0 } = {}) => {
    const cdp = await context.newCDPSession(page);
    const send = (type, p) => cdp.send("Input.dispatchTouchEvent", { type, touchPoints: p ? [{ x: p.x, y: p.y }] : [] });
    await send("touchStart", from);
    await page.waitForTimeout(hold);
    for (let i = 1; i <= moves; i++) {
      await send("touchMove", { x: from.x + ((to.x - from.x) * i) / moves, y: from.y + ((to.y - from.y) * i) / moves });
      await page.waitForTimeout(20);
    }
    await send("touchEnd");
    await page.waitForTimeout(500);
  };
  /** 新开一页做一个动作，交回前后的参数、滚了多少、断了几次 */
  const act = async (from, to) => {
    const { page } = await open(context, `${base}/${who}-simpson.html`);
    await page.evaluate(() => {
      window.cancels = 0;
      addEventListener("pointercancel", () => window.cancels++, true);
    });
    const spots = await page.evaluate(() => {
      const svg = document.querySelector(".over svg");
      const m = svg.getScreenCTM();
      const at = (x, y) => { const p = new DOMPoint(x, y).matrixTransform(m); return { x: p.x, y: p.y }; };
      const box = document.querySelector("[data-drag^=aEasy]").getBoundingClientRect();
      const y = 400;
      return { handle: { x: box.x + box.width / 2, y: box.y + box.height / 2 }, start: at(120, y), end: at(640, y), blank: at(360, 300), scale: m.a };
    });
    const before = await page.evaluate(readParams);
    const path = [from, to].map((f) => f(spots));
    await swipe(page, ...path);
    const after = await page.evaluate(readParams);
    const [scrolled, cancels, room] = await page.evaluate(() => [Math.round(scrollY), window.cancels, document.documentElement.scrollHeight - innerHeight]);
    await page.close();
    return { before, after, scrolled, cancels, room, said: `甲 ${before["甲报容易系的占比"]} → ${after["甲报容易系的占比"]}，页面滚了 ${scrolled}px，断了 ${cancels} 次` };
  };
  const share = (r) => Number(r.after["甲报容易系的占比"]);
  const still = (r) => JSON.stringify(r.before) === JSON.stringify(r.after);
  const id = `${who} 触摸`;
  await part(`${id} 从头拖到尾`, async () => {
    const r = await act((s) => s.handle, (s) => s.end);
    check(`${id} 拖柄从头拖到尾不断`, share(r) === 1 && r.cancels === 0 && r.scrolled === 0, r.said);
  });
  await part(`${id} 往回拖`, async () => {
    const r = await act((s) => s.handle, (s) => s.start);
    check(`${id} 拖柄往回拖到头不断`, share(r) === 0 && r.cancels === 0 && r.scrolled === 0, r.said);
  });
  await part(`${id} 斜着拖`, async () => {
    // 横竖都走：手指一路往右上，页面不该跟着
    const r = await act((s) => s.handle, (s) => ({ x: s.end.x, y: s.handle.y - 160 }));
    check(`${id} 斜着拖不带页面滚`, share(r) === 1 && r.scrolled === 0 && r.cancels === 0, r.said);
  });
  // 不试往下偏：手机上甲、乙两条只隔 20px，往下就是乙的柄
  for (const [name, by] of [["上", -20], ["左", -20], ["右", 20]]) {
    await part(`${id} 偏${name}抓`, async () => {
      const axis = name === "上" || name === "下" ? "y" : "x";
      const from = (s) => ({ ...s.handle, [axis]: s.handle[axis] + by });
      const r = await act(from, (s) => ({ x: s.end.x, y: from(s).y }));
      check(`${id} 拖柄偏${name} 20px 也抓得到`, share(r) > 0.5, r.said);
    });
  }
  await part(`${id} 图上竖着划`, async () => {
    const r = await act((s) => s.blank, (s) => ({ x: s.blank.x, y: s.blank.y - 160 }));
    if (r.room < 40) add(`${id} 图上竖着划页面照滚`, "skip", `这一屏只多出 ${r.room}px，滚不动`);
    else check(`${id} 图上竖着划页面照滚`, r.scrolled >= 40 && still(r), r.said);
  });
  await part(`${id} 拖柄上竖着划`, async () => {
    const r = await act((s) => s.handle, (s) => ({ x: s.handle.x, y: s.handle.y - 160 }));
    check(`${id} 横着拖的柄让出竖向滚动`, r.scrolled >= Math.min(40, r.room - 1) && r.scrolled > 10 && still(r), r.said);
  });
  // 滑块：开了抽屉，滚到中间再划。滚的是抽屉里那一截；抽屉不够高滚不动的，矮屏上再看
  const slide = async (dx, dy) => {
    const { page } = await open(context, `${base}/${who}-simpson.html`);
    await page.setViewportSize({ width: 390, height: 520 });
    await dials(page);
    const at = await page.evaluate(() => {
      const el = document.querySelector("input[type=range]");
      el.scrollIntoView({ block: "center", behavior: "instant" });
      const more = document.querySelector(".more");
      const box = el.getBoundingClientRect();
      const thumb = box.left + 7 + ((el.value - el.min) / (el.max - el.min)) * (box.width - 14);
      return { x: thumb, y: box.top + box.height / 2, wide: box.width, scroll: more.scrollTop, room: more.scrollHeight - more.clientHeight - more.scrollTop };
    });
    const before = await page.evaluate(readParams);
    // 页面能滚的方向：下面有就往上划，没有就往下划
    const up = at.room >= 40 ? -1 : 1;
    await swipe(page, at, { x: at.x + dx * at.wide, y: at.y + dy * up });
    const after = await page.evaluate(readParams);
    const scrolled = Math.round(Math.abs((await page.evaluate(() => document.querySelector(".more").scrollTop)) - at.scroll));
    await page.close();
    const [name] = Object.keys(before);
    return { before, after, scrolled, room: Math.max(at.room, at.scroll), said: `${name} ${before[name]} → ${after[name]}，页面滚了 ${scrolled}px` };
  };
  await part(`${id} 滑块上竖着划`, async () => {
    const r = await slide(0, 160);
    if (r.room < 40) add(`${id} 滑块上竖着划页面照滚、值不变`, "skip", "这一屏滚不动");
    else check(`${id} 滑块上竖着划页面照滚、值不变`, r.scrolled >= 40 && still(r), r.said);
  });
  await part(`${id} 滑块横着拖`, async () => {
    const r = await slide(0.5, 0);
    check(`${id} 滑块横着拖得动`, !still(r) && r.scrolled === 0, r.said);
  });
  await part(`${id} 抽屉上下拉`, async () => {
    for (const key of Object.keys(SAMPLES)) {
      const { page } = await open(context, `${base}/${who}-${key}.html`);
      const isOpen = () => page.evaluate(() => document.querySelector(".drawer").classList.contains("is-open"));
      const count = () => page.evaluate(() => document.querySelector(".count")?.textContent);
      const was = await count();
      const at = async (selector) => { const b = await page.locator(selector).first().boundingBox(); return { x: b.x + b.width / 2, y: b.y + b.height / 2 }; };
      const lead = await at(".lead button");
      await swipe(page, lead, { x: lead.x, y: lead.y - 90 });
      const up = await isOpen();
      const top = await at(".pull");
      await swipe(page, top, { x: top.x, y: top.y + 90 });
      check(`${id} ${key} 抽屉往上拉开、往下拉收`, up && !(await isOpen()) && (await count()) === was, `拉开 ${up}`);
      await page.close();
    }
  });
  const tap = async (page, p) => { await page.touchscreen.tap(p.x, p.y); };
  const middle = (page, selector) => page.evaluate((s) => { const b = document.querySelector(s).getBoundingClientRect(); return { x: b.x + b.width / 2, y: b.y + b.height / 2 }; }, selector);
  await part(`${id} 双点放大`, async () => {
    const { page } = await open(context, `${base}/${who}-simpson.html`);
    const frame = await page.locator(".frame").boundingBox();
    const spot = { x: frame.x + frame.width * 0.4, y: frame.y + frame.height * 0.45 };
    // 点的地方原来画着什么，放大后该在图的正中
    const read = () => page.evaluate(() => { const [v, f] = [".view", ".frame"].map((s) => document.querySelector(s).getBoundingClientRect()); return { zoom: v.width / f.width, x: (f.x + f.width / 2 - v.x) / v.width, y: (f.y + f.height / 2 - v.y) / v.height, left: v.x }; });
    const twice = async () => { await tap(page, spot); await page.waitForTimeout(80); await tap(page, spot); await page.waitForTimeout(500); };
    await twice();
    const big = await read();
    await shoot(page, `${who}-390x664-zoom`);
    check(`${id} 双点放大两倍、以点的地方为中心`, Math.abs(big.zoom - 2) < 0.01 && Math.abs(big.x - 0.4) < 0.02 && Math.abs(big.y - 0.45) < 0.02, JSON.stringify(big));
    const system = () => page.evaluate(() => visualViewport.scale);
    check(`${id} 双点不带出系统的放大`, (await system()) === 1);
    await swipe(page, spot, { x: spot.x + 60, y: spot.y + 40 });
    const moved = await read();
    check(`${id} 放大后单指挪图、页面不滚`, Math.abs(moved.left - big.left) > 30 && (await page.evaluate(() => scrollY)) === 0, `挪了 ${Math.round(moved.left - big.left)}px`);
    // 放大后拖柄还抓得准
    await page.getByRole("button", { name: "重置" }).click();
    await page.waitForTimeout(500);
    check(`${id} 重置放回原样`, (await read()).zoom === 1);
    const grip = await middle(page, ".grip");
    const near = { x: grip.x, y: grip.y - 32 };
    await tap(page, near); await page.waitForTimeout(80); await tap(page, near); await page.waitForTimeout(500);
    const now = await middle(page, ".grip");
    await swipe(page, now, { x: now.x + 74, y: now.y });
    const value = Number((await page.evaluate(readParams))["甲报容易系的占比"]);
    const after = await middle(page, ".grip");
    check(`${id} 放大后拖柄跟着手指`, value > 0.2 && Math.abs(after.x - now.x - 74) < 16, `手指走 74px，柄走 ${Math.round(after.x - now.x)}px，到 ${value}`);
    await tap(page, near); await page.waitForTimeout(80); await tap(page, near); await page.waitForTimeout(500);
    check(`${id} 再双点回原样`, (await read()).zoom === 1);
    await page.close();
  });
  await part(`${id} 双指缩放`, async () => {
    for (const [name, selector] of [["图上", ".frame"], ["拖柄上", ".grip"]]) {
      const { page } = await open(context, `${base}/${who}-simpson.html`);
      const c = await middle(page, selector);
      const was = await page.evaluate(readParams);
      const cdp = await context.newCDPSession(page);
      const fingers = (d) => [{ x: c.x, y: c.y - d, id: 0 }, { x: c.x, y: c.y + d, id: 1 }];
      await cdp.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: fingers(20) });
      for (let d = 25; d <= 100; d += 5) { await cdp.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: fingers(d) }); await page.waitForTimeout(20); }
      await cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      await page.waitForTimeout(300);
      const scale = await page.evaluate(() => visualViewport.scale);
      check(`${id} ${name}系统双指缩放照常`, scale > 1.3 && JSON.stringify(await page.evaluate(readParams)) === JSON.stringify(was), `放到 ${scale.toFixed(2)}`);
      await page.close();
    }
  });
  // 样例里没有的几种：竖着拖的、点的、点的东西压在柄底下
  await part(`${id} 竖柄和点`, async () => {
    const draw = `function compute(p) { return p; }
function draw(s) { const y = 400 - s.aEasy * 320; return '<svg viewBox="0 0 720 480"><rect x="60" y="' + (y - 8) + '" width="16" height="16" data-drag="aEasy y 400 80" fill="var(--lab-1)"/><rect x="300" y="200" width="16" height="16" data-set="bEasy=0.1" fill="var(--lab-2)"/><rect x="84" y="' + (y - 6) + '" width="12" height="12" data-set="bEasy=0.3" fill="var(--lab-3)"/></svg>'; }`;
    pages.set(`${who}-tall.html`, tamper(pages.get(`${who}-simpson.html`), (d) => { d.canvas = draw; }));
    const fresh = () => open(context, `${base}/${who}-tall.html`);
    const params = async (page) => Object.values(await page.evaluate(readParams));
    let { page } = await fresh();
    const c = await middle(page, ".grip");
    const scale = (await page.locator(".frame").boundingBox()).width / 720;
    await swipe(page, c, { x: c.x + 30, y: c.y - 0.6 * 320 * scale });
    check(`${id} 竖着拖的柄拖得动、页面不滚`, Math.abs(Number((await params(page))[0]) - 0.8) < 0.06 && (await page.evaluate(() => scrollY)) === 0, String((await params(page))[0]));
    await page.locator(".grip").focus();
    const was = Number((await params(page))[0]);
    await page.keyboard.press("ArrowUp");
    check(`${id} 竖柄按上键往上走`, Number((await params(page))[0]) > was);
    await page.close();
    ({ page } = await fresh());
    const dot = await middle(page, "[data-set='bEasy=0.1']");
    await tap(page, { x: dot.x + 16, y: dot.y - 14 });
    await rest(page);
    check(`${id} 点偏了 16px 也算点中`, (await params(page))[1] === "0.1", (await params(page))[1]);
    await tap(page, await middle(page, ".grip"));
    await rest(page);
    check(`${id} 点在柄上不误点旁边的`, (await params(page))[1] === "0.1", (await params(page))[1]);
    const below = await middle(page, "[data-set='bEasy=0.3']");
    await tap(page, below);
    await rest(page);
    check(`${id} 压在柄底下的也点得到`, (await params(page))[1] === "0.3", (await params(page))[1]);
    await page.close();
  });
  await context.close();
}

// ---- 四、键盘、鼠标、减弱动效 ----
async function hands(browser, who) {
  const context = await contextOf(browser, SCREENS["1280x800"]);
  const id = `${who} 键盘`;
  for (const key of Object.keys(SAMPLES)) {
    await part(`${id} ${key}`, async () => {
      const { page } = await open(context, `${base}/${who}-${key}.html`);
      const want = await page.evaluate(() => [...document.querySelectorAll("button, input, select")].filter((el) => !el.disabled && el.getClientRects().length).map((el, i) => { el.dataset.stop = i; return el.getAttribute("aria-label") ?? el.textContent; }));
      const got = new Set();
      const bare = [];
      for (let i = 0; i < want.length + 8; i++) {
        await page.keyboard.press("Tab");
        const on = await page.evaluate(() => {
          const el = document.activeElement;
          const style = getComputedStyle(el);
          return { stop: el.dataset.stop, ring: style.outlineStyle !== "none" && parseFloat(style.outlineWidth) > 0 };
        });
        if (on.stop === undefined) continue;
        got.add(Number(on.stop));
        if (!on.ring) bare.push(want[on.stop]);
      }
      const missed = want.filter((_, i) => !got.has(i));
      check(`${id} ${key} Tab 走得到每个控件`, missed.length === 0, missed.length ? `走不到：${missed.join("、")}` : `${want.length} 个`);
      check(`${id} ${key} 焦点看得见`, bare.length === 0, [...new Set(bare)].join("、"));
      const slider = page.locator("input[type=range]").first();
      const before = Number(await slider.inputValue());
      const step = Number(await slider.getAttribute("step"));
      await slider.focus();
      await page.keyboard.press("ArrowRight");
      check(`${id} ${key} 方向键调滑块一档`, Math.abs(Number(await slider.inputValue()) - before - step) < 1e-9, `${before} → ${await slider.inputValue()}`);
      if (key === "simpson") {
        const reach = await page.evaluate(() => {
          const el = document.querySelector(".grip[tabindex='0']");
          el?.focus();
          return !!el && document.activeElement === el;
        });
        const was = await page.evaluate(readParams);
        if (reach) await page.keyboard.press("ArrowRight");
        await page.waitForTimeout(200);
        check(`${id} 拖柄能用方向键挪`, reach && JSON.stringify(await page.evaluate(readParams)) !== JSON.stringify(was), reach ? "" : "聚焦不到");
      }
      await page.evaluate(() => document.activeElement.blur());
      if (key === "bayes") {
        await page.keyboard.press("ArrowRight");
        check(`${id} 方向键翻步骤`, (await counted(page)).startsWith("2 /"), await counted(page));
      }
      if (key === "prisoner") {
        // 开场停在 30，再跑一段
        await page.keyboard.press("Space");
        await page.waitForFunction(() => document.querySelector(".count").textContent.startsWith("60 /") && document.querySelector(".tool--main").title === "运行", null, { timeout: 20_000 }).catch(() => {});
        check(`${id} 空格跑一段`, (await counted(page)).startsWith("60 /"), await counted(page));
      }
      await page.close();
    });
  }
  await part(`${who} 鼠标`, async () => {
    const { page } = await open(context, `${base}/${who}-simpson.html`);
    const box = await page.locator("[data-drag^=aEasy]").boundingBox();
    const end = await page.evaluate(() => { const p = new DOMPoint(640, 400).matrixTransform(document.querySelector(".over svg").getScreenCTM()); return { x: p.x, y: p.y }; });
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.down();
    await page.mouse.move(end.x, end.y, { steps: 20 });
    await page.mouse.up();
    await page.waitForTimeout(200);
    const now = await page.evaluate(readParams);
    check(`${who} 鼠标把拖柄从头拖到尾`, now["甲报容易系的占比"] === "1", `到 ${now["甲报容易系的占比"]}`);
    // 双击放大后再拖：各家报的坐标都要算对
    const frame = await page.locator(".frame").boundingBox();
    await page.mouse.dblclick(frame.x + frame.width * 0.8, frame.y + frame.height * 0.7);
    await page.waitForTimeout(500);
    const grip = await page.evaluate(() => { const b = document.querySelector(".grip").getBoundingClientRect(); return { x: b.x + b.width / 2, y: b.y + b.height / 2, zoom: document.querySelector(".view").getBoundingClientRect().width / document.querySelector(".frame").clientWidth }; });
    await page.mouse.move(grip.x, grip.y);
    await page.mouse.down();
    await page.mouse.move(grip.x - 0.4 * 520 * 2 * (frame.width / 720), grip.y, { steps: 12 });
    await page.mouse.up();
    await page.waitForTimeout(200);
    const then = (await page.evaluate(readParams))["甲报容易系的占比"];
    check(`${who} 双击放大后鼠标拖得准`, Math.abs(grip.zoom - 2) < 0.01 && Math.abs(Number(then) - 0.6) < 0.051, `放大 ${grip.zoom}，到 ${then}`);
  });
  await context.close();

  // 减弱动效：点开提示、翻步骤都不该有动画；不减弱时要有，不然等于没测
  for (const motion of ["reduce", "no-preference"]) {
    await part(`${who} 动效 ${motion}`, async () => {
      const calm = await contextOf(browser, SCREENS["390x844"], { reducedMotion: motion });
      const { page } = await open(calm, `${base}/${who}-bayes.html`);
      await toStep(page, 1);
      const moving = await page.evaluate(async () => {
        document.querySelector(".hint").click();
        document.querySelector(".drawer [aria-expanded]").click();
        document.querySelector(".preset, .tool").focus();
        await new Promise((r) => requestAnimationFrame(r));
        return document.getAnimations().length;
      });
      check(`${who} ${motion === "reduce" ? "减弱动效时没有动画" : "不减弱时有动画（对照）"}`, motion === "reduce" ? moving === 0 : moving > 0, `${moving} 个`);
      if (motion === "reduce") await shoot(page, `${who}-390x844-reduce-bayes`);
      await calm.close();
    });
  }
}

// ---- 走档、开场：记下问 Worker 的每一问 ----
async function motion(browser, who) {
  const id = `${who} 动起来`;
  const watched = async (more) => {
    const context = await contextOf(browser, SCREENS["1280x800"], { deviceScaleFactor: 1, ...more });
    await context.addInitScript(() => {
      window.asks = [];
      const post = Worker.prototype.postMessage;
      Worker.prototype.postMessage = function (ask, ...rest) {
        window.asks.push({ at: performance.now(), values: JSON.parse(ask.values), step: ask.step, round: ask.round });
        return post.call(this, ask, ...rest);
      };
    });
    return context;
  };
  const [context, still] = await Promise.all([watched(), watched({ reducedMotion: "reduce" })]);
  const url = (key) => `${base}/${who}-${key}.html`;
  const specOf = (key) => JSON.parse(DATA.exec(pages.get(`${who}-${key}.html`))[2]).spec;
  /** 上次以后问的 */
  const taken = (page) => page.evaluate(() => window.asks.splice(0));
  /** 一串问的合不合规矩：都在档上、过了两帧、不超时、停在该停的地方 */
  const sound = (name, spec, asks, goal, limit) => {
    const off = asks.filter(({ values }) => { const good = acceptAll(spec.params, values); return !good || !sameValues(good, values); });
    const ms = Math.round(asks.at(-1).at - asks[0].at);
    check(`${id} ${name}`, off.length === 0 && asks.length > 3 && ms <= limit && sameValues(goal, asks.at(-1).values), `${asks.length} 问，${ms}ms，不在档上 ${off.length}，停在 ${JSON.stringify(asks.at(-1).values)}`);
  };
  /** 开场演到一半 */
  const halfway = async (context, key) => {
    const { page } = await open(context, url(key), { wait: false });
    await page.waitForFunction(() => window.asks.length > 5, null, { timeout: 15_000 });
    return page;
  };

  await part(`${id} 调参`, async () => {
    const spec = specOf("simpson");
    const home = defaults(spec.params);
    const { page } = await open(context, url("simpson"));
    await rest(page);
    const intro = await taken(page);
    sound("调参的开场扫一遍停回默认", spec, intro, home, 1400);
    const seen = intro.map((a) => a.values[spec.intent.vars[0]]);
    check(`${id} 开场扫到两头`, Math.min(...seen) === 0 && Math.max(...seen) === 1, `${Math.min(...seen)} 到 ${Math.max(...seen)}`);
    const { label, values } = spec.presets[1];
    await page.getByRole("button", { name: label }).click();
    await rest(page);
    sound("换预设沿档位走过去", spec, await taken(page), { ...home, ...values }, 600);
    // 点轨道跳一大截：按着不放也走到按的地方
    const slider = page.locator("input[type=range]").first();
    const box = await slider.boundingBox();
    await page.mouse.move(box.x + box.width * 0.8, box.y + box.height / 2);
    await page.mouse.down();
    await rest(page);
    const jumped = await taken(page);
    sound("点滑块轨道走过去", spec, jumped, { ...home, ...values, aEasy: Number(await slider.inputValue()) }, 600);
    await page.mouse.move(box.x + box.width * 0.3, box.y + box.height / 2);
    const held = Number(await slider.inputValue());
    await page.mouse.up();
    await rest(page);
    const dragged = await taken(page);
    check(`${id} 按住滑块拖直接跟手`, Math.abs(held - 0.3) < 0.06 && dragged.length === 1 && dragged[0].values.aEasy === held, `${held}，${dragged.length} 问`);
    await slider.focus();
    await page.keyboard.press("End");
    await page.waitForTimeout(100);
    await page.keyboard.press("ArrowLeft");
    const back = await slider.inputValue();
    await rest(page);
    check(`${id} 走到半路挪一档从终点算`, back === "0.95" && (await slider.inputValue()) === "0.95", back);
    await page.close();
  });
  await part(`${id} 推演`, async () => {
    const spec = specOf("prisoner");
    const { page } = await open(context, url("prisoner"));
    await rest(page);
    const intro = await taken(page);
    const rounds = intro.map((a) => a.round);
    const ms = Math.round(intro.at(-1).at - intro[0].at);
    check(`${id} 推演的开场跑到默认那一轮`, rounds.length > 3 && ms <= 1400 && rounds.at(-1) === spec.rounds.default && rounds.every((n, i) => !i || n >= rounds[i - 1]) && (await counted(page)).startsWith(`${spec.rounds.default} /`), `${rounds.length} 问，${ms}ms，${await counted(page)}`);
    const numeric = spec.presets.find((p) => spec.params.some((q) => "min" in q && Math.abs((p.values[q.id] ?? q.default) - q.default) > q.step * 1.5));
    if (numeric) {
      await page.getByRole("button", { name: numeric.label }).click();
      await rest(page);
      const asks = await taken(page);
      sound("推演的换预设也走", spec, asks, { ...defaults(spec.params), ...numeric.values }, 600);
      check(`${id} 换预设停在原来那一轮`, asks.every((a) => a.round === spec.rounds.default) && (await counted(page)).startsWith(`${spec.rounds.default} /`), await counted(page));
    }
    await page.close();
  });
  await part(`${id} 分步`, async () => {
    const spec = specOf("bayes");
    const { page } = await open(context, url("bayes"));
    await page.waitForTimeout(500);
    check(`${id} 分步的不开场`, (await taken(page)).length === 1);
    // 换步：旧的留在底下，抓手、图都指着新的
    const fading = await page.evaluate(() => new Promise((done) => {
      const was = document.querySelector(".over svg");
      const look = () => {
        if (document.querySelector(".over svg") === was) return requestAnimationFrame(look);
        const past = document.querySelector(".past");
        done({ kept: past.contains(was), only: document.querySelectorAll(".over svg").length, dim: Number(getComputedStyle(document.querySelector(".over")).opacity) < 1, hidden: past.getAttribute("aria-hidden") === "true" && getComputedStyle(past).pointerEvents === "none" });
      };
      document.querySelector('[aria-label="下一步"]').click();
      look();
    }));
    await rest(page);
    check(`${id} 换步淡入，旧的淡完就收`, fading.kept && fading.only === 1 && fading.dim && fading.hidden && (await page.locator(".past svg").count()) === 0, JSON.stringify(fading));
    const to = spec.steps.findIndex((s) => spec.params.some((q) => "min" in q && Math.abs((s.values?.[q.id] ?? q.default) - q.default) > q.step * 1.5));
    if (to > 0) {
      await toStep(page, to - 1);
      await taken(page);
      await toStep(page, to);
      sound("步骤盖住的参数也走过去", spec, await taken(page), { ...defaults(spec.params), ...spec.steps[to].values }, 600);
    }
    await page.close();
  });
  await part(`${id} 一碰就停`, async () => {
    const spec = specOf("simpson");
    let page = await halfway(context, "simpson");
    await page.mouse.click(5, 5);
    const now = Object.values(await page.evaluate(readParams)).map(Number);
    await taken(page);
    await rest(page);
    check(`${id} 调参的开场按一下马上回默认`, sameValues(now, spec.params.map((p) => p.default)) && (await taken(page)).length <= 1, now.join("、"));
    await page.close();
    page = await halfway(context, "prisoner");
    // 直接按在那儿：Playwright 的 click 要等画面稳住，等到开场都完了
    const play = await page.evaluate(() => { const b = document.querySelector(".tool--main").getBoundingClientRect(); return [b.x + b.width / 2, b.y + b.height / 2]; });
    await page.mouse.click(...play);
    await rest(page);
    const [count, title] = [await counted(page), await page.locator(".tool--main").getAttribute("title")];
    await page.waitForTimeout(300);
    check(`${id} 开场按暂停就停在这一轮`, Number(count.split(" ")[0]) < 30 && title === "运行" && (await counted(page)) === count, `${count}，${title}`);
    await page.close();
  });
  await part(`${id} 减弱动效`, async () => {
    const spec = specOf("simpson");
    const { page } = await open(still, url("simpson"));
    await page.waitForTimeout(400);
    const none = (await taken(page)).length;
    const { label, values } = spec.presets[1];
    await page.getByRole("button", { name: label }).click();
    await rest(page);
    const asks = await taken(page);
    check(`${id} 减弱动效时不开场、换预设一步到`, none === 1 && asks.length === 1 && sameValues({ ...defaults(spec.params), ...values }, asks[0].values), `${none}、${asks.length} 问`);
    await page.close();
    const { page: rounds } = await open(still, url("prisoner"));
    await rest(rounds);
    const seen = (await taken(rounds)).map((a) => a.round);
    check(`${id} 减弱动效时推演直接到默认那一轮`, seen.every((n) => n === 0 || n === 30) && (await counted(rounds)).startsWith("30 /"), `${seen.join("、")}，${await counted(rounds)}`);
    await rounds.close();
  });
  await Promise.all([context.close(), still.close()]);
}

// ---- 样例里没有的几种声明、画法：控件齐全的、预设很多的、大片拖区压小柄的、端点会变的 ----
async function odd(browser, who) {
  const id = `${who} 别的样子`;
  const context = await contextOf(browser, SCREENS["390x664"]);
  const make = (name, change) => { pages.set(`${who}-odd-${name}.html`, tamper(pages.get(`${who}-simpson.html`), change)); return `${base}/${who}-odd-${name}.html`; };
  const params = async (page) => Object.values(await page.evaluate(readParams));
  const middle = (page, selector) => page.evaluate((q) => { const b = document.querySelector(q).getBoundingClientRect(); return { x: b.x + b.width / 2, y: b.y + b.height / 2 }; }, selector);
  const drag = async (page, from, to) => {
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    await page.mouse.move(to.x, to.y, { steps: 10 });
    await page.mouse.up();
    await page.waitForTimeout(150);
  };

  await part(`${id} 控件`, async () => {
    const { page } = await open(context, make("controls", (d) => {
      d.spec.params.push({ id: "seg", label: "分段", type: "choice", default: "x", options: ["x", "y", "z"].map((v) => ({ value: v, label: v })) },
        { id: "on", label: "开关", type: "toggle", default: false }, { id: "n", label: "步进", type: "stepper", min: 0, max: 9, step: 1, default: 3 });
    }));
    await dials(page);
    for (const [kind, selector] of Object.entries({ 分段: ".pith-seg > button", 开关: ".pith-check", 步进: ".stepper .tool" })) {
      const all = await page.evaluate(measureTargets, [selector, true]);
      check(`${id} ${kind}命中区不小于 ${TARGET}px`, all.length > 0 && all.every((t) => t.width >= TARGET && t.height >= TARGET), all.map((t) => `${t.name} ${t.width} × ${t.height}`).join("、"));
    }
    await page.locator("input[type=range]").first().focus();
    await page.keyboard.press("Escape");
    check(`${id} 收起抽屉焦点落在开合钮上`, (await page.evaluate(() => document.activeElement.getAttribute("aria-label"))) === "参数");
    await page.close();
  });
  await part(`${id} 预设很多`, async () => {
    const { page } = await open(context, make("presets", (d) => { d.spec.presets = Array.from({ length: 8 }, (_, i) => ({ label: `二十个字的预设名字能有多长就写多长吧${i}`, values: { aEasy: i / 10 } })); }));
    await dials(page);
    const more = await page.evaluate(() => { const b = document.querySelector(".more").getBoundingClientRect(); return { height: b.height, bottom: b.bottom }; });
    check(`${id} 预设很多时参数还够得着`, more.height > 150 && more.bottom <= 664, JSON.stringify(more));
    await page.locator(".preset").last().click();
    await rest(page);
    check(`${id} 最后一个预设点得到`, (await params(page))[0] === "0.7");
    await page.close();
  });
  await part(`${id} 拖柄`, async () => {
    // a 垫在底下一大片，b 的小柄画在上面；a 的终点跟着 b 变；柄能走到图的右边上
    const canvas = `function compute(p) { return p; }
function draw(s) { const w = 720 - s.bEasy * 100; return '<svg viewBox="0 0 720 480"><rect x="0" y="0" width="720" height="300" fill="var(--lab-grid)" data-drag="aEasy x 0 ' + w + '"/><circle cx="' + (200 + 200 * s.bEasy) + '" cy="150" r="10" fill="var(--lab-1)" data-drag="bEasy x 200 400"/>' + (s.edge < 0.2 ? '<circle cx="' + (420 + s.edge * 1000) + '" cy="400" r="10" fill="var(--lab-2)" data-drag="edge x 420 720"/>' : "") + '</svg>'; }`;
    const { page } = await open(context, make("grips", (d) => { d.canvas = canvas; }));
    const wide = (await page.locator(".frame").boundingBox()).width / 720;
    const [a, b] = await params(page);
    const c = await middle(page, "circle[data-drag^=bEasy]");
    await drag(page, c, { x: c.x - 100 * wide, y: c.y });
    const then = await params(page);
    check(`${id} 大片拖区上的小柄拖得到`, then[0] === a && Number(then[1]) < Number(b), `a ${a} → ${then[0]}，b ${b} → ${then[1]}`);
    const stops = () => page.evaluate(() => [...document.querySelectorAll(".grip")].map((g) => `${g.ariaLabel} ${g.tabIndex}`));
    await page.locator('.grip[aria-label="乙报容易系的占比"]').focus();
    await page.keyboard.press("ArrowRight");
    await page.waitForTimeout(150);
    const kept = await page.evaluate(() => document.activeElement.getAttribute("aria-label"));
    check(`${id} 端点变了抓手不换、键盘还停得住`, kept === "乙报容易系的占比" && (await stops()).every((g) => g.endsWith(" 0")), (await stops()).join("、"));
    const e = await middle(page, "circle[data-drag^=edge]");
    await drag(page, e, { x: e.x + 250 * wide, y: e.y });
    check(`${id} 拖没了的柄松手就收走`, (await stops()).length === 2, (await stops()).join("、"));
    await page.close();
  });
  await part(`${id} 柄在边上`, async () => {
    const { page } = await open(context, make("edge", (d) => { d.canvas = `function compute(p) { return p; }\nfunction draw() { return '<svg viewBox="0 0 720 480"><circle cx="720" cy="200" r="10" data-drag="aEasy x 0 720"/></svg>'; }`; }));
    const spill = () => page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
    const still = await spill();
    await page.locator(".frame").dblclick({ position: { x: 60, y: 60 } });
    await page.waitForTimeout(400);
    await page.locator(".frame").dblclick({ position: { x: 60, y: 60 } });
    await page.waitForTimeout(60);
    check(`${id} 柄在图边上、缩回的路上都不撑宽页面`, still <= 0 && (await spill()) <= 0, `${still}、${await spill()}`);
    await page.close();
  });
  await part(`${id} 焦点不藏到抽屉后面`, async () => {
    const { page } = await open(context, `${base}/${who}-bayes.html`);
    await page.setViewportSize({ width: 390, height: 560 });
    await toStep(page, 1);
    await page.getByRole("button", { name: "重置" }).focus();
    await page.keyboard.press("Tab");
    await page.waitForTimeout(300);
    const at = await page.evaluate(() => [document.activeElement.className, document.activeElement.getBoundingClientRect().bottom, document.querySelector(".drawer").getBoundingClientRect().top]);
    check(`${id} 焦点不藏到抽屉后面`, at[0] === "hint" && at[1] <= at[2], at.join("，"));
    await page.close();
  });
  await context.close();
  // App 里的窄窗口用鼠标
  await part(`${id} 鼠标拉抽屉`, async () => {
    const desk = await browser.newContext({ viewport: { width: 500, height: 700 } });
    const { page } = await open(desk, `${base}/${who}-simpson.html`);
    const isOpen = () => page.evaluate(() => document.querySelector(".drawer").classList.contains("is-open"));
    const pill = await middle(page, ".pull");
    await drag(page, pill, { x: pill.x, y: pill.y - 60 });
    await rest(page);
    const up = await isOpen();
    const top = await middle(page, ".pull");
    await page.mouse.move(top.x, top.y);
    await page.mouse.move(top.x, top.y + 40, { steps: 5 });
    const kept = await isOpen();
    await drag(page, top, { x: top.x, y: top.y + 60 });
    check(`${id} 鼠标拉得开、拉得收，不按着不动`, up && kept && !(await isOpen()), `${up}、${kept}`);
    await desk.close();
  });
}

// ---- 五、导出件：两种开法、断网、坏输入、停不下来、起不来 ----
async function exported(browser, who, files) {
  const phone = await contextOf(browser, SCREENS["390x844"]);
  const id = `${who} 导出件`;
  await Promise.all(Object.keys(SAMPLES).flatMap((key) => ["HTTP", "file"].map((way) => part(`${id} ${key} ${way}`, async () => {
    const { page, asked, errors } = await open(phone, way === "HTTP" ? `${base}/${who}-${key}.html` : pathToFileURL(files[key]).href);
    const slider = page.locator("input[type=range]").first();
    const was = await page.locator(".over").innerHTML();
    // 推演型停在开场那一轮，再走一轮
    if (key === "prisoner") await page.getByRole("button", { name: "走一轮" }).click();
    else if (key === "bayes") await toStep(page, 1);
    else {
      await dials(page);
      await slider.fill("0.9");
    }
    const live = await page.waitForFunction((was) => document.querySelector(".over").innerHTML !== was, was, { timeout: 5000 }).then(() => true, () => false);
    const alone = await page.evaluate(() => !document.body.classList.contains("is-still"));
    check(`${id} ${key} ${way} 下开得了、调得动`, live && alone && errors.length === 0, errors.join("；"));
    check(`${id} ${key} ${way} 下没有外部请求`, asked.length === 0, asked.join("、"));
  }))));

  await part(`${id} 往外取`, async () => {
    const { page } = await open(phone, `${base}/${who}-simpson.html`);
    const got = await page.evaluate(async (to) => {
      const tries = {
        fetch: () => fetch(`${to}/leak-fetch`, { mode: "no-cors" }),
        image: () => new Promise((yes, no) => { const i = new Image(); i.onload = yes; i.onerror = no; i.src = `${to}/leak-image`; }),
        script: () => new Promise((yes, no) => { const s = document.createElement("script"); s.onload = yes; s.onerror = no; s.src = `${to}/leak-script`; document.head.append(s); }),
      };
      const out = [];
      for (const [name, go] of Object.entries(tries)) await go().then(() => out.push(name), () => {});
      return out;
    }, base);
    const leaked = strays.filter((s) => s.startsWith("/leak"));
    check(`${id} CSP 拦得住往外取`, got.length === 0 && leaked.length === 0, [...got, ...leaked].join("、"));
  });

  const good = readFileSync(files.simpson, "utf8");
  const serve = (name, html) => { pages.set(`${who}-${name}.html`, html); return `${base}/${who}-${name}.html`; };
  // 坏数据：没有约定要显示什么，只记下样子；不许执行、不许往外取
  for (const [name, text] of [["坏 JSON", '{"spec":'], ["空的", ""], ["缺声明", "{}"], ["参数写坏", null]]) {
    await part(`${id} ${name}`, async () => {
      const html = text === null ? tamper(good, (d) => { d.spec.params = "x"; }) : swapData(good, text);
      const { page, asked, errors } = await open(phone, serve(`bad-${name}`, html), { wait: false });
      await page.waitForTimeout(800);
      const shown = (await page.evaluate(() => document.body.innerText)).trim();
      check(`${id} ${name}：不往外取、没画东西`, asked.length === 0 && (await page.locator(".over svg").count()) === 0);
      add(`${id} ${name}：看到什么`, "note", `${shown ? `「${shown.slice(0, 40)}」` : "一片空白"}；报错 ${errors[0] ?? "没有"}`);
      await page.close();
    });
  }
  const frame = (inner) => `function compute() { return { n: 1 }; }\nfunction draw() { return ${JSON.stringify(`<svg viewBox="0 0 720 480">${inner}</svg>`)}; }`;
  const outside = {
    script: "<script>window.pwned = 1</script>",
    onload: '<rect width="9" height="9" onload="window.pwned = 1"/>',
    image: `<image href="${base}/leak-svg-image" width="9" height="9"/>`,
    style: `<style>@import url(${base}/leak-svg-style)</style>`,
    foreignObject: '<foreignObject width="9" height="9"><p xmlns="http://www.w3.org/1999/xhtml">x</p></foreignObject>',
    link: '<a href="https://example.com"><text x="9" y="9">x</text></a>',
    paint: `<rect width="9" height="9" fill="url(${base}/leak-svg-fill#a)"/>`,
  };
  await Promise.all(Object.entries(outside).map(([name, inner]) => part(`${id} 表外 ${name}`, async () => {
    const { page, asked } = await open(phone, serve(`svg-${name}`, tamper(good, (d) => { d.canvas = frame(inner); })), { wait: false });
    await page.waitForFunction(() => document.querySelector(".fault")?.textContent, null, { timeout: 10_000 });
    const seen = await page.evaluate(() => ({ drawn: document.querySelectorAll(".over > *").length, pwned: "pwned" in window }));
    check(`${id} 表外的 SVG（${name}）整帧不画`, seen.drawn === 0 && !seen.pwned && asked.length === 0, JSON.stringify(seen));
    await page.close();
  })));
  await part(`${id} 画布的口子`, async () => {
    const names = ["fetch", "XMLHttpRequest", "WebSocket", "EventSource", "importScripts", "postMessage", "indexedDB", "caches", "navigator", "location", "setTimeout", "eval", "Function", "Worker", "Date"];
    const canvas = `function compute() { return { left: ${JSON.stringify(names)}.filter((n) => typeof globalThis[n] !== "undefined") }; }\nfunction draw(s) { return '<svg viewBox="0 0 720 480"><text x="9" y="99">[' + s.left.join(" ") + ']</text></svg>'; }`;
    const { page } = await open(phone, serve("reach", tamper(good, (d) => { d.canvas = canvas; })));
    const left = await page.locator(".over text").textContent();
    check(`${id} 画布里够不着网络、时钟、编译`, left === "[]", left);
  });

  await part(`${id} 停不下来`, async () => {
    const { page } = await open(phone, `${base}/${who}-runaway.html`);
    // 主线程卡没卡：一直数最长隔了多久
    await page.evaluate(() => {
      window.gap = 0;
      let last = performance.now();
      setInterval(() => { const now = performance.now(); window.gap = Math.max(window.gap, now - last); last = now; }, 20);
    });
    const slider = page.locator("input[type=range]");
    // 开场扫过 7 停不下来：不接着演，回默认
    check(`${id} 开场撞上死循环就停回默认`, (await slider.inputValue()) === "3" && (await page.locator(".over text").textContent()) === "3", await slider.inputValue());
    const drawn = () => page.locator(".over text").textContent();
    await dials(page);
    await slider.fill("7");
    await page.waitForFunction(() => document.querySelector(".fault").textContent.includes("已停"), null, { timeout: 15_000 });
    const gap = Math.round(await page.evaluate(() => window.gap));
    check(`${id} 死循环停得下来、页面不卡`, gap < 500 && /^[3-6]$/.test(await drawn()), `主线程最长 ${gap}ms，画面留在 ${await drawn()}`);
    await shoot(page, `${who}-390x844-runaway`);
    await page.getByRole("button", { name: "重置" }).click();
    await page.waitForFunction(() => document.querySelector(".fault").textContent === "", null, { timeout: 8000 });
    await slider.fill("5");
    const back = await page.waitForFunction(() => document.querySelector(".over text")?.textContent === "5", null, { timeout: 5000 }).then(() => true, () => false);
    check(`${id} 重置后恢复`, back, `画面是 ${await drawn()}`);
  });
  await phone.close();

  // Worker 起不来：构造就抛、起来就出错、代码载不进、载入时死循环，都只放存下的那张
  for (const [name, screen, theme] of [["390x844", SCREENS["390x844"], "light"], ["844x390", SCREENS["844x390"], "light"], ["1280x800", SCREENS["1280x800"], "dark"]]) {
    const context = await contextOf(browser, screen, { colorScheme: theme });
    await context.addInitScript(() => { window.Worker = class { constructor() { throw new Error("不给起"); } }; });
    await Promise.all(Object.keys(SAMPLES).map((key) => part(`${id} 起不来 ${name} ${key}`, async () => {
      const { page } = await open(context, pathToFileURL(files[key]).href);
      const seen = await page.evaluate(async () => {
        const under = document.querySelector("img.under");
        await under?.decode();
        return {
          still: document.body.classList.contains("is-still"), wide: under?.naturalWidth ?? 0,
          controls: [...document.querySelectorAll("button, input, select")].filter((el) => el.getClientRects().length).length,
          goal: !!document.querySelector(".goal")?.innerText, basis: !!document.querySelector(".basis")?.innerText,
        };
      });
      check(`${id} Worker 起不来放静态图 ${name} ${key}`, seen.still && seen.goal && seen.basis && seen.controls === 0 && (key !== "prisoner" || seen.wide > 0), JSON.stringify(seen));
      await shoot(page, `${who}-${name}-${theme}-still-${key}`);
    })));
    await context.close();
  }
  const context = await contextOf(browser, SCREENS["390x844"]);
  for (const [name, canvas] of [["载入就抛", 'throw new Error("坏了");'], ["载入死循环", "while (true) {}"], ["语法错", "function ("]]) {
    await part(`${id} ${name}`, async () => {
      const { page } = await open(context, serve(`dead-${name}`, tamper(good, (d) => { d.canvas = canvas; })));
      check(`${id} 画布${name}时放静态图`, await page.evaluate(() => document.body.classList.contains("is-still")));
    });
  }
  await part(`${id} 静态图也过白名单`, async () => {
    const { page, asked } = await open(context, serve("dead-still", tamper(good, (d) => { d.canvas = 'throw 1;'; d.still.svg = `<svg viewBox="0 0 720 480">${outside.image}</svg>`; })), { wait: false });
    await page.waitForFunction(() => document.body.classList.contains("is-still"), null, { timeout: 10_000 });
    check(`${id} 存下的静态图也过白名单`, (await page.locator(".over svg").count()) === 0 && asked.length === 0);
  });
  await context.close();
}

// ---- 跑 ----
rmSync(OUT, { recursive: true, force: true });
for (const dir of ["shots", "export"]) mkdirSync(join(OUT, dir), { recursive: true });
const began = Date.now();
const kit = playwright();
const vite = await createVite({ root: ROOT, configFile: join(ROOT, "vite.config.ts"), logLevel: "error", server: { port: 1439, strictPort: false, host: "127.0.0.1", hmr: false } });
await vite.listen();
const mock = `http://127.0.0.1:${vite.httpServer.address().port}/?mock`;
const layouts = {};
const versions = {};
const skipped = [];

/** 起一家，照 App 的路导出 */
async function start(who) {
  // 没装的说清楚再跳过；装了却起不来的照实报错
  if (!existsSync(kit[who].executablePath())) {
    skipped.push(who);
    return add(`${who} 全部`, "skip", "这一版 Playwright 没有它，装法见 docs/testing.md");
  }
  const browser = await kit[who].launch();
  versions[who] = browser.version();
  browsers.push(browser);
  const files = await app(browser, who, mock, layouts);
  files.simpson = join(OUT, "export", `${who}-simpson.html`);
  writeFileSync(files.simpson, simpson(readFileSync(files.bayes, "utf8")));
  for (const [key, file] of Object.entries(files)) pages.set(`${who}-${key}.html`, readFileSync(file, "utf8"));
  live.push({ who, browser, files });
}
const browsers = [];
const live = [];
const both = (work) => Promise.all(live.map((one) => part(`${one.who} 全部`, () => work(one))));
try {
  await Promise.all((only ? [only] : ["chromium", "webkit"]).map((who) => part(`${who} 全部`, () => start(who))));
  // 量时长的等两家都导出完、别的还没开始时跑，不被抢
  await both(({ browser, who }) => motion(browser, who));
  // 互不相干的几段并着跑，各开各的窗口
  await both(({ browser, who, files }) => Promise.all([screens(browser, who), touch(browser, who), hands(browser, who), odd(browser, who), exported(browser, who, files), tale(browser, who, files)]));
} finally {
  await Promise.all(browsers.map((b) => b.close()));
  await vite.close();
  http.closeAllConnections();
  http.close();
}
const leaked = strays.filter((s) => s !== "/");
check("全程没有请求打到服务上别的地址", leaked.length === 0, leaked.join("、"));

// 两家一起跑，记的先后每次不同：照名字排
results.sort((a, b) => a.id.localeCompare(b.id, "zh"));

// ---- 和基线比 ----
const known = existsSync(BASELINE) ? JSON.parse(readFileSync(BASELINE, "utf8")) : { failing: {}, layouts: {} };
if (!update) {
  for (const [key, now] of Object.entries(layouts)) {
    const was = known.layouts[key];
    if (!was) add(`${key} App 桌面版面`, "note", "基线里没有");
    else {
      const moved = [...new Set([...Object.keys(was), ...Object.keys(now)])].filter((n) => !was[n] || !now[n] || was[n].some((v, i) => Math.abs(v - now[n][i]) > 1));
      check(`${key} App 桌面版面和基线一样`, moved.length === 0, moved.map((n) => `${n} ${was[n]} → ${now[n]}`).join("；"));
    }
  }
}
const of = (status) => results.filter((r) => r.status === status);
const failing = of("fail");
const fresh = failing.filter((r) => !(r.id in known.failing));
const healed = of("ok").filter((r) => r.id in known.failing);
const seen = new Set(results.map((r) => r.id));
/** 基线里有、这次根本没量到的：多半是改了名字或那一段没跑到 */
const lost = Object.keys(known.failing).filter((id) => !seen.has(id) && !(only && !id.startsWith(only)) && !skipped.some((who) => id.startsWith(who)));
const bad = update ? of("broken") : [...fresh, ...of("broken")];

if (update) {
  if (bad.length || skipped.length) console.error("有没跑成的，基线没动");
  else writeFileSync(BASELINE, `${JSON.stringify({ failing: Object.fromEntries(failing.map((r) => [r.id, r.detail])), layouts: Object.fromEntries(Object.entries(layouts).sort()) }, null, 2)}\n`);
}

const lines = (list) => list.map((r) => `- ${r.id}${r.detail ? `：${r.detail}` : ""}`).join("\n") || "- 没有";
const summary = `过 ${of("ok").length}，不过 ${failing.length}（基线外 ${update ? 0 : fresh.length}），没跑成 ${of("broken").length}，没测 ${of("skip").length}；${shots.length} 张截图，${Math.round((Date.now() - began) / 1000)} 秒`;
writeFileSync(join(OUT, "result.json"), JSON.stringify({ versions, results, layouts, shots }, null, 2));
writeFileSync(join(OUT, "result.md"), `# 小实验回归

${Object.entries(versions).map(([who, v]) => `${who} ${v}`).join("，")}。${summary}。

## 基线外的不过

${update ? "- 这次在重写基线" : lines(fresh)}

## 没跑成

${lines(of("broken"))}

## 基线里的不过

${lines(failing.filter((r) => update || r.id in known.failing))}

## 基线里、现在过了的（用 --update 拿掉）

${lines(healed)}

## 基线里、这次没量到的

${lines(lost.map((id) => ({ id })))}

## 只记数

${lines(of("note"))}

## 没测

${lines(of("skip"))}

## 过了的

${lines(of("ok"))}
`);
writeFileSync(join(OUT, "index.html"), `<!doctype html><meta charset="utf-8"><title>小实验回归</title><style>body{font:14px sans-serif;margin:16px;display:flex;flex-wrap:wrap;gap:16px}figure{margin:0}img{height:360px;border:1px solid #ccc;display:block}</style>${shots.sort().map((s) => `<figure><a href="shots/${s}.png"><img loading="lazy" src="shots/${s}.png"></a><figcaption>${s}</figcaption></figure>`).join("")}`);

console.log(`${summary}\n结果：local/lab-e2e/result.md`);
for (const r of bad) console.log(`${r.status === "broken" ? "没跑成" : "不过"}  ${r.id}：${r.detail}`);
if (healed.length && !update) console.log(`基线里 ${healed.length} 项现在过了，用 --update 拿掉`);
if (lost.length && !update) console.log(`基线里 ${lost.length} 项这次没量到：${lost.join("；")}`);
process.exit(bad.length || (update && skipped.length) ? 1 : 0);
