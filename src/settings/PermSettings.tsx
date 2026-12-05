// 设置 › Agent 的权限表（2.0.0 第 14 期，decisions/0061「工具权限」）：一行一个会写的工具，按插件分组；三个圆点选档（不给 / 先问 / 直接），
// 表头写一次档名，圆点悬停出档名。点一下就存（agent_permission_set），没有保存按钮。
// 不能撤的工具「直接」那颗点是虚的、点不了；项目里改文件、跑命令的现有规矩（fixed）整行只看，带一把锁。
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { LoaderCircle, Lock } from "lucide-react";
import { api, type PermLevel, type PermRow } from "@/shared/ipc";
import { useUi } from "@/shared/ui";
import { canPick, groupRows, LEVEL_NAME, LEVELS, setLevel } from "@/settings/perm";

export function PermSettings() {
  const qc = useQueryClient();
  const { notify } = useUi();
  const perms = useQuery({ queryKey: ["agentPermissions"], queryFn: api.agentPermissions, staleTime: 0 });
  const pick = async (row: PermRow, level: PermLevel) => {
    if (row.level === level || !canPick(row, level)) return;
    qc.setQueryData<PermRow[]>(["agentPermissions"], (rows) => (rows ? setLevel(rows, row.tool, level) : rows));
    try {
      qc.setQueryData(["agentPermissions"], await api.agentPermissionSet(row.tool, level));
    } catch (e) {
      notify(String(e), "error");
      void qc.invalidateQueries({ queryKey: ["agentPermissions"] });
    }
  };

  if (perms.isLoading)
    return (
      <p className="st-empty">
        <LoaderCircle size={14} className="st-spin" />
      </p>
    );
  if (perms.error) return <p className="st-err st-pre selectable">{String(perms.error)}</p>;
  return (
    <div className="perm">
      <div className="perm-head" aria-hidden="true">
        <span />
        {LEVELS.map((l) => (
          <span key={l}>{LEVEL_NAME[l]}</span>
        ))}
      </div>
      {groupRows(perms.data ?? []).map((g) => (
        <div key={g.plugin} className="perm-group" role="group" aria-label={g.name}>
          <p className="perm-g">{g.name}</p>
          {g.rows.map((r) => (
            <div key={r.tool} className={`perm-row ${r.fixed ? "is-fixed" : ""}`} role="radiogroup" aria-label={r.label}>
              <span className="perm-label">
                {r.label}
                {r.fixed && <Lock size={12} className="perm-lock" />}
              </span>
              {LEVELS.map((l) => {
                const ok = canPick(r, l);
                return (
                  <span key={l} className="perm-cell">
                    <button
                      role="radio"
                      aria-checked={r.level === l}
                      aria-label={LEVEL_NAME[l]}
                      title={LEVEL_NAME[l]}
                      className={`perm-dot ${r.level === l ? "is-on" : ""} ${ok ? "" : r.fixed ? "is-fixed" : "is-locked"}`}
                      disabled={!ok}
                      onClick={() => void pick(r, l)}
                    />
                  </span>
                );
              })}
            </div>
          ))}
        </div>
      ))}
    </div>
  );
}
