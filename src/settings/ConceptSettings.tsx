// 设置 › 技能 › 概念研究（v0.4，decisions/0024；1.2.0 第 6 期照 R1 重画）：模型（默认 GPT-6.1 Sol，可选 Opus 5.5）、推理深浅、专用搜索、PDF 页数上限、单价，
// 技能列表（内置的、用户的、覆盖内置的；在访达里打开技能文件夹），本机模型，最近的调用。点了就存。
import { useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { LoaderCircle } from "lucide-react";
import { api, type ConceptSettings, type LocalStatus } from "@/shared/ipc";
import { useUi } from "@/shared/ui";
import { money } from "@/research/labels";
import { EFFORT, EFFORTS, MODEL_NAME, SEARCH_ENGINE } from "@/concept/labels";
import "@/styles/st-skills.css";

const ENTRY: Record<string, string> = { chapter: "整章", selection: "划选", question: "问题", concept: "追踪", card: "卡片" };

export function ConceptSettingsSection({ onKeys }: { onKeys: () => void }) {
  const qc = useQueryClient();
  const ui = useUi();
  const status = useQuery({ queryKey: ["conceptStatus"], queryFn: api.conceptStatus, staleTime: 0 });
  const [saving, setSaving] = useState(false);
  const s = status.data;
  if (status.isLoading)
    return (
      <p className="st-empty">
        <LoaderCircle size={14} className="st-spin" />
      </p>
    );
  if (status.error) return <p className="st-err selectable">{String(status.error)}</p>;
  if (!s) return null;
  const set = async (patch: Partial<ConceptSettings>) => {
    setSaving(true);
    try {
      qc.setQueryData(["conceptStatus"], await api.conceptSettingsSet({ ...s.settings, ...patch }));
    } catch (e) {
      ui.notify(String(e), "error");
    } finally {
      setSaving(false);
    }
  };
  const missing = s.keys.filter((k) => k.needed && !k.has && k.which === "openai");
  return (
    <>
      <p className="st-note">读书、做卡片用的模型和联网。每次发送前都先列出要发的段落、步骤和按最坏情况算的费用，你确认了才发；费用和别的技能共用一个月上限。</p>
      {s.mock && <p className="mdl-mock">开发版、测试用模拟接口：不联网、不花钱。下面的设置在换成真接口时用到。</p>}
      {!s.mock && missing.length > 0 && s.provider === "openai" && (
        <p className="st-err">
          还没有填 OpenAI 的密钥。
          <button className="pith-link" onClick={onKeys}>
            去「模型与费用」
          </button>
        </p>
      )}

      <div className="st-rows">
        <div className="st-row">
          <span className="st-k">模型</span>
          <div className="st-v">
            <div className="seg">
              {["gpt-6.1-sol", "claude-opus-5-5"].map((m) => (
                <button key={m} disabled={saving} onClick={() => void set({ model: m })} className={s.settings.model === m ? "is-on" : ""}>
                  {MODEL_NAME[m]}
                  {m === "gpt-6.1-sol" && "（默认）"}
                </button>
              ))}
            </div>
            <small className="num">
              每百万 token：输入 ${s.priceInput}，缓存输入 ${s.priceCached}，输出 ${s.priceOutput}
              {s.settings.model === "gpt-6.1-sol" && `；单次输入超过 ${(s.longContextTokens / 1000).toFixed(0)}K 时，整次按输入 2 倍、输出 1.5 倍算`}
            </small>
          </div>
        </div>
        <div className="st-row">
          <span className="st-k">推理深浅</span>
          <div className="st-v">
            <div className={`seg ${s.provider !== "openai" ? "is-dim" : ""}`}>
              {EFFORTS.map((e) => (
                <button key={e} disabled={saving || s.provider !== "openai"} onClick={() => void set({ effort: e })} className={s.settings.effort === e ? "is-on" : ""}>
                  {EFFORT[e]}
                </button>
              ))}
            </div>
            <small>OpenAI 的 reasoning.effort。推理的 token 也算输出、占每步的输出上限：越深越贵，太深可能写到上限被截断。Opus 5.5 固定用 medium。</small>
          </div>
        </div>
        <div className="st-row">
          <span className="st-k">专用搜索</span>
          <div className="st-v">
            <label className="st-check">
              <input type="checkbox" className="pith-check" checked={s.settings.dedicatedSearch} disabled={saving} onChange={(e) => void set({ dedicatedSearch: e.target.checked })} />
              反方「也上网找」时用模型自带的网页搜索
            </label>
            <small className="num">
              现在用 {SEARCH_ENGINE[s.searchEngine] ?? s.searchEngine}。OpenAI 网页搜索每次 ${s.webSearchUsd}，搜到的内容按输入 token 计；关掉就用 Tavily（要填 Tavily 的密钥）。网页照旧在这台电脑上下载、存快照。
            </small>
          </div>
        </div>
        <div className="st-row">
          <span className="st-k">PDF 页数上限</span>
          <div className="st-v">
            <form
              className="st-inline"
              onSubmit={(e) => {
                e.preventDefault();
                const v = Number(new FormData(e.currentTarget).get("limit"));
                if (Number.isFinite(v)) void set({ pdfPageLimit: Math.round(v) });
              }}
            >
              <input name="limit" type="number" min={1} max={2000} defaultValue={s.settings.pdfPageLimit} className="pith-field pith-field--s st-num" aria-label="PDF 页数上限" />
              <span className="st-sm">页</span>
              <button type="submit" className="pith-link">
                存好
              </button>
            </form>
            <small className="num">超过就提示改用 EPUB；Mathpix 每页 ${s.mathpixPageUsd}。</small>
          </div>
        </div>
      </div>

      <p className="set-h3">技能（{s.skills.length}）</p>
      <p className="st-note">技能是一个文件夹里的 SKILL.md：开头写名字、入口、产出和步骤，正文写每步怎么做。自己的技能放进下面的文件夹；和内置技能同名的，覆盖内置的。</p>
      <div className="st-rows">
        <div className="st-row">
          <span className="st-k">技能文件夹</span>
          <span className="st-v">
            <span className="st-path selectable">{s.skillsDir}</span>
          </span>
          <span className="st-act">
            <button className="pith-link" onClick={() => void api.conceptSkillsReveal().catch((e) => ui.notify(String(e), "error"))}>
              在访达里打开
            </button>
          </span>
        </div>
        {s.skills.map((k) => (
          <div key={k.name} className="st-row">
            <span className="st-k st-id selectable">{k.name}</span>
            <span className="st-v">
              {k.title}
              <span className={`st-tag ${k.origin === "user" ? "is-accent" : ""}`}>{k.overridesBuiltin ? "用户的（覆盖内置的）" : k.origin === "user" ? "用户的" : "内置"}</span>
              <small>{k.description}</small>
              <small>
                入口：{k.entries.map((e) => ENTRY[e]).join("、")} · 步骤：
                {k.steps.map((st) => `${st.title || st.id}${st.kind === "library" ? "（查文献库）" : st.kind === "web" ? "（网页检索）" : ""}${st.optional ? "（可选）" : ""}`).join(" → ")}
              </small>
            </span>
          </div>
        ))}
      </div>
      {s.brokenSkills.length > 0 && (
        <div className="st-err selectable">
          这些技能读不了（格式不对），没有列进来：
          <ul>
            {s.brokenSkills.map((b, i) => (
              <li key={i}>
                {b.folder}：{b.error}
              </li>
            ))}
          </ul>
        </div>
      )}

      <LocalModels />

      {s.calls.length > 0 && (
        <>
          <p className="set-h3">最近的调用</p>
          <div className="st-calls">
            {s.calls.map((c, i) => (
              <div key={i} className={`st-call ${c.mock ? "is-mock" : ""}`}>
                <span>
                  <b>{c.model}</b>
                  <span className="st-sub num">
                    {c.at.replace("T", " ").slice(0, 16)} · {c.provider}
                    {c.note && ` · ${c.note}`}
                  </span>
                </span>
                <span className="st-call-cost num">{c.mock ? "模拟" : money(c.costUsd)}</span>
              </div>
            ))}
          </div>
        </>
      )}
    </>
  );
}

/** 本机模型（~/Documents/LLM 里的向量和重排）：只显示状态。Pith 只读那个文件夹，用到时才启动，闲置 15 分钟自己停 */
function LocalModels() {
  const q = useQuery({ queryKey: ["localStatus"], queryFn: api.localStatus, staleTime: 0 });
  const st: LocalStatus | undefined = q.data;
  if (!st) return null;
  const row = (label: string, m: LocalStatus["embedding"], running: boolean) => (
    <div className="st-row">
      <span className="st-k">{label}</span>
      <span className="st-v">
        {m ? (
          <>
            {m.name}
            <span className={`st-tag ${running ? "is-accent" : ""}`}>{running ? "在运行" : "没在运行，用到时启动"}</span>
          </>
        ) : (
          <span className="st-dim">清单里没有</span>
        )}
      </span>
    </div>
  );
  return (
    <>
      <p className="set-h3">本机模型</p>
      <p className="st-note">「问这本书」按意思找段落、反方挑相关的片段时用：向量模型把段落变成向量，重排模型给候选段落打分。都在这台电脑上算，不联网、不花钱；用到时才启动，闲置 15 分钟自己停。</p>
      {st.mode === "mock" && <p className="mdl-mock">现在用的是模拟的本机模型（测试用）。</p>}
      {st.issue && <p className="st-err selectable">{st.issue}</p>}
      <div className="st-rows">
        <div className="st-row">
          <span className="st-k">位置</span>
          <span className="st-v">
            <span className="st-path selectable">{st.dir}</span>
          </span>
        </div>
        {st.mode !== "off" && row("向量模型", st.embedding, st.embeddingRunning)}
        {st.mode !== "off" && row("重排模型", st.rerank, st.rerankRunning)}
      </div>
    </>
  );
}
