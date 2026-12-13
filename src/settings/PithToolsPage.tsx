import { useEffect, useRef, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Check, CircleAlert, Coins, Copy } from "lucide-react";
import { Switch } from "@/shared/controls";
import { api } from "@/shared/ipc";

const KEY = ["pithToolsMatrix"];
const CLIENTS = [
  ["Claude", "~/Library/Application Support/Claude/claude_desktop_config.json"],
  ["ChatGPT", "Settings › MCP"],
  ["Gemini", "~/.gemini/settings.json"],
] as const;

export function PithToolsPage() {
  const qc = useQueryClient();
  const set = useMutation({
    mutationFn: (args: Parameters<typeof api.pithToolsSet>) => api.pithToolsSet(...args),
    onMutate: () => qc.cancelQueries({ queryKey: KEY }),
    onSuccess: (matrix) => qc.setQueryData(KEY, matrix),
  });
  const query = useQuery({
    queryKey: KEY,
    queryFn: api.pithToolsMatrix,
    refetchInterval: set.isPending ? false : 5000,
  });
  if (!query.data) return query.isError ? <CircleAlert role="img" aria-label="加载失败" /> : null;
  const { families, tools, command } = query.data;
  const json = JSON.stringify({ mcpServers: { pith: { command } } });
  const toml = `[mcp_servers.pith]\ncommand = ${JSON.stringify(command)}`;

  return (
    <>
      <section className="st">
        <h3 className="set-h3">接入</h3>
        <div className="st-rows">
          <div className="st-row pith-mcp-row">
            <span className="st-k">命令</span>
            <code className="st-path selectable">{command}</code>
            <CopyButton label="命令" text={command} />
          </div>
          {CLIENTS.map(([label, location]) => (
            <div className="st-row pith-mcp-row" key={label}>
              <span className="st-k">{label}</span>
              <code className="st-path selectable">{location}</code>
              <CopyButton label={label} text={label === "ChatGPT" ? toml : json} />
            </div>
          ))}
        </div>
      </section>
      <div className="pith-tool-matrix no-swipe">
        {set.isError && <CircleAlert role="img" aria-label="保存失败" />}
        <table aria-label="Pith 工具开关">
          <thead>
            <tr>
              <th scope="col">工具</th>
              {families.map(({ slug, label, seen }) => (
                <th scope="col" key={slug}>
                  <span className="pith-tool-label">
                    {label}
                    {seen && <span className="st-dot is-done" role="img" aria-label="已连接过" />}
                  </span>
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {tools.map((tool) => (
              <tr key={tool.name}>
                <th scope="row">
                  <span className="pith-tool-label">
                    {tool.title}
                    {tool.paid && <Coins className="pith-tool-coins" role="img" aria-label="付费" />}
                  </span>
                  <code className="pith-tool-name">{tool.name}</code>
                </th>
                {tool.cells.map((cell, i) => (
                  <td key={cell.family}>
                    <div className="pith-tool-cell">
                      <Switch
                        title={`${families[i].label} · ${tool.title}`}
                        on={cell.enabled}
                        onChange={(on) => set.mutate([cell.family, tool.name, on])}
                        disabled={set.isPending}
                      />
                      <span className="pith-tool-calls num">{cell.calls > 0 ? cell.calls : ""}</span>
                    </div>
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </>
  );
}

function CopyButton({ label, text }: { label: string; text: string }) {
  const [status, setStatus] = useState<"copied" | "failed" | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text);
      setStatus("copied");
    } catch {
      setStatus("failed");
    }
    clearTimeout(timer.current);
    timer.current = setTimeout(() => setStatus(null), 1400);
  };
  const Icon = status === "copied" ? Check : status === "failed" ? CircleAlert : Copy;
  return (
    <button type="button" className="pith-iconbtn pith-mcp-copy" aria-label={`复制${label}`} onClick={() => void copy()}>
      <Icon aria-hidden="true" />
    </button>
  );
}
