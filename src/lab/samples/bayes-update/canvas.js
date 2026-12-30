// 每一步多看到一次阳性，拿上一步的后验当这一步的先验。
function compute(params, step) {
  const chain = [{ before: params.prior, after: params.prior }];
  // 最后一步只换先验，证据和上一步一样多
  const seen = Math.min(step, 2);
  let possible = true;
  for (let i = 1; i <= seen && possible; i++) {
    const before = chain[i - 1].after;
    const hit = before * params.hit;
    const miss = (1 - before) * params.alarm;
    // 两边都不会出阳性：看到阳性这件事不可能，后验没有定义
    possible = hit + miss > 0;
    if (possible) chain.push({ before, after: hit / (hit + miss) });
  }
  return { prior: params.prior, chain, possible, posterior: possible ? chain[seen].after : null, evidence: { hit: params.hit, alarm: params.alarm } };
}

// 画面里的字
const SAY = {
  sick: "得了流感",
  well: "没得",
  tall: "查出阳性",
  crowd: ["来看病的人，一格是 100 人里的 1 个", "第一次阳性的人，一格是 100 人里的 1 个"],
  any: "随便挑一个，得了流感的可能",
  positive: ["查出阳性，得了流感的可能", "两次都阳性，得了流感的可能"],
  none: "没有人查出阳性",
  trail: ["一开始", "一次阳性", "两次"],
  cell: "格",
};
const SICK = "var(--lab-1)";
const WELL = "var(--lab-2)";
const MUTED = "var(--lab-muted)";
const PAPER = "var(--lab-bg)";
// 上面一整块是所有人，十格乘十格：横着分得没得，竖着看多少人查出阳性。下面一条只留查出阳性的，左右和上面对齐
const LEFT = 104;
const WIDE = 560;
const RIGHT = LEFT + WIDE;
const TOP = 56;
const TALL = 230;
const BASE = TOP + TALL;
const BAR = 388;
const THICK = 40;

/** 百分数：靠近两头的留一位小数，没到头的不写成 0、100 */
function pct(n) {
  const p = n * 100;
  if (p > 0 && p < 0.1) return "不到 0.1%";
  const said = p < 10 || p > 99 ? p.toFixed(1).replace(/\.0$/, "") : p.toFixed(0);
  return `${said === "100" && n < 1 ? "99.9" : said}%`;
}
const count = (n) => `${n.toFixed(1).replace(/\.0$/, "")} ${SAY.cell}`;
const rect = (x, y, w, h, fill, opacity = 1) => `<rect x="${x.toFixed(2)}" y="${y.toFixed(2)}" width="${Math.max(0, w).toFixed(2)}" height="${Math.max(0, h).toFixed(2)}" fill="${fill}" fill-opacity="${opacity}"/>`;
const text = (x, y, said, { fill = MUTED, anchor = "start", size = 24, weight = 400 } = {}) =>
  `<text x="${x.toFixed(1)}" y="${y}" font-size="${size}" font-weight="${weight}" text-anchor="${anchor}" fill="${fill}">${said}</text>`;
const line = (x1, y1, x2, y2, width) => `<line x1="${x1.toFixed(2)}" y1="${y1}" x2="${x2.toFixed(2)}" y2="${y2}" stroke="${PAPER}" stroke-width="${width}"/>`;
const knob = (x, y, color, drag) => `<circle cx="${x.toFixed(2)}" cy="${y.toFixed(2)}" r="11" fill="${PAPER}" stroke="${color}" stroke-width="5" data-drag="${drag}"/>`;

function draw(state, view) {
  const { chain, possible, evidence } = state;
  const now = chain[chain.length - 1];
  const tested = !possible || chain.length > 1;
  const again = chain.length > 2;
  const before = now.before;
  const split = LEFT + WIDE * before;
  const [hitY, alarmY] = [evidence.hit, evidence.alarm].map((rate) => BASE - TALL * rate);

  // ---- 所有人 ----
  let people = rect(LEFT, TOP, split - LEFT, TALL, SICK, 0.22) + rect(split, TOP, RIGHT - split, TALL, WELL, 0.16);
  let caught = "";
  let axis = "";
  if (tested) {
    caught =
      rect(LEFT, hitY, split - LEFT, BASE - hitY, SICK) +
      rect(split, alarmY, RIGHT - split, BASE - alarmY, WELL);
    axis =
      text(LEFT - 18, TOP + 18, "100%", { anchor: "end" }) +
      text(LEFT - 18, BASE, "0", { anchor: "end" }) +
      // 竖着写的轴名
      [...SAY.tall].map((c, i) => text(LEFT - 34, TOP + 74 + i * 28, c, { anchor: "middle" })).join("");
  }
  let grid = "";
  for (let i = 1; i < 10; i++) grid += line(LEFT + (WIDE * i) / 10, TOP, LEFT + (WIDE * i) / 10, BASE, 1.5) + line(LEFT, TOP + (TALL * i) / 10, RIGHT, TOP + (TALL * i) / 10, 1.5);
  const names =
    text(LEFT, 38, `${SAY.sick} ${pct(before)}`, { fill: SICK, weight: 700 }) +
    text(RIGHT, 38, `${SAY.well} ${pct(1 - before)}`, { fill: WELL, weight: 700, anchor: "end" }) +
    text((LEFT + RIGHT) / 2, BASE + 38, SAY.crowd[again ? 1 : 0], { anchor: "middle" });

  // ---- 只看查出阳性的 ----
  const share = tested ? now.after : before;
  const cut = WIDE * share;
  let answer = text(LEFT, BAR - 16, tested ? SAY.positive[again ? 1 : 0] : SAY.any, { fill: "var(--lab-text)" });
  if (possible) {
    answer += rect(LEFT, BAR, cut, THICK, SICK) + rect(LEFT + cut, BAR, WIDE - cut, THICK, WELL, tested ? 1 : 0.16) + text(RIGHT, BAR - 14, pct(share), { fill: SICK, anchor: "end", size: 36, weight: 700 });
    if (tested) {
      const cells = [before * evidence.hit * 100, (1 - before) * evidence.alarm * 100];
      if (cut > 90) answer += text(LEFT + 12, BAR + 29, count(cells[0]), { fill: PAPER });
      if (WIDE - cut > 90) answer += text(RIGHT - 12, BAR + 29, count(cells[1]), { fill: PAPER, anchor: "end" });
      answer += text(LEFT, BAR + THICK + 34, chain.map((link, i) => `${SAY.trail[i]} ${pct(link.after)}`).join(" → "));
    }
  } else answer += rect(LEFT, BAR, WIDE, THICK, "var(--lab-grid)") + text((LEFT + RIGHT) / 2, BAR + 29, SAY.none, { anchor: "middle" });

  // ---- 能拖的 ----
  // 第二次起，上面分的是第一次阳性的人，不是一开始那群，拖不了
  let knobs = "";
  if (tested) knobs += knob((LEFT + split) / 2, hitY, SICK, `hit y ${BASE} ${TOP}`) + knob((split + RIGHT) / 2, alarmY, WELL, `alarm y ${BASE} ${TOP}`);
  if (!again) knobs += knob(split, BASE, "var(--lab-text)", `prior x ${LEFT + WIDE * 0.01} ${LEFT + WIDE * 0.99}`);

  return (
    `<svg viewBox="0 0 ${view.width} ${view.height}">` +
    `<g data-mark="prior">${people}</g><g data-mark="evidence">${caught}</g>` +
    `${grid}${line(split, TOP, split, BASE, 5)}${axis}${names}<g data-mark="posterior">${answer}</g>${knobs}</svg>`
  );
}
