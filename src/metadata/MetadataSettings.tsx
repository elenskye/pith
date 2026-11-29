// 设置页的「联网补全」：开关、自动、联系邮箱、说明，以及「补全全部文献」。1.2.0 第 6 期照 R1 重画（.st-* 一行一项，块的标题在 SettingsScreen）。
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

  const save = async (patch: MetadataSettingsPatch, ok?: string) => {
    try {
      await api.metadataSettingsSet(patch);
      if (ok) ui.notify(ok);
    } catch (e) {
      ui.notify(String(e), "error");
    }
    qc.invalidateQueries({ queryKey: ["metadataSettings"] });
  };
  const all = async () => {
    if (!(await ensureConsent())) return;
    try {
      const n = await api.metadataLookupAll();
      ui.notify(n ? `开始联网补全 ${n} 条（已经查过的会跳过）` : "库里没有带 DOI / ISBN 的文献");
    } catch (e) {
      ui.notify(String(e), "error");
    }
    qc.invalidateQueries({ queryKey: ["lookupStatus"] });
  };

  return (
    <>
      <p className="st-note">
        按 DOI / ISBN 联网查出版信息：只补空着的字段，和现有不同的放进侧栏「待确认」。DOI 发给 doi.org（再转到 Crossref、DataCite 等），带下面的联系邮箱；ISBN 发给 Open Library，不带邮箱。只发 DOI / ISBN 本身。
      </p>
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
              {s?.enabled === null ? "还没打开" : s?.enabled ? "已打开" : "已关闭"}
            </label>
            {s?.enabled === null && <small>第一次用时会先问你</small>}
          </span>
          <span />
        </div>
        <div className="st-row">
          <span className="st-k">自动查</span>
          <span className="st-v">
            <label className="st-check">
              <input type="checkbox" className="pith-check" checked={s?.auto ?? true} disabled={s?.enabled !== true} onChange={(e) => void save({ auto: e.target.checked })} />
              导入后、填写 DOI / ISBN 后自动查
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
            <button className="pith-link" onClick={() => void save({ email }, email.trim() ? "已保存邮箱" : "已清除邮箱")} disabled={email.trim() === (s?.email ?? "")}>
              保存
            </button>
          </span>
        </div>
      </div>
      <div className="st-bar">
        <button className="pith-button pith-button--s pith-sweep" onClick={() => void all()} disabled={s?.enabled === false || status?.running}>
          {status?.running ? `正在查 ${status.done} / ${status.total}` : "补全全部文献"}
        </button>
      </div>
    </>
  );
}
