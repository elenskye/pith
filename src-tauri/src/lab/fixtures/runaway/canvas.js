// 过得了检查、调到 7 才停不下来，给看门狗试。上限是 11：0 到 10 的话检查正好会试到 7
function compute(params) {
  if (params.n === 7) while (true) {}
  return { n: params.n, height: params.n * 10 };
}

function draw(state, view) {
  const base = 380;
  const h = state.height * 3;
  return (
    `<svg viewBox="0 0 ${view.width} ${view.height}">` +
    `<line x1="200" y1="${base}" x2="520" y2="${base}" stroke="var(--lab-axis)"/>` +
    `<rect x="310" y="${base - h}" width="100" height="${h}" rx="3" fill="var(--lab-1)"/>` +
    `<text x="360" y="${base - h - 12}" text-anchor="middle" font-size="18" fill="var(--lab-text)">${state.n}</text>` +
    "</svg>"
  );
}
