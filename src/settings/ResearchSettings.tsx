// 设置 › 技能 › 事实调查（decisions/0020；1.2.0 第 6 期照 R1 重画）：计划模型和执行模型、各接口的专用搜索、下载失败时的网页抓取、单价、可信度等级表、最近的调用。
// 密钥和月上限在「设置 › 模型与费用」（1.1.0 起是 ModelSettings，decisions/0036），这里只看填了没有。
// 改动先放在草稿里，点「保存设置」才一起存；「还原」回到存着的那份。
import { useEffect, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { LoaderCircle } from "lucide-react";
import { api, type ResearchEndpoint, type ResearchSettings, type ResearchStatus, type ResearchTier } from "@/shared/ipc";
import { useUi } from "@/shared/ui";
import { count, when } from "@/format/labels";
import { ENGINE, PROVIDER, PURPOSE, TIER, TIERS, money } from "@/research/labels";
import { Select } from "@/shared/controls";
import "@/styles/st-skills.css";

/** 一个模型接口：哪一家、模型名（一行），接口地址（单占一行） */
function EndpointEditor({ value, onChange }: { value: ResearchEndpoint; onChange: (e: ResearchEndpoint) => void }) {
  return (
    <>
      <span className="st-inline">
        <Select
          variant="field"
          value={value.provider}
          onChange={(v) => {
            const provider = v as ResearchEndpoint["provider"];
            onChange(provider === "anthropic" ? { provider, model: "claude-opus-5-5", baseUrl: null } : { provider, model: "deepseek-flash", baseUrl: "https://api.deepseek.com" });
          }}
        >
          <option value="anthropic">{PROVIDER.anthropic}</option>
          <option value="openai_compatible">{PROVIDER.openai_compatible}</option>
        </Select>
        <input className="pith-field st-grow selectable" value={value.model} onChange={(e) => onChange({ ...value, model: e.target.value })} placeholder="模型名" aria-label="模型名" />
      </span>
      <input
        className="pith-field st-url selectable"
        value={value.baseUrl ?? ""}
        onChange={(e) => onChange({ ...value, baseUrl: e.target.value.trim() ? e.target.value : null })}
        placeholder={value.provider === "anthropic" ? "https://api.anthropic.com（默认）" : "https://api.deepseek.com"}
        aria-label="接口地址"
      />
    </>
  );
}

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
        if (Number.isFinite(n) && n >= 0) onChange(n);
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
  const [draft, setDraft] = useState<ResearchSettings | null>(null);
  const [saving, setSaving] = useState(false);
  useEffect(() => {
    if (s) setDraft(structuredClone(s.settings));
  }, [s]);
  const dirty = !!s && !!draft && JSON.stringify(draft) !== JSON.stringify(s.settings);

  const save = async () => {
    if (!draft) return;
    setSaving(true);
    try {
      put(await api.researchSettingsSet(draft));
      notify("事实调查的设置已保存");
    } catch (e) {
      notify(String(e), "error");
    } finally {
      setSaving(false);
    }
  };
  const setTier = (kind: string, tier: ResearchTier) => draft && setDraft({ ...draft, trust: { tiers: { ...draft.trust.tiers, [kind]: tier } } });
  const tierOf = (kind: string, fallback: ResearchTier) => (draft?.trust.tiers as Record<string, ResearchTier> | undefined)?.[kind] ?? fallback;
  const setPrice = (model: string, which: "input" | "output", v: number, current: { input: number; output: number }) =>
    draft && setDraft({ ...draft, prices: { ...draft.prices, models: { ...draft.prices.models, [model]: { ...current, ...(draft.prices.models[model] ?? {}), [which]: v } } } });
  const missing = s ? s.keys.filter((k) => k.needed && !k.has).map((k) => k.label) : [];

  return (
    <>
      <p className="st-note">调查时，拆问题、写结论用计划模型，读网页、摘证据用执行模型；检索用执行模型那一家的专用搜索，没有就用 Tavily。网页和文件在这台电脑上下载，摘录和数字由 Pith 核对。每次发送前都先列出要发的内容和预计的费用。</p>
      {status.isLoading && (
        <p className="st-empty">
          <LoaderCircle size={14} className="st-spin" />
        </p>
      )}
      {status.error && <p className="st-err selectable">{String(status.error)}</p>}
      {s && draft && (
        <>
          {s.mock && <p className="mdl-mock">开发版、测试用模拟接口：不联网、不花钱。下面的密钥、模型和单价只在换成真接口时用到。</p>}
          {s.ledgerError && (
            <div className="st-err selectable">
              用量账本读不了，为了不超支，现在发不了请求。
              <small>{s.ledgerError}</small>
            </div>
          )}

          <div className="st-rows">
            <div className="st-row">
              <span className="st-k">密钥与上限</span>
              <span className="st-v">
                <span className={missing.length ? "st-warn" : ""}>{missing.length ? `还没有填 ${missing.join("、")} 的密钥` : "要用的密钥都填了"}</span>
                <small className="num">
                  本月花了 {money(s.monthSpentUsd)}，上限 {money(s.budgetUsd)}（所有接口合计）
                </small>
              </span>
              <span className="st-act">
                <button className="pith-link" onClick={onKeys}>
                  去「模型与费用」
                </button>
              </span>
            </div>
          </div>

          <p className="set-h3">模型</p>
          <div className="st-rows">
            <div className="st-row">
              <span className="st-k">计划和结论</span>
              <div className="st-v">
                <EndpointEditor value={draft.planner} onChange={(planner) => setDraft({ ...draft, planner })} />
                <small>拆问题、下结论要准，默认 Claude Opus 5.5。</small>
              </div>
            </div>
            <div className="st-row">
              <span className="st-k">执行</span>
              <div className="st-v">
                <EndpointEditor value={draft.worker} onChange={(worker) => setDraft({ ...draft, worker })} />
                <small>读网页、摘证据用便宜的模型，默认 DeepSeek（deepseek-flash，OpenAI 兼容接口）。</small>
              </div>
            </div>
          </div>

          <p className="set-h3">检索</p>
          <div className="st-rows">
            <div className="st-row">
              <span className="st-k">专用搜索</span>
              <div className="st-v">
                <span className="st-inline">
                  <span className="st-sm">Anthropic 用</span>
                  <Select variant="field" value={draft.dedicatedSearch.anthropic ?? "none"} onChange={(v) => setDraft({ ...draft, dedicatedSearch: { ...draft.dedicatedSearch, anthropic: v } })}>
                    <option value="claude_web_search">Claude 网页搜索（每千次 $10）</option>
                    <option value="none">不用，改用 Tavily</option>
                  </Select>
                </span>
                <small>OpenAI 兼容接口没有专用搜索，用 Tavily。</small>
              </div>
              <span className="st-act">现在用 {ENGINE[s.searchEngine] ?? s.searchEngine}</span>
            </div>
            <div className="st-row">
              <span className="st-k">Tavily 搜索深度</span>
              <div className="st-v">
                <Select variant="field" value={draft.tavilyDepth} onChange={(v) => setDraft({ ...draft, tavilyDepth: v as "basic" | "advanced" })}>
                  <option value="basic">基础（1 点）</option>
                  <option value="advanced">高级（2 点）</option>
                </Select>
              </div>
            </div>
            <div className="st-row">
              <span className="st-k">计划时摸底</span>
              <div className="st-v">
                <span className="st-inline">
                  <input
                    type="number"
                    min={0}
                    max={10}
                    value={draft.planWebSearches}
                    onChange={(e) => setDraft({ ...draft, planWebSearches: Math.max(0, Math.min(10, Number(e.target.value) || 0)) })}
                    className="pith-field pith-field--s st-num"
                    aria-label="计划时摸底搜几次"
                  />
                  <span className="st-sm">次 Claude 网页搜索</span>
                </span>
                <small>计划模型是 Anthropic、专用搜索开着时才搜；0 就是不搜。</small>
              </div>
            </div>
            <div className="st-row">
              <span className="st-k">下载失败时</span>
              <div className="st-v">
                <span className="st-inline">
                  <label className="st-check">
                    <input type="checkbox" className="pith-check" checked={draft.webFetchFallback} onChange={(e) => setDraft({ ...draft, webFetchFallback: e.target.checked })} />
                    改用 Claude 网页抓取
                  </label>
                  <input
                    value={draft.fetchModel}
                    disabled={!draft.webFetchFallback}
                    onChange={(e) => setDraft({ ...draft, fetchModel: e.target.value })}
                    placeholder="claude-haiku-5-5"
                    aria-label="网页抓取用的模型"
                    className="pith-field st-grow selectable"
                  />
                </span>
                <small>网站挡程序、证书太旧这类本机下载不了的网页和 PDF，交给 Claude 抓一次（要 Anthropic 的密钥，没填就不用）。不按次收费，抓到的正文按输入 token 计，用便宜的模型一页通常不到 1 美分；报告里会注明哪些来源是这样拿到的。</small>
              </div>
            </div>
          </div>

          <p className="set-h3">单价</p>
          <p className="st-note">按美元每百万 token 记。DeepSeek 按高峰价记（闲时半价也照高峰价，宁可多记）；Tavily 的免费额度也照价记。</p>
          <div className="st-rows">
            {s.prices.map((p) => (
              <div key={p.role} className="st-row">
                <span className="st-k">{p.role === "planner" ? "计划和结论" : "执行"}</span>
                <span className="st-v">
                  {p.model}
                  {!p.known && !draft.prices.models[p.model] && <small className="st-warn">单价表里没有，按 $10 / $50 记</small>}
                  <span className="st-inline st-sm st-under">
                    <span className="st-pair">
                      输入 $
                      <PriceInput label={`${p.model} 输入单价`} value={draft.prices.models[p.model]?.input ?? p.input} onChange={(v) => setPrice(p.model, "input", v, p)} />
                    </span>
                    <span className="st-pair">
                      输出 $
                      <PriceInput label={`${p.model} 输出单价`} value={draft.prices.models[p.model]?.output ?? p.output} onChange={(v) => setPrice(p.model, "output", v, p)} />
                    </span>
                  </span>
                </span>
              </div>
            ))}
            <div className="st-row">
              <span className="st-k">搜索</span>
              <span className="st-v">
                <span className="st-inline st-sm">
                  <span className="st-pair">
                    Tavily 每点 $
                    <PriceInput label="Tavily 每点的价钱" value={draft.prices.tavilyCreditUsd ?? s.tavilyCreditUsd} onChange={(v) => setDraft({ ...draft, prices: { ...draft.prices, tavilyCreditUsd: v } })} />
                  </span>
                  <span className="st-pair">
                    Claude 网页搜索每次 $
                    <PriceInput label="Claude 网页搜索每次的价钱" value={draft.prices.claudeSearchUsd ?? s.claudeSearchUsd} onChange={(v) => setDraft({ ...draft, prices: { ...draft.prices, claudeSearchUsd: v } })} />
                  </span>
                </span>
              </span>
            </div>
          </div>

          <p className="set-h3">可信度等级表</p>
          <p className="st-note">
            按数据生产者（谁统计的，不是谁转述的）分级，来源和事实照它排序，报告里写明用的是哪张表。现在用的是<b>「{s.trustName}」</b>。
            <button className="pith-link" onClick={() => setDraft({ ...draft, trust: { tiers: {} } })}>
              恢复默认
            </button>
          </p>
          <div className="st-rows">
            {s.trust.map((t) => {
              const tier = tierOf(t.kind, t.defaultTier);
              return (
                <div key={t.kind} className="st-row">
                  <span className="st-k" title={t.hint}>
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
                      {tier !== t.defaultTier && <span className="st-sm">默认「{TIER[t.defaultTier]}」</span>}
                    </span>
                  </span>
                </div>
              );
            })}
          </div>

          <div className="st-bar">
            <button className="pith-button pith-button--s pith-sweep" onClick={() => void save()} disabled={!dirty || saving}>
              {saving ? "在保存…" : "保存设置"}
            </button>
            <button className="pith-button pith-button--s pith-button--quiet" onClick={() => setDraft(structuredClone(s.settings))} disabled={!dirty}>
              还原
            </button>
            {dirty && <span className="st-sm st-warn">有改动还没保存</span>}
          </div>

          <p className="set-h3">最近的调用</p>
          {s.calls.length === 0 ? (
            <p className="st-empty">还没有调用过。</p>
          ) : (
            <div className="st-calls is-scroll">
              {s.calls.map((c, i) => (
                <div key={`${c.at}-${i}`} className={`st-call ${c.mock ? "is-mock" : ""}`} title={c.note ?? undefined}>
                  <span>
                    <b>{PURPOSE[c.purpose] ?? c.purpose}</b>
                    <span className="st-sub num">
                      {when(c.at)} · {PROVIDER[c.provider] ?? c.provider} · {c.model} · {c.kind === "search" ? `${c.searches} 次` : `输入 ${count(c.tokens.input)} / 输出 ${count(c.tokens.output)} token`}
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
