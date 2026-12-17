import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Coins, RotateCcw } from "lucide-react";
import { Alert, GroupToggle, useOpenGroups } from "@/settings/PithToolsPage";
import { Switch } from "@/shared/controls";
import { api } from "@/shared/ipc";

const KEY = ["engineToolsMatrix"];

export function EngineToolsPage() {
  const qc = useQueryClient();
  const [open, toggle] = useOpenGroups("set.engineTools.open");
  const update = useMutation({
    mutationFn: (args: Parameters<typeof api.engineToolsSet> | null) =>
      args ? api.engineToolsSet(...args) : api.engineToolsReset(),
    onMutate: () => qc.cancelQueries({ queryKey: KEY }),
    onSuccess: (matrix) => qc.setQueryData(KEY, matrix),
    // 整组改到一半出错：后端已把能改回的改回，这里重读显示真实状态
    onError: () => qc.invalidateQueries({ queryKey: KEY }),
  });
  const query = useQuery({
    queryKey: KEY,
    queryFn: api.engineToolsMatrix,
    enabled: !update.isPending,
    staleTime: 5000,
    refetchInterval: update.isPending ? false : 5000,
  });
  if (query.data?.problem || (!query.data && query.isError)) {
    return <Alert label="加载失败" title={query.data?.problem ?? undefined} />;
  }
  if (!query.data) return null;
  const { callers, groups, services, warning } = query.data;

  return (
    <>
      <div className="pith-tool-toolbar">
        {services.map(({ title, engine, service, spent, limit }) => (
          <div className="pith-tool-service" key={`${engine}/${service}`}>
            <span>{title}</span>
            <span className="num">${spent.toFixed(2)} / ${limit}</span>
          </div>
        ))}
        {warning && <Alert label="开关文件读不了" title={warning} />}
        {update.isError && <Alert label="保存失败" title={String(update.error)} />}
        {query.isError && <Alert label="刷新失败" title={String(query.error)} />}
        <button
          type="button"
          className="pith-iconbtn pith-tool-reset"
          aria-label="恢复默认"
          disabled={update.isPending}
          onClick={() => update.mutate(null)}
        >
          <RotateCcw aria-hidden="true" />
        </button>
      </div>
      <div className="pith-tool-matrix no-swipe">
        <table aria-label="引擎工具开关">
          <thead>
            <tr>
              <th />
              {callers.map(({ id, name }) => <th key={id} scope="col">{name}</th>)}
            </tr>
          </thead>
          {groups.map((group) => (
            <tbody key={group.engine}>
              <tr className="pith-tool-group">
                <th scope="rowgroup">
                  <GroupToggle title={group.title} count={group.tools.length} open={open.includes(group.engine)} onToggle={() => toggle(group.engine)} />
                </th>
                {callers.map(({ id, name }, i) => {
                  const cells = group.tools.map((tool) => tool.cells[i]).filter((cell) => !cell.locked);
                  return (
                    <td key={id}>
                      <Switch
                        label={`${name} · ${group.title}`}
                        on={cells.length > 0 && cells.every((cell) => cell.on)}
                        onChange={(on) => update.mutate([id, group.engine, on])}
                        disabled={update.isPending || cells.length === 0}
                      />
                    </td>
                  );
                })}
              </tr>
              {open.includes(group.engine) && group.tools.map((tool) => (
                <tr key={tool.name}>
                  <th scope="row">
                    <span className="pith-tool-label">
                      {tool.title}
                      {tool.paid && <Coins className="pith-tool-coins" role="img" aria-label="付费" />}
                    </span>
                    <code className="pith-tool-name">{tool.name}</code>
                  </th>
                  {tool.cells.map((cell, i) => (
                    <td key={cell.caller}>
                      <div className="pith-tool-cell">
                        <Switch
                          label={`${callers[i].name} · ${tool.title}`}
                          on={cell.on}
                          onChange={(on) => update.mutate([cell.caller, tool.name, on])}
                          disabled={update.isPending || cell.locked}
                        />
                        <span className="pith-tool-calls num">{cell.calls > 0 ? cell.calls : ""}</span>
                      </div>
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          ))}
        </table>
      </div>
    </>
  );
}
