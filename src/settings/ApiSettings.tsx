// 设置 › API 接口（1.3.4，decisions/0051）：只管密钥的存取和更新——十个接口（Vertex AI 是项目、区域和 gcloud 登录）、
// Tavily 和 Mathpix 两把别的密钥；Gemini、Vertex 能标「用免费额度」。模型和预设在「模型预设」，用量在「用量与费用」。
// 大留白、少按钮：填过的密钥只露「换」「清掉」。1.3.5 照规则 0（decisions/0052）：不写说明；存好就收起，Esc 或 × 退出。
import { useEffect, useState } from "react";
import { X } from "lucide-react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api, type ApiKeyWhich, type ModelKeyView, type ModelProviderView, type ModelStatus } from "@/shared/ipc";
import { useUi } from "@/shared/ui";

// 钥匙串是常态，不写；只标两种少见的
const PLACE: Record<string, string> = { keychain: "", memory: "临时", file: "文件" };

/** 三页共用：读状态、换掉缓存（旧流程的状态也跟着刷新） */
export function useModelStatus() {
  const qc = useQueryClient();
  const status = useQuery({ queryKey: ["modelStatus"], queryFn: api.modelStatus, staleTime: 0 });
  const put = (s: ModelStatus) => {
    qc.setQueryData(["modelStatus"], s);
    void qc.invalidateQueries({ queryKey: ["researchStatus"] });
    void qc.invalidateQueries({ queryKey: ["agentStatus"] });
    void qc.invalidateQueries({ queryKey: ["conceptStatus"] });
  };
  return { status, put };
}

/** 发一个改设置的命令：成了换掉状态、说一声；没成把原因说出来 */
export function useSet(onStatus: (s: ModelStatus) => void) {
  const { notify } = useUi();
  return async (f: () => Promise<ModelStatus>, ok?: string): Promise<boolean> => {
    try {
      onStatus(await f());
      if (ok) notify(ok);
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
      {s.mock && <p className="mdl-mock">模拟</p>}
      <p className="set-h3">模型</p>
      {s.providers.map((p) => (
        <ProviderBlock key={p.id} s={s} p={p} onStatus={put} />
      ))}
      <p className="set-h3">其他</p>
      {s.otherKeys.map((k) => (
        <KeyRow key={k.which} which={k.which} label={k.label} has={k.has} place={k.place} onStatus={put} />
      ))}
      <EngineRow engine={s.engine} />
    </div>
  );
}

/** 一个接口：密钥（Vertex 是项目和登录）、免费额度 */
function ProviderBlock({ s, p, onStatus }: { s: ModelStatus; p: ModelProviderView; onStatus: (s: ModelStatus) => void }) {
  const run = useSet(onStatus);
  return (
    <section className={`mdl-prov ${p.ready || s.mock ? "" : "is-off"}`}>
      {p.key ? <KeyRow which={p.key} label={p.label} has={p.ready} place={p.keyPlace ?? "memory"} cny={p.cny} onStatus={onStatus} /> : <Vertex s={s} onStatus={onStatus} />}
      {p.free !== null && (p.ready || s.mock) && (
        <div className="mdl-prov-bar">
          <label className="mdl-free">
            <input type="checkbox" className="pith-check" checked={p.free} onChange={(e) => void run(() => api.modelFreeSet(p.id, e.target.checked))} />
            免费额度
          </label>
        </div>
      )}
    </section>
  );
}

function KeyRow({ which, label, has, place, cny, onStatus }: { which: ApiKeyWhich; label: string; has: boolean; place: ModelKeyView["place"]; cny?: boolean; onStatus: (s: ModelStatus) => void }) {
  const { notify } = useUi();
  const [editing, setEditing] = useState(!has);
  const [key, setKey] = useState("");
  const [appKey, setAppKey] = useState("");
  useEffect(() => setEditing(!has), [has]);
  const fromFile = place === "file";
  const save = async () => {
    try {
      onStatus(await api.modelKeySet(which, key, which === "mathpix" ? appKey : undefined));
      setKey("");
      setAppKey("");
      // 存好就收起回到这一行（换密钥时 has 一直是 true，上面的 effect 不会动）
      setEditing(false);
    } catch (e) {
      notify(String(e), "error");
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
    <div className="mdl-key">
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
          <button className="pith-button pith-sweep" type="submit" disabled={!key.trim()}>
            存好
          </button>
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

/** Vertex AI：项目和区域（不用密钥，gcloud 登录）。和密钥一样：填过只露一行和「换」，存好就收起 */
function Vertex({ s, onStatus }: { s: ModelStatus; onStatus: (s: ModelStatus) => void }) {
  const { notify } = useUi();
  const [project, setProject] = useState(s.vertex.project);
  const [location, setLocation] = useState(s.vertex.location || "global");
  const [editing, setEditing] = useState(!s.vertex.project);
  const ready = s.providers.find((p) => p.id === "vertex")?.ready ?? false;
  const dirty = project.trim() !== s.vertex.project || location.trim() !== (s.vertex.location || "global");
  const back = () => {
    setProject(s.vertex.project);
    setLocation(s.vertex.location || "global");
    setEditing(false);
  };
  const save = async () => {
    try {
      onStatus(await api.modelVertexSet({ project: project.trim(), location: location.trim() }));
      setEditing(false);
    } catch (e) {
      notify(String(e), "error");
    }
  };
  return (
    <div className="mdl-key is-vertex">
      <div className="mdl-key-name">
        <i className={ready ? "is-on" : ""} />
        <b>Vertex AI</b>
        <span className={`mdl-dot ${s.vertex.gcloud ? "is-on" : ""}`}>gcloud</span>
        <span className={`mdl-dot ${s.vertex.adc ? "is-on" : ""}`}>登录</span>
      </div>
      {s.vertex.project && !editing ? (
        <div className="mdl-key-act">
          <span className="selectable">
            {s.vertex.project} · {s.vertex.location || "global"}
          </span>
          <button className="pith-link" onClick={() => setEditing(true)}>
            换
          </button>
        </div>
      ) : (
        <form
          className="mdl-key-form"
          onSubmit={(e) => {
            e.preventDefault();
            void save();
          }}
          onKeyDown={(e) => s.vertex.project && e.key === "Escape" && back()}
        >
          <input className="pith-field selectable" placeholder="项目 ID" value={project} onChange={(e) => setProject(e.target.value)} autoFocus={!!s.vertex.project} />
          <input className="pith-field selectable mdl-loc" placeholder="区域" value={location} onChange={(e) => setLocation(e.target.value)} />
          <button className="pith-button pith-sweep" type="submit" disabled={!dirty || !project.trim()}>
            存好
          </button>
          {s.vertex.project && (
            <button className="mdl-x" type="button" onClick={back} aria-label="不换">
              <X size={16} />
            </button>
          )}
        </form>
      )}
      {!s.vertex.adc && <code className="mdl-cmd selectable">gcloud auth application-default login</code>}
    </div>
  );
}
