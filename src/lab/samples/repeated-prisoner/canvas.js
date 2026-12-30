// 每天两家各选守价（C）或降价（D）；noise 是选好以后标错成相反的概率。
const PAY = { CC: [3, 3], CD: [0, 5], DC: [5, 0], DD: [1, 1] };

const choose = {
  coop: () => "C",
  defect: () => "D",
  tft: (other) => (other.length ? other[other.length - 1] : "C"),
  grim: (other) => (other.includes("D") ? "D" : "C"),
};

function init(params) {
  // plan 只给画面写两家的做法用，不进计算
  return { plan: { me: params.me, you: params.you }, moves: { me: "", you: "" }, score: { me: 0, you: 0 }, trail: [[0, 0]] };
}

function step(state, params, round) {
  const slip = (move) => (Math.random() < params.noise ? (move === "C" ? "D" : "C") : move);
  const me = slip(choose[params.me](state.moves.you));
  const you = slip(choose[params.you](state.moves.me));
  const [a, b] = PAY[me + you];
  const score = { me: state.score.me + a, you: state.score.you + b };
  return {
    moves: { me: state.moves.me + me, you: state.moves.you + you },
    score,
    trail: [...state.trail, [score.me, score.you]],
    round,
    plan: state.plan,
  };
}

// 画面里的字
const SAY = {
  who: { me: "我", you: "隔壁" },
  plan: { tft: "以牙还牙", grim: "记仇到底", coop: "从不降价", defect: "天天降价" },
  money: "一共赚了（元）",
  peace: "两家都不降价",
  price: { me: "我的价", you: "隔壁的价" },
  high: "原价",
  low: "降价",
  day: "天",
};
const COLOR = { me: "var(--lab-1)", you: "var(--lab-2)" };
const MUTED = "var(--lab-muted)";
const SIDES = ["me", "you"];
const NEXT = { tft: "grim", grim: "coop", coop: "defect", defect: "tft" };
/** 一分合多少元 */
const YUAN = 100;

// 上面是两家一共赚了多少，下面两排是每天标的价，横着共用一根日子的轴
const LEFT = 118;
const WIDE = 432;
const RIGHT = LEFT + WIDE;
const TOP = 106;
const BASE = 306;
const ROWS = { me: 368, you: 426 };
const HIGH = 34;
const LOW = 12;

/** 有一家赚得比「都不降价」还多时，竖轴的刻度（分），都是整数 */
const TICKS = { 30: [0, 50, 100, 150], 60: [0, 100, 200, 300], 120: [0, 200, 400, 600], 200: [0, 300, 600, 900] };

/** 横轴画到第几天：够用就不动，免得一天一缩 */
const span = (round) => [30, 60, 120, 200].find((n) => round <= n);

// 每天一根：高的是原价，矮的是降了价
function paint(ctx, state) {
  const cell = WIDE / span(state.trail.length - 1);
  const gap = Math.min(3, cell * 0.2);
  for (const who of SIDES) {
    ctx.fillStyle = COLOR[who];
    [...state.moves[who]].forEach((move, i) => {
      const tall = move === "C" ? HIGH : LOW;
      ctx.globalAlpha = move === "C" ? 1 : 0.55;
      ctx.fillRect(LEFT + i * cell + gap / 2, ROWS[who] - tall, cell - gap, tall);
    });
  }
}

function draw(state, view) {
  const today = state.trail.length - 1;
  const days = span(today);
  // 两家都不降价时每人每天 3 分；有人赚得比这多，才把竖轴放高
  const peace = 3 * days;
  const best = Math.max(state.score.me, state.score.you);
  const high = best > peace * 1.08;
  const most = high ? 5 * days : peace * 1.08;
  const x = (day) => LEFT + (day / days) * WIDE;
  const y = (score) => BASE - (score / most) * (BASE - TOP);
  const text = (at, down, said, { fill = MUTED, anchor = "start", size = 24, weight = 400, halo = false } = {}) =>
    `<text x="${at.toFixed(1)}" y="${down.toFixed(1)}" font-size="${size}" font-weight="${weight}" text-anchor="${anchor}" fill="${fill}"${halo ? ' stroke="var(--lab-bg)" stroke-width="6" stroke-linejoin="round" paint-order="stroke"' : ""}>${said}</text>`;
  const rule = (down, color, more = "") => `<line x1="${LEFT}" y1="${down.toFixed(1)}" x2="${RIGHT}" y2="${down.toFixed(1)}" stroke="${color}" ${more}/>`;

  // ---- 两家的做法，点一下换一种 ----
  const pills = SIDES.map((who, i) => {
    const at = 24 + i * 344;
    const plan = state.plan[who];
    return (
      `<g data-set="${who}=${NEXT[plan]}"><rect x="${at}" y="6" width="328" height="50" rx="25" fill="${COLOR[who]}" fill-opacity="0.14"/>` +
      text(at + 24, 40, `${SAY.who[who]}：${SAY.plan[plan]}`, { fill: COLOR[who], weight: 700, size: 26 }) +
      `<path d="M${at + 290} 21l10 10l-10 10" fill="none" stroke="${COLOR[who]}" stroke-width="3.5" stroke-linecap="round" stroke-linejoin="round"/></g>`
    );
  }).join("");

  // ---- 一共赚了多少 ----
  // 两个数写在线头边上，挨得近就上下让开，也不压到底下的轴
  const ends = SIDES.map((who) => y(state.score[who]));
  const up = ends[0] < ends[1] ? 0 : 1;
  const middle = (ends[0] + ends[1]) / 2;
  const lower = Math.min(BASE - 6, Math.max(ends[1 - up], middle + 14) + 9);
  const downs = [lower, lower];
  downs[up] = Math.min(lower - 28, ends[up] + 9);
  // 虚线的名字写在线上面；有一家冲到线上面去了，就写到线下面。压着线头的数时不写
  const spot = best > 3 * today + 4 ? [RIGHT, y(peace * 0.6) + 30] : [x(days * 0.6) - 16, y(peace * 0.6) - 8];
  const clear = spot[0] <= x(today) || spot[0] - 144 > x(today) + 170 || downs.every((down) => Math.abs(down - spot[1]) > 30);
  const note = clear ? text(spot[0], spot[1], SAY.peace, { anchor: "end", halo: true }) : "";
  const marks = high ? TICKS[days] : [0, 30, 60, 90].map((n) => (n * days) / 30);
  let money = text(LEFT, 88, SAY.money);
  for (const mark of marks) {
    money += rule(y(mark), mark ? "var(--lab-grid)" : "var(--lab-axis)", 'stroke-width="1.5"') + text(LEFT - 12, y(mark) + 8, String(mark * YUAN), { anchor: "end" });
  }
  money +=
    `<line x1="${LEFT}" y1="${BASE}" x2="${RIGHT}" y2="${y(peace).toFixed(1)}" stroke="${MUTED}" stroke-width="2" stroke-dasharray="2 7" stroke-linecap="round"/>` +
    note;
  const route = (k) => state.trail.map((p, i) => `${x(i).toFixed(1)},${y(p[k]).toFixed(1)}`).join(" ");
  const lines = SIDES.map((who, k) => {
    return (
      `<g data-mark="${who}"><polyline points="${route(k)}" fill="none" stroke="${COLOR[who]}" stroke-width="4" stroke-linejoin="round"${k ? ' stroke-dasharray="9 6"' : ""}/>` +
      `<circle cx="${x(today).toFixed(1)}" cy="${ends[k].toFixed(1)}" r="6" fill="${COLOR[who]}"/>` +
      text(x(today) + 14, downs[k], `${SAY.who[who]} ${state.score[who] * YUAN}`, { fill: COLOR[who], weight: 700, size: 28, halo: true }) +
      "</g>"
    );
  }).join("");

  // ---- 每天标的价 ----
  let prices = "";
  for (const who of SIDES) prices += text(LEFT - 12, ROWS[who] - 6, SAY.price[who], { anchor: "end", fill: COLOR[who] }) + rule(ROWS[who], "var(--lab-axis)", 'stroke-width="1.5"');
  const key = (down, tall, opacity, said) => `<rect x="${RIGHT + 26}" y="${down - tall}" width="14" height="${tall}" fill="${MUTED}" fill-opacity="${opacity}"/>` + text(RIGHT + 52, down - 2, said);
  prices += key(ROWS.me, HIGH, 1, SAY.high) + key(ROWS.you, LOW, 0.55, SAY.low);
  for (const part of days === 200 ? [0, 0.5, 1] : [0, 1 / 3, 2 / 3, 1]) {
    const day = Math.round(days * part);
    prices += text(x(day), 460, part === 1 ? `${day} ${SAY.day}` : String(day), { anchor: "middle" });
  }

  return `<svg viewBox="0 0 ${view.width} ${view.height}">${pills}${money}${lines}${prices}</svg>`;
}
