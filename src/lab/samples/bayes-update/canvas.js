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

function draw(state, view) {
  const wide = 560;
  const row = (y, label, p, mark, color) =>
    `<g data-mark="${mark}"><rect x="110" y="${y}" width="${wide}" height="40" rx="4" fill="var(--lab-grid)"/>` +
    `<rect x="110" y="${y}" width="${wide * p}" height="40" rx="4" fill="${color}"/>` +
    `<text x="98" y="${y + 26}" text-anchor="end" font-size="16" fill="var(--lab-muted)">${label}</text>` +
    `<text x="${110 + wide * p + 8}" y="${y + 26}" font-size="16" fill="var(--lab-text)">${(p * 100).toFixed(1)}%</text></g>`;
  const now = state.chain[state.chain.length - 1];
  let out = `<svg viewBox="0 0 ${view.width} ${view.height}">`;
  out += row(60, "先验", now.before, "prior", "var(--lab-1)");
  if (!state.possible) {
    out += `<text x="110" y="206" font-size="16" fill="var(--lab-muted)">不可能出现阳性</text>`;
  } else if (state.chain.length > 1) {
    // 看到阳性以后剩下的两块：真有的、误报的
    const hit = now.before * state.evidence.hit;
    const miss = (1 - now.before) * state.evidence.alarm;
    out +=
      `<g data-mark="evidence"><rect x="110" y="180" width="${wide * hit}" height="40" fill="var(--lab-1)"/>` +
      `<rect x="${110 + wide * hit}" y="180" width="${wide * miss}" height="40" fill="var(--lab-3)"/>` +
      `<text x="98" y="206" text-anchor="end" font-size="16" fill="var(--lab-muted)">阳性</text></g>` +
      row(300, "后验", now.after, "posterior", "var(--lab-accent)");
  }
  state.chain.forEach((link, i) => {
    out += `<circle cx="${130 + i * 60}" cy="410" r="${4 + 14 * link.after}" fill="var(--lab-1)"/>`;
  });
  return out + "</svg>";
}
