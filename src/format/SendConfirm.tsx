// 每次把内容发给模型之前的确认框（提炼要求、文档计划共用）：列出要发什么、发给谁、预计多少钱；
// 用户点「发送」才调用，发送中显示进度和「停止」，出错把后端的原因原样显示；退出用 Esc 或右上角 ×。
import { useEffect, useRef, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { listen } from "@tauri-apps/api/event";
import { LoaderCircle, Send, Square } from "lucide-react";
import { api, type AgentEstimate, type AgentProgress, type FormatExtractPreview, type FormatMode, type FormatPlanPreview, type FormatRulesetView, type FormatRunView } from "@/shared/ipc";
import { Modal } from "@/shared/ui";
import { useNav } from "@/app/nav";
import { count, MODE, modelName, usd } from "@/format/labels";
import { Badge, Notice } from "@/format/parts";

type Props<T> = {
  /** 这次调用做什么，如「提炼要求」 */
  purpose: string;
  estimate: AgentEstimate;
  mock: boolean;
  hasKey: boolean;
  /** 要发的内容 */
  children: React.ReactNode;
  preparing?: boolean;
  run: () => Promise<T>;
  onDone: (result: T) => void;
  onClose: () => void;
  /** 去「设置 › API 接口」 */
  onSettings: () => void;
};

function SendDialog<T>({ purpose, estimate, mock, hasKey, children, preparing, run, onDone, onClose, onSettings }: Props<T>) {
  const nav = useNav();
  const qc = useQueryClient();
  const [phase, setPhase] = useState<"confirm" | "sending" | "error">("confirm");
  const [progress, setProgress] = useState<AgentProgress | null>(null);
  const [seconds, setSeconds] = useState(0);
  const [stopping, setStopping] = useState(false);
  const [error, setError] = useState("");
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  // 发送中：听进度事件、数秒
  useEffect(() => {
    if (phase !== "sending") return;
    const un = listen<AgentProgress>("agent-progress", (e) => setProgress(e.payload));
    const timer = setInterval(() => setSeconds((s) => s + 1), 1000);
    return () => {
      clearInterval(timer);
      un.then((f) => f());
    };
  }, [phase]);

  const noKey = !mock && !hasKey;
  const overBudget = !mock && !estimate.withinBudget;
  // 1.3.5 审查：发给「Word 排版」那一格的预设的接口（以前写死 Anthropic，实际可能发给 DeepSeek）
  const who = `${estimate.provider} 的 ${modelName(estimate.model)}`;

  const send = async () => {
    setPhase("sending");
    try {
      const r = await run();
      // 账本多了一行
      qc.invalidateQueries({ queryKey: ["agentStatus"] });
      if (alive.current) onDone(r);
    } catch (e) {
      // 出错、中途停止也可能已经产生费用
      qc.invalidateQueries({ queryKey: ["agentStatus"] });
      if (!alive.current) return;
      setError(String(e));
      setPhase("error");
    }
  };

  const stop = () => {
    setStopping(true);
    void api.formatCancel();
  };

  const title = phase === "error" ? `${purpose}：出错` : mock ? purpose : `发给 ${who}？`;

  return (
    // 估价完成前先留着确认框；发送中只能点「停止」。
    <Modal title={title} onClose={preparing || phase === "sending" ? () => {} : onClose} width="w-[32rem]">
      {phase === "error" ? (
        <>
          <p className="selectable t-small leading-relaxed whitespace-pre-wrap text-destructive">{error}</p>
        </>
      ) : (
        <div className="space-y-3 t-small">
          {mock && <Badge tone="warn">模拟</Badge>}

          <div>
            <p className="mb-1 font-medium">要发的内容</p>
            <fieldset disabled={phase === "sending"} className="min-w-0 rounded-md border px-3 py-2">{children}</fieldset>
          </div>

          <div>
            <p className="mb-1 font-medium">费用</p>
            {mock ? (
              <p className="text-muted-foreground">—</p>
            ) : (
              <>
                <p>
                  约 <span className="font-medium tabular-nums">{usd(estimate.typicalUsd)}</span> · 最多 <span className="tabular-nums">{usd(estimate.maxUsd)}</span>
                </p>
                <p className="text-muted-foreground tabular-nums">
                  本月 {usd(estimate.monthSpentUsd)} / {usd(estimate.budgetUsd)}
                </p>
              </>
            )}
          </div>

          {noKey && (
            <Notice tone="danger" title={`缺 ${estimate.provider} 密钥`}>
              <button onClick={onSettings} className="pith-link">
                设置
              </button>
            </Notice>
          )}
          {overBudget && (
            <Notice tone="danger" title="超出月上限">
              <button onClick={() => nav.openSettings("usage")} className="pith-link">
                设置
              </button>
            </Notice>
          )}

          {phase === "sending" ? (
            <div className="flex items-center gap-2 rounded-md bg-muted px-3 py-2">
              <LoaderCircle size={14} className="shrink-0 st-spin text-muted-foreground" />
              <span className="min-w-0 flex-1 tabular-nums">
                {stopping ? "停止中" : progressText(progress, mock)}
                <span className="ml-2 text-muted-foreground">{seconds} 秒</span>
              </span>
              <button onClick={stop} disabled={stopping} className="pith-button pith-button--quiet pith-button--s shrink-0">
                <Square size={11} />
                停止
              </button>
            </div>
          ) : (
            <div className="flex justify-end gap-2 pt-1">
              <button onClick={send} disabled={preparing || noKey || overBudget} className="pith-button pith-button--s pith-sweep">
                <Send size={12} />
                发送
              </button>
            </div>
          )}
        </div>
      )}
    </Modal>
  );
}

function progressText(p: AgentProgress | null, mock: boolean): string {
  if (p && p.outputChars > 0) return `收到 ${count(p.outputChars)} 字`;
  if (p && p.thinkingChars > 0) return `思考 ${count(p.thinkingChars)} 字`;
  return mock ? "模拟" : "已发送";
}

/** 提炼要求：把选的规范文档发给模型 */
export function ExtractSend({ preview, onDone, onClose, onSettings }: { preview: FormatExtractPreview; onDone: (r: FormatRulesetView) => void; onClose: () => void; onSettings: () => void }) {
  const total = preview.docs.reduce((n, d) => n + d.chars, 0);
  return (
    <SendDialog purpose="提炼要求" estimate={preview.estimate} mock={preview.mock} hasKey={preview.hasKey} run={() => api.formatExtractRun(preview.ticket)} onDone={onDone} onClose={onClose} onSettings={onSettings}>
      <ul className="space-y-1">
        {preview.docs.map((d) => (
          <li key={d.label} className="flex items-baseline gap-2">
            <span className="w-6 shrink-0 font-mono text-muted-foreground">{d.label}</span>
            <span className="selectable min-w-0 flex-1 break-all">{d.name}</span>
            <span className="shrink-0 text-muted-foreground tabular-nums">{count(d.chars)} 字</span>
          </li>
        ))}
      </ul>
      <p className="mt-1.5 border-t pt-1.5 text-muted-foreground">
        {preview.docs.length} 份 · <span className="tabular-nums">{count(total)}</span> 字
      </p>
    </SendDialog>
  );
}

/** 文档计划：把论文按选的方式发给模型 */
export function PlanSend({ preview: initial, onDone, onClose, onSettings }: { preview: FormatPlanPreview; onDone: (r: FormatRunView) => void; onClose: () => void; onSettings: () => void }) {
  const [preview, setPreview] = useState(initial);
  const [preparing, setPreparing] = useState(false);
  const [error, setError] = useState("");
  const changeMode = async (mode: FormatMode) => {
    if (mode === preview.mode || preparing) return;
    setPreparing(true);
    setError("");
    try {
      setPreview(await api.formatPlanPrepare(preview.rulesetId, preview.path, mode));
    } catch (e) {
      setError(String(e));
    } finally {
      setPreparing(false);
    }
  };

  return (
    <SendDialog purpose="生成文档计划" estimate={preview.estimate} mock={preview.mock} hasKey={preview.hasKey} preparing={preparing} run={() => api.formatPlanRun(preview.ticket)} onDone={onDone} onClose={onClose} onSettings={onSettings}>
      <dl className="grid grid-cols-[4.5rem_minmax(0,1fr)] gap-x-2 gap-y-1">
        <dt className="text-muted-foreground">论文</dt>
        <dd className="selectable break-all">{preview.thesisName}</dd>
        <dt className="text-muted-foreground">发送方式</dt>
        <dd>
          <div className="seg seg-sm" role="group" aria-label="发送方式" aria-busy={preparing}>
            {(["brief", "full"] as const).map((mode) => (
              <button key={mode} className={mode === preview.mode ? "is-on" : ""} aria-pressed={mode === preview.mode} disabled={preparing} onClick={() => void changeMode(mode)}>
                {MODE[mode]}
              </button>
            ))}
          </div>
        </dd>
        <dt className="text-muted-foreground">论文大小</dt>
        <dd className="tabular-nums">
          {count(preview.paragraphs)} 段 · {count(preview.totalChars)} 字
        </dd>
      </dl>
      <p className="mt-1.5 border-t pt-1.5">
        发出 <span className="font-medium tabular-nums">{count(preview.sentChars)}</span> 字
      </p>
      {error && <p className="mt-1.5 selectable whitespace-pre-wrap text-destructive">{error}</p>}
    </SendDialog>
  );
}
