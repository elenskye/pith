// 设置页的「联网补全」：开关、自动、联系邮箱，以及「补全全部文献」（1.3.5 规则 0：说明不上界面，发什么给谁见 `docs/decisions/library.md`「入库和联网补全」）。1.2.0 第 6 期照 R1 重画（.st-* 一行一项，块的标题在 SettingsScreen）。
import { useEffect, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api, type MetadataSettingsPatch } from "@/shared/ipc";
import { useUi } from "@/shared/ui";
import { Switch } from "@/shared/controls";
import { SaveTick } from "@/shared/SaveTick";
import { useMetadata } from "./MetadataProvider";
import "@/styles/st-word.css";
import { composing } from "@/shared/ime";

export function MetadataSettingsSection() {
  const qc = useQueryClient();
  const ui = useUi();
  const { ensureConsent } = useMetadata();
  const s = useQuery({ queryKey: ["metadataSettings"], queryFn: api.metadataSettingsGet }).data;
  const status = useQuery({ queryKey: ["lookupStatus"], queryFn: api.metadataStatus }).data;
  const [email, setEmail] = useState("");
  const [savingEmail, setSavingEmail] = useState(false);
  useEffect(() => setEmail(s?.email ?? ""), [s?.email]);

  const save = async (patch: MetadataSettingsPatch) => {
    try {
      await api.metadataSettingsSet(patch);

    } catch (e) {
      ui.notify(String(e), "error");
    }
    qc.invalidateQueries({ queryKey: ["metadataSettings"] });
  };
  const emailChanged = email.trim() !== (s?.email ?? "");
  const saveEmail = async () => {
    if (!emailChanged || savingEmail) return;
    setSavingEmail(true);
    await save({ email });
    setSavingEmail(false);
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
    <div className="st">
      <div className="set-head is-block">
        <h3 className="set-block-title">联网补全</h3>
        <button className="pith-button pith-button--s pith-sweep" onClick={() => void all()} disabled={s?.enabled === false || status?.running}>
          {status?.running ? `${status.done} / ${status.total}` : "全部补全"}
        </button>
      </div>
      <div className="st-rows">
        <div className="st-row">
          <span className="st-k">联网</span>
          <span className="st-v">
            <Switch on={s?.enabled === true} onChange={(v) => void (v && s?.enabled === null ? ensureConsent() : save({ enabled: v }))} />
          </span>
          <span />
        </div>
        <div className="st-row">
          <span className="st-k">自动查</span>
          <span className="st-v">
            <Switch on={s?.auto ?? true} disabled={s?.enabled !== true} onChange={(v) => void save({ auto: v })} />
          </span>
          <span />
        </div>
        <div className="st-row">
          <span className="st-k">联系邮箱</span>
          <span className="st-v">
            <input
              value={email}
              onChange={(e) => setEmail(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && !composing(e.nativeEvent)) {
                  e.preventDefault();
                  void saveEmail();
                }
              }}
              placeholder="可留空"
              className="pith-field pith-field--s selectable"
            />
          </span>
          <span className="st-act">
            <SaveTick show={emailChanged} onClick={() => void saveEmail()} pending={savingEmail} />
          </span>
        </div>
      </div>
    </div>
  );
}
