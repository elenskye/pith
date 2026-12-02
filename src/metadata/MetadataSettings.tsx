// 设置页的「联网补全」：开关、自动、联系邮箱，以及「补全全部文献」（1.3.5 规则 0：说明不上界面，发什么给谁见 decisions/0012）。1.2.0 第 6 期照 R1 重画（.st-* 一行一项，块的标题在 SettingsScreen）。
import { useEffect, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api, type MetadataSettingsPatch } from "@/shared/ipc";
import { useUi } from "@/shared/ui";
import { useMetadata } from "./MetadataProvider";
import "@/styles/st-word.css";

export function MetadataSettingsSection() {
  const qc = useQueryClient();
  const ui = useUi();
  const { ensureConsent } = useMetadata();
  const s = useQuery({ queryKey: ["metadataSettings"], queryFn: api.metadataSettingsGet }).data;
  const status = useQuery({ queryKey: ["lookupStatus"], queryFn: api.metadataStatus }).data;
  const [email, setEmail] = useState("");
  useEffect(() => setEmail(s?.email ?? ""), [s?.email]);

  const save = async (patch: MetadataSettingsPatch) => {
    try {
      await api.metadataSettingsSet(patch);

    } catch (e) {
      ui.notify(String(e), "error");
    }
    qc.invalidateQueries({ queryKey: ["metadataSettings"] });
  };
  const all = async () => {
    if (!(await ensureConsent())) return;
    try {
      const n = await api.metadataLookupAll();
      if (!n) ui.notify("没有带 DOI / ISBN 的");
    } catch (e) {
      ui.notify(String(e), "error");
    }
    qc.invalidateQueries({ queryKey: ["lookupStatus"] });
  };

  return (
    <>
      <div className="st-rows">
        <div className="st-row">
          <span className="st-k">联网</span>
          <span className="st-v">
            <label className="st-check">
              <input
                type="checkbox"
                className="pith-check"
                checked={s?.enabled === true}
                onChange={(e) => void (e.target.checked && s?.enabled === null ? ensureConsent() : save({ enabled: e.target.checked }))}
              />
              {s?.enabled ? "开" : "关"}
            </label>
          </span>
          <span />
        </div>
        <div className="st-row">
          <span className="st-k">自动查</span>
          <span className="st-v">
            <label className="st-check">
              <input type="checkbox" className="pith-check" checked={s?.auto ?? true} disabled={s?.enabled !== true} onChange={(e) => void save({ auto: e.target.checked })} />
              {s?.auto ?? true ? "开" : "关"}
            </label>
          </span>
          <span />
        </div>
        <div className="st-row">
          <span className="st-k">联系邮箱</span>
          <span className="st-v">
            <input value={email} onChange={(e) => setEmail(e.target.value)} placeholder="可留空" className="pith-field pith-field--s selectable" />
          </span>
          <span className="st-act">
            <button className="pith-link" onClick={() => void save({ email })} disabled={email.trim() === (s?.email ?? "")}>
              存好
            </button>
          </span>
        </div>
      </div>
      <div className="st-bar">
        <button className="pith-button pith-button--s pith-sweep" onClick={() => void all()} disabled={s?.enabled === false || status?.running}>
          {status?.running ? `${status.done} / ${status.total}` : "全部补全"}
        </button>
      </div>
    </>
  );
}
