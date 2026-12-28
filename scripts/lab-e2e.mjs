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
const RUNAWAY = "Runaway";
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
    letter: texts.length ? Math.min(...texts.map((t) => t.px)) : null,
    out: texts.filter((t) => t.out).map((t) => t.text),
    frame: { top: frame.top + scrollY, bottom: frame.bottom + scrollY, width: frame.width, height: frame.height },
    overflow: document.documentElement.scrollWidth - innerWidth,
  };
};

/** 命中区：从中心往四边一像素一像素探，点下去还落在它身上的都算（伪元素撑大的、盖住的都量得准） */
const measureTargets = (selector) => {
  // 里面还有能点的，点到那个不算它的
  const mine = (el, x, y) => {
    const at = document.elementFromPoint(x, y);
    return !!at && (el.contains(at) || (el.closest("label")?.contains(at) ?? false));
  };
  return [...document.querySelectorAll(selector)].filter((el) => el.getClientRects().length).map((el) => {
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

/** 开一份，等画出来（或放上静态图）。交回页面、听到的请求和报错 */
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
  if (wait) await page.waitForSelector(".over svg", { timeout: 15_000 });
  return { page, asked, errors };
}

const contextOf = (browser, screen, more = {}) =>
  browser.newContext({ viewport: { width: screen.width, height: screen.height }, deviceScaleFactor: 2, isMobile: !!screen.phone, hasTouch: !!screen.phone, ...more });

async function shoot(page, name, options = {}) {
  await page.waitForTimeout(250);
  await page.screenshot({ path: join(OUT, "shots", `${name}.png`), ...options });
  shots.push(name);
}

const counted = (page) => page.locator(".count").first().textContent();
/** 分步型翻到第几步（从 0 起） */
async function toStep(page, step) {
  while (Number((await counted(page)).split("/")[0]) - 1 < step) {
    const before = await counted(page);
    await page.getByRole("button", { name: "下一步" }).click();
    await page.waitForFunction((was) => document.querySelector(".count").textContent !== was, before);
  }
  await page.waitForTimeout(120);
}
/** 推演型跑完一段 */
async function runRounds(page) {
  await page.getByRole("button", { name: "运行" }).click();
  await page.waitForFunction(() => document.querySelector(".count").textContent.startsWith("30 /") && document.querySelector(".tool--main").title === "运行", null, { timeout: 20_000 });
}

// ---- 一、App 里（?mock）：桌面版面，照 App 的路导出 ----
async function app(browser, who, mock, layouts) {
  const files = {};
  for (const theme of ["light", "dark"]) {
    const context = await browser.newContext({ viewport: { width: 1280, height: 800 }, colorScheme: theme, acceptDownloads: true });
    const page = await context.newPage();
    await page.goto(mock);
    await page.getByRole("button", { name: "实验", exact: true }).click();
    for (const [key, name] of [...Object.entries(SAMPLES), ...(theme === "light" ? [["runaway", RUNAWAY]] : [])]) {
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

// ---- 二、各种屏：截图、量数 ----
async function screens(browser, who) {
  // 亮的要量数、暗的只截图，两条线并着走
  await Promise.all(["light", "dark"].map(async (theme) => {
    for (const [size, screen] of Object.entries(SCREENS)) {
      const context = await contextOf(browser, screen, { colorScheme: theme });
      await Promise.all(Object.keys(SAMPLES).map((key) => part(`${who} ${size} ${theme} ${key}`, async () => {
        const { page } = await open(context, `${base}/${who}-${key}.html`);
        const at = `${who} ${size} ${key}`;
        if (key === "prisoner") await runRounds(page);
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
        await shoot(page, name, { fullPage: size.startsWith("390x") });
        if (theme === "dark") {
          check(`${at} 跟着系统变暗`, (await page.evaluate(() => document.documentElement.dataset.theme)) === "dark");
          return;
        }
        const { frame, overflow } = seen[0];
        const letter = Math.min(...seen.map((s) => s.letter));
        const out = [...new Set(seen.flatMap((s) => s.out))];
        if (size.startsWith("390x")) check(`${at} 图里的字不小于 ${LETTER}px`, letter >= LETTER, `最小 ${letter.toFixed(1)}px`);
        else add(`${at} 图里最小的字`, "note", `${letter.toFixed(1)}px`);
        check(`${at} 字不出屏`, out.length === 0, out.join("、"));
        check(`${at} 不横着滚`, overflow <= 0, `多出 ${overflow}px`);
        if (screen.wide) check(`${at} 图不出屏`, frame.top >= 0 && frame.bottom <= screen.height, `图高 ${Math.round(frame.height)}，底边在 ${Math.round(frame.bottom)}，屏高 ${screen.height}`);
        if (!screen.phone) return;
        const shown = await page.evaluate(measureShown);
        const worst = shown.reduce((a, b) => (b.shown < a.shown ? b : a));
        check(`${at} 调滑块时看得见图`, worst.shown >= SHOWN, shown.map((s) => `${s.name} ${Math.round(s.shown * 100)}%`).join("、"));
        for (const [kind, selector] of Object.entries({ 图标钮: ".tool", 提示: ".hint", 预设: ".preset", 滑块: "input[type=range]", 下拉: "select", 拖柄: "[data-drag]" })) {
          const all = await page.evaluate(measureTargets, selector);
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
    check(`${id} 横着拖的柄让出竖向滚动`, r.scrolled >= 40 && still(r), r.said);
  });
  // 滑块：滚到中间再划
  const slide = async (dx, dy) => {
    const { page } = await open(context, `${base}/${who}-simpson.html`);
    const at = await page.evaluate(() => {
      const el = document.querySelector("input[type=range]");
      el.scrollIntoView({ block: "center", behavior: "instant" });
      const box = el.getBoundingClientRect();
      const thumb = box.left + 7 + ((el.value - el.min) / (el.max - el.min)) * (box.width - 14);
      return { x: thumb, y: box.top + box.height / 2, wide: box.width, scroll: scrollY, room: document.documentElement.scrollHeight - innerHeight - scrollY };
    });
    const before = await page.evaluate(readParams);
    // 页面能滚的方向：下面有就往上划，没有就往下划
    const up = at.room >= 40 ? -1 : 1;
    await swipe(page, at, { x: at.x + dx * at.wide, y: at.y + dy * up });
    const after = await page.evaluate(readParams);
    const scrolled = Math.round(Math.abs((await page.evaluate(() => scrollY)) - at.scroll));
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
      for (let i = 0; i < want.length + 6; i++) {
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
        // 拖柄能聚焦、方向键挪一档（现在没有）
        const reach = await page.evaluate(() => {
          const el = document.querySelector("[data-drag]").closest("[tabindex]") ?? document.querySelector(".over [tabindex='0']");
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
        await page.keyboard.press("Space");
        await page.waitForFunction(() => document.querySelector(".count").textContent.startsWith("30 /"), null, { timeout: 20_000 }).catch(() => {});
        check(`${id} 空格跑一段`, (await counted(page)).startsWith("30 /"), await counted(page));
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

// ---- 五、导出件：两种开法、断网、坏输入、停不下来、起不来 ----
async function exported(browser, who, files) {
  const phone = await contextOf(browser, SCREENS["390x844"]);
  const id = `${who} 导出件`;
  await Promise.all(Object.keys(SAMPLES).flatMap((key) => ["HTTP", "file"].map((way) => part(`${id} ${key} ${way}`, async () => {
    const { page, asked, errors } = await open(phone, way === "HTTP" ? `${base}/${who}-${key}.html` : pathToFileURL(files[key]).href);
    const slider = page.locator("input[type=range]").first();
    const was = await page.locator(".over").innerHTML();
    // 推演型没开始时调参数画面不变，先走一轮
    if (key === "prisoner") await page.getByRole("button", { name: "走一轮" }).click();
    else if (key === "bayes") await toStep(page, 1);
    else await slider.fill("0.9");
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
    const drawn = () => page.locator(".over text").textContent();
    await slider.fill("7");
    await page.waitForFunction(() => document.querySelector(".fault").textContent.includes("已停"), null, { timeout: 15_000 });
    const gap = Math.round(await page.evaluate(() => window.gap));
    check(`${id} 死循环停得下来、页面不卡`, gap < 500 && (await drawn()) === "3", `主线程最长 ${gap}ms，画面留在 ${await drawn()}`);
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

async function engine(who) {
  // 没装的说清楚再跳过；装了却起不来的照实报错
  if (!existsSync(kit[who].executablePath())) {
    skipped.push(who);
    return add(`${who} 全部`, "skip", "这一版 Playwright 没有它，装法见 docs/testing.md");
  }
  const browser = await kit[who].launch();
  versions[who] = browser.version();
  try {
    const files = await app(browser, who, mock, layouts);
    for (const [key, file] of Object.entries(files)) pages.set(`${who}-${key}.html`, readFileSync(file, "utf8"));
    // 互不相干的几段并着跑，各开各的窗口
    await Promise.all([screens(browser, who), touch(browser, who).then(() => hands(browser, who)), exported(browser, who, files)]);
  } finally {
    await browser.close();
  }
}
try {
  await Promise.all((only ? [only] : ["chromium", "webkit"]).map((who) => part(`${who} 全部`, () => engine(who))));
} finally {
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
  else writeFileSync(BASELINE, `${JSON.stringify({ failing: Object.fromEntries(failing.map((r) => [r.id, r.detail])), layouts }, null, 2)}\n`);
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
