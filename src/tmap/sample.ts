import { structureClass, type XmindSheet } from "./xmind.ts";

export const sampleImage = `data:image/svg+xml,${encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="112" height="62" viewBox="0 0 112 62"><rect width="112" height="62" rx="6" fill="#e9e2d2"/><path d="M23 44h66M29 43V25m13 18V25m14 18V25m14 18V25m13 18V25M23 24l33-12 33 12z" fill="none" stroke="#76604f" stroke-width="2" stroke-linecap="round"/></svg>')}`;
export const sampleImagePath = "xap:resources/market.svg";

export const sampleSheet: XmindSheet = {
  id: "sample-sheet", class: "sheet", title: "读《国富论》",
  rootTopic: {
    id: "wealth", class: "topic", title: "国富论", structureClass: structureClass.right,
    children: {
      attached: [
        { id: "division", class: "topic", title: "分工", children: {
          attached: [
            { id: "pin", class: "topic", title: "制针工场", markers: [{ markerId: "star-purple" }],
              notes: { plain: { content: "同一工序反复练习，提高熟练度。\n工序之间的切换时间随之减少。" }, realHTML: { content: "<p>同一工序反复练习，提高熟练度。</p><p>工序之间的切换时间随之减少。</p>" } } },
            { id: "market", class: "topic", title: "市场范围限制分工", width: 148, markers: [{ markerId: "symbol-question" }, { markerId: "flag-blue", custom: 4 }],
              attributedTitle: [{ text: "市场范围", "fo:font-weight": "bold" }, { text: "限制分工", "fo:font-style": "italic" }],
              style: { id: "market-style", properties: { "fo:font-size": "13.5pt", "fo:font-family": "sans-serif", "fo:font-weight": "400", "line-width": "1.4pt", "vendor:tracking": 2 } } },
          ],
          summary: [{ id: "division-summary", class: "topic", title: "生产力" }],
        }, summaries: [{ id: "division-range", range: "(0,1)", topicId: "division-summary" }], boundaries: [{ id: "division-box", title: "机制", range: "(0,1)", extensions: [] }] },
        { id: "prices", class: "topic", title: "价格与交换", children: { attached: [
          { id: "labor", class: "topic", title: "劳动与价值", labels: ["价值"], href: "https://www.gutenberg.org/ebooks/3300", custom: { edition: 5 } },
          { id: "natural", class: "topic", title: "自然价格与市场价格", image: { src: sampleImagePath, width: 112, height: 62 } },
        ] } },
        { id: "wealth-growth", class: "topic", title: "资本积累", branch: "folded", pith: { branchColor: 3, custom: true }, children: { attached: [
          { id: "stock", class: "topic", title: "资本的用途" },
          { id: "growth", class: "topic", title: "节俭与积累" },
        ] } },
      ],
      detached: [{ id: "question", class: "topic", title: "阅读札记", position: { x: -190, y: 94 }, markers: [{ markerId: "symbol-question" }],
        children: { attached: [{ id: "compare", class: "topic", title: "和斯密的早期讲义对读" }] } }],
      custom: ["保留"],
    },
  },
  relationships: [{ id: "market-labor", end1Id: "market", end2Id: "labor", title: "交换", controlPoints: { "0": { amount: 0.28, angle: 24 }, "1": { amount: 0.28, angle: 24 } } }],
  theme: { custom: { id: "sample-theme" } }, topicPositioning: "fixed", pith: { palette: "ink", line: "curve", custom: 7 },
};
