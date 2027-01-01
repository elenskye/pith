// 1973 年秋，伯克利报名最多的六个系：[男生报名, 男生录取, 女生报名, 女生录取]。学校没公布系名，只有 A 到 F。
const SIX = [
  [825, 512, 108, 89],
  [560, 353, 25, 17],
  [325, 120, 593, 202],
  [417, 138, 375, 131],
  [191, 53, 393, 94],
  [373, 22, 341, 24],
];
/** 前两个系好进，后四个难进（教科书的分法） */
const EASY = 2;

function compute(params) {
  const sum = (rows, k) => rows.reduce((n, row) => n + row[k], 0);
  const sides = [SIX.slice(0, EASY), SIX.slice(EASY)];
  const people = (k) => {
    const asked = sum(SIX, k);
    return { asked, admitted: sum(SIX, k + 1), rate: sum(SIX, k + 1) / asked, easyShare: sum(sides[0], k) / asked, easyRate: sum(sides[0], k + 1) / sum(sides[0], k), hardRate: sum(sides[1], k + 1) / sum(sides[1], k) };
  };
  // 100 个人里：几个报好进的，合起来录几个。好进的录几个由合起来的减去难进的得出，加得拢，挪人时也不会倒着变
  const hundred = (share, { easyRate, hardRate }) => {
    const exact = 100 * (share * easyRate + (1 - share) * hardRate);
    const easy = Math.round(100 * share);
    const all = Math.round(exact);
    const hardIn = Math.round(100 * (1 - share) * hardRate);
    return { easy, hard: 100 - easy, all, easyIn: all - hardIn, hardIn, exact };
  };
  const real = { men: people(0), women: people(2) };
  // 两堆各自男女合起来，每个人录取的可能
  const piles = sides.map((rows) => (sum(rows, 1) + sum(rows, 3)) / (sum(rows, 0) + sum(rows, 2)));
  const depts = SIX.map(([m, mIn, w, wIn], i) => ({ name: "ABCDEF"[i], men: mIn / m, women: wIn / w }));
  return {
    real,
    depts,
    piles,
    menAhead: depts.filter((d) => d.men > d.women).length,
    guess: params.guess === "none" ? null : Number(params.guess),
    men: hundred(real.men.easyShare, real.men),
    women: hundred(params.easy / 100, real.women),
    share: params.easy,
  };
}

// 画面里的字
const SAY = {
  men: "100 个男生",
  women: "100 个女生",
  admitted: (n) => `录取 ${n} 个`,
  easy: (n) => `报好进的系 ${n} 个`,
  hard: (n) => `报难进的系 ${n} 个`,
  easyIn: (n, k) => `好进的 ${n} 个，录取 ${k} 个`,
  hardIn: (n, k) => `难进的 ${n} 个，录取 ${k} 个`,
  axis: "每 100 人录取几个",
  man: "男生",
  woman: "女生",
  ahead: "男生更好进",
  guessed: "你猜",
  truth: "其实",
  many: (n) => `${n} 个系`,
  easySide: "好进",
  hardSide: "难进",
  pile: (rate) => `男女合起来 ${Math.round(rate * 100)} 个`,
  less: (n) => `比男生少 ${n} 个`,
  tie: "和男生打平",
  more: (n) => `比男生多 ${n} 个`,
};
const MEN = "var(--lab-2)";
const WOMEN = "var(--lab-1)";
const INK = "var(--lab-text)";
const MUTED = "var(--lab-muted)";
const PAPER = "var(--lab-bg)";

const text = (x, y, said, { fill = INK, anchor = "start", size = 26, weight = 400, late = false } = {}) =>
  `<text x="${x}" y="${y}" font-size="${size}" font-weight="${weight}"${late ? ' class="lab-late"' : ""} text-anchor="${anchor}" fill="${fill}">${said}</text>`;
const rect = (x, y, w, h, more) => `<rect x="${x.toFixed(1)}" y="${y.toFixed(1)}" width="${w.toFixed(1)}" height="${h.toFixed(1)}" ${more}/>`;
/** 这一拍的话放在哪 */
const say = `<rect class="lab-say" x="42" y="0" width="640" height="110" fill="none"/>`;

// ---- 100 个人：一竖排 4 个，左边是报好进的 ----
const LEFT = 42;
const PITCH = 24;
const ROWS = 4;
const GAP = 36;
/** `split`：分成两堆；`lit`：录取的实心，没录取的浅；还没说到录取时是空心的 */
function crowd(who, color, y, { easy, easyIn, hardIn, all }, { split, lit }) {
  let dots = "";
  for (let i = 0; i < 100; i++) {
    const right = split && i >= easy;
    // 没分开时匀着铺满
    const x = Number((LEFT + 12 + Math.floor(i / ROWS) * (split ? PITCH : PITCH + GAP / 24) + (right ? GAP : 0)).toFixed(1));
    // 还没分开时从左往右亮；分开了，难进的那堆从右往左亮：挪过去的人就是从没录取变成录取
    const on = lit && (split ? (right ? i >= 100 - hardIn : i < easyIn) : i < all);
    dots += `<circle id="${who}${i}" cx="${x}" cy="${y + 12 + (i % ROWS) * PITCH}" r="9" fill="${color}" fill-opacity="${on ? 1 : lit ? 0.2 : 0}"${lit ? "" : ` stroke="${color}" stroke-width="2"`}/>`;
  }
  return dots;
}

function strip(who, color, y, side, { split, lit, note = "" }) {
  const women = who === "w";
  return `<g data-mark="${women ? "women" : "men"}">` +
    text(LEFT, y + 26, women ? SAY.women : SAY.men, { fill: color, weight: 700 }) +
    (lit ? text(678, y + 27, SAY.admitted(side.all), { fill: color, weight: 700, size: 32, anchor: "end", late: split === "new" }) : "") +
    (note ? text(372, y + 26, note, { anchor: "middle", size: 24, weight: note === SAY.tie ? 700 : 400, late: split === "new" }) : "") +
    crowd(who, color, y + 40, side, { split: !!split, lit }) +
    (split ? text(LEFT, y + 164, lit ? SAY.easyIn(side.easy, side.easyIn) : SAY.easy(side.easy), { size: 24 }) + text(678, y + 164, lit ? SAY.hardIn(side.hard, side.hardIn) : SAY.hard(side.hard), { size: 24, anchor: "end" }) : "") +
    "</g>";
}

// ---- 先猜 ----
function options(guess) {
  let out = "";
  for (let n = 0; n <= 6; n++) {
    const on = guess === n;
    const x = 360 + (n - 3) * 92;
    out += `<g data-set="guess=${n}"><circle cx="${x}" cy="440" r="32" fill="${on ? INK : PAPER}" stroke="${INK}" stroke-width="2.5"/>${text(x, 451, String(n), { fill: on ? PAPER : INK, anchor: "middle", size: 32, weight: 700 })}</g>`;
  }
  return out;
}

/** 六个小方块涂掉几个 */
function tally(x, name, n, color) {
  let out = text(x, 466, name, { fill: color, weight: 700 });
  for (let i = 0; i < 6; i++) out += rect(x + 64 + i * 26, 446, 20, 20, `rx="4" fill="${color}" fill-opacity="${i < n ? 1 : 0.18}"`);
  return out + text(x + 228, 466, SAY.many(n), { fill: color, weight: 700 });
}

// ---- 六个系 ----
const BASE = 396;
const TALL = 210;
const WIDE = 104;
const column = (i) => 54 + i * WIDE + (i >= EASY ? 12 : 0);
function departments(state, { ahead, sides }) {
  let out = text(678, 132, SAY.axis, { fill: MUTED, size: 24, anchor: "end" }) +
    rect(370, 114, 18, 18, `rx="3" fill="${WOMEN}"`) + text(394, 132, SAY.woman, { fill: WOMEN, size: 24 }) +
    rect(288, 114, 18, 18, `rx="3" fill="${MEN}"`) + text(312, 132, SAY.man, { fill: MEN, size: 24 });
  if (sides) out += [[0, EASY], [EASY, 6]].map(([a, b], i) => rect(column(a) - 6, 142, column(b - 1) + WIDE - column(a), 334, `rx="14" fill="${MUTED}" fill-opacity="${i ? 0.2 : 0.08}"`)).join("") +
    text(column(0) + 98, 170, SAY.pile(state.piles[0]), { anchor: "middle", size: 24 }) + text(column(2) + 202, 170, SAY.pile(state.piles[1]), { anchor: "middle", size: 24 });
  out += `<line x1="48" y1="${BASE}" x2="690" y2="${BASE}" stroke="var(--lab-axis)" stroke-width="2"/>`;
  state.depts.forEach((d, i) => {
    const x = column(i);
    const bar = (at, rate, color) => rect(at, BASE - rate * TALL, 36, rate * TALL, `rx="4" fill="${color}"`) + text(at + 18, Math.round(BASE - rate * TALL - 8), String(Math.round(rate * 100)), { fill: color, anchor: "middle", size: 28, weight: 700 });
    const higher = d.men > d.women;
    if (ahead && higher) out += rect(x - 1, 214, WIDE - 12, 216, `rx="12" fill="none" stroke="${MEN}" stroke-width="3" class="lab-late"`) + text(x + 45, 204, SAY.ahead, { fill: MEN, anchor: "middle", weight: 700, late: true });
    out += bar(x + 7, d.men, MEN) + bar(x + 47, d.women, WOMEN) + text(x + 45, 422, d.name, { fill: MUTED, anchor: "middle", size: 24 });
  });
  return out;
}

function draw(state, view) {
  const { men, women, guess, share } = state;
  const at = view.step;
  let body = "";
  if (at === 0) body = strip("m", MEN, 112, men, { lit: true }) + strip("w", WOMEN, 256, women, { lit: true }) + options(guess);
  else if (at === 1) body = departments(state, { ahead: true }) + (guess === null ? tally(200, SAY.truth, state.menAhead, INK) : tally(48, SAY.guessed, guess, MUTED) + tally(372, SAY.truth, state.menAhead, INK));
  else if (at === 2) body = departments(state, { sides: true }) + text(column(0) + 98, 464, SAY.easySide, { anchor: "middle", size: 32, weight: 700 }) + text(column(2) + 202, 464, SAY.hardSide, { anchor: "middle", size: 32, weight: 700 });
  else {
    const lit = at >= 5;
    const gap = women.all - men.all;
    const note = at < 5 ? "" : gap < 0 ? SAY.less(-gap) : gap ? SAY.more(gap) : SAY.tie;
    body = strip("m", MEN, 112, men, { split: at === 5 ? "new" : "on", lit }) + strip("w", WOMEN, 296, women, { split: at < 4 ? "" : at === 5 ? "new" : "on", lit, note });
    if (at === 7) {
      const x = LEFT + GAP / 2 + share * 6;
      body += `<line x1="${x}" y1="330" x2="${x}" y2="438" stroke="${INK}" stroke-width="3" stroke-linecap="round"/><circle cx="${x}" cy="384" r="12" fill="${PAPER}" stroke="${INK}" stroke-width="5" data-drag="easy x ${LEFT + GAP / 2} ${LEFT + GAP / 2 + 600}"/>`;
    }
  }
  return `<svg viewBox="0 0 ${view.width} ${view.height}">${say}${body}</svg>`;
}
