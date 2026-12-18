// 设置 › API 接口：只管密钥的存取和更新——九个接口的密钥、
// Mathpix 和联网服务的密钥。模型和预设在「模型预设」，用量在「用量与费用」。
// 大留白、少按钮：填过的密钥只露「换」「清掉」。1.3.5 照规则 0：不写说明；存好就收起，Esc 或 × 退出。
import { useEffect, useState } from "react";
import { X } from "lucide-react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api, type ApiKeyWhich, type ModelKeyView, type ModelStatus } from "@/shared/ipc";
import { useUi } from "@/shared/ui";
import { ScrollList } from "@/shared/ScrollList";
import { SaveTick } from "@/shared/SaveTick";

// 钥匙串是常态，不写；只标两种少见的
const PLACE: Record<string, string> = { keychain: "", memory: "临时", file: "文件" };

/** 三页共用：读状态、换掉缓存（对话也跟着刷新） */
export function useModelStatus() {
  const qc = useQueryClient();
  const status = useQuery({ queryKey: ["modelStatus"], queryFn: api.modelStatus, staleTime: 0 });
  const put = (s: ModelStatus) => {
    qc.setQueryData(["modelStatus"], s);
    void qc.invalidateQueries({ queryKey: ["chat"] });
    void qc.invalidateQueries({ queryKey: ["chatContext"] });
  };
  return { status, put };
}

/** 发一个改设置的命令：成了换掉状态；没成把原因说出来 */
export function useSet(onStatus: (s: ModelStatus) => void) {
  const { notify } = useUi();
  return async (f: () => Promise<ModelStatus>): Promise<boolean> => {
    try {
      onStatus(await f());
      return true;
    } catch (e) {
      notify(String(e), "error");
      return false;
    }
  };
}

export function ApiSettings() {
  const { status, put } = useModelStatus();
  const s = status.data;
  if (status.error) return <p className="set-line selectable">{String(status.error)}</p>;
  if (!s) return null;
  return (
    <div className="mdl">
      {s.mock && <p className="mock-tag">模拟</p>}
      <p className="set-h3">模型</p>
      <ScrollList label="模型">
        {s.providers.flatMap((p) =>
          p.key ? [<KeyRow key={p.id} which={p.key} label={p.label} has={p.ready} place={p.keyPlace ?? "memory"} cny={p.cny} off={!p.ready && !s.mock} onStatus={put} />] : [],
        )}
      </ScrollList>
      <p className="set-h3">其他</p>
      <ScrollList label="其他">
        {s.otherKeys.map((k) => (
          <KeyRow key={k.which} which={k.which} label={k.label} has={k.has} place={k.place} onStatus={put} />
        ))}
        <EngineRow engine={s.engine} />
      </ScrollList>
    </div>
  );
}

/** 一把密钥一行（模型的接口、别的服务）；off：接口没密钥（名字淡一点） */
function KeyRow({ which, label, has, place, cny, off, onStatus }: { which: ApiKeyWhich; label: string; has: boolean; place: ModelKeyView["place"]; cny?: boolean; off?: boolean; onStatus: (s: ModelStatus) => void }) {
  const { notify } = useUi();
  const [editing, setEditing] = useState(!has);
  const [key, setKey] = useState("");
  const [appKey, setAppKey] = useState("");
  const [saving, setSaving] = useState(false);
  useEffect(() => setEditing(!has), [has]);
  const fromFile = place === "file";
  const save = async () => {
    if (!key.trim() || saving) return;
    setSaving(true);
    try {
      onStatus(await api.modelKeySet(which, key, which === "mathpix" ? appKey : undefined));
      setKey("");
      setAppKey("");
      // 存好就收起回到这一行（换密钥时 has 一直是 true，上面的 effect 不会动）
      setEditing(false);
    } catch (e) {
      notify(String(e), "error");
    } finally {
      setSaving(false);
    }
  };
  const clear = async () => {
    try {
      onStatus(await api.modelKeyClear(which));
    } catch (e) {
      notify(String(e), "error");
    }
  };
  const back = () => {
    setKey("");
    setAppKey("");
    setEditing(false);
  };
  return (
    <div className={`mdl-key ${off ? "is-off" : ""} ${editing && has ? "is-open" : ""}`}>
      <div className="mdl-key-name">
        <i className={has ? "is-on" : ""} />
        <b>{label}</b>
        {cny && <span className="mdl-cur">¥</span>}
      </div>
      {has && !editing ? (
        <div className="mdl-key-act">
          {PLACE[place] && <span>{PLACE[place]}</span>}
          {!fromFile && (
            <>
              <button className="pith-link" onClick={() => setEditing(true)}>
                换
              </button>
              <button className="pith-link" onClick={() => void clear()}>
                清掉
              </button>
            </>
          )}
        </div>
      ) : fromFile ? (
        <span className="mdl-key-act">—</span>
      ) : (
        <form
          className={`mdl-key-form ${which === "mathpix" ? "is-pair" : ""}`}
          onSubmit={(e) => {
            e.preventDefault();
            void save();
          }}
          onKeyDown={(e) => has && e.key === "Escape" && back()}
        >
          <input className="pith-field selectable" type="password" placeholder={which === "mathpix" ? "app_id" : "密钥"} value={key} onChange={(e) => setKey(e.target.value)} autoComplete="off" autoFocus={has} />
          {which === "mathpix" && <input className="pith-field selectable" type="password" placeholder="app_key" value={appKey} onChange={(e) => setAppKey(e.target.value)} autoComplete="off" />}
          <SaveTick show={!!key.trim()} onClick={() => void save()} pending={saving} />
          {has && (
            <button className="mdl-x" type="button" onClick={back} aria-label="不换">
              <X size={16} />
            </button>
          )}
        </form>
      )}
    </div>
  );
}

/** 装好的 engine（2.0.0）：对话里读 PDF、Word、文字文件的工具从它来。没装时给安装命令 */
function EngineRow({ engine }: { engine: ModelStatus["engine"] }) {
  return (
    <div className="mdl-key">
      <div className="mdl-key-name">
        <i className={engine.version ? "is-on" : ""} />
        <b>engine</b>
      </div>
      {engine.version ? (
        <div className="mdl-key-act">
          <span className="selectable">
            {engine.version} · {engine.tools}
          </span>
        </div>
      ) : (
        <code className="mdl-cmd selectable">agent-engine/scripts/install.sh</code>
      )}
    </div>
  );
}
