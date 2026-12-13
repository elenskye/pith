import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { CircleAlert, Coins, RotateCcw } from "lucide-react";
import { Switch } from "@/shared/controls";
import { api } from "@/shared/ipc";

const KEY = ["engineToolsMatrix"];

export function EngineToolsPage() {
  const qc = useQueryClient();
  const update = useMutation({
    mutationFn: (args: Parameters<typeof api.engineToolsSet> | null) =>
      args ? api.engineToolsSet(...args) : api.engineToolsReset(),
    onMutate: () => qc.cancelQueries({ queryKey: KEY }),
    onSuccess: (matrix) => qc.setQueryData(KEY, matrix),
  });
  const query = useQuery({
    queryKey: KEY,
    queryFn: api.engineToolsMatrix,
    enabled: !update.isPending,
    staleTime: 5000,
    refetchInterval: update.isPending ? false : 5000,
  });
  if (query.data?.problem || (!query.data && query.isError)) {
    return <CircleAlert role="img" aria-label="加载失败" />;
  }
  if (!query.data) return null;
  const { callers, groups, services, warning } = query.data;

  return (
    <>
      <div className="pith-tool-toolbar">
        {services.map(({ engine, service, spent, limit }) => (
          <div className="pith-tool-service" key={`${engine}/${service}`}>
            <span>{service}</span>
            <span className="num">${spent.toFixed(2)} / ${limit}</span>
          </div>
        ))}
        {warning && <CircleAlert role="img" aria-label="开关文件读不了" />}
        {update.isError && <CircleAlert role="img" aria-label="保存失败" />}
        {query.isError && <CircleAlert role="img" aria-label="刷新失败" />}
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
                <th scope="rowgroup">{group.title}</th>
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
              {group.tools.map((tool) => (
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
