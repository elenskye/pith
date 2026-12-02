// 排版 Agent（v0.2 W3，decisions/0018）：选学校的规范文档 → 模型提炼要求清单 → 逐条确认 → 选论文 → 模型出文档计划 → 确认 → 确定性排版 → 报告。
// 联网只有「提炼」「出计划」两步，每次发送前都弹确认框（SendConfirm）。规则都在 Rust（src-tauri/src/agent/）。
import { useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { LoaderCircle, Plus } from "lucide-react";
import { api, type FormatExtractPreview } from "@/shared/ipc";
import { usd } from "@/format/labels";
import { Badge, Notice, Page } from "@/format/parts";
import { ExtractSend } from "@/format/SendConfirm";
import { RulesetView } from "@/format/RulesetView";
import { RunView } from "@/format/RunView";

/** 排版页现在看的是哪一层：规范列表 / 一套规范 / 一份论文的计划 */
export type FormatAt = { rulesetId: string | null; runId: string | null };

export function FormatPage({ at, onAt, onSettings }: { at: FormatAt; onAt: (at: FormatAt) => void; onSettings: () => void }) {
  const root = () => onAt({ rulesetId: null, runId: null });
  if (at.rulesetId && at.runId) return <RunView key={at.runId} rulesetId={at.rulesetId} runId={at.runId} onRoot={root} onBack={() => onAt({ rulesetId: at.rulesetId, runId: null })} />;
  if (at.rulesetId) return <RulesetView key={at.rulesetId} id={at.rulesetId} onBack={root} onRun={(runId) => onAt({ rulesetId: at.rulesetId, runId })} onSettings={onSettings} />;
  return <RulesetList onOpen={(rulesetId) => onAt({ rulesetId, runId: null })} onSettings={onSettings} />;
}

function RulesetList({ onOpen, onSettings }: { onOpen: (id: string) => void; onSettings: () => void }) {
  const qc = useQueryClient();
  const list = useQuery({ queryKey: ["formatRulesets"], queryFn: api.formatRulesetsList });
  const status = useQuery({ queryKey: ["agentStatus"], queryFn: api.agentStatus, staleTime: 0 });
  const [preparing, setPreparing] = useState(false);
  const [preview, setPreview] = useState<FormatExtractPreview | null>(null);
  const [error, setError] = useState<string | null>(null);

  const create = async () => {
    setError(null);
    try {
      const paths = await api.pickFormatDocs();
      if (paths.length === 0) return;
      setPreparing(true);
      setPreview(await api.formatExtractPrepare(paths));
    } catch (e) {
      setError(String(e));
    } finally {
      setPreparing(false);
    }
  };

  const s = status.data;
  return (
    <Page
      crumbs={[{ label: "排版" }, { label: "新建规范" }]}
      actions={
        <button onClick={create} disabled={preparing} className="pith-button pith-button--s pith-sweep">
          {preparing ? <LoaderCircle size={13} className="animate-spin" /> : <Plus size={13} />}
          新建规范…
        </button>
      }
    >
      {s && (
        <div className="flex items-center gap-2 text-xs text-muted-foreground tabular-nums">
          {s.mock ? (
            <Badge tone="warn">模拟</Badge>
          ) : (
            <span>
              {usd(s.monthSpentUsd)} / {usd(s.budgetUsd)}
            </span>
          )}
        </div>
      )}
      {s && !s.mock && !s.hasKey && (
        <Notice title="缺密钥">
          <button onClick={onSettings} className="pith-link">
            设置
          </button>
        </Notice>
      )}
      {error && <p className="selectable text-xs whitespace-pre-wrap text-destructive">{error}</p>}
      {list.error && <p className="selectable text-xs text-destructive">{String(list.error)}</p>}

      {preview && (
        <ExtractSend
          preview={preview}
          onSettings={onSettings}
          onClose={() => setPreview(null)}
          onDone={(r) => {
            setPreview(null);
            qc.setQueryData(["formatRuleset", r.id], r);
            qc.invalidateQueries({ queryKey: ["formatRulesets"] });
            onOpen(r.id);
          }}
        />
      )}
    </Page>
  );
}
