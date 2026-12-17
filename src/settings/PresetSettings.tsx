// 设置 › 模型预设：别处只选预设，模型和它的参数只在这一页定。三块：
// - 模型：手填（接口、接口里的名字、显示名、最大输入、最大输出、思考和认的强度、能不能看图、价格），Pith 先填好推荐的几个；
//   中国的几家按人民币填，汇率在这里改。
// - 预设：一个模型 + 想不想、想多深 + 一句说明（适合干什么）。选的时候看得见说明和价，不用记哪个模型适合哪个。
// - 用在哪：对话、导入文献库、三档子代理各选一个预设。
// 大留白、少按钮：每一行只露「改」，点开在原地改，「存好」就收起；Esc 或 × 不改了（规则 0：不写说明）。
import { useState } from "react";
import { X } from "lucide-react";
import { useNav } from "@/app/nav";
import { api, EFFORTS, type ModelCurrency, type ModelDef, type ModelItemView, type ModelProvider, type ModelStatus, type ModelThinking, type Preset, type PresetView } from "@/shared/ipc";
import { Select } from "@/shared/controls";
import { useUi } from "@/shared/ui";
import { ScrollList } from "@/shared/ScrollList";
import { EFFORT, PresetPicker, effortLabel, pricePair, thinkOf } from "@/chat/PresetPicker";
import { useModelStatus, useSet } from "@/settings/ApiSettings";
import { clampTo } from "@/shared/format";
import { SaveTick } from "@/shared/SaveTick";

const CHINESE: ModelProvider[] = ["aliyun", "stepfun", "kimi", "deepseek"];
/** 新加一个模型时，照接口先填好思考和强度（照各家文档的写法，能改） */
const DEFAULTS: Record<ModelProvider, { thinking: ModelThinking; efforts: string[]; def: string }> = {
  anthropic: { thinking: "always", efforts: ["low", "medium", "high", "xhigh", "max"], def: "high" },
  openai: { thinking: "switch", efforts: ["low", "medium", "high", "xhigh", "max"], def: "medium" },
  google: { thinking: "always", efforts: ["low", "medium", "high", "xhigh"], def: "high" },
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
/** 模型、预设编辑区有没有改过：照保存时收拾过的样子比 */
const defKey = (x: ModelDef) =>
  JSON.stringify({
    provider: x.provider,
    apiModel: x.apiModel.trim(),
    label: x.label.trim(),
    context: x.context,
    maxOutput: x.maxOutput,
    thinking: x.thinking,
    efforts: x.thinking === "never" ? [] : x.efforts,
    defaultEffort: x.thinking === "never" ? null : x.defaultEffort,
    vision: x.vision,
    currency: x.currency,
    input: x.input,
    output: x.output,
    cacheRead: x.cacheRead,
    above: x.above ? [x.above.tokens, x.above.input, x.above.output, x.above.cacheRead] : null,
  });
const presetKey = (x: Preset) => JSON.stringify({ name: x.name.trim(), model: x.model, think: x.think, effort: x.effort, note: x.note.trim() });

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
      {s.mock && <p className="mock-tag">模拟</p>}
      <Models s={s} onStatus={put} />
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
      <div className="set-head is-h3">
        <p className="set-h3">模型</p>
        {open !== "+" && (
          <button className="prs-add set-head-add" onClick={() => setOpen("+")}>
            ＋ 新增模型
          </button>
        )}
      </div>
      <Rate s={s} onStatus={onStatus} />
      <ScrollList label="模型">
        {s.models.map((m) => (
          <ModelRow key={m.id} s={s} m={m} open={open === m.id} onOpen={(o) => setOpen(o ? m.id : null)} onStatus={onStatus} />
        ))}
      </ScrollList>
      {open === "+" && <ModelEditor s={s} old={null} start={blankDef()} onDone={() => setOpen(null)} onStatus={onStatus} />}
    </div>
  );
}

function Rate({ s, onStatus }: { s: ModelStatus; onStatus: (s: ModelStatus) => void }) {
  const run = useSet(onStatus);
  const [editing, setEditing] = useState(false);
  const [v, setV] = useState(String(s.cnyPerUsd));
  const [saving, setSaving] = useState(false);
  const n = clampTo(v, s.rateRange);
  const changed = n !== null && n !== s.cnyPerUsd;
  const save = async () => {
    if (saving) return;
    const n = clampTo(v, s.rateRange);
    if (n === null || n === s.cnyPerUsd) return setEditing(false);
    setSaving(true);
    const ok = await run(() => api.modelRateSet(n));
    setSaving(false);
    if (ok) setEditing(false);
  };
  return (
    <div className="prs-rate">
      <span className="num">$1 = ¥</span>
      {editing ? (
        <form
          className="mdl-budget"
          noValidate
          onSubmit={(e) => {
            e.preventDefault();
            void save();
          }}
          onKeyDown={(e) => e.key === "Escape" && setEditing(false)}
        >
          <input className="pith-field num" type="number" min={s.rateRange[0]} max={s.rateRange[1]} step="any" value={v} onChange={(e) => setV(e.target.value)} autoFocus />
          <SaveTick show={changed} onClick={() => void save()} pending={saving} />
          <button className="mdl-x" type="button" onClick={() => setEditing(false)} aria-label="不改">
            <X size={16} />
          </button>
        </form>
      ) : (
        <>
          <b className="num">{s.cnyPerUsd}</b>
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
  const [saving, setSaving] = useState(false);
  const set = (p: Partial<ModelDef>) => setD((x) => ({ ...x, ...p }));
  const dirty = defKey(d) !== defKey(start);
  const savable = !!d.apiModel.trim();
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
    if (!savable || saving) return;
    setSaving(true);
    const def: ModelDef = { ...d, apiModel: d.apiModel.trim(), label: d.label.trim(), efforts: d.thinking === "never" ? [] : d.efforts, defaultEffort: d.thinking === "never" ? null : d.defaultEffort };
    const ok = await run(() => api.modelDefSave(def, old));
    setSaving(false);
    if (ok) onDone();
  };
  const remove = async () => {
    if (!old) return;
    if (!(await confirm({ title: `删掉「${d.label || d.apiModel}」？`, confirm: "删掉", danger: true }))) return;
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
      onKeyDown={(e) => e.key === "Escape" && onDone()}
    >
      <label className="prs-f">
        <span>接口</span>
        <Select variant="field" value={d.provider} onChange={(v) => chooseProvider(v as ModelProvider)} options={s.providers.map((p) => ({ value: p.id, label: p.label, hint: p.cny ? "¥" : undefined }))} />
      </label>
      <label className="prs-f">
        <span>显示名</span>
        <input className="pith-field" placeholder="可空" value={d.label} onChange={(e) => set({ label: e.target.value })} />
      </label>
      <label className="prs-f is-wide">
        <span>接口里的名字</span>
        <input className="pith-field selectable" placeholder={d.provider === "openrouter" ? "厂家/模型" : "model-id"} value={d.apiModel} onChange={(e) => set({ apiModel: e.target.value })} autoFocus={!old} />
      </label>
      <label className="prs-f">
        <span>最大输入</span>
        {numIn(d.context, (n) => set({ context: n }))}
      </label>
      <label className="prs-f">
        <span>最大输出</span>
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
          <span>强度</span>
          <div className="prs-chips">
            {EFFORTS.filter((e) => e !== "none").map((e) => (
              <button type="button" key={e} className={`prs-chip ${d.efforts.includes(e) ? "is-on" : ""} ${d.defaultEffort === e ? "is-def" : ""}`} onClick={() => toggleEffort(e)} onDoubleClick={() => d.efforts.includes(e) && set({ defaultEffort: e })} title={e}>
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
        看图
      </label>
      <div className="prs-f is-wide">
        <span>价格 · 每百万 token</span>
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
          长提示另一档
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
        <button className="mdl-x" type="button" onClick={onDone} aria-label="不改">
          <X size={16} />
        </button>
        <span className="ml-auto flex flex-wrap items-center gap-3">
          {old && (
            <button className="pith-link prs-del" type="button" onClick={() => void remove()} disabled={users.length > 0}>
              删掉
            </button>
          )}
          {users.length > 0 && <em>在用：{users.join("、")}</em>}
          <SaveTick show={dirty && savable} onClick={() => void save()} pending={saving} />
        </span>
      </div>
    </form>
  );
}

// ---------- 预设 ----------

// 格子都是后端交回的，这里只是短名
const SLOT_SHORT: Record<string, string> = { chat: "对话", import: "导入文献库", subagent_worker: "简单", subagent_member: "重活", subagent_auditor: "审查", map: "导图", reader: "阅读" };

function Presets({ s, onStatus }: { s: ModelStatus; onStatus: (s: ModelStatus) => void }) {
  const [open, setOpen] = useState<string | null>(null);
  const first = s.models[0];
  return (
    <div className="prs-list">
      <div className="set-head is-h3">
        <p className="set-h3">预设</p>
        {open !== "+" && (
          <button className="prs-add set-head-add" onClick={() => setOpen("+")} disabled={!first}>
            ＋ 新增预设
          </button>
        )}
      </div>
      <ScrollList label="预设">
        {s.presets.map((p) => (
          <PresetRow key={p.id} s={s} p={p} open={open === p.id} onOpen={(o) => setOpen(o ? p.id : null)} onStatus={onStatus} />
        ))}
      </ScrollList>
      {open === "+" && <PresetEditor s={s} start={{ id: "", name: "", model: first?.id ?? "", think: true, effort: null, note: "" }} onDone={() => setOpen(null)} onStatus={onStatus} />}
    </div>
  );
}

function PresetRow({ s, p, open, onOpen, onStatus }: { s: ModelStatus; p: PresetView; open: boolean; onOpen: (o: boolean) => void; onStatus: (s: ModelStatus) => void }) {
  const nav = useNav();
  return (
    <div className={`prs-row ${open ? "is-open" : ""} ${p.ready || s.mock ? "" : "is-off"}`}>
      <div className="prs-line">
        <b>{p.name}</b>
        <span className="prs-where">
          {p.modelLabel} · {thinkOf(p)}
          {!p.ready && !s.mock && (
            <button className="prs-need" onClick={() => nav.openSettings("keys")}>
              缺密钥
            </button>
          )}
        </span>
        <span className="prs-used">
          {p.slots.map((x) => (
            <i key={x}>{SLOT_SHORT[x] ?? x}</i>
          ))}
        </span>
        <span className="prs-price num">{pricePair(p)}</span>
        <button className="pith-link" onClick={() => onOpen(!open)} aria-expanded={open}>
          {open ? "收起" : "改"}
        </button>
      </div>

      {open && <PresetEditor s={s} start={p} onDone={() => onOpen(false)} onStatus={onStatus} />}
    </div>
  );
}

function PresetEditor({ s, start, onDone, onStatus }: { s: ModelStatus; start: Preset; onDone: () => void; onStatus: (s: ModelStatus) => void }) {
  const run = useSet(onStatus);
  const { confirm } = useUi();
  const [p, setP] = useState<Preset>({ id: start.id, name: start.name, model: start.model, think: start.think, effort: start.effort, note: start.note });
  const [saving, setSaving] = useState(false);
  const m = s.models.find((x) => x.id === p.model)?.def;
  const set = (x: Partial<Preset>) => setP((o) => ({ ...o, ...x }));
  const dirty = presetKey(p) !== presetKey(start);
  const savable = !!p.name.trim() && !!p.model;
  const pickModel = (id: string) => {
    const d = s.models.find((x) => x.id === id)?.def;
    set({ model: id, think: d?.thinking === "always" ? true : p.think, effort: d && p.effort && d.efforts.includes(p.effort) ? p.effort : (d?.defaultEffort ?? null) });
  };
  const save = async () => {
    if (!savable || saving) return;
    setSaving(true);
    const ok = await run(() => api.modelPresetSave({ ...p, name: p.name.trim(), note: p.note.trim() }));
    setSaving(false);
    if (ok) onDone();
  };
  const remove = async () => {
    if (!(await confirm({ title: `删掉预设「${p.name}」？`, confirm: "删掉", danger: true }))) return;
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
      onKeyDown={(e) => {
        if (e.key === "Escape") return onDone();
        if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
          if (e.nativeEvent.isComposing) return;
          e.preventDefault();
          void save();
        }
      }}
    >
      <label className="prs-f">
        <span>名字</span>
        <input className="pith-field" value={p.name} onChange={(e) => set({ name: e.target.value })} autoFocus={!p.id} maxLength={24} />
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
          <span>思考</span>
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
        <span>备注</span>
        <textarea className="pith-field" rows={2} maxLength={200} value={p.note} onChange={(e) => set({ note: e.target.value })} />
      </label>
      <div className="prs-act">
        <button className="mdl-x" type="button" onClick={onDone} aria-label="不改">
          <X size={16} />
        </button>
        <span className="ml-auto flex flex-wrap items-center gap-3">
          {p.id && (
            <button className="pith-link prs-del" type="button" onClick={() => void remove()}>
              删掉
            </button>
          )}
          <SaveTick show={dirty && savable} onClick={() => void save()} pending={saving} />
        </span>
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
        </div>
      ))}
    </div>
  );
}
