// 设置 › 技能 › 排版（decisions/0018；1.2.0 第 6 期照 R1 重画）：用的预设（1.3.4 起，decisions/0051）、论文发送方式、最近的调用。
// 密钥在「设置 › API 接口」，月上限在「用量与费用」，所有接口合计（decisions/0023、0036）。发送方式点了就存。
// 1.3.5 规则 0：说明不上界面——两种发送方式发什么见 format/labels 的 MODE_HINT（确认框里还写着）。
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { LoaderCircle } from "lucide-react";
import { api, type FormatMode } from "@/shared/ipc";
import { useUi } from "@/shared/ui";
import { count, MODE, modelName, PURPOSE, usd, when } from "@/format/labels";
import { SlotLine } from "@/settings/SlotLine";
import "@/styles/st-skills.css";

export function AgentSettingsSection({ onKeys }: { onKeys: () => void }) {
  const qc = useQueryClient();
  const { notify } = useUi();
  const status = useQuery({ queryKey: ["agentStatus"], queryFn: api.agentStatus, staleTime: 0 });
  const s = status.data;
  const saveMode = useMutation({
    mutationFn: (mode: FormatMode) => api.agentSendModeSet(mode),
    onSuccess: (st) => qc.setQueryData(["agentStatus"], st),
    onError: (e) => notify(String(e), "error"),
  });
  const error = status.error;

  return (
    <>
      {status.isLoading && (
        <p className="st-empty">
          <LoaderCircle size={14} className="st-spin" />
        </p>
      )}
      {s && (
        <>
          {s.mock && <p className="mdl-mock">模拟</p>}
          {s.ledgerError && (
            <div className="st-err selectable">
              账本读不了
              <small>{s.ledgerError}</small>
            </div>
          )}

          <div className="st-rows">
            <SlotLine slot="format" k="模型" />
            {!s.hasKey && (
              <div className="st-row">
                <span className="st-k">密钥</span>
                <span className="st-v st-warn">缺</span>
                <span className="st-act">
                  <button className="pith-link" onClick={onKeys}>
                    填
                  </button>
                </span>
              </div>
            )}
            <div className="st-row">
              <span className="st-k">发送</span>
              <div className="st-v">
                <div className="st-choices">
                  {(["brief", "full"] as FormatMode[]).map((m) => (
                    <label key={m} className="st-choice">
                      <input type="radio" name="agent-send-mode" className="pith-radio" checked={s.sendMode === m} disabled={saveMode.isPending} onChange={() => saveMode.mutate(m)} />
                      <span>
                        {MODE[m]}
                        {m === "brief" && <span className="st-tag">默认</span>}
                      </span>
                    </label>
                  ))}
                </div>
              </div>
            </div>
          </div>

          {error && <p className="st-err st-pre selectable">{String(error)}</p>}

          {s.calls.length > 0 && <p className="set-h3">最近</p>}
          {s.calls.length === 0 ? null : (
            <div className="st-calls">
              {s.calls.map((c, i) => (
                <div key={`${c.at}-${i}`} className={`st-call ${c.mock ? "is-mock" : ""}`} title={c.note ?? undefined}>
                  <span>
                    <b>{PURPOSE[c.purpose] ?? c.purpose}</b>
                    <span className="st-sub num">
                      {when(c.at)} · {modelName(c.model)} · {count(c.tokens.input)} → {count(c.tokens.output)}
                    </span>
                  </span>
                  <span className="st-call-cost num">
                    {c.mock ? "模拟" : usd(c.costUsd)}
                    {c.estimated && (
                      <span className="st-tag is-warn">
                        估计
                      </span>
                    )}
                    {c.note && !c.estimated && (
                      <span className="st-tag is-accent" title={c.note}>
                        备注
                      </span>
                    )}
                  </span>
                </div>
              ))}
            </div>
          )}
        </>
      )}
      {!s && error && <p className="st-err st-pre selectable">{String(error)}</p>}
    </>
  );
}
