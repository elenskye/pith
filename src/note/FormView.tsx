// 待办和问卷：在阅读器里能勾、能写答案的两种笔记（写法 docs/schema.md「待办和问卷」）。题目和正文改不了。
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { ArrowLeft, ArrowRight, Check, ChevronRight, X } from "lucide-react";
import type { Fill, FormItem, FormQuestion, NoteForm } from "@/shared/ipc";
import { counts, picked, plain, questions, spots, suggestible } from "./form";
import type { Filling } from "./useFill";
import "@/styles/form.css";

/** 一小段 Markdown 画出来（NotePanel 给，双链、原文编号照样能点） */
type Md = (text: string) => ReactNode;
type Props = { form: NoteForm; md: Md; fill: (op: Fill) => void };
type Turn = { page: number; go: (page: number) => void };

const today = () => new Date().toLocaleDateString("sv");
function Due({ date, done = false }: { date: string; done?: boolean }) {
  const [y, m, d] = date.split("-").map(Number);
  const text = `${y === new Date().getFullYear() ? "" : `${y}年`}${m}月${d}日`;
  return <time className="form-due num" dateTime={date} data-late={(!done && date < today()) || undefined}>{text}</time>;
}

export function FormView({ filling, ...more }: { filling: Filling; md: Md } & Turn) {
  const { form, rev, queue } = filling;
  const props = { ...more, form, fill: (op: Fill) => queue.fill(rev, op) };
  return form.kind === "todo" ? <><Todo {...props} /><Lost queue={queue} /></> : <Survey {...props} filling={filling} />;
}

/** 题目下面一行：几分之几、进度、截止 */
export function FormProgress({ form }: { form: NoteForm }) {
  return (
    <div className="form-progress num">
      <span>{form.done} / {form.total}</span>
      {form.kind === "todo" && <i role="progressbar" aria-valuemin={0} aria-valuemax={form.total} aria-valuenow={form.done} aria-label="进度"><b style={{ width: `${form.total ? (form.done / form.total) * 100 : 0}%` }} /></i>}
      {form.due && <Due date={form.due} done={form.done === form.total} />}
      {form.submitted && <span className="form-sent"><Check aria-hidden="true" />已提交</span>}
    </div>
  );
}

function Todo({ form, md, fill }: Props) {
  return form.groups.map((g, i) => (
    <section key={i} className="form-group" data-done={(g.total > 0 && g.done === g.total) || undefined}>
      {g.title && (
        <header>
          <h2 data-block="">{md(g.title)}</h2>
          {g.total > 0 && <span className="form-count num">{g.done}/{g.total}</span>}
          {g.due && <Due date={g.due} done={g.done === g.total} />}
        </header>
      )}
      {g.blocks.map((b, j) => "text" in b
        ? <div key={`t${j}`} className="form-text">{md(b.text)}</div>
        : <TodoItem key={b.item.n} item={b.item} md={md} fill={fill} />)}
    </section>
  ));
}

function TodoItem({ item, md, fill }: { item: FormItem; md: Md; fill: Props["fill"] }) {
  const [open, setOpen] = useState(false);
  return (
    <div className="form-item" data-on={item.on || undefined} style={{ "--depth": item.depth } as React.CSSProperties}>
      <label data-block="">
        <input type="checkbox" className="pith-check" aria-label={plain(item.text)} checked={item.on} onChange={(e) => fill({ op: "tick", n: item.n, label: item.text, on: e.target.checked })} />
        <span>{md(item.text)}</span>
      </label>
      {item.due && <Due date={item.due} done={item.on} />}
      {item.detail && <button className="form-more" aria-expanded={open} aria-label="备注" onClick={() => setOpen(!open)}><ChevronRight aria-hidden="true" /></button>}
      {open && <div className="form-detail">{md(item.detail)}</div>}
    </div>
  );
}

/** 一页一页填，最后一页核对。page 等于页数就是核对 */
function Survey({ form, md, fill, page, go, filling }: Props & Turn & { filling: Filling }) {
  const last = form.pages.length;
  const at = Math.min(page, last);
  const cur = form.pages[at];
  const all = questions(form);
  const root = useRef<HTMLDivElement>(null);
  const turned = useRef(at);
  useLayoutEffect(() => {
    if (turned.current === at) return;
    turned.current = at;
    root.current?.closest(".note-scroll")?.scrollTo({ top: 0 });
  }, [at]);
  const can = suggestible(cur ? cur.questions : all);
  const typing = spots(form).filter((s) => s.page === at);
  const answer = (q: number | null, label: string, value: string) => {
    const spot = typing.find((s) => s.q === q)!;
    return <Answer key={spot.id} spot={spot} label={label} value={value} filling={filling} />;
  };
  return (
    <div className="form-survey" ref={root}>
      <nav className="form-pages" aria-label="页">
        {[...form.pages.map((p) => p.title), "核对"].map((title, i) => (
          <button key={i} aria-current={i === at ? "step" : undefined} aria-label={title} title={title} onClick={() => go(i)}
            data-full={(i < last && form.pages[i].questions.every((q) => !counts(q) || picked(q))) || undefined} />
        ))}
      </nav>
      {cur ? (
        <section className="form-page" key={at}>
          {cur.title && <h2 data-block="">{md(cur.title)}</h2>}
          {cur.lead && <div className="form-text">{md(cur.lead)}</div>}
          {cur.questions.map((q) => <Question key={q.n} q={q} md={md} fill={fill} answer={answer} />)}
          <div className="form-q">
            <h3>补充</h3>
            {answer(null, "补充", cur.note)}
          </div>
        </section>
      ) : <><Review form={form} go={go} /><Lost queue={filling.queue} /></>}
      <footer className="form-foot">
        {at > 0 && <button className="pith-iconbtn pith-ink" aria-label="上一页" onClick={() => go(at - 1)}><ArrowLeft size={18} /></button>}
        {can && <button className="pith-link" onClick={() => fill({ op: "suggest", page: cur ? at : null })}>照建议填</button>}
        {cur
          ? <button className="pith-button" onClick={() => go(at + 1)}>{at + 1 === last ? "核对" : "下一页"}<ArrowRight size={16} aria-hidden="true" /></button>
          : <button className="pith-button" onClick={() => fill({ op: "submit" })}>{form.submitted ? "再交一次" : "提交"}</button>}
      </footer>
    </div>
  );
}

function Question({ q, md, fill, answer }: { q: FormQuestion; md: Md; fill: Props["fill"]; answer: (q: number, label: string, value: string) => ReactNode }) {
  const full = q.ask === "multi" && q.max !== null && q.options.filter((o) => o.on).length >= q.max;
  return (
    <fieldset className="form-q">
      <legend data-block=""><h3>{md(q.title)}</h3>{q.ask === "multi" && <span className="form-count num">{q.max ? `最多 ${q.max}` : "多选"}</span>}</legend>
      {q.hint && <div className="form-text">{md(q.hint)}</div>}
      {q.options.map((o, i) => (
        <label key={i} className="form-choice" data-on={o.on || undefined} data-block="">
          {/* 单选再点一下是取消，浏览器的 radio 不会，所以点的那下自己接 */}
          <input type={q.ask === "multi" ? "checkbox" : "radio"} className={q.ask === "multi" ? "pith-check" : "pith-radio"} name={`q${q.n}`} aria-label={plain(o.text)}
            checked={o.on} disabled={full && !o.on} onChange={() => fill({ op: "pick", q: q.n, n: i, label: o.text, on: !o.on })}
            onClick={() => { if (q.ask !== "multi" && o.on) fill({ op: "pick", q: q.n, n: i, label: o.text, on: false }); }} />
          <div><span>{md(o.text)}</span>{o.detail && <div className="form-why">{md(o.detail)}</div>}</div>
          {o.rec && <span className="form-rec">建议</span>}
        </label>
      ))}
      {q.rows.length > 0 && (
        <div className="note-table">
          <table className="form-matrix">
            <thead><tr><th />{q.scale.map((s, i) => <th key={i}>{md(s)}</th>)}</tr></thead>
            <tbody>
              {q.rows.map((r, i) => (
                <tr key={i} data-block="">
                  <th scope="row">{md(r.text)}</th>
                  {r.cells.map((c, j) => (
                    <td key={j} data-rec={c?.rec || undefined}>
                      {c && <input type="radio" className="pith-radio" name={`q${q.n}r${i}`} aria-label={`${plain(r.text)}：${q.scale[j]}${c.rec ? "（建议）" : ""}`} checked={c.on}
                        onChange={() => fill({ op: "cell", q: q.n, row: i, col: j, label: r.text, on: true })} />}
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {q.ask === "text" && answer(q.n, plain(q.title), q.answer)}
    </fieldset>
  );
}

/** 字先留在队列里，停一下就存；离开这一格、翻页、关面板、退出都会补上 */
function Answer({ spot, label, value, filling: { rev, queue } }: { spot: ReturnType<typeof spots>[number]; label: string; value: string; filling: Filling }) {
  const text = queue.draft(spot.id) ?? value;
  const box = useRef<HTMLTextAreaElement>(null);
  useEffect(() => () => queue.leave(spot.id), [queue, spot.id]);
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${el.scrollHeight + 2}px`;
  }, [text]);
  return <textarea ref={box} className="pith-field form-answer" rows={2} aria-label={label} value={text} maxLength={20000}
    onChange={(e) => queue.type(spot, e.target.value, rev)} onBlur={() => queue.leave(spot.id)} />;
}

/** 题目换过、对不上原处的字：能选中复制，不要了就丢 */
function Lost({ queue }: { queue: Filling["queue"] }) {
  return queue.lost.length > 0 && (
    <dl className="form-lost">
      {queue.lost.map((d, i) => (
        <div key={i}>
          <dt>{plain(d.spot.name)}</dt>
          <dd>{d.text}</dd>
          <button className="source-icon" aria-label="丢掉" onClick={() => queue.drop(d)}><X aria-hidden="true" /></button>
        </div>
      ))}
    </dl>
  );
}

function Review({ form, go }: { form: NoteForm; go: (page: number) => void }) {
  return (
    <section className="form-page form-review">
      <h2>核对</h2>
      {form.pages.map((p, i) => (
        <button key={i} className="form-sum" onClick={() => go(i)}>
          {p.title && <h3>{plain(p.title)}</h3>}
          <dl>
            {p.questions.filter((q) => q.ask !== "prose").map((q) => {
              const said = q.ask === "text" ? q.answer.trim()
                : q.ask === "matrix" ? q.rows.map((r) => { const at = r.cells.findIndex((c) => c?.on); return at < 0 ? "" : `${plain(r.text)}：${q.scale[at]}`; }).filter(Boolean).join("；")
                  : q.options.filter((o) => o.on).map((o) => plain(o.text)).join("、");
              return <div key={q.n} data-empty={(counts(q) && !picked(q)) || undefined}><dt>{plain(q.title)}</dt><dd>{said || (counts(q) ? "没选" : "—")}</dd></div>;
            })}
            {p.note.trim() && <div><dt>补充</dt><dd>{p.note.trim()}</dd></div>}
          </dl>
        </button>
      ))}
    </section>
  );
}
