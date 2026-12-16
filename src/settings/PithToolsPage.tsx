import { useEffect, useRef, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { listen } from "@tauri-apps/api/event";
import { Check, CircleAlert, Coins, Copy, Unlink } from "lucide-react";
import { Switch } from "@/shared/controls";
import { api, type McpRemoteView, type OutsideFamily, type PermLevel } from "@/shared/ipc";

const KEY = ["pithToolsMatrix"];
const REMOTE = ["mcpRemoteView"];
const ASKS = ["mcpRemoteAsks"];
const FAMILY: Record<OutsideFamily, string> = {
  claude: "Claude", chatgpt: "ChatGPT", gemini: "Gemini", agy: "AGY", muse: "Muse", other: "其他",
};
const LEVELS: [PermLevel, string][] = [["never", "不给"], ["ask", "先问"], ["auto", "直接"]];
const PAIR_SECONDS = 120;
const CLIENTS = [
  ["Claude", "~/Library/Application Support/Claude/claude_desktop_config.json"],
  ["ChatGPT", "Settings › MCP"],
  ["Gemini", "~/.gemini/settings.json"],
] as const;

/** 出错的小图标（原因放在悬停里，不上界面） */
export function Alert({ label, title }: { label: string; title?: string }) {
  return <span className="pith-remote-error" role="img" aria-label={label} title={title}><CircleAlert aria-hidden="true" /></span>;
}

export function PithToolsPage() {
  const qc = useQueryClient();
  const set = useMutation({
    mutationFn: (args: Parameters<typeof api.pithToolsSet>) => api.pithToolsSet(...args),
    onMutate: () => qc.cancelQueries({ queryKey: KEY }),
    onSuccess: (matrix) => {
      qc.setQueryData(KEY, matrix);
      void qc.invalidateQueries({ queryKey: ["chatContext"] });
      void qc.invalidateQueries({ queryKey: ["chatSkills"] });
    },
  });
  const query = useQuery({
    queryKey: KEY,
    queryFn: api.pithToolsMatrix,
    refetchInterval: set.isPending ? false : 5000,
  });
  if (!query.data) return (
    <>
      <CloudMcp />
      {query.isError && <Alert label="加载失败" title={String(query.error)} />}
    </>
  );
  const { families, tools, chat, command } = query.data;
  const json = JSON.stringify({ mcpServers: { pith: { command } } });
  const toml = `[mcp_servers.pith]\ncommand = ${JSON.stringify(command)}`;

  const row = (tool: (typeof tools)[number]) => (
    <tr key={tool.name}>
      <th scope="row">
        <span className="pith-tool-label">
          {tool.title}
          {tool.paid && <Coins className="pith-tool-coins" role="img" aria-label="付费" />}
        </span>
        <code className="pith-tool-name">{tool.name}</code>
      </th>
      {tool.cells.map((cell) => {
        const label = `${families.find((f) => f.slug === cell.family)?.label} · ${tool.title}`;
        return (
          <td key={cell.family}>
            {cell.level ? (
              <div className="pith-tool-levels" role="group" aria-label={label}>
                {LEVELS.map(([level, name]) => level === "auto" && !cell.auto ? <span key={level} /> : (
                  <button
                    key={level}
                    className={cell.level === level ? "is-on" : ""}
                    aria-pressed={cell.level === level}
                    aria-label={name}
                    title={name}
                    disabled={set.isPending}
                    onClick={() => { if (level !== cell.level) set.mutate([cell.family, tool.name, level]); }}
                  />
                ))}
              </div>
            ) : (
              <div className="pith-tool-cell">
                <Switch title={label} on={cell.enabled} onChange={(on) => set.mutate([cell.family, tool.name, on])} disabled={set.isPending} />
                <span className="pith-tool-calls num">{cell.calls > 0 ? cell.calls : ""}</span>
              </div>
            )}
          </td>
        );
      })}
      {tool.cells.length < families.length && <td colSpan={families.length - tool.cells.length} />}
    </tr>
  );

  return (
    <>
      <CloudMcp />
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
      <div className="st pith-tool-matrix no-swipe">
        {set.isError && <Alert label="保存失败" title={String(set.error)} />}
        <table aria-label="Pith 工具">
          <thead>
            <tr>
              <th scope="col">工具</th>
              {families.map(({ slug, label, seen, client }) => (
                <th scope="col" key={slug}>
                  <span className="pith-tool-label">
                    {label}
                    {seen && <span className="st-dot is-done" role="img" aria-label="已连接过" title={client ?? undefined} />}
                  </span>
                  {slug === "pith" && (
                    <span className="pith-tool-levels" aria-hidden="true">
                      {LEVELS.map(([level, name]) => <span key={level}>{name}</span>)}
                    </span>
                  )}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>{tools.map(row)}</tbody>
          <tbody>
            <tr className="pith-tool-group"><th scope="rowgroup" colSpan={families.length + 1}>对话</th></tr>
            {chat.map(row)}
          </tbody>
        </table>
      </div>
    </>
  );
}

function CloudMcp() {
  const qc = useQueryClient();
  const query = useQuery({
    queryKey: REMOTE,
    queryFn: api.mcpRemoteView,
    refetchInterval: (q) => q.state.data?.pair ? 1000 : 3000,
    refetchIntervalInBackground: true,
  });
  const [draft, setDraft] = useState<string | null>(null);
  const mutate = useMutation({
    mutationFn: (action: () => Promise<unknown>) => action(),
    onMutate: () => qc.cancelQueries({ queryKey: REMOTE }),
    onSettled: async () => {
      await Promise.all([
        qc.invalidateQueries({ queryKey: REMOTE }),
        qc.invalidateQueries({ queryKey: ASKS }),
      ]);
    },
  });
  const remote = query.data;
  const error = mutate.error ?? query.error ?? remote?.error;
  const pair = remote?.pair;
  const left = pair ? Math.max(0, pair.until - Math.floor(Math.max(Date.now(), query.dataUpdatedAt) / 1000)) : 0;
  return (
    <section className="st pith-remote">
      <h3 className="set-h3">云端</h3>
      {error && !remote && <Alert label="加载失败" title={String(error)} />}
      {remote && (
        <>
          <div className="st-rows">
            <div className="pith-remote-controls">
              <div className="pith-remote-switch">
                <Switch label="云端" on={remote.on} disabled={mutate.isPending} onChange={(on) => mutate.mutate(() => api.mcpRemoteSet(on))} />
                {error
                  ? <Alert label="出错" title={String(error)} />
                  : <span
                      className={`st-dot ${remote.state === "on" ? "is-done" : remote.state === "starting" ? "is-run" : ""}`}
                      role="img"
                      aria-label={remote.state === "on" ? "通" : remote.state === "starting" ? "正在连" : "关闭"}
                    />}
              </div>
              <input
                className="pith-field pith-remote-host"
                aria-label="域名"
                value={draft ?? remote.host}
                onChange={(e) => setDraft(e.currentTarget.value)}
                onKeyDown={(e) => { if (e.key === "Enter") e.currentTarget.blur(); }}
                onBlur={(e) => {
                  const host = e.currentTarget.value.trim();
                  setDraft(null);
                  if (host !== remote.host) mutate.mutate(() => api.mcpRemoteHost(host));
                }}
                spellCheck={false}
              />
              <div className="pith-remote-address">
                <code className="st-path selectable">{remote.url}</code>
                <CopyButton label="云端地址" text={remote.url} />
              </div>
            </div>
            <div className="pith-remote-connect">
              {pair && left > 0 ? (
                <div className="pith-remote-pair">
                  <strong className="num">{pair.code}</strong>
                  <progress aria-label="连接倒计时" max={PAIR_SECONDS} value={left} />
                </div>
              ) : (
                <button
                  type="button"
                  className="pith-button pith-button--quiet"
                  disabled={!remote.on || mutate.isPending}
                  onClick={() => mutate.mutate(async () => {
                    const pair = await api.mcpRemotePair();
                    qc.setQueryData<McpRemoteView>(REMOTE, (data) => data && { ...data, pair });
                  })}
                >连接</button>
              )}
            </div>
          </div>
          <McpAskCard />
          {remote.grants.map((g) => (
            <div className="pith-remote-grant" key={g.id}>
              <span className="st-v">{g.name}</span>
              <span className="st-k">{FAMILY[g.family]}</span>
              <time className="st-k num" dateTime={new Date(g.used * 1000).toISOString()}>
                {new Date(g.used * 1000).toLocaleDateString("zh-CN")}
              </time>
              <button
                type="button"
                className="pith-iconbtn pith-mcp-copy"
                aria-label="断开"
                disabled={mutate.isPending}
                onClick={() => mutate.mutate(() => api.mcpRemoteRevoke(g.id))}
              ><Unlink aria-hidden="true" /></button>
            </div>
          ))}
        </>
      )}
    </section>
  );
}

export function McpAskCard({ floating = false }: { floating?: boolean }) {
  const qc = useQueryClient();
  const query = useQuery({
    queryKey: ASKS,
    queryFn: api.mcpRemoteAsks,
    refetchInterval: (q) => q.state.data?.length ? 1000 : false,
  });
  useEffect(() => {
    const off = listen("mcp-ask", () => {
      void qc.invalidateQueries({ queryKey: ASKS });
      void qc.invalidateQueries({ queryKey: REMOTE });
    });
    return () => void off.then((f) => f());
  }, [qc]);
  const answer = useMutation({
    mutationFn: ({ id, allow }: { id: string; allow: boolean }) => api.mcpRemoteAnswer(id, allow),
    onSettled: () => qc.invalidateQueries({ queryKey: ASKS }),
  });
  const ask = query.data?.[0];
  if (!ask) return null;
  return (
    <div className={`pith-remote-ask ${floating ? "is-floating" : ""}`} role="group" aria-label="连接确认">
      <div className="pith-remote-identity">
        <span className="st-v">{ask.name}</span>
        <span className="st-k">{FAMILY[ask.family]}</span>
      </div>
      <strong className="num">{ask.pair}</strong>
      <div className="pith-remote-actions">
        {answer.error && <Alert label="出错" title={String(answer.error)} />}
        <button type="button" className="pith-button pith-button--quiet" disabled={answer.isPending} onClick={() => answer.mutate({ id: ask.id, allow: false })}>拒绝</button>
        <button type="button" className="pith-button" disabled={answer.isPending} onClick={() => answer.mutate({ id: ask.id, allow: true })}>允许</button>
      </div>
    </div>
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
