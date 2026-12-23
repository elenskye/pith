// 两个系：容易进的和难进的。甲在每个系的录取率都比乙高 edge，合计却可能更低。
const EASY = 0.6;
const HARD = 0.2;

function compute(params) {
  const depts = [EASY, HARD].map((base) => ({ a: base + params.edge, b: base }));
  const mix = (share, key) => share * depts[0][key] + (1 - share) * depts[1][key];
  const total = { a: mix(params.aEasy, "a"), b: mix(params.bEasy, "b") };
  // 打平不算反：留一点浮点尾数
  return { depts, total, shares: { a: params.aEasy, b: params.bEasy }, reversed: total.a < total.b - 1e-9 };
}

function draw(state, view) {
  const base = 330;
  const tall = 260;
  const pct = (n) => `${Math.round(n * 100)}%`;
  const bar = (x, rate, color, mark) => {
    const h = rate * tall;
    return (
      `<g data-mark="${mark}"><rect x="${x}" y="${base - h}" width="54" height="${h}" rx="3" fill="${color}"/>` +
      `<text x="${x + 27}" y="${base - h - 8}" text-anchor="middle" font-size="15" fill="var(--lab-text)">${pct(rate)}</text></g>`
    );
  };
  const pair = (x, label, rates, mark) =>
    bar(x, rates.a, "var(--lab-1)", mark) +
    bar(x + 62, rates.b, "var(--lab-2)", mark) +
    `<text x="${x + 58}" y="${base + 26}" text-anchor="middle" font-size="16" fill="var(--lab-muted)">${label}</text>`;
  // 下面两条：各有多少人报容易的系，能拖
  const track = (y, id, share, color) =>
    `<line x1="120" y1="${y}" x2="640" y2="${y}" stroke="var(--lab-grid)" stroke-width="6" stroke-linecap="round"/>` +
    `<line x1="120" y1="${y}" x2="${120 + share * 520}" y2="${y}" stroke="${color}" stroke-width="6" stroke-linecap="round"/>` +
    `<circle cx="${120 + share * 520}" cy="${y}" r="10" fill="${color}" data-drag="${id} x 120 640"/>`;
  return (
    `<svg viewBox="0 0 ${view.width} ${view.height}">` +
    `<line x1="60" y1="${base}" x2="660" y2="${base}" stroke="var(--lab-axis)"/>` +
    pair(90, "容易的系", state.depts[0], "dept") +
    pair(290, "难的系", state.depts[1], "dept") +
    pair(500, "合计", state.total, "total") +
    (state.reversed ? `<rect x="486" y="40" width="146" height="${base - 40}" rx="8" fill="none" stroke="var(--lab-accent)" stroke-dasharray="5 5"/>` : "") +
    track(400, "aEasy", state.shares.a, "var(--lab-1)") +
    track(440, "bEasy", state.shares.b, "var(--lab-2)") +
    `<text x="100" y="405" text-anchor="end" font-size="15" fill="var(--lab-text)">甲</text>` +
    `<text x="100" y="445" text-anchor="end" font-size="15" fill="var(--lab-text)">乙</text>` +
    "</svg>"
  );
}
