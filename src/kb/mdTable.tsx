// 整块是一张 Markdown 表格的（种进来的表格按行切的块）画成表格：第一行表头、第二行分隔，「|」隔开格子。
// 知识库的阅读面板和对话的页边注共用；不是表格就给 null。

export function mdTable(text: string, className: string) {
  const lines = text.trim().split("\n");
  const row = (l: string) => /^\|.*\|$/.test(l.trim());
  if (lines.length < 3 || !lines.every(row) || !/^\|(\s*:?-{3,}:?\s*\|)+$/.test(lines[1].trim())) return null;
  const cells = (l: string) => l.trim().slice(1, -1).split("|").map((c) => c.trim());
  const [head, ...body] = [lines[0], ...lines.slice(2)].map(cells);
  return (
    <div className={`reply-table ${className} selectable`}>
      <table>
        <thead>
          <tr>
            {head.map((c, i) => (
              <th key={i}>{c}</th>
            ))}
          </tr>
        </thead>
        <tbody>
          {body.map((r, i) => (
            <tr key={i}>
              {r.map((c, j) => (
                <td key={j} className={j === 0 ? "num" : undefined}>
                  {c}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
