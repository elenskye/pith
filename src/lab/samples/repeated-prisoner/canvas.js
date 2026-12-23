// 每轮两边各选合作（C）或背叛（D）；noise 是选好以后手滑成相反的概率。
const PAY = { CC: [3, 3], CD: [0, 5], DC: [5, 0], DD: [1, 1] };

const choose = {
  coop: () => "C",
  defect: () => "D",
  tft: (other) => (other.length ? other[other.length - 1] : "C"),
  grim: (other) => (other.includes("D") ? "D" : "C"),
};

function init() {
  return { moves: { me: "", you: "" }, score: { me: 0, you: 0 }, trail: [[0, 0]] };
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
  };
}

const LEFT = 70;
const WIDE = 610;

// 下面两排格子：每轮合作还是背叛
function paint(ctx, state) {
  const n = Math.max(state.moves.me.length, 30);
  const cell = WIDE / n;
  ["me", "you"].forEach((who, row) => {
    for (let i = 0; i < state.moves[who].length; i++) {
      ctx.fillStyle = state.moves[who][i] === "C" ? "var(--lab-1)" : "var(--lab-accent)";
      ctx.fillRect(LEFT + i * cell, 390 + row * 34, Math.max(cell - 1, 0.5), 26);
    }
  });
}

function draw(state, view) {
  const rounds = Math.max(state.trail.length - 1, 30);
  const top = Math.max(state.score.me, state.score.you, 30);
  const x = (i) => LEFT + (i / rounds) * WIDE;
  const y = (v) => 350 - (v / top) * 300;
  const line = (k) => state.trail.map((p, i) => `${x(i).toFixed(1)},${y(p[k]).toFixed(1)}`).join(" ");
  const label = (yy, text) => `<text x="58" y="${yy}" text-anchor="end" font-size="15" fill="var(--lab-text)">${text}</text>`;
  return (
    `<svg viewBox="0 0 ${view.width} ${view.height}">` +
    `<line x1="${LEFT}" y1="350" x2="${LEFT + WIDE}" y2="350" stroke="var(--lab-axis)"/>` +
    `<polyline data-mark="me" points="${line(0)}" fill="none" stroke="var(--lab-1)" stroke-width="3"/>` +
    `<polyline data-mark="you" points="${line(1)}" fill="none" stroke="var(--lab-2)" stroke-width="3" stroke-dasharray="7 4"/>` +
    `<text x="${LEFT}" y="34" font-size="16" fill="var(--lab-1)">我 ${state.score.me}</text>` +
    `<text x="${LEFT + 110}" y="34" font-size="16" fill="var(--lab-2)">对方 ${state.score.you}</text>` +
    label(408, "我") +
    label(442, "对方") +
    "</svg>"
  );
}
