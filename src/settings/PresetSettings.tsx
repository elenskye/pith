// 设置 › 模型预设（1.3.4，decisions/0051）：别处只选预设，模型和它的参数只在这一页定。三块：
// - 模型：手填（接口、接口里的名字、显示名、最大输入、最大输出、思考和认的强度、能不能看图、价格），Pith 先填好推荐的几个；
//   中国的几家按人民币填，汇率在这里改。
// - 预设：一个模型 + 想不想、想多深 + 一句说明（适合干什么）。选的时候看得见说明和价，不用记哪个模型适合哪个。
// - 用在哪：对话、子代理、联网搜索、导入文献库、事实调查两步、概念研究、Word 排版各选一个预设。
// 大留白、少按钮：每一行只露「改」，点开在原地改，改完「存好」。
import { useState } from "react";
import { api, EFFORTS, type ModelCurrency, type ModelDef, type ModelItemView, type ModelProvider, type ModelStatus, type ModelThinking, type Preset, type PresetView } from "@/shared/ipc";
import { Select } from "@/shared/controls";
import { useUi } from "@/shared/ui";
import { EFFORT, PresetPicker, effortLabel, pricePair, thinkOf } from "@/chat/PresetPicker";
import { useModelStatus, useSet } from "@/settings/ApiSettings";

const CHINESE: ModelProvider[] = ["aliyun", "stepfun", "kimi", "deepseek"];
/** 新加一个模型时，照接口先填好思考和强度（照各家文档的写法，能改） */
const DEFAULTS: Record<ModelProvider, { thinking: ModelThinking; efforts: string[]; def: string }> = {
  anthropic: { thinking: "always", efforts: ["low", "medium", "high", "xhigh", "max"], def: "high" },
  openai: { thinking: "switch", efforts: ["low", "medium", "high", "xhigh", "max"], def: "medium" },
  google: { thinking: "always", efforts: ["low", "medium", "high", "xhigh"], def: "high" },
  vertex: { thinking: "always", efforts: ["low", "medium", "high", "xhigh"], def: "high" },
  meta: { thinking: "always", efforts: ["minimal", "low", "medium", "high", "xhigh", "max"], def: "max" },
  aliyun: { thinking: "switch", efforts: ["low", "high", "xhigh"], def: "high" },
  stepfun: { thinking: "always", efforts: ["low", "medium", "high", "xhigh", "max"], def: "medium" },
  kimi: { thinking: "always", efforts: ["low", "high", "max"], def: "max" },
  deepseek: { thinking: "switch", efforts: ["low", "high", "max"], def: "high" },
  openrouter: { thinking: "switch", efforts: ["low", "medium", "high"], def: "medium" },
};
const THINK: Record<ModelThinking, string> = { always: "一直想", switch: "能关", never: "不想" };

/** 128000 → 128K，393216 → 384K，1048576 → 1M */
export const tokensK = (n: number) => {
  if (n >= 1_000_000) return `${n % 1_048_576 === 0 ? n / 1_048_576 : Number((n / 1_000_000).toFixed(2))}M`;
  return `${n % 1000 === 0 ? n / 1000 : n % 1024 === 0 ? n / 1024 : Math.round(n / 1000)}K`;
};
const sym = (c: ModelCurrency) => (c === "cny" ? "¥" : "$");
const num = (n: number) => String(Number(n.toFixed(4)));

function blankDef(provider: ModelProvider = "openrouter"): ModelDef {
  const d = DEFAULTS[provider];
  return { provider, apiModel: "", label: "", context: 1_000_000, maxOutput: 65_536, thinking: d.thinking, efforts: d.efforts, defaultEffort: d.def, vision: true, currency: CHINESE.includes(provider) ? "cny" : "usd", input: 0, output: 0, cacheRead: 0, above: null };
}

export function PresetSettings() {
  const { status, put } = useModelStatus();
  const s = status.data;
  if (status.error) return <p className="set-line selectable">{String(status.error)}</p>;
  if (!s) return null;
  return (
    <div className="mdl prs">
      {s.mock && <p className="mdl-mock">开发版、测试用模拟模型：不联网、不花钱。这里改的只在这次运行里。</p>}
      <p className="set-h3">模型</p>
      <p className="mdl-hint">上限和价格照官方文档填，Pith 先填好了推荐的几个（2026-12-01 核过）。中国的几家（阿里云、阶跃、Kimi、DeepSeek）走中国站、按人民币填。</p>
      <Models s={s} onStatus={put} />
      <p className="set-h3">预设</p>
      <p className="mdl-hint">一个预设是一个模型加上想不想、想多深，再写一句它适合干什么。别处都只选预设。</p>
      <Presets s={s} onStatus={put} />
      <p className="set-h3">用在哪</p>
      <Slots s={s} onStatus={put} />
    </div>
  );
}

// ---------- 模型 ----------

function Models({ s, onStatus }: { s: ModelStatus; onStatus: (s: ModelStatus) => void }) {
  const [open, setOpen] = useState<string | null>(null);
  return (
    <div className="prs-list">
      <Rate s={s} onStatus={onStatus} />
      {s.models.map((m) => (
        <ModelRow key={m.id} s={s} m={m} open={open === m.id} onOpen={(o) => setOpen(o ? m.id : null)} onStatus={onStatus} />
      ))}
      {open === "+" ? (
        <ModelEditor s={s} old={null} start={blankDef()} onDone={() => setOpen(null)} onStatus={onStatus} />
      ) : (
        <button className="prs-add" onClick={() => setOpen("+")}>
          ＋ 新增模型
        </button>
      )}
    </div>
  );
}

function Rate({ s, onStatus }: { s: ModelStatus; onStatus: (s: ModelStatus) => void }) {
  const run = useSet(onStatus);
  const [editing, setEditing] = useState(false);
  const [v, setV] = useState(String(s.cnyPerUsd));
  return (
    <div className="prs-rate">
      人民币折美元记账：1 美元 =
      {editing ? (
        <form
          className="mdl-budget"
          onSubmit={(e) => {
            e.preventDefault();
            void run(() => api.modelRateSet(Number(v))).then((ok) => ok && setEditing(false));
          }}
        >
          <input className="pith-field num" type="number" min={1} max={20} step={0.01} value={v} onChange={(e) => setV(e.target.value)} autoFocus />
          元
          <button className="pith-link" type="submit">
            存好
          </button>
          <button className="pith-link" type="button" onClick={() => setEditing(false)}>
            算了
          </button>
        </form>
      ) : (
        <>
          <b className="num">{s.cnyPerUsd}</b> 元
          <button className="pith-link" onClick={() => (setV(String(s.cnyPerUsd)), setEditing(true))}>
            改
          </button>
        </>
      )}
    </div>
  );
}

function ModelRow({ s, m, open, onOpen, onStatus }: { s: ModelStatus; m: ModelItemView; open: boolean; onOpen: (o: boolean) => void; onStatus: (s: ModelStatus) => void }) {
  const d = m.def;
  const prov = s.providers.find((p) => p.id === d.provider);
  const levels = d.efforts.filter((e) => e !== "none").length;
  return (
    <div className={`prs-row ${open ? "is-open" : ""} ${m.ready || s.mock ? "" : "is-off"}`}>
      <div className="prs-line is-model">
        <b>{m.label}</b>
        <span className="prs-where">
          {prov?.label} · <code>{d.apiModel}</code>
        </span>
        <span className="prs-caps">
          入 {tokensK(d.context)} · 出 {tokensK(d.maxOutput)} · {THINK[d.thinking]}
          {d.thinking !== "never" && levels > 0 && ` ${levels} 档`}
          {d.vision && " · 看图"}
        </span>
        <span className="prs-price num">
          {sym(d.currency)}
          {num(d.input)} / {sym(d.currency)}
          {num(d.output)}
          <em>缓存 {sym(d.currency)}{num(d.cacheRead)}</em>
        </span>
        <button className="pith-link" onClick={() => onOpen(!open)} aria-expanded={open}>
          {open ? "收起" : "改"}
        </button>
      </div>
      {open && <ModelEditor s={s} old={m.id} start={d} users={m.presets} onDone={() => onOpen(false)} onStatus={onStatus} />}
    </div>
  );
}

function ModelEditor({ s, old, start, users = [], onDone, onStatus }: { s: ModelStatus; old: string | null; start: ModelDef; users?: string[]; onDone: () => void; onStatus: (s: ModelStatus) => void }) {
  const run = useSet(onStatus);
  const { confirm } = useUi();
  const [d, setD] = useState<ModelDef>(start);
  const set = (p: Partial<ModelDef>) => setD((x) => ({ ...x, ...p }));
  const chooseProvider = (provider: ModelProvider) => {
    // 新加的：照接口换上默认的思考、强度和币种；改已有的只换接口和币种
    const def = DEFAULTS[provider];
    set(old ? { provider, currency: CHINESE.includes(provider) ? "cny" : d.currency } : { provider, thinking: def.thinking, efforts: def.efforts, defaultEffort: def.def, currency: CHINESE.includes(provider) ? "cny" : "usd" });
  };
  const toggleEffort = (e: string) => {
    const has = d.efforts.includes(e);
    const efforts = (EFFORTS as readonly string[]).filter((x) => x !== "none" && (x === e ? !has : d.efforts.includes(x)));
    set({ efforts, defaultEffort: d.defaultEffort && efforts.includes(d.defaultEffort) ? d.defaultEffort : (efforts[Math.floor(efforts.length / 2)] ?? null) });
  };
  // step="any"、表单 noValidate：浏览器的步长校验会悄悄拦下提交（1,000,000 不是 1024 的倍数），数对不对由 Rust 查
  const numIn = (v: number, on: (n: number) => void) => <input className="pith-field num" type="number" min={0} step="any" value={Number.isFinite(v) ? v : ""} onChange={(e) => on(Number(e.target.value))} />;
  const save = async () => {
    const def: ModelDef = { ...d, apiModel: d.apiModel.trim(), label: d.label.trim(), efforts: d.thinking === "never" ? [] : d.efforts, defaultEffort: d.thinking === "never" ? null : d.defaultEffort };
    if (await run(() => api.modelDefSave(def, old), old ? "模型改好了" : "模型加好了")) onDone();
  };
  const remove = async () => {
    if (!old) return;
    if (!(await confirm({ title: `删掉「${d.label || d.apiModel}」？`, message: "只是从清单里拿掉；以前的账照旧。", confirm: "删掉", danger: true }))) return;
    if (await run(() => api.modelDefDelete(old))) onDone();
  };
  const c = sym(d.currency);
  return (
    <form
      className="prs-edit"
      noValidate
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
    >
      <label className="prs-f">
        <span>接口</span>
        <Select variant="field" value={d.provider} onChange={(v) => chooseProvider(v as ModelProvider)} options={s.providers.map((p) => ({ value: p.id, label: p.label, hint: p.note }))} />
      </label>
      <label className="prs-f">
        <span>显示名</span>
        <input className="pith-field" placeholder="空着用接口里的名字" value={d.label} onChange={(e) => set({ label: e.target.value })} />
      </label>
      <label className="prs-f is-wide">
        <span>接口里的名字</span>
        <input className="pith-field selectable" placeholder={d.provider === "openrouter" ? "厂家/模型，例如 moonshotai/kimi-k3.1-pro" : "例如 deepseek-flash"} value={d.apiModel} onChange={(e) => set({ apiModel: e.target.value })} autoFocus={!old} />
      </label>
      <label className="prs-f">
        <span>最大输入（token）</span>
        {numIn(d.context, (n) => set({ context: n }))}
      </label>
      <label className="prs-f">
        <span>最大输出（token，思考算在里面）</span>
        {numIn(d.maxOutput, (n) => set({ maxOutput: n }))}
      </label>
      <div className="prs-f is-wide">
        <span>思考</span>
        <div className="seg">
          {(["always", "switch", "never"] as ModelThinking[]).map((t) => (
            <button type="button" key={t} className={d.thinking === t ? "is-on" : ""} onClick={() => set({ thinking: t })}>
              {THINK[t]}
            </button>
          ))}
        </div>
      </div>
      {d.thinking !== "never" && (
        <div className="prs-f is-wide">
          <span>它认的强度（点选）· 默认哪一档</span>
          <div className="prs-chips">
            {EFFORTS.filter((e) => e !== "none").map((e) => (
              <button type="button" key={e} className={`prs-chip ${d.efforts.includes(e) ? "is-on" : ""} ${d.defaultEffort === e ? "is-def" : ""}`} onClick={() => toggleEffort(e)} onDoubleClick={() => d.efforts.includes(e) && set({ defaultEffort: e })} title={`${e}；双击设成默认`}>
                {EFFORT[e]}
                <em>{e}</em>
              </button>
            ))}
          </div>
          {d.efforts.length > 0 && (
            <Select variant="field" value={d.defaultEffort ?? ""} onChange={(v) => set({ defaultEffort: v })} options={d.efforts.map((e) => ({ value: e, label: `默认：${effortLabel(e)}`, hint: e }))} />
          )}
        </div>
      )}
      <label className="prs-f prs-check">
        <input type="checkbox" className="pith-check" checked={d.vision} onChange={(e) => set({ vision: e.target.checked })} />
        能看图（PDF 页图、网页里的图给它看）
      </label>
      <div className="prs-f is-wide">
        <span>价格（每百万 token）</span>
        <div className="prs-prices">
          <div className="seg">
            {(["usd", "cny"] as ModelCurrency[]).map((x) => (
              <button type="button" key={x} className={d.currency === x ? "is-on" : ""} onClick={() => set({ currency: x })}>
                {x === "usd" ? "美元" : "人民币"}
              </button>
            ))}
          </div>
          <label>
            入 {c}
            {numIn(d.input, (n) => set({ input: n }))}
          </label>
          <label>
            出 {c}
            {numIn(d.output, (n) => set({ output: n }))}
          </label>
          <label>
            缓存读 {c}
            {numIn(d.cacheRead, (n) => set({ cacheRead: n }))}
          </label>
        </div>
      </div>
      <div className="prs-f is-wide">
        <label className="prs-check">
          <input type="checkbox" className="pith-check" checked={!!d.above} onChange={(e) => set({ above: e.target.checked ? { tokens: 200_000, input: d.input, output: d.output, cacheRead: d.cacheRead } : null })} />
          长提示另一档价（一次请求的提示超过多少 token，整条按这一档算）
        </label>
        {d.above && (
          <div className="prs-prices">
            <label>
              超过
              {numIn(d.above.tokens, (n) => set({ above: { ...d.above!, tokens: n } }))}
              token
            </label>
            <label>
              入 {c}
              {numIn(d.above.input, (n) => set({ above: { ...d.above!, input: n } }))}
            </label>
            <label>
              出 {c}
              {numIn(d.above.output, (n) => set({ above: { ...d.above!, output: n } }))}
            </label>
            <label>
              缓存读 {c}
              {numIn(d.above.cacheRead, (n) => set({ above: { ...d.above!, cacheRead: n } }))}
            </label>
          </div>
        )}
      </div>
      <div className="prs-act">
        <button className="pith-button pith-sweep" type="submit" disabled={!d.apiModel.trim()}>
          存好
        </button>
        <button className="pith-link" type="button" onClick={onDone}>
          算了
        </button>
        {old && (
          <button className="pith-link prs-del" type="button" onClick={() => void remove()} disabled={users.length > 0} title={users.length ? `预设「${users.join("」「")}」在用它` : undefined}>
            删掉
          </button>
        )}
        {users.length > 0 && <em>在用它的预设：{users.join("、")}</em>}
      </div>
    </form>
  );
}

// ---------- 预设 ----------

const SLOT_SHORT: Record<string, string> = { chat: "对话", subagent: "子代理", web: "联网搜索", import: "导入文献库", research_plan: "调查·计划", research_work: "调查·摘证据", concept: "概念研究", format: "排版" };

function Presets({ s, onStatus }: { s: ModelStatus; onStatus: (s: ModelStatus) => void }) {
  const [open, setOpen] = useState<string | null>(null);
  const first = s.models[0];
  return (
    <div className="prs-list">
      {s.presets.map((p) => (
        <PresetRow key={p.id} s={s} p={p} open={open === p.id} onOpen={(o) => setOpen(o ? p.id : null)} onStatus={onStatus} />
      ))}
      {open === "+" ? (
        <PresetEditor s={s} start={{ id: "", name: "", model: first?.id ?? "", think: true, effort: null, note: "" }} onDone={() => setOpen(null)} onStatus={onStatus} />
      ) : (
        <button className="prs-add" onClick={() => setOpen("+")} disabled={!first}>
          ＋ 新增预设
        </button>
      )}
    </div>
  );
}

function PresetRow({ s, p, open, onOpen, onStatus }: { s: ModelStatus; p: PresetView; open: boolean; onOpen: (o: boolean) => void; onStatus: (s: ModelStatus) => void }) {
  return (
    <div className={`prs-row ${open ? "is-open" : ""} ${p.ready || s.mock ? "" : "is-off"}`}>
      <div className="prs-line">
        <b>{p.name}</b>
        <span className="prs-where">
          {p.modelLabel} · {thinkOf(p)}
        </span>
        <span className="prs-used">
          {p.slots.map((x) => (
            <i key={x}>{SLOT_SHORT[x]}</i>
          ))}
        </span>
        <span className="prs-price num">{pricePair(p)}</span>
        <button className="pith-link" onClick={() => onOpen(!open)} aria-expanded={open}>
          {open ? "收起" : "改"}
        </button>
      </div>
      {p.note && !open && <p className="prs-note">{p.note}</p>}
      {!p.ready && !s.mock && <p className="prs-need">这个接口还没填密钥：到「API 接口」填好才用得上。</p>}
      {open && <PresetEditor s={s} start={p} onDone={() => onOpen(false)} onStatus={onStatus} />}
    </div>
  );
}

function PresetEditor({ s, start, onDone, onStatus }: { s: ModelStatus; start: Preset; onDone: () => void; onStatus: (s: ModelStatus) => void }) {
  const run = useSet(onStatus);
  const { confirm } = useUi();
  const [p, setP] = useState<Preset>({ id: start.id, name: start.name, model: start.model, think: start.think, effort: start.effort, note: start.note });
  const m = s.models.find((x) => x.id === p.model)?.def;
  const set = (x: Partial<Preset>) => setP((o) => ({ ...o, ...x }));
  const pickModel = (id: string) => {
    const d = s.models.find((x) => x.id === id)?.def;
    set({ model: id, think: d?.thinking === "always" ? true : p.think, effort: d && p.effort && d.efforts.includes(p.effort) ? p.effort : (d?.defaultEffort ?? null) });
  };
  const save = async () => {
    if (await run(() => api.modelPresetSave({ ...p, name: p.name.trim(), note: p.note.trim() }), p.id ? "预设改好了" : "预设加好了")) onDone();
  };
  const remove = async () => {
    if (!(await confirm({ title: `删掉预设「${p.name}」？`, message: "用了它的角色会改用「对话」那一格的预设。", confirm: "删掉", danger: true }))) return;
    if (await run(() => api.modelPresetDelete(p.id))) onDone();
  };
  const think = m ? m.thinking === "always" || (m.thinking === "switch" && p.think) : false;
  return (
    <form
      className="prs-edit"
      noValidate
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
    >
      <label className="prs-f">
        <span>预设名</span>
        <input className="pith-field" placeholder="例如 日常 · Flash Max" value={p.name} onChange={(e) => set({ name: e.target.value })} autoFocus={!p.id} maxLength={24} />
      </label>
      <label className="prs-f is-wide">
        <span>模型</span>
        <Select
          variant="field"
          value={p.model}
          onChange={pickModel}
          options={s.models.map((x) => ({ value: x.id, label: x.label, hint: `${s.providers.find((q) => q.id === x.def.provider)?.label} · ${x.def.apiModel}` }))}
        />
      </label>
      {m && m.thinking !== "never" && (
        <div className="prs-f is-wide">
          <span>想不想、想多深</span>
          <div className="prs-think">
            {m.thinking === "switch" && (
              <div className="seg">
                <button type="button" className={p.think ? "is-on" : ""} onClick={() => set({ think: true })}>
                  想
                </button>
                <button type="button" className={!p.think ? "is-on" : ""} onClick={() => set({ think: false })}>
                  不想
                </button>
              </div>
            )}
            {m.thinking === "always" && <span className="prs-always">一直想</span>}
            <div className={`seg ${think ? "" : "is-dim"}`} aria-label="想多深">
              {m.efforts.map((e) => (
                <button type="button" key={e} className={think && (p.effort ?? m.defaultEffort) === e ? "is-on" : ""} onClick={() => set({ think: true, effort: e })} title={e}>
                  {EFFORT[e] ?? e}
                </button>
              ))}
            </div>
          </div>
        </div>
      )}
      <label className="prs-f is-wide">
        <span>说明：适合干什么、要注意什么</span>
        <textarea className="pith-field" rows={2} maxLength={200} placeholder="例如：便宜的长文阅读；不会时爱猜，问事实要让它查" value={p.note} onChange={(e) => set({ note: e.target.value })} />
      </label>
      <div className="prs-act">
        <button className="pith-button pith-sweep" type="submit" disabled={!p.name.trim() || !p.model}>
          存好
        </button>
        <button className="pith-link" type="button" onClick={onDone}>
          算了
        </button>
        {p.id && (
          <button className="pith-link prs-del" type="button" onClick={() => void remove()}>
            删掉
          </button>
        )}
      </div>
    </form>
  );
}

// ---------- 用在哪 ----------

function Slots({ s, onStatus }: { s: ModelStatus; onStatus: (s: ModelStatus) => void }) {
  const run = useSet(onStatus);
  return (
    <div className="prs-slots">
      {s.slots.map((x) => (
        <div className="prs-slot" key={x.id}>
          <span className="mdl-def-k">{x.label}</span>
          <PresetPicker status={s} value={x.preset} onPick={(id) => void run(() => api.modelSlotSet(x.id, id))} />
          <span className="prs-hint">{x.hint}</span>
        </div>
      ))}
    </div>
  );
}
