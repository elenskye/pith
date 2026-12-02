// 设置 › 技能 › 事实调查（decisions/0020；1.2.0 第 6 期照 R1 重画）：计划模型和执行模型、各接口的专用搜索、下载失败时的网页抓取、单价、可信度等级表、最近的调用。
// 密钥和月上限在「设置 › 模型与费用」（1.1.0 起是 ModelSettings，decisions/0036），这里只看填了没有。
// 1.3.5 规则 0（decisions/0052）：改了就存（选框、勾选马上存，单价离开输入框时存），没有「保存设置」「还原」；说明不上界面。
import { useEffect, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { LoaderCircle } from "lucide-react";
import { api, type ResearchSettings, type ResearchStatus, type ResearchTier } from "@/shared/ipc";
import { SlotLine } from "@/settings/SlotLine";
import { useUi } from "@/shared/ui";
import { count, when } from "@/format/labels";
import { ENGINE, PROVIDER, PURPOSE, TIER, TIERS, money } from "@/research/labels";
import { Select } from "@/shared/controls";
import "@/styles/st-skills.css";

/** 一个模型接口：哪一家、模型名（一行），接口地址（单占一行） */
function PriceInput({ value, onChange, label }: { value: number; onChange: (v: number) => void; label: string }) {
  const [v, setV] = useState(String(value));
  useEffect(() => setV(String(value)), [value]);
  return (
    <input
      value={v}
      inputMode="decimal"
      aria-label={label}
      onChange={(e) => setV(e.target.value)}
      onBlur={() => {
        const n = Number(v);
        if (Number.isFinite(n) && n >= 0) n !== value && onChange(n);
        else setV(String(value));
      }}
      className="pith-field pith-field--s st-num selectable"
    />
  );
}

export function ResearchSettingsSection({ onKeys }: { onKeys: () => void }) {
  const qc = useQueryClient();
  const { notify } = useUi();
  const status = useQuery({ queryKey: ["researchStatus"], queryFn: api.researchStatus, staleTime: 0 });
  const put = (s: ResearchStatus) => qc.setQueryData(["researchStatus"], s);
  const s = status.data;
  const [draft, setDraftState] = useState<ResearchSettings | null>(null);
  useEffect(() => {
    if (s) setDraftState(structuredClone(s.settings));
  }, [s]);
  // 改一处就存一处；存不进退回存着的那份、说原因
  const setDraft = async (next: ResearchSettings) => {
    setDraftState(next);
    try {
      put(await api.researchSettingsSet(next));
    } catch (e) {
      notify(String(e), "error");
      if (s) setDraftState(structuredClone(s.settings));
    }
  };
  const setTier = (kind: string, tier: ResearchTier) => draft && void setDraft({ ...draft, trust: { tiers: { ...draft.trust.tiers, [kind]: tier } } });
  const tierOf = (kind: string, fallback: ResearchTier) => (draft?.trust.tiers as Record<string, ResearchTier> | undefined)?.[kind] ?? fallback;
  const missing = s ? s.keys.filter((k) => k.needed && !k.has).map((k) => k.label) : [];

  return (
    <>
      {status.isLoading && (
        <p className="st-empty">
          <LoaderCircle size={14} className="st-spin" />
        </p>
      )}
      {status.error && <p className="st-err selectable">{String(status.error)}</p>}
      {s && draft && (
        <>
          {s.mock && <p className="mdl-mock">模拟</p>}
          {s.ledgerError && (
            <div className="st-err selectable">
              账本读不了
              <small>{s.ledgerError}</small>
            </div>
          )}

          {missing.length > 0 && (
            <div className="st-rows">
              <div className="st-row">
                <span className="st-k">密钥</span>
                <span className="st-v st-warn">缺 {missing.join("、")}</span>
                <span className="st-act">
                  <button className="pith-link" onClick={onKeys}>
                    填
                  </button>
                </span>
              </div>
            </div>
          )}

          <p className="set-h3">模型</p>
          <div className="st-rows">
            <SlotLine slot="research_plan" k="计划" />
            <SlotLine slot="research_work" k="摘证据" />
          </div>

          <p className="set-h3">检索</p>
          <div className="st-rows">
            <div className="st-row">
              <span className="st-k">引擎</span>
              <div className="st-v">
                {ENGINE[s.searchEngine] ?? s.searchEngine}
              </div>
            </div>
            <div className="st-row">
              <span className="st-k">Tavily 深度</span>
              <div className="st-v">
                <Select variant="field" value={draft.tavilyDepth} onChange={(v) => void setDraft({ ...draft, tavilyDepth: v as "basic" | "advanced" })}>
                  <option value="basic">基础（1 点）</option>
                  <option value="advanced">高级（2 点）</option>
                </Select>
              </div>
            </div>
            <div className="st-row">
              <span className="st-k">下载失败时</span>
              <div className="st-v">
                <span className="st-inline">
                  <label className="st-check">
                    <input type="checkbox" className="pith-check" checked={draft.webFetchFallback} onChange={(e) => void setDraft({ ...draft, webFetchFallback: e.target.checked })} />
                    Claude 抓取
                  </label>
                </span>
              </div>
            </div>
          </div>

          <p className="set-h3">单价</p>
          <div className="st-rows">
            <div className="st-row">
              <span className="st-k">搜索</span>
              <span className="st-v">
                <span className="st-inline st-sm">
                  <span className="st-pair">
                    Tavily / 点 $
                    <PriceInput label="Tavily 每点" value={draft.prices.tavilyCreditUsd ?? s.tavilyCreditUsd} onChange={(v) => void setDraft({ ...draft, prices: { ...draft.prices, tavilyCreditUsd: v } })} />
                  </span>
                  <span className="st-pair">
                    Claude 搜索 / 次 $
                    <PriceInput label="Claude 搜索每次" value={draft.prices.claudeSearchUsd ?? s.claudeSearchUsd} onChange={(v) => void setDraft({ ...draft, prices: { ...draft.prices, claudeSearchUsd: v } })} />
                  </span>
                </span>
              </span>
            </div>
          </div>

          <p className="set-h3">可信度</p>
          <p className="st-note">
            <b>{s.trustName}</b>
            <button className="pith-link" onClick={() => void setDraft({ ...draft, trust: { tiers: {} } })}>
              恢复默认
            </button>
          </p>
          <div className="st-rows">
            {s.trust.map((t) => {
              const tier = tierOf(t.kind, t.defaultTier);
              return (
                <div key={t.kind} className="st-row">
                  <span className="st-k">
                    {t.label}
                  </span>
                  <span className="st-v">
                    <span className="st-inline">
                      <Select variant="field" className="pith-select--s" value={tier} onChange={(v) => setTier(t.kind, v as ResearchTier)}>
                        {TIERS.map((x) => (
                          <option key={x} value={x}>
                            {TIER[x]}
                          </option>
                        ))}
                      </Select>
                      {tier !== t.defaultTier && <span className="st-sm">默认 {TIER[t.defaultTier]}</span>}
                    </span>
                  </span>
                </div>
              );
            })}
          </div>

          {s.calls.length > 0 && <p className="set-h3">最近</p>}
          {s.calls.length === 0 ? null : (
            <div className="st-calls is-scroll">
              {s.calls.map((c, i) => (
                <div key={`${c.at}-${i}`} className={`st-call ${c.mock ? "is-mock" : ""}`} title={c.note ?? undefined}>
                  <span>
                    <b>{PURPOSE[c.purpose] ?? c.purpose}</b>
                    <span className="st-sub num">
                      {when(c.at)} · {PROVIDER[c.provider] ?? c.provider} · {c.model} · {c.kind === "search" ? `${c.searches} 次` : `${count(c.tokens.input)} → ${count(c.tokens.output)}`}
                    </span>
                  </span>
                  <span className="st-call-cost num">
                    {c.mock ? "模拟" : money(c.costUsd)}
                    {c.estimated && <span className="st-tag is-warn">估计</span>}
                  </span>
                </div>
              ))}
            </div>
          )}
        </>
      )}
    </>
  );
}
