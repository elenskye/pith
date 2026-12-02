// 设置 › 技能 › 概念研究（v0.4，decisions/0024；1.2.0 第 6 期照 R1 重画）：用的预设（1.3.4 起，decisions/0051）、专用搜索、PDF 页数上限，
// 技能列表（内置的、用户的、覆盖内置的；在访达里打开技能文件夹），本机模型，最近的调用。点了就存。1.3.5 规则 0：说明不上界面。
import { useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { LoaderCircle } from "lucide-react";
import { api, type ConceptSettings, type LocalStatus } from "@/shared/ipc";
import { useUi } from "@/shared/ui";
import { money } from "@/research/labels";
import { SEARCH_ENGINE } from "@/concept/labels";
import { SlotLine } from "@/settings/SlotLine";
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
  const missing = s.keys.filter((k) => k.needed && !k.has && k.which !== "mathpix" && k.which !== "tavily");
  return (
    <>
      {s.mock && <p className="mdl-mock">模拟</p>}
      {!s.mock && missing.length > 0 && (
        <p className="st-err">
          缺 {missing.map((k) => k.label).join("、")}
          <button className="pith-link" onClick={onKeys}>
            填
          </button>
        </p>
      )}

      <div className="st-rows">
        <SlotLine slot="concept" k="模型" />
        <div className="st-row">
          <span className="st-k">自带搜索</span>
          <div className="st-v">
            <label className="st-check">
              <input type="checkbox" className="pith-check" checked={s.settings.dedicatedSearch} disabled={saving} onChange={(e) => void set({ dedicatedSearch: e.target.checked })} />
              {SEARCH_ENGINE[s.searchEngine] ?? s.searchEngine}
            </label>
          </div>
        </div>
        <div className="st-row">
          <span className="st-k">PDF 上限</span>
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
            <small className="num">Mathpix ${s.mathpixPageUsd} / 页</small>
          </div>
        </div>
      </div>

      <p className="set-h3">技能（{s.skills.length}）</p>
      <div className="st-rows">
        <div className="st-row">
          <span className="st-k">文件夹</span>
          <span className="st-v">
            <span className="st-path selectable">{s.skillsDir}</span>
          </span>
          <span className="st-act">
            <button className="pith-link" onClick={() => void api.conceptSkillsReveal().catch((e) => ui.notify(String(e), "error"))}>
              访达
            </button>
          </span>
        </div>
        {s.skills.map((k) => (
          <div key={k.name} className="st-row">
            <span className="st-k st-id selectable">{k.name}</span>
            <span className="st-v">
              {k.title}
              <span className={`st-tag ${k.origin === "user" ? "is-accent" : ""}`}>{k.overridesBuiltin ? "覆盖内置" : k.origin === "user" ? "用户" : "内置"}</span>
              <small>
                {k.entries.map((e) => ENTRY[e]).join("、")} · {k.steps.map((st) => st.title || st.id).join(" → ")}
              </small>
            </span>
          </div>
        ))}
      </div>
      {s.brokenSkills.length > 0 && (
        <div className="st-err selectable">
          读不了：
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
          <p className="set-h3">最近</p>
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
            <span className={`st-tag ${running ? "is-accent" : ""}`}>{running ? "在运行" : "未运行"}</span>
          </>
        ) : (
          <span className="st-dim">—</span>
        )}
      </span>
    </div>
  );
  return (
    <>
      <p className="set-h3">本机模型</p>
      {st.mode === "mock" && <p className="mdl-mock">模拟</p>}
      {st.issue && <p className="st-err selectable">{st.issue}</p>}
      <div className="st-rows">
        <div className="st-row">
          <span className="st-k">位置</span>
          <span className="st-v">
            <span className="st-path selectable">{st.dir}</span>
          </span>
        </div>
        {st.mode !== "off" && row("向量", st.embedding, st.embeddingRunning)}
        {st.mode !== "off" && row("重排", st.rerank, st.rerankRunning)}
      </div>
    </>
  );
}
