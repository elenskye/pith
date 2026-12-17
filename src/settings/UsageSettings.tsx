// 设置 › 用量与费用（1.3.4 从「模型与费用」分出来）：本月花了多少（大圈、每天的细柱、各家、缓存命中、月上限）、
// 月上限、最近的几笔（「每回轮数」3.4.0 第 8 期挪到设置 › Agent）。所有模型、转换接口合计一个月上限；
// 发之前按最坏情况估、超了不发，人民币按「模型预设」里的汇率折美元。1.3.5 规则 0：这些说明不上界面。
import { useEffect, useState } from "react";
import { X } from "lucide-react";
import { useQuery } from "@tanstack/react-query";
import { api, type ModelStatus, type UsageCall } from "@/shared/ipc";
import { useUi } from "@/shared/ui";
import { clampTo, localMinute, money } from "@/shared/format";
import { UsageRing, DayBars } from "@/chat/Usage";
import { useModelStatus } from "@/settings/ApiSettings";
import { ScrollList } from "@/shared/ScrollList";
import { SaveTick } from "@/shared/SaveTick";

// 还在用的：chat 对话（含子代理，子代理不单独记）、compact 压缩对话、chat_web 对话里的联网搜索与付费取页后备、
// intake 智能导入的付费搜索和模型（kb_import 是更早的名字）、pdf_mathpix Mathpix 识别（引擎账本里 Pith 的那几行）、
// map_ai 导图页的 AI 小窗（模型和它的联网搜索，3.4.0 第 6 期）、reader_ai 阅读器的 AI 侧栏（同上，第 8 期）。
// 以前的账照旧列出：extract / plan 是旧排版（标「排版」）；其余统一标「以前」：chat_subagent 是 3.0.0 以前的子代理，research* 是事实调查和 Claude 的网页搜索、抓取，
// concept* 是概念研究和 OpenAI 的网页搜索，web_tavily 是 Tavily（3.4.0 起 Pith 不用、也不再读引擎账本里那份）。
const PURPOSE: Record<string, string> = { chat: "对话", compact: "对话", chat_web: "联网", extract: "排版", plan: "排版", intake: "导入文献库", kb_import: "导入文献库", pdf_mathpix: "识别", map_ai: "导图", reader_ai: "阅读" };
const PAST = ["chat_subagent", "web_tavily"];
const purpose = (p: string) => PURPOSE[p] ?? (PAST.includes(p) || p.startsWith("research") || p.startsWith("concept") ? "以前" : p);

export function UsageSettings() {
  const { status } = useModelStatus();
  const usage = useQuery({ queryKey: ["usage", null], queryFn: () => api.usageSummary(null), staleTime: 0 });
  const s = status.data;
  if (status.error) return <p className="set-line selectable">{String(status.error)}</p>;
  if (!s) return null;
  return (
    <div className="mdl">
      {s.mock && <p className="mock-tag">模拟</p>}
      {usage.data && <Spend s={s} onBudget={() => void Promise.all([status.refetch(), usage.refetch()])} />}
      {usage.data && usage.data.recent.length > 0 && (
        <>
          <p className="set-h3">最近</p>
          <ScrollList label="最近">
            {usage.data.recent.map((c, i) => (
              <Call key={i} c={c} />
            ))}
          </ScrollList>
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
  const [saving, setSaving] = useState(false);
  useEffect(() => setBudget(String(s.budgetUsd)), [s.budgetUsd]);
  const n = clampTo(budget, s.budgetRange);
  const changed = n !== null && n !== s.budgetUsd;
  const save = async () => {
    if (saving) return;
    const n = clampTo(budget, s.budgetRange);
    if (n === null || n === s.budgetUsd) return setEditing(false);
    setSaving(true);
    try {
      await api.agentBudgetSet(n);
      setEditing(false);
      onBudget();
    } catch (e) {
      notify(String(e), "error");
    } finally {
      setSaving(false);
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
              noValidate
              onSubmit={(e) => {
                e.preventDefault();
                void save();
              }}
              onKeyDown={(e) => e.key === "Escape" && setEditing(false)}
            >
              上限 $
              <input className="pith-field num" type="number" min={s.budgetRange[0]} max={s.budgetRange[1]} step="any" value={budget} onChange={(e) => setBudget(e.target.value)} autoFocus />
              <SaveTick show={changed} onClick={() => void save()} pending={saving} />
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

function Call({ c }: { c: UsageCall }) {
  const when = localMinute(c.at);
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
