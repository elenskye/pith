// 设置 › 用量与费用（1.3.4 从「模型与费用」分出来）：本月花了多少（大圈、每天的细柱、各家、缓存命中、月上限）、
// 两个上限（月上限、一回最多查几轮）、最近的几笔。所有模型、转换接口合计一个月上限；
// 发之前按最坏情况估、超了不发，人民币按「模型预设」里的汇率折美元。1.3.5 规则 0：这些说明不上界面。
import { useEffect, useState } from "react";
import { X } from "lucide-react";
import { useQuery } from "@tanstack/react-query";
import { api, type ModelStatus, type UsageCall } from "@/shared/ipc";
import { useUi } from "@/shared/ui";
import { money } from "@/shared/format";
import { UsageRing, DayBars } from "@/chat/Usage";
import { useModelStatus, useSet } from "@/settings/ApiSettings";

// 还在用的：chat 对话（含子代理，子代理不单独记）、compact 压缩对话、chat_web 对话里的联网搜索与付费取页后备、
// intake 导入文献库认题录的模型那一步（kb_import 是更早的名字）、extract / plan 排版、pdf_mathpix Mathpix 识别（引擎账本里 Pith 的那几行）、
// map_ai 导图页的 AI 小窗（模型和它的联网搜索，3.4.0 第 6 期）。
// 以前的账照旧列出、统一标「以前」：chat_subagent 是 3.0.0 以前的子代理，research* 是事实调查和 Claude 的网页搜索、抓取，
// concept* 是概念研究和 OpenAI 的网页搜索，web_tavily 是 Tavily（3.4.0 起 Pith 不用、也不再读引擎账本里那份）。
const PURPOSE: Record<string, string> = { chat: "对话", compact: "对话", chat_web: "联网", extract: "排版", plan: "排版", intake: "导入文献库", kb_import: "导入文献库", pdf_mathpix: "识别", map_ai: "导图" };
const PAST = ["chat_subagent", "web_tavily"];
const purpose = (p: string) => PURPOSE[p] ?? (PAST.includes(p) || p.startsWith("research") || p.startsWith("concept") ? "以前" : p);

export function UsageSettings() {
  const { status, put } = useModelStatus();
  const usage = useQuery({ queryKey: ["usage", null], queryFn: () => api.usageSummary(null), staleTime: 0 });
  const s = status.data;
  if (status.error) return <p className="set-line selectable">{String(status.error)}</p>;
  if (!s) return null;
  return (
    <div className="mdl">
      {s.mock && <p className="mock-tag">模拟</p>}
      {usage.data && <Spend s={s} onBudget={() => void Promise.all([status.refetch(), usage.refetch()])} />}
      <p className="set-h3">上限</p>
      <div className="mdl-defaults">
        <Rounds s={s} onStatus={put} />
      </div>
      {usage.data && usage.data.recent.length > 0 && (
        <>
          <p className="set-h3">最近</p>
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
    if (!Number.isFinite(n) || n < 1 || n > 50) return notify("$1–50", "error");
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
              onKeyDown={(e) => e.key === "Escape" && setEditing(false)}
            >
              上限 $
              <input className="pith-field num" type="number" min={1} max={50} step={1} value={budget} onChange={(e) => setBudget(e.target.value)} autoFocus />
              <button className="pith-link" type="submit">
                存好
              </button>
              <button className="mdl-x" type="button" onClick={() => setEditing(false)} aria-label="不改">
                <X size={16} />
              </button>
            </form>
          ) : (
            <>
              <span className="num">
                上限 {money(u.budgetUsd)} · 剩 {money(Math.max(0, u.budgetUsd - u.spentUsd))}
              </span>
              <button className="pith-link" onClick={() => setEditing(true)}>
                改
              </button>
            </>
          )}
        </p>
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
        </ul>
        {u.cache.read + u.cache.input > 0 && (
          <p className="mdl-cache">
            缓存命中 <b className="num">{Math.round(u.cache.hitRate * 100)}%</b>
          </p>
        )}
      </div>
    </section>
  );
}

/** 一回最多查几轮（1.3.2）：到了再给一轮不查、只写的收尾 */
function Rounds({ s, onStatus }: { s: ModelStatus; onStatus: (s: ModelStatus) => void }) {
  const run = useSet(onStatus);
  const [editing, setEditing] = useState(false);
  const [n, setN] = useState(String(s.rounds));
  useEffect(() => setN(String(s.rounds)), [s.rounds]);
  return (
    <div className="mdl-def">
      <span className="mdl-def-k">每回轮数</span>
      {editing ? (
        <form
          className="mdl-budget"
          onSubmit={(e) => {
            e.preventDefault();
            void run(() => api.modelRoundsSet(Number(n))).then((done) => done && setEditing(false));
          }}
          onKeyDown={(e) => e.key === "Escape" && setEditing(false)}
        >
          <input className="pith-field num" type="number" min={5} max={200} step={1} value={n} onChange={(e) => setN(e.target.value)} autoFocus />
          轮
          <button className="pith-link" type="submit">
            存好
          </button>
          <button className="mdl-x" type="button" onClick={() => setEditing(false)} aria-label="不改">
            <X size={16} />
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
