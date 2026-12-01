// 设置 › API 接口（1.3.4，decisions/0051）：只管密钥的存取和更新——十个接口（Vertex AI 是项目、区域和 gcloud 登录）、
// Tavily 和 Mathpix 两把别的密钥；Gemini、Vertex 能标「用免费额度」。模型和预设在「模型预设」，用量在「用量与费用」。
// 大留白、少按钮：填过的密钥只露「换」「清掉」。
import { useEffect, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api, type ApiKeyWhich, type ModelKeyView, type ModelProviderView, type ModelStatus } from "@/shared/ipc";
import { useUi } from "@/shared/ui";

const PLACE: Record<string, string> = { keychain: "存在钥匙串", memory: "只在这次运行里", file: "来自密钥文件" };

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
      {s.mock && <p className="mdl-mock">开发版、测试用模拟模型：不联网、不花钱。下面的密钥只在换成真接口（正式版，或 PITH_REAL_MODEL=1）时用到。</p>}
      <p className="set-h3">模型的接口</p>
      <p className="mdl-hint">填了密钥的接口，它上面的模型才能用；中国的几家走中国站、按人民币计价。哪个模型、怎么用，在「模型预设」里定。</p>
      {s.providers.map((p) => (
        <ProviderBlock key={p.id} s={s} p={p} onStatus={put} />
      ))}
      <p className="set-h3">别的密钥</p>
      {s.otherKeys.map((k) => (
        <KeyRow key={k.which} which={k.which} label={k.label} has={k.has} place={k.place} note={k.note} onStatus={put} />
      ))}
    </div>
  );
}

/** 一个接口：密钥（Vertex 是项目和登录）、走哪个站、免费额度、清单里有几个模型在这上面 */
function ProviderBlock({ s, p, onStatus }: { s: ModelStatus; p: ModelProviderView; onStatus: (s: ModelStatus) => void }) {
  const run = useSet(onStatus);
  const note = `${p.note}${p.models ? ` · 清单里 ${p.models} 个模型` : ""}`;
  return (
    <section className={`mdl-prov ${p.ready || s.mock ? "" : "is-off"}`}>
      {p.key ? <KeyRow which={p.key} label={p.label} has={p.ready} place={p.keyPlace ?? "memory"} note={note} onStatus={onStatus} /> : <Vertex s={s} note={note} onStatus={onStatus} />}
      {p.free !== null && (p.ready || s.mock) && (
        <div className="mdl-prov-bar">
          <label className="mdl-free">
            <input type="checkbox" className="pith-check" checked={p.free} onChange={(e) => void run(() => api.modelFreeSet(p.id, e.target.checked))} />
            用免费额度
            <em>账本记 0、不占月上限</em>
          </label>
        </div>
      )}
    </section>
  );
}

function KeyRow({ which, label, has, place, note, onStatus }: { which: ApiKeyWhich; label: string; has: boolean; place: ModelKeyView["place"]; note: string; onStatus: (s: ModelStatus) => void }) {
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
      notify(`${label} 的密钥存好了`);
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
  return (
    <div className="mdl-key">
      <div className="mdl-key-name">
        <i className={has ? "is-on" : ""} />
        <b>{label}</b>
        <span title={note}>{note}</span>
      </div>
      {has && !editing ? (
        <div className="mdl-key-act">
          <span>{PLACE[place]}</span>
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
        <span className="mdl-key-act">密钥文件里没有这一把</span>
      ) : (
        <form
          className={`mdl-key-form ${which === "mathpix" ? "is-pair" : ""}`}
          onSubmit={(e) => {
            e.preventDefault();
            void save();
          }}
        >
          <input className="pith-field selectable" type="password" placeholder={which === "mathpix" ? "app_id" : "粘贴密钥"} value={key} onChange={(e) => setKey(e.target.value)} autoComplete="off" />
          {which === "mathpix" && <input className="pith-field selectable" type="password" placeholder="app_key" value={appKey} onChange={(e) => setAppKey(e.target.value)} autoComplete="off" />}
          <button className="pith-button pith-sweep" type="submit" disabled={!key.trim()}>
            存好
          </button>
          {has && (
            <button className="pith-link" type="button" onClick={() => setEditing(false)}>
              算了
            </button>
          )}
        </form>
      )}
    </div>
  );
}

function Vertex({ s, note, onStatus }: { s: ModelStatus; note: string; onStatus: (s: ModelStatus) => void }) {
  const { notify } = useUi();
  const [project, setProject] = useState(s.vertex.project);
  const [location, setLocation] = useState(s.vertex.location || "global");
  const ready = s.providers.find((p) => p.id === "vertex")?.ready ?? false;
  const dirty = project.trim() !== s.vertex.project || location.trim() !== (s.vertex.location || "global");
  const save = async () => {
    try {
      onStatus(await api.modelVertexSet({ project: project.trim(), location: location.trim() }));
      notify("Vertex AI 的项目存好了");
    } catch (e) {
      notify(String(e), "error");
    }
  };
  return (
    <div className="mdl-key is-vertex">
      <div className="mdl-key-name">
        <i className={ready ? "is-on" : ""} />
        <b>Vertex AI</b>
        <span title={note}>{note}</span>
      </div>
      <form
        className="mdl-key-form"
        onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}
      >
        <input className="pith-field selectable" placeholder="项目 ID，例如 my-project-123" value={project} onChange={(e) => setProject(e.target.value)} />
        <input className="pith-field selectable mdl-loc" placeholder="区域" value={location} onChange={(e) => setLocation(e.target.value)} />
        <button className="pith-button pith-sweep" type="submit" disabled={!dirty}>
          存好
        </button>
      </form>
      <p className="mdl-adc">
        <span className={s.vertex.gcloud ? "is-on" : ""}>{s.vertex.gcloud ? "找到了 gcloud" : "没找到 gcloud"}</span>
        <span className={s.vertex.adc ? "is-on" : ""}>{s.vertex.adc ? "登录过了" : "还没登录"}</span>
        {!s.vertex.adc && (
          <>
            在终端里跑一次 <code className="selectable">gcloud auth application-default login</code>
          </>
        )}
      </p>
    </div>
  );
}
