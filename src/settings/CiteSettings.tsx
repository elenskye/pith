// 设置 › 引文样式（内置 + 导入 .csl）与 Zotero 文档转换（Word 外，写新文件）。decisions/0017
// 1.2.0 第 6 期照 R1 重画：样式是一列 .st-item（导入的悬停出「删除」）；转换先列出找到了什么，转完是一张 .st-done 小卡。
import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { api, type CiteStyle, type ZoteroConvertReport, type ZoteroDocPreview } from "@/shared/ipc";
import { useUi } from "@/shared/ui";
import "@/styles/st-word.css";

function kindLabel(s: CiteStyle): string {
  return { numeric: "顺序编码", "author-date": "著者-出版年", author: "著者", label: "标签" }[s.kind] ?? s.kind;
}

export function CiteStylesSection() {
  const qc = useQueryClient();
  const { confirm, notify } = useUi();
  const styles = useQuery({ queryKey: ["citeStyles"], queryFn: api.citeStylesList });
  const refresh = () => {
    qc.invalidateQueries({ queryKey: ["citeStyles"] });
    qc.invalidateQueries({ queryKey: ["wordStatus"] });
  };
  const importStyle = useMutation({
    mutationFn: async () => {
      const path = await api.pickCsl();
      return path ? api.citeStyleImport(path) : null;
    },
    onSuccess: (r) => {
      if (!r) return;
      refresh();
      notify(r.replaced ? `已更新「${r.style.label}」` : `已导入「${r.style.label}」，Word 里 Pith › Style 可以选它`);
    },
  });
  const remove = useMutation({ mutationFn: api.citeStyleRemove, onSuccess: refresh });

  const askRemove = async (s: CiteStyle) => {
    const ok = await confirm({
      title: `删除样式「${s.label}」？`,
      message: "已经用这个样式的文档，在 Word 里刷新时会提示样式不在了，换一个样式或重新导入就好。文档里的引文不受影响。",
      confirm: "删除",
      danger: true,
    });
    if (ok) remove.mutate(s.id);
  };

  return (
    <>
      <p className="set-h3">引文样式</p>
      <p className="st-note">
        在 Word 里点 Pith › Style 换样式。新文档默认 GB/T 7714-2015 顺序编码制；同一文献再引时页码标在方括号外，如「[2]17」。导入的 .csl 可以是 Zotero 样式库里下载的任意样式（依赖样式要先有它的母样式）。
      </p>
      <div className="st-bar">
        <button className="pith-button pith-button--s pith-sweep" onClick={() => importStyle.mutate()} disabled={importStyle.isPending}>
          {importStyle.isPending ? "在导入…" : "导入 .csl…"}
        </button>
      </div>
      <div className="st-list">
        {(styles.data ?? []).map((s) => (
          <div key={s.id} className="st-item">
            <span>
              <b>{s.label}</b>
              <span className="st-sub">
                {kindLabel(s)}
                {s.imported ? ` · 导入的${s.parent ? `（依赖 ${s.parent}）` : ""}` : " · 内置"}
                {s.en !== s.label && !s.imported ? ` · Word 里叫 ${s.en}` : ""}
              </span>
            </span>
            <span className="st-act">
              {s.imported && (
                <button className="pith-link is-danger" onClick={() => askRemove(s)}>
                  删除
                </button>
              )}
            </span>
          </div>
        ))}
      </div>
      {(importStyle.error || remove.error || styles.error) && <p className="st-err selectable">{String(importStyle.error ?? remove.error ?? styles.error)}</p>}
    </>
  );
}

/** 转换前的一行：名、值（前面的小圆点：好的是强调色，要留意的是第二色）、小字的补充 */
function Stat({ k, ok, children, sub }: { k: string; ok: boolean; children: React.ReactNode; sub?: React.ReactNode }) {
  return (
    <div className="st-row">
      <span className="st-k">{k}</span>
      <span className={`st-v st-light ${ok ? "" : "is-warn"}`}>
        {children}
        {sub && <small>{sub}</small>}
      </span>
      <span />
    </div>
  );
}

function Preview({ p }: { p: ZoteroDocPreview }) {
  const f = p.found;
  const odd = f.fields - f.codes.length - (f.bibliography ? 1 : 0);
  return (
    <>
      <Stat k="找到" ok={f.codes.length > 0} sub={odd > 0 ? `另有 ${odd} 个结构特殊，会原样留着` : undefined}>
        {f.codes.length} 处 Zotero 引文{f.bibliography ? "、1 个 Zotero 书目" : "，没有找到 Zotero 书目"}
      </Stat>
      <Stat k="文献" ok={p.stats.fromDocument + p.stats.missing === 0}>
        引文里的 {p.stats.items} 条文献：{p.stats.inLibrary} 条在文献库里
        {p.stats.fromDocument > 0 && `，${p.stats.fromDocument} 条不在（用文档里自带的数据）`}
        {p.stats.missing > 0 && `，${p.stats.missing} 条哪里都没有数据（会去掉）`}
      </Stat>
      <Stat k="样式" ok={!!p.style || !f.zoteroStyle}>
        {p.style ?? (f.zoteroStyle ? `Zotero 用的 ${f.zoteroStyle} Pith 里没有，先用默认样式` : "文档里没有 Zotero 设置，用默认样式")}
      </Stat>
      {f.noteStyle && (
        <Stat k="脚注" ok={false}>
          Zotero 用的是脚注样式；Pith 只转换正文里的引文
        </Stat>
      )}
      {f.hasPith && (
        <Stat k="Pith 引文" ok>
          文档里已经有 Pith 引文，沿用它的样式
        </Stat>
      )}
      <div className="st-row">
        <span className="st-k">转换后写到</span>
        <span className="st-v">
          <span className="st-path selectable">{p.out}</span>
          <small>原文件不动</small>
        </span>
        <span />
      </div>
    </>
  );
}

function Result({ out, r, onReveal }: { out: string; r: ZoteroConvertReport; onReveal: () => void }) {
  const totalCites = r.sameCitations + r.citationDiffs.length;
  const warn = r.citationDiffs.length > 0 || (r.bibliography && r.entryDiffs.length > 0) || r.left > 0 || !!r.styleNote;
  return (
    <div className={`st-done ${warn ? "is-warn" : ""}`}>
      <h4>
        已转换 {r.stats.converted}/{r.stats.citations} 处引文{r.bibliography ? "和书目" : ""}，独立核对通过
      </h4>
      <p className={`num ${r.citationDiffs.length === 0 ? "" : "st-err"}`}>
        引文文字和 Zotero 原来显示的一致 {r.sameCitations}/{totalCites}
      </p>
      {r.bibliography && (
        <p className={`num ${r.entryDiffs.length === 0 ? "" : "st-err"}`}>
          书目条目一致 {r.sameEntries}/{r.zoteroEntries}
        </p>
      )}
      {r.left > 0 && <p className="st-err">{r.left} 个 Zotero 域没法转换，原样留着</p>}
      {r.styleNote && <p className="st-err">{r.styleNote}</p>}
      {(r.citationDiffs.length > 0 || r.entryDiffs.length > 0 || r.notes.length > 0) && (
        <details className="st-fold">
          <summary>不一致的地方与提示</summary>
          <ul>
            {r.citationDiffs.slice(0, 20).map((d) => (
              <li key={`c${d.index}`}>
                第 {d.index + 1} 处引文：Zotero「{d.zotero}」→ Pith「{d.pith}」
              </li>
            ))}
            {r.entryDiffs.slice(0, 20).map((d) => (
              <li key={`e${d.index}`}>
                书目第 {d.index + 1} 条：Zotero「{d.zotero}」→ Pith「{d.pith}」
              </li>
            ))}
            {r.notes.slice(0, 20).map((n, i) => (
              <li key={`n${i}`}>{n}</li>
            ))}
          </ul>
        </details>
      )}
      <p>
        <span className="st-path selectable">{out}</span>
        <button className="pith-link" onClick={onReveal}>
          在访达里显示
        </button>
      </p>
    </div>
  );
}

/** Word 外转换：选一份有 Zotero 引文的 .docx → 预览 → 转换成新文件 */
export function ZoteroConvertSection() {
  const [path, setPath] = useState<string | null>(null);
  const preview = useMutation({ mutationFn: api.wordZoteroInspect });
  const convert = useMutation({ mutationFn: api.wordZoteroConvert });
  const reveal = useMutation({ mutationFn: api.wordRevealFile });

  const choose = async () => {
    const p = await api.pickDocx();
    if (!p) return;
    setPath(p);
    convert.reset();
    preview.mutate(p);
  };

  return (
    <>
      <p className="set-h3">转换 Zotero 文档</p>
      <p className="st-note">
        把用 Zotero 插的引文和书目换成 Pith 引文：按 Zotero 条目对应到文献库，文字和 Zotero 原来显示的逐处比对。在 Word 里也可以直接点 Pith › Convert Zotero（改的是打开的那份）。
      </p>
      {!path ? (
        <div className="st-bar">
          <button className="pith-button pith-button--s" onClick={choose}>
            选择 Word 文档…
          </button>
        </div>
      ) : (
        <>
          <div className="st-rows">
            <div className="st-row">
              <span className="st-k">文档</span>
              <span className="st-v">
                {path.split("/").pop()}
                {preview.isPending && <small>在读…</small>}
              </span>
              <span className="st-act">
                <button className="pith-link" onClick={choose}>
                  换一份…
                </button>
              </span>
            </div>
            {preview.data && !convert.data && <Preview p={preview.data} />}
          </div>
          {preview.error && <p className="st-err selectable">{String(preview.error)}</p>}
          {preview.data && !convert.data && (
            <div className="st-bar">
              <button
                className="pith-button pith-button--s pith-sweep"
                onClick={() => convert.mutate(path)}
                disabled={convert.isPending || (preview.data.found.codes.length === 0 && !preview.data.found.bibliography)}
              >
                {convert.isPending ? "在转换…" : "转换成新文件"}
              </button>
            </div>
          )}
          {convert.data && <Result out={convert.data.out} r={convert.data.report} onReveal={() => reveal.mutate(convert.data.out)} />}
          {(convert.error || reveal.error) && <p className="st-err selectable">{String(convert.error ?? reveal.error)}</p>}
        </>
      )}
    </>
  );
}
