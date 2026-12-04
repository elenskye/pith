// ?mock 的项目（2.0.0 第 2 期）：三个项目（一个写了骨架的、一个只挂上的、一个文件夹不在了的），和 Rust 一样的规矩说法。
// 对话属于哪个项目记在 mockChat 的对话上；/init 的模拟（问题卡 → 起项目）、/handoff、/takeover、/organize 也在 mockChat。
import type { Project, ProjectCreated, ProjectKind, ProjectPatch } from "@/shared/ipc";

type Args = Record<string, unknown>;

const now = () => new Date().toISOString();
const ago = (days: number) => new Date(Date.now() - days * 86400000).toISOString();
let seq = 0;
const uid = () => `pj${++seq}`;

const HOME = "/Users/mock";
const DEFAULT_HOME = `${HOME}/Pith Dev/Studio`;
let homeSet: string | null = null;

export const KINDS: ProjectKind[] = [
  { id: "code", name: "Code", line: "出软件", git: true, questions: [{ key: "stack", ask: "用什么写", default: "照仓库里已有的" }, { key: "check", ask: "怎么检查", default: "能跑的测试都跑一遍" }, { key: "env", ask: "运行环境放哪", default: "建在项目里" }, { key: "boundaries", ask: "有什么不能碰", default: "没有" }] },
  { id: "work", name: "Work", line: "出文档", git: false, questions: [{ key: "stack", ask: "交什么", default: "Word 或 PDF" }, { key: "check", ask: "谁看、怎么算好", default: "站主看过" }, { key: "boundaries", ask: "有什么不能碰", default: "没有" }] },
  { id: "research", name: "Research", line: "出研究", git: false, questions: [{ key: "stack", ask: "研究什么", default: "照站主说的" }, { key: "check", ask: "结论要什么证据", default: "每句都有出处" }, { key: "boundaries", ask: "有什么不能碰", default: "没有" }] },
];

const make = (p: Partial<Project> & Pick<Project, "name" | "slug" | "root">): Project => ({
  uid: uid(),
  kind: null,
  initialized: false,
  kbs: [],
  preset: null,
  suggestHandoff: true,
  folders: [],
  missing: false,
  createdAt: ago(10),
  updatedAt: ago(1),
  ...p,
});

export const projects: Project[] = [
  make({ uid: "pj-wn", name: "国富论读书会", slug: "wn-club", kind: "research", root: `${HOME}/Documents/Studio/wn-club`, initialized: true, kbs: ["kb-wn"], folders: [{ path: `${HOME}/Documents/Sandbox/wn-data`, writable: false, missing: false }] }),
  make({ uid: "pj-pith", name: "Pith", slug: "pith", kind: "code", root: `${HOME}/Documents/Forge/pith`, createdAt: ago(4) }),
  make({ uid: "pj-thesis", name: "毕业论文", slug: "thesis", kind: "work", root: `${HOME}/Documents/Studio/thesis`, initialized: true, kbs: ["kb-thesis"], missing: true }),
];

/** 每个项目的暂存箱（inbox/，第 4 期）：名字、来源；mockChat 的 /organize 种走 */
export const inbox: Record<string, { name: string; source: string }[]> = {
  "pj-wn": [
    { name: "Stigler-1951.pdf", source: "https://www.jstor.org/stable/1826431" },
    { name: "分工与城市化.docx", source: "Claude Code 找的：知网" },
    { name: "读书会纪要.md", source: "站主放的" },
  ],
};

/** 每个项目交出去的交接单（mockChat 的 /handoff、/takeover） */
export const tasks: Record<string, { number: number; title: string; dir: string; taken: boolean }[]> = {};

/** 项目删了：对话变成没有项目的（mockChat 挂上来） */
export const onRemoved: ((uid: string) => void)[] = [];

const find = (u: unknown) => projects.find((p) => p.uid === u) ?? (() => { throw "这个项目不在了。"; })();
const inside = (a: string, b: string) => a === b || a.startsWith(`${b}/`);
const normalize = (raw: string) => {
  const p = raw.trim().replace(/^~(?=\/|$)/, HOME).replace(/\/+$/, "");
  if (!p.startsWith("/")) throw "路径要写完整（/ 或 ~/ 开头）。";
  return p || "/";
};

/** 和 Rust 的 roots::Fence 一样的几条 */
function check(path: string, except?: string) {
  if (path === "/" || HOME.startsWith(path)) throw path === HOME ? "不能是家目录。" : "不能是 / 或家目录的上层。";
  const data = `${HOME}/Pith Dev`;
  if ((inside(path, data) || inside(data, path)) && !path.startsWith(`${data}/Studio/`)) throw "不能放在 Pith 的数据目录里。";
  if (inside(path, `${HOME}/Zotero`)) throw "不能是 ~/Zotero。";
  for (const p of projects) {
    if (p.uid === except) continue;
    for (const f of [p.root, ...p.folders.map((x) => x.path)]) {
      if (inside(path, f) || inside(f, path)) throw `和项目「${p.name}」的文件夹套在一起了。`;
    }
  }
}

/** 起一个项目：空的（Studio 下、不存在的）写骨架，别处的当成有东西、只挂上 */
export function createProject(path: string | null, name: string, slug: string, kind: string | null): ProjectCreated {
  if (!name.trim()) throw "要一个名字。";
  if (slug && !/^[a-z0-9][a-z0-9._-]{0,63}$/.test(slug)) throw "英文短名只能用小写字母、数字、横线、点、下划线。";
  const root = normalize(path ?? `${homeSet ?? DEFAULT_HOME}/${slug}`);
  const back = projects.find((p) => p.missing && p.slug === slug && path);
  if (back) {
    Object.assign(back, { root, missing: false, updatedAt: now() });
    return { project: structuredClone(back), how: "relinked", wrote: [], git: null };
  }
  check(root);
  const empty = root.includes("/Studio/");
  if (empty && !kind) throw "空文件夹要选一种类型。";
  const p = make({ name: name.trim(), slug: slug || root.split("/").pop()!.toLowerCase(), kind: kind || null, root, initialized: empty, createdAt: now(), updatedAt: now() });
  projects.push(p);
  const k = KINDS.find((x) => x.id === kind);
  const wrote = empty ? ["CLAUDE.md", "AGENTS.md", "HANDOFF.md", "ROADMAP.md", "docs/", "skills/", "scripts/", "tasks/", "inbox/", ".pith/", ".claude/", ".agents/", ...(k?.git ? [".gitignore"] : [])] : [];
  return { project: structuredClone(p), how: empty ? "initialized" : "attached", wrote, git: empty && k?.git ? true : null };
}

export const projectHandlers: Record<string, (a: Args) => unknown> = {
  project_list: () => structuredClone(projects),
  // 地址带 nogit：这台机器上没有 git（设置 › 项目里的「没有 git」）
  project_setup: () => ({ kinds: KINDS, home: homeSet ?? DEFAULT_HOME, homeSet: !!homeSet, snapshots: !new URLSearchParams(location.search).has("nogit") }),
  project_home_set: ({ path }) => void (homeSet = path ? normalize(String(path)) : null),
  project_create: ({ path, name, slug, kind }) => createProject((path as string | null) ?? null, String(name), String(slug ?? ""), (kind as string | null) ?? null),
  project_update: ({ uid: u, patch, root }) => {
    const p = find(u);
    const x = patch as ProjectPatch;
    if (root) {
      const r = normalize(String(root));
      check(r, p.uid);
      Object.assign(p, { root: r, missing: false });
    }
    if (x.name !== undefined) {
      if (!x.name.trim()) throw "要一个名字。";
      p.name = x.name.trim();
    }
    if (x.slug !== undefined) p.slug = x.slug;
    if (x.kind !== undefined) p.kind = x.kind || null;
    if (x.kbs) p.kbs = x.kbs;
    if (x.preset !== undefined) p.preset = x.preset || null;
    if (x.suggestHandoff !== undefined) p.suggestHandoff = x.suggestHandoff;
    p.updatedAt = now();
    return structuredClone(p);
  },
  project_remove: ({ uid: u }) => {
    projects.splice(projects.indexOf(find(u)), 1);
    onRemoved.forEach((f) => f(String(u)));
  },
  project_folder_add: ({ uid: u, path, writable }) => {
    const p = find(u);
    const f = normalize(String(path));
    check(f);
    p.folders.push({ path: f, writable: !!writable, missing: false });
    return structuredClone(p);
  },
  project_folder_remove: ({ uid: u, path }) => {
    const p = find(u);
    p.folders = p.folders.filter((f) => f.path !== path);
    return structuredClone(p);
  },
  project_reveal: () => undefined,
  project_inbox: ({ uid: u }) => (inbox[String(u)] ?? []).length,
  project_folder_set: ({ uid: u, path, writable }) => {
    const p = find(u);
    const f = p.folders.find((x) => x.path === path);
    if (!f) throw "这个项目没挂这个文件夹。";
    f.writable = !!writable;
    return structuredClone(p);
  },
};
