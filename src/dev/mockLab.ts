// 小实验的假后端：三份样例，加一份调到 7 就死循环的、一份没过检查的。改名、删除只改内存。
import type { LabDoc, LabInfo, LabKind } from "@/shared/ipc";
import simpsonSpec from "@/lab/samples/simpson-paradox/spec.json?raw";
import simpsonCanvas from "@/lab/samples/simpson-paradox/canvas.js?raw";
import bayesSpec from "@/lab/samples/bayes-update/spec.json?raw";
import bayesCanvas from "@/lab/samples/bayes-update/canvas.js?raw";
import prisonerSpec from "@/lab/samples/repeated-prisoner/spec.json?raw";
import prisonerCanvas from "@/lab/samples/repeated-prisoner/canvas.js?raw";
// 放在 Rust 那边：它的测试守着这份真过得了检查
import runawaySpec from "../../src-tauri/src/lab/fixtures/runaway/spec.json?raw";
import runawayCanvas from "../../src-tauri/src/lab/fixtures/runaway/canvas.js?raw";

type MockLab = { kind: LabKind; modified: string; doc: Omit<LabDoc, "name" | "rev"> };

const ago = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();

function passed(minutes: number, spec: string, canvas: string): MockLab {
  const { title, goal, kind } = JSON.parse(spec) as { title: string; goal: string; kind: LabKind };
  return { kind, modified: ago(minutes), doc: { title, goal, spec, canvas, problems: [] } };
}

const idOf = (spec: string | null): string => (spec && (JSON.parse(spec) as { id?: string }).id) || "";

const labs = new Map<string, MockLab>([
  ["Simpson Paradox", passed(1, simpsonSpec, simpsonCanvas)],
  ["Bayes Update", passed(90, bayesSpec, bayesCanvas)],
  ["Repeated Prisoner", passed(60 * 26, prisonerSpec, prisonerCanvas)],
  ["Runaway", passed(60 * 50, runawaySpec, runawayCanvas)],
  ["Broken", {
    kind: "tune",
    modified: ago(60 * 80),
    doc: {
      title: "中心极限定理",
      goal: "看清样本均值的分布怎么随样本量收窄。",
      spec: null,
      canvas: null,
      problems: [
        { file: "spec.json", line: 0, message: "invariants.0.cases.0「样本越大越窄」不成立（默认值）：n 增大时 spread 没有一路降：0.5、0.5、0.4" },
        { file: "canvas.js", line: 12, message: "compute 交回的 state.mean 是 NaN（n=0）" },
      ],
    },
  }],
]);

const GONE = "这个实验不在了。";
const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();
const find = (name: unknown) => [...labs.keys()].find((n) => same(n, String(name)));

/** 对话里写成一个（mockChat.ts）：交回撤它的办法 */
export function mockLabWrite(id: string, name: string, title: string): () => void {
  labs.set(name, passed(0, JSON.stringify({ ...JSON.parse(simpsonSpec), id, title }), simpsonCanvas));
  return () => void labs.delete(name);
}

export const labHandlers = {
  labs_list: (): LabInfo[] =>
    [...labs].map(([name, { kind, modified, doc }]) => ({ id: idOf(doc.spec) || name, name, title: doc.title, kind, modified })).sort((a, b) => b.modified.localeCompare(a.modified)),
  lab_read: ({ name }: Record<string, unknown>): LabDoc => {
    const found = find(name);
    if (!found) throw GONE;
    return { name: found, rev: `mock-${found}`, ...structuredClone(labs.get(found)!.doc) };
  },
  lab_rename: ({ name, to }: Record<string, unknown>) => {
    const next = String(to).trim();
    if (!/^[A-Za-z0-9][A-Za-z0-9 _-]{0,63}$/.test(next)) throw "名字用英文：字母或数字开头，只用字母、数字、空格、- _，最多 64 个。";
    const found = find(name);
    if (!found) throw GONE;
    if ([...labs.keys()].some((n) => n !== found && same(n, next))) throw "已经有这个名字的实验。";
    const lab = labs.get(found)!;
    labs.delete(found);
    labs.set(next, lab);
    return next;
  },
  lab_delete: ({ name }: Record<string, unknown>) => {
    const found = find(name);
    if (found) labs.delete(found);
    return null;
  },
  // 浏览器里写不了选的位置，改成下载
  lab_export: ({ path, html }: Record<string, unknown>) => {
    const file = String(path);
    if (!file.startsWith("/") || !/\.html$/i.test(file)) throw "请选一个 .html 的位置。";
    const url = URL.createObjectURL(new Blob([String(html)], { type: "text/html" }));
    const link = Object.assign(document.createElement("a"), { href: url, download: file.split("/").pop()! });
    link.click();
    setTimeout(() => URL.revokeObjectURL(url), 10_000);
    return null;
  },
};
