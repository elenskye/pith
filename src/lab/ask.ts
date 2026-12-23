// 阅读器里划了一段、点「做成实验」：新对话的第一句，点名技能 pith-lab（技能照这里的写法找原文、填出处，改了要一起改）。

export const LAB_SKILL = "pith-lab";
const MOST = 2000;

/** source：`PDF-35`（文献库的附件）或 `FILE-3`（本机 PDF），引擎工具认的编号；page 到 last 是物理页码，label 给印在页上的 */
export function labAsk({ text, title, source, page, last, label }: { text: string; title: string; source: string; page: number; last: number; label: (page: number) => string | null }): string {
  // 并成一行（中文之间不留空格）：对话的标题取的是这一句的开头
  const said = [...text.trim().replace(/([\u3000-\u9fff\uff00-\uffef])\s*\n\s*(?=[\u3000-\u9fff\uff00-\uffef])/g, "$1").replace(/\s*\n\s*/g, " ")];
  const quote = said.length > MOST ? `${said.slice(0, MOST).join("")}……` : said.join("");
  const span = (from: string, to: string) => (from === to ? from : `${from}–${to}`);
  const pages = span(String(page), String(last));
  const labels = span(label(page) ?? String(page), label(last) ?? String(last));
  const printed = labels !== pages ? `第 ${labels} 页，` : "";
  return `做成实验：“${quote}”\n\n出处：《${title}》（${printed}${source} 第 ${pages} 页）`;
}
