// 事实调查每次发送前的确认框（decisions/0020「流程」第 10 条）：计划前一次、确认计划后一次。
// 列出要发什么、发给谁、预计多少钱；用户点「发送」才联网。拆问题这一步在框里等结果（可以停止）；执行在后台做，框直接关掉。
import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { LoaderCircle, Send, Square } from "lucide-react";
import { api, type ResearchEstimate, type ResearchExecutePreview, type ResearchPlanPreview, type ResearchProgress, type ResearchRunView } from "@/shared/ipc";
import { Modal } from "@/shared/ui";
import { Badge, Notice } from "@/format/parts";
import { modelName } from "@/format/labels";
import { ENGINE, PROVIDER, STAGE, money } from "@/research/labels";

function EstimateBox({ estimate, mock }: { estimate: ResearchEstimate; mock: boolean }) {
  return (
    <div>
      <p className="mb-1 font-medium">费用</p>
      <table className="w-full text-left">
        <tbody>
          {estimate.lines.map((l) => (
            <tr key={l.label} className="border-b border-border/60">
              <td className="py-1 pr-2">{l.label}</td>
              <td className="py-1 pr-2 text-right text-muted-foreground tabular-nums">{l.count > 1 ? `${l.count} 次` : ""}</td>
              <td className="py-1 text-right whitespace-nowrap tabular-nums">
                约 {money(l.typicalUsd)} <span className="text-muted-foreground">/ 最多 {money(l.maxUsd)}</span>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      {!mock && (
        <p className="mt-1 tabular-nums">
          合计约 <span className="font-medium">{money(estimate.typicalUsd)}</span> · 最多 {money(estimate.maxUsd)}
          <span className="ml-2 text-muted-foreground">
            本月 {money(estimate.monthSpentUsd)} / {money(estimate.budgetUsd)}
          </span>
        </p>
      )}
    </div>
  );
}

function MissingKeys({ keys, onSettings }: { keys: string[]; onSettings: () => void }) {
  if (keys.length === 0) return null;
  return (
    <Notice tone="danger" title={`缺 ${keys.join("、")} 密钥`}>
      <button onClick={onSettings} className="pith-link">
        设置
      </button>
    </Notice>
  );
}

/** 新问题：确认后让模型拆成子问题（在框里等，几十秒到几分钟） */
export function PlanSend({ preview, onDone, onClose, onSettings }: { preview: ResearchPlanPreview; onDone: (v: ResearchRunView) => void; onClose: () => void; onSettings: () => void }) {
  const [phase, setPhase] = useState<"confirm" | "sending" | "error">("confirm");
  const [progress, setProgress] = useState<ResearchProgress | null>(null);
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
  useEffect(() => {
    if (phase !== "sending") return;
    const un = listen<ResearchProgress>("research-progress", (e) => e.payload.uid === null && setProgress(e.payload));
    const timer = setInterval(() => setSeconds((s) => s + 1), 1000);
    return () => {
      clearInterval(timer);
      un.then((f) => f());
    };
  }, [phase]);

  const blocked = preview.missingKeys.length > 0 || (!preview.mock && !preview.estimate.withinBudget);
  const send = async () => {
    setPhase("sending");
    try {
      const v = await api.researchPlanRun(preview.ticket);
      if (alive.current) onDone(v);
    } catch (e) {
      if (!alive.current) return;
      setError(String(e));
      setPhase("error");
    }
  };
  const who = `${PROVIDER[preview.provider] ?? preview.provider} 的 ${modelName(preview.model)}`;

  return (
    <Modal title={phase === "error" ? "拆问题：出错" : preview.mock ? "拆问题" : `发给 ${who}？`} onClose={phase === "sending" ? () => {} : onClose} width="w-[34rem]">
      {phase === "error" ? (
        <>
          <p className="selectable text-xs leading-relaxed whitespace-pre-wrap text-destructive">{error}</p>
        </>
      ) : (
        <div className="space-y-3 text-xs">
          {preview.mock && <Badge tone="warn">模拟</Badge>}
          <div>
            <p className="mb-1 font-medium">要发的内容</p>
            <div className="selectable max-h-40 overflow-y-auto rounded-md border px-3 py-2 whitespace-pre-wrap">{preview.question}</div>
            <p className="mt-1 text-muted-foreground tabular-nums">{preview.chars} 字{preview.webSearches > 0 ? ` · 网页搜索 ≤ ${preview.webSearches} 次` : ""}</p>
          </div>
          <EstimateBox estimate={preview.estimate} mock={preview.mock} />
          <MissingKeys keys={preview.missingKeys} onSettings={onSettings} />
          {!preview.mock && !preview.estimate.withinBudget && <Notice tone="danger" title="超出月上限" />}
          {phase === "sending" ? (
            <div className="flex items-center gap-2 rounded-md bg-muted px-3 py-2">
              <LoaderCircle size={14} className="shrink-0 animate-spin text-muted-foreground" />
              <span className="min-w-0 flex-1 tabular-nums">
                {stopping ? "停止中" : (progress?.message ?? "已发送")}
                <span className="ml-2 text-muted-foreground">{seconds} 秒</span>
              </span>
              <button
                onClick={() => {
                  setStopping(true);
                  void api.researchCancel();
                }}
                disabled={stopping}
                className="pith-button pith-button--quiet pith-button--s shrink-0"
              >
                <Square size={11} />
                停止
              </button>
            </div>
          ) : (
            <div className="flex justify-end gap-2 pt-1">
              <button onClick={send} disabled={blocked} className="pith-button pith-button--s pith-sweep">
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

/** 确认计划后：开始（或接着）检索 → 下载 → 摘证据 → 核对 → 结论 → 报告。在后台做，框马上关 */
export function ExecuteSend({ preview, onStarted, onClose, onSettings }: { preview: ResearchExecutePreview; onStarted: () => void; onClose: () => void; onSettings: () => void }) {
  const [error, setError] = useState<string | null>(null);
  const [starting, setStarting] = useState(false);
  const resume = preview.stage !== "search";
  const start = async () => {
    setStarting(true);
    setError(null);
    try {
      await api.researchExecute(preview.uid, preview.ticket);
      onStarted();
    } catch (e) {
      setError(String(e));
      setStarting(false);
    }
  };
  return (
    <Modal title={resume ? `从「${STAGE[preview.stage]}」接着做？` : "开始调查？"} onClose={onClose} width="w-[34rem]">
      <div className="space-y-3 text-xs">
        {preview.mock ? (
          <Badge tone="warn">模拟</Badge>
        ) : (
          <p className="text-muted-foreground">
            {ENGINE[preview.searchEngine] ?? preview.searchEngine} · {modelName(preview.workerModel)} · {modelName(preview.plannerModel)}
          </p>
        )}
        <div>
          <p className="mb-1 font-medium">要做的</p>
          <ul className="list-disc space-y-0.5 rounded-md border py-2 pr-3 pl-7">
            {!resume && (
              <li>
                {preview.subQuestions} 个子问题 · {preview.queries} 次搜索
              </li>
            )}
            <li>≤ {preview.maxSources} 个来源{preview.manualSources > 0 ? `（手动 ${preview.manualSources}）` : ""}</li>
          </ul>
        </div>
        <EstimateBox estimate={preview.estimate} mock={preview.mock} />
        {preview.mayStop && <Notice title="可能超出月上限" />}
        <MissingKeys keys={preview.missingKeys} onSettings={onSettings} />
        {error && <p className="selectable whitespace-pre-wrap text-destructive">{error}</p>}
        <div className="flex justify-end gap-2 pt-1">
          <button onClick={start} disabled={starting || preview.missingKeys.length > 0} className="pith-button pith-button--s pith-sweep">
            {starting ? <LoaderCircle size={12} className="animate-spin" /> : <Send size={12} />}
            {resume ? "接着做" : "开始"}
          </button>
        </div>
      </div>
    </Modal>
  );
}
