// 设置 › 用量与费用（1.3.4 从「模型与费用」分出来，decisions/0051）：本月花了多少（大圈、每天的细柱、各家、缓存命中、月上限）、
// 两个上限（月上限、一回最多查几轮）、最近的几笔。所有模型、搜索、转换接口合计一个月上限（decisions/0030）。
import { useEffect, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { api, type ModelStatus, type UsageCall } from "@/shared/ipc";
import { useUi } from "@/shared/ui";
import { money } from "@/research/labels";
import { UsageRing, DayBars } from "@/chat/Usage";
import { useModelStatus, useSet } from "@/settings/ApiSettings";

const PURPOSE: Record<string, string> = { chat: "对话", chat_subagent: "子代理", chat_web: "联网", extract: "排版", plan: "排版", kb_import: "导入文献库" };
const purpose = (p: string) => PURPOSE[p] ?? (p.startsWith("research") ? "事实调查" : p.startsWith("concept") ? "概念研究" : p);

export function UsageSettings() {
  const { status, put } = useModelStatus();
  const usage = useQuery({ queryKey: ["usage", null], queryFn: () => api.usageSummary(null), staleTime: 0 });
  const s = status.data;
  if (status.error) return <p className="set-line selectable">{String(status.error)}</p>;
  if (!s) return null;
  return (
    <div className="mdl">
      {s.mock && <p className="mdl-mock">开发版、测试用模拟模型：不联网、不花钱，账本里记作「模拟」。</p>}
      {usage.data && <Spend s={s} onBudget={() => void Promise.all([status.refetch(), usage.refetch()])} />}
      <p className="set-h3">上限</p>
      <div className="mdl-defaults">
        <Rounds s={s} onStatus={put} />
        <p className="mdl-hint">每次回答都让模型写到它的最大输出（思考算在里面），钱只看月上限：发之前按最坏情况估一遍，超了就不发。人民币计价的模型按 1 美元 = {s.cnyPerUsd} 元折成美元记账（在「模型预设」里改）。</p>
      </div>
      {usage.data && usage.data.recent.length > 0 && (
        <>
          <p className="set-h3">最近的几笔</p>
          <div className="mdl-calls">
            {usage.data.recent.slice(0, 16).map((c, i) => (
              <Call key={i} c={c} />
            ))}
          </div>
        </>
      )}
    </div>
  );
}

function Spend({ s, onBudget }: { s: ModelStatus; onBudget: () => void }) {
  const { notify } = useUi();
  const usage = useQuery({ queryKey: ["usage", null], queryFn: () => api.usageSummary(null) });
  const u = usage.data!;
  const [editing, setEditing] = useState(false);
  const [budget, setBudget] = useState(String(s.budgetUsd));
  useEffect(() => setBudget(String(s.budgetUsd)), [s.budgetUsd]);
  const save = async () => {
    const n = Number(budget);
    if (!Number.isFinite(n) || n < 1 || n > 50) return notify("月上限写一个 1 到 50 之间的数", "error");
    try {
      await api.agentBudgetSet(n);
      setEditing(false);
      onBudget();
    } catch (e) {
      notify(String(e), "error");
    }
  };
  const total = Math.max(u.spentUsd, 0.0001);
  return (
    <section className="mdl-spend">
      <UsageRing spent={u.spentUsd} budget={u.budgetUsd} size={112} stroke={6} />
      <div className="mdl-spend-main">
        <p className="set-k">{u.month.replace("-", " 年 ")} 月</p>
        <p className="mdl-big num">{money(u.spentUsd)}</p>
        <p className="mdl-of">
          {editing ? (
            <form
              className="mdl-budget"
              onSubmit={(e) => {
                e.preventDefault();
                void save();
              }}
            >
              上限 $
              <input className="pith-field num" type="number" min={1} max={50} step={1} value={budget} onChange={(e) => setBudget(e.target.value)} autoFocus />
              <button className="pith-link" type="submit">
                存好
              </button>
              <button className="pith-link" type="button" onClick={() => setEditing(false)}>
                算了
              </button>
            </form>
          ) : (
            <>
              月上限 {money(u.budgetUsd)}，还剩 {money(Math.max(0, u.budgetUsd - u.spentUsd))}
              <button className="pith-link" onClick={() => setEditing(true)}>
                改
              </button>
            </>
          )}
        </p>
        <p className="mdl-hint">所有模型、搜索、转换接口合计；每次发送前按最坏情况估一遍，超了就不发，不逐次问你。</p>
        {u.ledgerError && <p className="mdl-warn selectable">{u.ledgerError}</p>}
      </div>
      <div className="mdl-spend-side">
        <DayBars days={u.days.length ? u.days : [0]} height={46} />
        <ul className="mdl-slices">
          {u.byProvider.map((p) => (
            <li key={p.key}>
              <span>{p.label}</span>
              <i style={{ width: `${(p.usd / total) * 100}%` }} />
              <b className="num">{money(p.usd)}</b>
            </li>
          ))}
          {u.byProvider.length === 0 && <li className="is-empty">这个月还没花钱</li>}
        </ul>
        {u.cache.read + u.cache.input > 0 && (
          <p className="mdl-cache">
            缓存命中 <b className="num">{Math.round(u.cache.hitRate * 100)}%</b>
            <span>命中的部分只收一成左右的钱</span>
          </p>
        )}
      </div>
    </section>
  );
}

/** 一回最多查几轮（1.3.2）：到了再给一轮收尾 */
function Rounds({ s, onStatus }: { s: ModelStatus; onStatus: (s: ModelStatus) => void }) {
  const run = useSet(onStatus);
  const [editing, setEditing] = useState(false);
  const [n, setN] = useState(String(s.rounds));
  useEffect(() => setN(String(s.rounds)), [s.rounds]);
  return (
    <div className="mdl-def">
      <span className="mdl-def-k">一回最多查几轮</span>
      {editing ? (
        <form
          className="mdl-budget"
          onSubmit={(e) => {
            e.preventDefault();
            void run(() => api.modelRoundsSet(Number(n))).then((done) => done && setEditing(false));
          }}
        >
          <input className="pith-field num" type="number" min={5} max={200} step={1} value={n} onChange={(e) => setN(e.target.value)} autoFocus />
          轮
          <button className="pith-link" type="submit">
            存好
          </button>
          <button className="pith-link" type="button" onClick={() => setEditing(false)}>
            算了
          </button>
        </form>
      ) : (
        <span className="mdl-rounds">
          <span className="num">{s.rounds} 轮</span>
          <button className="pith-link" onClick={() => setEditing(true)}>
            改
          </button>
        </span>
      )}
      <span className="mdl-brief">
        <span>到了再给一轮不查、只写</span>
      </span>
    </div>
  );
}

function Call({ c }: { c: UsageCall }) {
  const when = c.at.slice(5, 16).replace("T", " ");
  const tokens = c.tokens.input + c.tokens.cacheRead + c.tokens.cacheWrite;
  return (
    <div className={`mdl-call ${c.mock ? "is-mock" : ""}`}>
      <span className="num">{when}</span>
      <span>{purpose(c.purpose)}</span>
      <span className="mdl-call-model">{c.model}</span>
      <span className="num">
        {tokens > 0 ? `${(tokens / 1000).toFixed(1)}k → ${(c.tokens.output / 1000).toFixed(1)}k` : ""}
        {c.tokens.cacheRead > 0 && <em> · 缓存 {Math.round((c.tokens.cacheRead / tokens) * 100)}%</em>}
      </span>
      <b className="num">{c.mock ? "模拟" : `${c.estimated ? "≈" : ""}${money(c.costUsd)}`}</b>
    </div>
  );
}
