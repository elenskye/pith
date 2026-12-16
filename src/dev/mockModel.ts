// ?mock 的接口、模型预设和用量（1.3.4 起预设制）：推荐的模型、预设和默认和 src-tauri/src/gateway/catalog.rs、presets.rs
// 同一份，一本合成的账。
import { emit } from "@tauri-apps/api/event";
import type { ApiKeyWhich, CliStatus, CliToolView, ModelDef, ModelItemView, ModelProvider, ModelProviderView, ModelStatus, Preset, PresetSlot, PresetView, UsageCall, UsageSummary } from "@/shared/ipc";

type Args = Record<string, unknown>;

const C5 = ["low", "medium", "high", "xhigh", "max"];
const G4 = ["low", "medium", "high", "xhigh"];
const D = (provider: ModelProvider, apiModel: string, label: string, context: number, maxOutput: number, thinking: ModelDef["thinking"], efforts: string[], defaultEffort: string, vision: boolean, price: [number, number, number], extra: Partial<ModelDef> = {}): ModelDef => ({
  provider,
  apiModel,
  label,
  context,
  maxOutput,
  thinking,
  efforts,
  defaultEffort,
  vision,
  currency: ["aliyun", "stepfun", "kimi", "deepseek"].includes(provider) ? "cny" : "usd",
  input: price[0],
  output: price[1],
  cacheRead: price[2],
  above: null,
  ...extra,
});

let defs: ModelDef[] = [
  D("meta", "muse-ember-1.0", "Muse Ember", 1_048_576, 524_288, "always", ["minimal", ...C5], "max", true, [0.1, 0.5, 0.004], { above: { tokens: 200_000, input: 0.3, output: 1.5, cacheRead: 0.012 } }),
  D("openai", "gpt-6.1-terra", "GPT-6.1 Terra", 922_000, 128_000, "switch", C5, "medium", true, [1, 5, 0.05], { above: { tokens: 272_000, input: 2, output: 7.5, cacheRead: 0.1 } }),
  D("deepseek", "deepseek-flash", "DeepSeek V4.1 Flash", 1_048_576, 393_216, "switch", ["low", "high", "max"], "high", false, [2, 8, 0.04]),
  D("aliyun", "qwen4-max", "Qwen4-Max", 983_616, 131_072, "switch", ["low", "high", "xhigh"], "high", true, [10, 30, 0.5]),
  D("stepfun", "step-5", "Step-5", 1_000_000, 65_536, "always", C5, "medium", true, [7, 20, 0.7]),
  D("google", "gemini-4-hydrogen", "Gemini 4 Hydrogen", 1_048_576, 65_536, "always", G4, "high", true, [1.5, 7.5, 0.075]),
  D("google", "gemini-4-neon", "Gemini 4 Neon", 1_048_576, 65_536, "always", G4, "high", true, [3, 15, 0.15]),
  D("anthropic", "claude-fable-5-2", "Claude Fable 5.2", 1_000_000, 128_000, "always", C5, "high", true, [8, 40, 0.2]),
  D("anthropic", "claude-haiku-5-5", "Claude Haiku 5.5", 1_000_000, 128_000, "switch", C5, "medium", true, [0.1, 0.5, 0.01], { above: { tokens: 100_000, input: 0.5, output: 2.5, cacheRead: 0.05 }, off: "disabled" }),
  D("kimi", "kimi-k3.1-pro", "Kimi K3.1 Pro", 1_048_576, 262_144, "always", ["low", "high", "max"], "max", true, [13, 68, 1.3]),
];
const P = (id: string, name: string, model: string, effort: string, note: string): Preset => ({ id, name, model, think: true, effort, note });
let presets: Preset[] = [
  P("daily", "日常 · Flash Max", "deepseek/deepseek-flash", "max", "常驻模型，性价比极高。Pith 的功能先用它测：它答得好，这个功能就算好用。闭卷问事实容易编，要让它查。"),
  P("ember", "轻快 · Ember", "meta/muse-ember-1.0", "low", "极低成本：快速问答。偏英文；不会的常说不知道（幻觉低是因为常拒答），知识面窄。"),
  P("terra", "英文 · Terra", "openai/gpt-6.1-terra", "medium", "性价比高的常用模型，偏英文。长于看图、表格表单和自然的写作。"),
  P("qwen", "研究主力 · Qwen4-Max", "aliyun/qwen4-max", "high", "研究主力，中文强、编程弱：长周期文档审计、可溯源的引文整理、财法和学术；对同一批文献反复追问时缓存读便宜九成五。"),
  P("step", "长文阅读 · Step-5", "stepfun/step-5", "medium", "便宜的长文阅读。知识准确率比 Qwen4-Max 高，但不会时更爱猜（AA 幻觉率 36%，Qwen 28%）；一次最多写 64K。"),
  P("hydrogen", "长文献比对 · Hydrogen", "google/gemini-4-hydrogen", "high", "1M 窗口没有长文本加价，表格、扫描件、密集图表和视频很强，幻觉率最低（AA 8.5%）。专吃超长的跨文献比对；短问答别用，话多、烧思考。"),
  P("neon", "英文研究 · Neon", "google/gemini-4-neon", "high", "Qwen 的英文平替，也是这里第二强的（AA 62）、幻觉率低（14%）。价格是 Hydrogen 的两倍。"),
  P("fable", "深查 · Fable", "anthropic/claude-fable-5-2", "high", "最强，知识准确率最高。贵：一次带缓存的提问约 $0.6，难题、要深查一次时用。"),
  P("haiku", "快读 · Haiku", "anthropic/claude-haiku-5-5", "high", "Flash 级里最聪明、最快（AA 36.5，每秒约 246 token），长文读得好：读章节、快问。提示超过 10 万 token 整条按五倍价。"),
  P("kimi", "长书 · Kimi", "kimi/kimi-k3.1-pro", "high", "长文阅读最强（AA 长文推理 86.3），猜得比 GPT-6.2 Sol 少。慢、输出贵：整本书、中文材料。"),
];
const SLOTS: { id: PresetSlot; label: string }[] = [
  { id: "chat", label: "对话" },
  { id: "import", label: "导入文献库" },
  { id: "subagent_worker", label: "子代理 · 简单" },
  { id: "subagent_member", label: "子代理 · 重活" },
  { id: "subagent_auditor", label: "子代理 · 审查" },
  { id: "map", label: "导图" },
  { id: "reader", label: "阅读" },
];
// 「导图」「阅读」空着：退回「对话」那一格
const RECOMMENDED_SLOTS: Record<PresetSlot, string> = { chat: "daily", import: "haiku", subagent_worker: "daily", subagent_member: "qwen", subagent_auditor: "neon", map: "", reader: "" };
const slots: Record<PresetSlot, string> = { ...RECOMMENDED_SLOTS };

const PROVIDERS: { id: ModelProvider; label: string; key: ApiKeyWhich | null; cny?: boolean }[] = [
  { id: "anthropic", label: "Anthropic", key: "anthropic" },
  { id: "openai", label: "OpenAI", key: "openai" },
  { id: "google", label: "Gemini", key: "google" },
  { id: "vertex", label: "Vertex AI", key: null },
  { id: "meta", label: "Meta", key: "meta" },
  { id: "aliyun", label: "阿里云百炼", key: "aliyun", cny: true },
  { id: "stepfun", label: "阶跃星辰", key: "stepfun", cny: true },
  { id: "kimi", label: "Kimi", key: "kimi", cny: true },
  { id: "deepseek", label: "DeepSeek", key: "deepseek", cny: true },
  { id: "openrouter", label: "OpenRouter", key: "openrouter" },
];

const keys = new Set<ApiKeyWhich>(["anthropic", "deepseek"]);
const vertex = { project: "", location: "global", adc: false, gcloud: true };
let budget = 30;
let rounds = 40;
let rate = 7.1;

const idOf = (d: ModelDef) => `${d.provider}/${d.apiModel.trim()}`;
const ready = (p: ModelProvider) => (p === "vertex" ? !!vertex.project && vertex.adc : keys.has(PROVIDERS.find((x) => x.id === p)!.key!));
const usd = (d: ModelDef, v: number) => (d.currency === "cny" ? v / rate : v);

const status = (): ModelStatus => ({
  mock: true,
  providers: PROVIDERS.map(
    (p): ModelProviderView => ({ id: p.id, label: p.label, ready: ready(p.id), key: p.key, keyPlace: p.key ? "memory" : null, cny: !!p.cny, models: defs.filter((d) => d.provider === p.id).length }),
  ),
  otherKeys: [
    { which: "mathpix", label: "Mathpix", has: keys.has("mathpix"), place: "memory" },
    { which: "parallel", label: "Parallel", has: keys.has("parallel"), place: "memory" },
    { which: "qianfan", label: "百度千帆", has: keys.has("qianfan"), place: "memory" },
    { which: "openalex", label: "OpenAlex", has: keys.has("openalex"), place: "memory" },
  ],
  vertex,
  engine: { version: "1.0.0", tools: 31 },
  models: defs.map((d): ModelItemView => ({ id: idOf(d), label: d.label || d.apiModel, def: d, ready: true, presets: presets.filter((p) => p.model === idOf(d)).map((p) => p.name) })),
  presets: presets.map((p): PresetView => {
    const d = defs.find((x) => idOf(x) === p.model);
    const on = d ? d.thinking === "always" || (d.thinking === "switch" && p.think) : false;
    return {
      ...p,
      modelLabel: d ? d.label || d.apiModel : `（清单里没有 ${p.model}）`,
      provider: d?.provider ?? null,
      effort: on ? (p.effort && d?.efforts.includes(p.effort) ? p.effort : (d?.defaultEffort ?? null)) : null,
      ready: true,
      slots: SLOTS.filter((x) => slots[x.id] === p.id).map((x) => x.id),
      inputUsd: d ? usd(d, d.input) : 0,
      outputUsd: d ? usd(d, d.output) : 0,
      currency: d?.currency ?? "usd",
      input: d?.input ?? 0,
      output: d?.output ?? 0,
    };
  }),
  slots: SLOTS.map((x) => ({ ...x, preset: slots[x.id] })),
  cnyPerUsd: rate,
  budgetUsd: budget,
  rounds,
  budgetRange: [1, 50],
  roundsRange: [5, 200],
  rateRange: [1, 20],
});

const day = (d: number, h: number) => `2026-11-${String(d).padStart(2, "0")}T${String(h).padStart(2, "0")}:12:00.000Z`;
const call = (at: string, purpose: string, provider: string, model: string, input: number, output: number, cacheRead: number, costUsd: number, conversation?: string): UsageCall => ({
  at,
  purpose,
  provider,
  kind: "model",
  searches: 0,
  model,
  tokens: { input, output, cacheRead, cacheWrite: 0 },
  costUsd,
  estimated: false,
  mock: false,
  note: null,
  requestId: null,
  conversation: conversation ?? null,
});

/** 对话（mockChat）要的：有没有这个预设、它的窗口（2.0.0 第 15 期） */
export const chatPreset = () => slots.chat;
export const hasPreset = (id: string) => presets.some((p) => p.id === id);
/** 预设的模型窗口多大（小环照现在挑的预设算，2.0.3） */
export const presetWindow = (id: string) => defs.find((d) => idOf(d) === presets.find((p) => p.id === id)?.model)?.context ?? 200_000;

export const ledger: UsageCall[] = [
  call(day(3, 9), "research_conclude", "anthropic", "claude-opus-5-5", 9_000, 3_000, 0, 0.096),
  call(day(3, 9), "research_extract", "openai_compatible", "deepseek-flash", 60_000, 9_000, 0, 0.029),
  call(day(9, 14), "concept_search", "openai", "gpt-6.1-sol", 4_000, 600, 0, 0.02),
  call(day(14, 20), "chat", "anthropic", "claude-sonnet-5-5", 2_400, 900, 18_000, 0.0156, "c-wn"),
  call(day(21, 10), "chat", "anthropic", "claude-sonnet-5-5", 1_800, 1_100, 26_000, 0.0172, "c-wn"),
  call(day(25, 16), "chat_subagent", "anthropic", "claude-opus-5-5", 30_000, 4_000, 0, 0.2, "c-wn"),
  call(day(26, 8), "chat", "anthropic", "claude-sonnet-5-5", 1_200, 700, 31_000, 0.0125, "c-wn"),
  call(day(30, 9), "chat", "deepseek", "deepseek-flash", 3_000, 1_400, 40_000, 0.0028, "c-wn"),
  call(day(30, 9), "chat_subagent", "meta", "muse-ember-1.0", 52_000, 3_000, 0, 0.0067, "c-wn"),
];

function summary(conversation: string | null): UsageSummary {
  const real = ledger.filter((c) => !c.mock);
  const days = Array.from({ length: 30 }, (_, i) => real.filter((c) => Number(c.at.slice(8, 10)) === i + 1).reduce((a, c) => a + c.costUsd, 0));
  const slice = (key: (c: UsageCall) => string, label: (k: string) => string) => {
    const m = new Map<string, { usd: number; calls: number }>();
    for (const c of real) {
      const k = key(c);
      const v = m.get(k) ?? { usd: 0, calls: 0 };
      m.set(k, { usd: v.usd + c.costUsd, calls: v.calls + 1 });
    }
    return [...m.entries()].map(([k, v]) => ({ key: k, label: label(k), ...v })).sort((a, b) => b.usd - a.usd);
  };
  const PL: Record<string, string> = Object.fromEntries([
    ...PROVIDERS.map((p) => [p.id, p.label]),
    ["openai_compatible", "DeepSeek"],
    ["parallel", "Parallel"],
    ["qianfan", "百度千帆"],
    ["openalex", "OpenAlex"],
  ]);
  const input = real.reduce((a, c) => a + c.tokens.input, 0);
  const read = real.reduce((a, c) => a + c.tokens.cacheRead, 0);
  return {
    month: "2026-11",
    spentUsd: real.reduce((a, c) => a + c.costUsd, 0),
    budgetUsd: budget,
    mock: true,
    ledgerError: null,
    byProvider: slice((c) => PL[c.provider] ?? c.provider, (k) => k),
    days,
    cache: { input, read, write: 0, hitRate: read / Math.max(1, input + read) },
    recent: [...ledger].reverse().slice(0, 20),
    conversationUsd: conversation ? real.filter((c) => c.conversation === conversation).reduce((a, c) => a + c.costUsd, 0) : null,
  };
}

export const modelHandlers: Record<string, (a: Args) => unknown> = {
  model_status: () => status(),
  model_def_save: ({ def, old }) => {
    const d = def as ModelDef;
    if (!d.apiModel.trim() || /\s/.test(d.apiModel.trim())) throw "接口里的名字只能有英文字母、数字和 . - _ : / @ ~，不超过 120 个字符。";
    if (d.thinking !== "never" && d.efforts.length === 0) throw "会思考的模型至少要选一档强度。";
    if (d.defaultEffort && !d.efforts.includes(d.defaultEffort)) throw `默认强度「${d.defaultEffort}」不在它认的几档里。`;
    const id = idOf(d);
    if (defs.some((x) => idOf(x) === id && idOf(x) !== old)) throw `清单里已经有这个接口上的「${d.apiModel}」了。`;
    const i = old ? defs.findIndex((x) => idOf(x) === old) : -1;
    if (i >= 0) defs[i] = d;
    else defs = [...defs, d];
    presets = presets.map((p) => (p.model === old || p.model === id ? { ...p, model: id, effort: p.effort && d.efforts.includes(p.effort) ? p.effort : null, think: d.thinking === "always" ? true : p.think } : p));
    return status();
  },
  model_def_delete: ({ id }) => {
    const users = presets.filter((p) => p.model === id).map((p) => p.name);
    if (users.length) throw `预设「${users.join("」「")}」在用它，先删掉或换掉那几个预设。`;
    defs = defs.filter((d) => idOf(d) !== id);
    return status();
  },
  model_preset_save: ({ preset }) => {
    const p = { ...(preset as Preset) };
    if (!p.name.trim()) throw "预设名写 1 到 24 个字。";
    if (presets.some((x) => x.name === p.name.trim() && x.id !== p.id)) throw `已经有叫「${p.name.trim()}」的预设了。`;
    const d = defs.find((x) => idOf(x) === p.model);
    if (!d) throw "模型清单里没有这个模型。";
    if (!p.think && d.thinking === "always") throw `${d.label} 的思考关不掉。`;
    if (!p.id) p.id = `p${Date.now()}`;
    const i = presets.findIndex((x) => x.id === p.id);
    presets = i >= 0 ? presets.map((x) => (x.id === p.id ? p : x)) : [...presets, p];
    return status();
  },
  // 用着的格子照没设时退回：推荐的还在用推荐的；不然对话、导入退回「日常」（没了用第一个），别的清空（运行时跟对话）
  model_preset_delete: ({ id }) => {
    if (presets.length <= 1) throw "至少留一个预设。";
    presets = presets.filter((p) => p.id !== id);
    const has = (p: string) => presets.some((x) => x.id === p);
    const fallback = has("daily") ? "daily" : presets[0].id;
    for (const x of SLOTS) {
      if (slots[x.id] !== id) continue;
      const rec = RECOMMENDED_SLOTS[x.id];
      slots[x.id] = rec && has(rec) ? rec : x.id === "chat" || x.id === "import" ? fallback : "";
    }
    return status();
  },
  model_slot_set: ({ slot, preset }) => {
    if (!presets.some((p) => p.id === preset)) throw "没有这个预设。";
    slots[slot as PresetSlot] = String(preset);
    return status();
  },
  model_rate_set: ({ cnyPerUsd }) => {
    const v = Number(cnyPerUsd);
    if (!(v >= 1 && v <= 20)) throw "汇率写 1 到 20 之间的数（1 美元 = 多少元）。";
    rate = v;
    return status();
  },
  model_rounds_set: ({ rounds: n }) => {
    const v = Number(n);
    if (!Number.isInteger(v) || v < 5 || v > 200) throw new Error("一回最多几轮要在 5 到 200 之间。");
    rounds = v;
    return status();
  },
  model_key_set: ({ which, key }) => {
    if (!String(key).trim()) throw "先粘贴密钥。";
    keys.add(which as ApiKeyWhich);
    return status();
  },
  model_key_clear: ({ which }) => {
    keys.delete(which as ApiKeyWhich);
    return status();
  },
  model_vertex_set: ({ config }) => {
    const c = config as { project: string; location: string };
    vertex.project = c.project;
    vertex.location = c.location || "global";
    return status();
  },
  usage_summary: ({ conversation }) => summary((conversation as string | null) ?? null),
  agent_budget_set: ({ usd }) => {
    const n = Number(usd);
    if (!Number.isFinite(n) || n < 1 || n > 50) throw "月度上限要在 $1 到 $50 之间。";
    budget = Math.round(n * 100) / 100;
  },
  ...cliHandlers(),
};

/** 设置 › 命令行工具：gcloud 装好并登录了，Codex 没装；点「安装」「更新」走一段假进度再装好 */
function cliHandlers(): Record<string, (a: Args) => unknown> {
  const cli = "~/Pith Dev/Studio/CLI";
  const tools: CliToolView[] = [
    { id: "gcloud", name: "gcloud", installed: true, version: "551.0.0", dir: `${cli}/gcloud`, login: true, running: false, progress: null, error: null },
    { id: "codex", name: "Codex", installed: false, version: null, dir: `${cli}/codex`, login: false, running: false, progress: null, error: null },
  ];
  let path = true;
  const view = (): CliStatus => ({ tools: tools.map((t) => ({ ...t })), path, bin: `${cli}/bin` });
  return {
    cli_status: () => view(),
    cli_install: ({ tool }) => {
      const t = tools.find((x) => x.id === tool);
      if (!t) throw `没有 ${String(tool)}。`;
      if (t.running) throw `${t.name} 正在装。`;
      Object.assign(t, { running: true, progress: t.installed ? null : 0, error: null });
      const steps = t.installed ? [null, null, null] : [0.2, 0.45, 0.7, 0.95, null];
      steps.forEach((p, i) =>
        setTimeout(() => {
          t.progress = p;
          void emit("cli-changed", view());
        }, (i + 1) * 600),
      );
      setTimeout(() => {
        Object.assign(t, { running: false, progress: null, installed: true, version: t.id === "codex" ? "0.98.0" : "552.0.0" });
        void emit("cli-changed", view());
      }, (steps.length + 1) * 600);
      return view();
    },
    cli_path_set: ({ on }) => {
      path = Boolean(on);
      return view();
    },
    cli_reveal: () => null,
  };
}
