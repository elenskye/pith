// 设置 › 技能 › 排版（decisions/0018；1.2.0 第 6 期照 R1 重画）：模型与单价、论文发送方式、最近的调用。
// 密钥和月上限在「设置 › 模型与费用」，所有接口合计（decisions/0023、0036）。发送方式点了就存。
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { LoaderCircle } from "lucide-react";
import { api, type FormatMode } from "@/shared/ipc";
import { useUi } from "@/shared/ui";
import { count, MODE, MODE_HINT, modelName, PURPOSE, usd, when } from "@/format/labels";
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
      <p className="st-note">「排版」里提炼要求清单、生成文档计划这两步要用模型。只在你点「发送」时，把确认框里列出的内容发到 api.anthropic.com；排版和核对都在这台电脑上做。</p>
      {status.isLoading && (
        <p className="st-empty">
          <LoaderCircle size={14} className="st-spin" />
        </p>
      )}
      {s && (
        <>
          {s.mock && <p className="mdl-mock">开发版、测试用模拟模型：不联网、不花钱。下面的密钥和上限只在换成真模型时用到。</p>}
          {s.ledgerError && (
            <div className="st-err selectable">
              用量账本读不了，为了不超支，现在发不了请求。
              <small>{s.ledgerError}</small>
            </div>
          )}

          <div className="st-rows">
            <div className="st-row">
              <span className="st-k">模型</span>
              <span className="st-v">
                {modelName(s.model)}
                <small className="num">
                  每百万 token：输入 ${s.priceInput}，输出 ${s.priceOutput}
                </small>
              </span>
            </div>
            <div className="st-row">
              <span className="st-k">密钥与上限</span>
              <span className="st-v">
                <span className={s.hasKey ? "" : "st-warn"}>{s.hasKey ? "Anthropic 的密钥填了" : "还没有填 Anthropic 的密钥"}</span>
                <small className="num">
                  本月花了 {usd(s.monthSpentUsd)}，上限 {usd(s.budgetUsd)}（所有接口合计）
                </small>
              </span>
              <span className="st-act">
                <button className="pith-link" onClick={onKeys}>
                  去「模型与费用」
                </button>
              </span>
            </div>
            <div className="st-row">
              <span className="st-k">论文发送方式</span>
              <div className="st-v">
                <div className="st-choices">
                  {(["brief", "full"] as FormatMode[]).map((m) => (
                    <label key={m} className="st-choice">
                      <input type="radio" name="agent-send-mode" className="pith-radio" checked={s.sendMode === m} disabled={saveMode.isPending} onChange={() => saveMode.mutate(m)} />
                      <span>
                        {MODE[m]}
                        {m === "brief" && <span className="st-tag">默认</span>}
                        <small>{MODE_HINT[m]}</small>
                      </span>
                    </label>
                  ))}
                </div>
                <small>生成文档计划时给模型看论文的哪些内容。两种排出来的结果相当，「全文」约贵两三倍；每次发送前的确认框会写明用的是哪种。</small>
              </div>
            </div>
          </div>

          {error && <p className="st-err st-pre selectable">{String(error)}</p>}

          <p className="set-h3">最近的调用</p>
          {s.calls.length === 0 ? (
            <p className="st-empty">还没有调用过模型。</p>
          ) : (
            <div className="st-calls">
              {s.calls.map((c, i) => (
                <div key={`${c.at}-${i}`} className={`st-call ${c.mock ? "is-mock" : ""}`} title={c.note ?? undefined}>
                  <span>
                    <b>{PURPOSE[c.purpose] ?? c.purpose}</b>
                    <span className="st-sub num">
                      {when(c.at)} · {modelName(c.model)} · 输入 {count(c.tokens.input)} / 输出 {count(c.tokens.output)} token
                    </span>
                  </span>
                  <span className="st-call-cost num">
                    {c.mock ? "模拟" : usd(c.costUsd)}
                    {c.estimated && (
                      <span className="st-tag is-warn" title="中断或出错，拿不到确切用量，按估计记（宁多勿少）">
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
