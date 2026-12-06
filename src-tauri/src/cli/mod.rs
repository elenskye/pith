//! 命令行 `pith`（2.0.0 第 4 期，`decisions/0055`）：外面的 Agent（Claude Code 等）在项目文件夹里查站主的知识库。
//!
//! - **只读**：库用只读方式打开（`SQLITE_OPEN_READ_ONLY`，再加 `query_only`）；不写 Pith 的数据目录（WAL 的 `-shm` 除外，SQLite 读的时候要它）；
//!   不带密钥、不联网、不花钱。本机向量服务开着才按意思找，不替它启动（`LocalModels::passive`）。能写的只有当前项目的 `inbox/` 和 `materials/`。
//! - **认项目**：从当前文件夹往上找 `.pith/project.json`；找不到拿当前路径对库里记的项目文件夹。不在项目里：一句话、退出码 2。
//! - **范围**：只认这个项目引用的知识库（`projects.kbs`）；空的什么都查不到。
//! - 默认输出给 Agent 看的 Markdown；`--json` 给结构化的。
//!
//! 入口在 `src/bin/pith.rs`（只取环境、打印），逻辑都在这里，测试直接调 `run`。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde_json::{Value, json};

use crate::common::err;
use crate::kb::passages::{self, Passage};
use crate::kb::{Borrowed, retrieve};
use crate::local::LocalModels;
use crate::paths::DataPaths;
use crate::project::store::Project;

/// 用法（项目里的 `skills/pith/SKILL.md` 就是这一份；`pith skill` 打出来）
pub const SKILL: &str = include_str!("../../defaults/skills/pith/SKILL.md");

/// 不在项目里
pub const OUTSIDE: i32 = 2;
const USAGE_CODE: i32 = 64;
const CLIP: usize = 1500;

/// 跑一次的环境：数据目录、当前文件夹、本机模型（只用开着的）、现在的时间
pub struct Ctx {
    pub data: PathBuf,
    pub cwd: PathBuf,
    pub local: LocalModels,
    pub now: String,
}

/// 结果：退出码和要打印的字（0 打到 stdout，别的打到 stderr）
#[derive(Debug, PartialEq)]
pub struct Out {
    pub code: i32,
    pub text: String,
}

impl Out {
    fn ok(text: impl Into<String>) -> Out {
        Out { code: 0, text: text.into() }
    }
    fn fail(text: impl Into<String>) -> Out {
        Out { code: 1, text: text.into() }
    }
}

const HELP: &str = "pith：在项目文件夹里查站主的 Pith 知识库（只读）。

  pith kb list [--kb 库名]
  pith kb find \"<问句>\" [--kb 库名] [--limit 8]
  pith kb read P123 [--around 2]
  pith kb read M12 [--from 1] [--limit 40]
  pith kb file M12
  pith lib cite M12 [--format csl-json|text]
  pith inbox add <文件> --source \"<来源>\" [--note \"<备注>\"]
  pith skill

都能加 --json。全部用法：pith skill";

/// 解析好的参数：位置参数和 `--名字 值`（`--json` 不带值）
struct Args {
    pos: Vec<String>,
    flags: HashMap<String, String>,
    json: bool,
    /// `--help`、`-h` 写在哪都算（`pith inbox add --help`）
    help: bool,
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut pos = Vec::new();
    let mut flags = HashMap::new();
    let mut json = false;
    let mut help = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--json" {
            json = true;
        } else if a == "--help" || a == "-h" {
            help = true;
        } else if a == "--version" {
            pos.push("version".to_string());
        } else if let Some(k) = a.strip_prefix("--") {
            let (k, v) = match k.split_once('=') {
                Some((k, v)) => (k.to_string(), v.to_string()),
                None => (k.to_string(), it.next().cloned().ok_or_else(|| format!("--{k} 后面要给值。"))?),
            };
            if !["kb", "limit", "around", "from", "format", "source", "note"].contains(&k.as_str()) {
                return Err(format!("不认得 --{k}。"));
            }
            flags.insert(k, v);
        } else {
            pos.push(a.clone());
        }
    }
    Ok(Args { pos, flags, json, help })
}

impl Args {
    fn num(&self, k: &str, default: usize, min: usize, max: usize) -> Result<usize, String> {
        match self.flags.get(k) {
            None => Ok(default),
            Some(v) => v.trim().parse::<usize>().map(|n| n.clamp(min, max)).map_err(|_| format!("--{k} 要一个数。")),
        }
    }
}

/// `pith` 的入口：取环境（数据目录照 `paths.rs`，`PITH_DATA_DIR` 覆盖）、跑、打印，交回退出码
pub fn main() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let home = crate::project::home();
    let ctx = Ctx {
        data: crate::paths::resolve_root(&home, std::env::var_os(crate::paths::DATA_DIR_ENV).map(PathBuf::from)),
        cwd: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
        local: LocalModels::detect().passive(),
        now: crate::text::now_iso(),
    };
    let out = run(&args, &ctx);
    // 管道那头关了（`pith kb find … | head`）不算出错：`println!` 这时会 panic
    use std::io::Write;
    let _ = if out.code == 0 { writeln!(std::io::stdout(), "{}", out.text) } else { writeln!(std::io::stderr(), "{}", out.text) };
    out.code
}

/// 跑一条命令（`args` 不含程序名）
pub fn run(args: &[String], ctx: &Ctx) -> Out {
    let a = match parse(args) {
        Ok(a) => a,
        Err(e) => return Out { code: USAGE_CODE, text: format!("{e}\n\n{HELP}") },
    };
    if a.help {
        return Out::ok(HELP);
    }
    let words: Vec<&str> = a.pos.iter().map(String::as_str).collect();
    match words.as_slice() {
        [] | ["help"] => return Out::ok(HELP),
        ["skill"] => return Out::ok(SKILL),
        ["version"] => return Out::ok(format!("pith {}", env!("CARGO_PKG_VERSION"))),
        _ => {}
    }
    let known = matches!(words.as_slice(), ["kb", "list"] | ["kb", "find", _] | ["kb", "read", _] | ["kb", "file", _] | ["lib", "cite", _] | ["inbox", "add", _]);
    if !known {
        return Out { code: USAGE_CODE, text: format!("不认得这条命令：pith {}\n\n{HELP}", args.join(" ")) };
    }
    let (c, project) = match open(ctx) {
        Ok(x) => x,
        Err(o) => return o,
    };
    let kbs: Vec<String> = project.kbs.iter().filter(|k| crate::kb::store::kb_id(&c, k).is_ok()).cloned().collect();
    let s = Scope { c: &c, project: &project, kbs, ctx };
    let done = match words.as_slice() {
        ["kb", "list"] => s.list(&a),
        ["kb", "find", q] => s.find(q, &a),
        ["kb", "read", h] => s.read(h, &a),
        ["kb", "file", m] => s.file(m, &a),
        ["lib", "cite", m] => s.cite(m, &a),
        ["inbox", "add", f] => s.inbox_add(f, &a),
        _ => unreachable!(),
    };
    match done {
        Ok(v) if a.json => Out::ok(serde_json::to_string_pretty(&v.1).unwrap_or_default()),
        Ok(v) => Out::ok(v.0),
        Err(e) => Out::fail(e),
    }
}

// ---------- 打开库、认项目 ----------

/// 路径写进 SQLite 的 URI（`file:` 后面）：空格、`?`、`#`、`%` 要转义
fn uri(path: &Path) -> String {
    let mut s = String::from("file:");
    for b in path.to_string_lossy().bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => s.push(b as char),
            _ => s.push_str(&format!("%{b:02X}")),
        }
    }
    s
}

/// 只读打开主库，挂上检索索引（`search.db` 也只读；还没有知识库的索引就在内存里临时建一份）
pub fn open_readonly(paths: &DataPaths) -> Result<Connection, String> {
    if !paths.library_db.is_file() {
        return Err("没找到 Pith 的库。先开一次 Pith。".into());
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let c = Connection::open_with_flags(format!("{}?mode=ro", uri(&paths.library_db)), flags).map_err(|e| format!("打不开 Pith 的库：{e}"))?;
    c.busy_timeout(std::time::Duration::from_secs(5)).map_err(err)?;
    let v = crate::db::user_version(&c)?;
    let latest = crate::db::latest();
    if v > latest {
        return Err("这个 pith 命令比 Pith 旧：跟着 Pith 重装一次。".into());
    }
    if v < latest {
        return Err("Pith 的库还是旧版的：先开一次新版 Pith，让它升级。".into());
    }
    let has = |c: &Connection| -> bool {
        let n: i64 = c.query_row("SELECT COUNT(*) FROM search.sqlite_master WHERE name IN ('kb_fts', 'kb_vecs')", [], |r| r.get(0)).unwrap_or(0);
        n == 2
    };
    let attached = paths.search_db.is_file() && c.execute_batch(&format!("ATTACH DATABASE '{}?mode=ro' AS search", uri(&paths.search_db).replace('\'', "''"))).is_ok();
    if !attached || !has(&c) {
        if attached {
            c.execute_batch("DETACH DATABASE search").map_err(err)?;
        }
        c.execute_batch("ATTACH DATABASE ':memory:' AS search").map_err(err)?;
        crate::kb::index::ensure(&c)?;
    }
    c.execute_batch("PRAGMA query_only = 1").map_err(err)?;
    Ok(c)
}

/// 当前文件夹属于哪个项目：往上找 `.pith/project.json`；找不到对库里记的文件夹（最长的那个）。
/// `.pith/project.json` 是文件夹里的一个文件，谁都能写（复制来的、解压来的、别人给的）：只有它所在的文件夹
/// 就是库里记的这个项目的文件夹（主文件夹或挂的）才认，不然抄一个 uid 就能读到那个项目引用的知识库
pub fn which_project(c: &Connection, cwd: &Path) -> Result<Option<Project>, String> {
    let here = std::fs::canonicalize(cwd).unwrap_or_else(|_| cwd.to_path_buf());
    let real = |s: &str| std::fs::canonicalize(s).unwrap_or_else(|_| PathBuf::from(s));
    for dir in here.ancestors() {
        if let Some(uid) = crate::project::init::read_marker(dir)
            && let Some(p) = crate::project::store::find(c, &uid)?
            && std::iter::once(&p.root).chain(p.folders.iter().map(|f| &f.path)).any(|f| real(f) == dir)
        {
            return Ok(Some(p));
        }
    }
    let mut best: Option<(usize, Project)> = None;
    for p in crate::project::store::list(c)? {
        for f in std::iter::once(p.root.clone()).chain(p.folders.iter().map(|f| f.path.clone())) {
            let f = real(&f);
            if here.starts_with(&f) {
                let n = f.as_os_str().len();
                if best.as_ref().is_none_or(|(m, _)| n > *m) {
                    best = Some((n, p.clone()));
                }
            }
        }
    }
    Ok(best.map(|(_, p)| p))
}

fn open(ctx: &Ctx) -> Result<(Connection, Project), Out> {
    let c = open_readonly(&DataPaths::new(ctx.data.clone())).map_err(Out::fail)?;
    match which_project(&c, &ctx.cwd) {
        Ok(Some(p)) => Ok((c, p)),
        Ok(None) => Err(Out { code: OUTSIDE, text: "这里不在 Pith 的项目里。到项目文件夹里再跑；还没有项目就让站主在 Pith 里起一个（/init）或者把这个文件夹挂成项目。".into() }),
        Err(e) => Err(Out::fail(e)),
    }
}

// ---------- 命令 ----------

type Done = Result<(String, Value), String>;

struct Scope<'a> {
    c: &'a Connection,
    project: &'a Project,
    /// 项目引用的、还在的库（uid）
    kbs: Vec<String>,
    ctx: &'a Ctx,
}

const NO_KBS: &str = "这个项目没引用知识库，什么也查不到。站主在 Pith 设置 › 项目里勾上要用的库。";

/// 「M12」「m12」「12」
fn material_handle(s: &str) -> Option<i64> {
    let t = s.trim();
    t.strip_prefix(['M', 'm']).unwrap_or(t).parse().ok()
}

fn clip(text: &str, id: i64) -> String {
    let n = text.chars().count();
    if n <= CLIP { text.to_string() } else { format!("{}……（这一段还有 {} 字：pith kb read P{id}）", text.chars().take(CLIP).collect::<String>(), n - CLIP) }
}

fn safe_name(s: &str) -> String {
    let t: String = s.chars().map(|ch| if ch.is_control() || "/\\:*?\"<>|".contains(ch) { ' ' } else { ch }).collect();
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    let t: String = t.chars().take(80).collect();
    if t.is_empty() { "material".into() } else { t }
}

/// 检索结果里给外面看的一条
struct Shown<'h> {
    passage: &'h Passage,
    source: &'h retrieve::Source,
    pair: Vec<&'h Passage>,
    pair_source: Option<&'h retrieve::Source>,
    score: Option<f32>,
}

/// 只给范围（项目引用的库）里的：检索在译本里找到一段时会把主的换成原著那一段，原著可能不在范围里。
/// 主的在范围外、对照的在范围里：给对照的那一段；都不在：这一条不给。对照的也只留范围里的
fn in_scope<'h>(h: &'h retrieve::Hit, scope: &[i64]) -> Option<Shown<'h>> {
    let pair: Vec<&Passage> = h.pair.iter().filter(|p| scope.contains(&p.material_id)).collect();
    if scope.contains(&h.passage.material_id) {
        return Some(Shown { passage: &h.passage, source: &h.source, pair_source: h.pair_source.as_ref().filter(|_| !pair.is_empty()), pair, score: h.score });
    }
    let first = *pair.first()?;
    Some(Shown { passage: first, source: h.pair_source.as_ref()?, pair: Vec::new(), pair_source: None, score: h.score })
}

fn passage_json(p: &Passage) -> Value {
    json!({ "id": format!("P{}", p.id), "role": p.role, "locator": retrieve::locator(p), "page": p.page, "text": p.text })
}

impl Scope<'_> {
    fn names(&self) -> Result<Vec<(String, String)>, String> {
        Ok(crate::kb::store::kbs_list(self.c)?.into_iter().filter(|k| self.kbs.contains(&k.uid)).map(|k| (k.uid, k.name)).collect())
    }

    /// `--kb 名`：项目引用的库里叫这个名字的（也认 uid）；没给是全部
    fn chosen(&self, a: &Args) -> Result<Vec<String>, String> {
        let Some(want) = a.flags.get("kb").map(|s| s.trim()) else { return Ok(self.kbs.clone()) };
        self.names()?.into_iter().find(|(u, n)| n == want || u == want).map(|(u, _)| vec![u]).ok_or_else(|| format!("这个项目没引用叫「{want}」的库。pith kb list 看有哪些。"))
    }

    /// 材料在不在项目引用的库里
    fn material(&self, raw: &str) -> Result<retrieve::Source, String> {
        let id = material_handle(raw).ok_or_else(|| format!("「{raw}」不是材料号（M12 这样的）。"))?;
        if !retrieve::scope(self.c, &self.kbs)?.contains(&id) {
            return Err(format!("找不到 M{id}：材料号不对，或者它不在这个项目引用的库里。"));
        }
        retrieve::source(self.c, id)
    }

    fn list(&self, a: &Args) -> Done {
        let names = self.names()?;
        if names.is_empty() {
            return Ok((NO_KBS.into(), json!({ "project": self.project.name, "kbs": [] })));
        }
        if a.flags.contains_key("kb") {
            let kb = self.chosen(a)?.remove(0);
            let name = names.iter().find(|(u, _)| *u == kb).map(|(_, n)| n.clone()).unwrap_or_default();
            let id = crate::kb::store::kb_id(self.c, &kb)?;
            let mut st = self
                .c
                .prepare("SELECT x.id, x.kind, x.title, x.sub, (SELECT COUNT(*) FROM passages p WHERE p.material_id = x.id AND p.role <> 'matter') FROM kb_members m JOIN kb_materials x ON x.id = m.material_id WHERE m.kb_id = ?1 ORDER BY x.tended_at DESC, x.id DESC")
                .map_err(err)?;
            let rows: Vec<(i64, String, String, String, i64)> = st.query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
            let mut text = format!("「{name}」里有 {} 份材料：\n", rows.len());
            for (id, kind, title, sub, n) in &rows {
                let sub = if sub.is_empty() { String::new() } else { format!(" {sub}") };
                text.push_str(&format!("- M{id} {} 《{title}》{sub} · {n} 段\n", retrieve::kind_name(kind)));
            }
            let items: Vec<Value> = rows.iter().map(|(id, kind, title, sub, n)| json!({ "id": format!("M{id}"), "kind": kind, "title": title, "sub": sub, "passages": n })).collect();
            return Ok((text, json!({ "kb": name, "materials": items })));
        }
        let all = crate::kb::store::kbs_list(self.c)?;
        let mut text = format!("项目「{}」引用了 {} 个知识库：\n", self.project.name, names.len());
        let mut items = Vec::new();
        for (uid, name) in &names {
            let n = all.iter().find(|k| &k.uid == uid).map_or(0, |k| k.count);
            text.push_str(&format!("- {name}：{n} 份材料\n"));
            items.push(json!({ "name": name, "materials": n }));
        }
        text.push_str("（pith kb list --kb 库名 列出一个库的材料；pith kb find \"问句\" 找段落。）");
        Ok((text, json!({ "project": self.project.name, "kbs": items })))
    }

    fn find(&self, q: &str, a: &Args) -> Done {
        let q = q.trim();
        if q.is_empty() {
            return Err("要给问句：pith kb find \"分工和市场的关系\"".into());
        }
        let limit = a.num("limit", 8, 1, 20)?;
        let kbs = self.chosen(a)?;
        if kbs.is_empty() {
            return Ok((NO_KBS.into(), json!({ "query": q, "mode": "none", "hits": [], "note": NO_KBS })));
        }
        let names: Vec<String> = self.names()?.into_iter().filter(|(u, _)| kbs.contains(u)).map(|(_, n)| format!("「{n}」")).collect();
        let found = retrieve::search(&Borrowed(self.c), &self.ctx.local, q, &kbs, limit)?;
        let scope = retrieve::scope(self.c, &kbs)?;
        let how = match (found.mode, found.reranked) {
            ("semantic", true) => "按意思和词找，重排过",
            ("semantic", false) => "按意思和词找",
            (_, true) => "只按词找，重排过",
            _ => "只按词找",
        };
        let note = found.note.clone().map(|n| n.replace("kb_read", "pith kb read")).unwrap_or_default();
        let shown: Vec<Shown> = found.hits.iter().filter_map(|h| in_scope(h, &scope)).collect();
        let mut text = if shown.is_empty() {
            format!("在{}里没找到和「{q}」有关的段落（{how}）。换个说法再找，或者 pith kb list --kb 库名 看有哪些材料。", names.join(""))
        } else {
            format!("在{}里找「{q}」：{} 段（{how}）。", names.join(""), shown.len())
        };
        if !note.is_empty() {
            text.push_str(&format!("\n（{note}）"));
        }
        let mut hits = Vec::new();
        for h in &shown {
            let unit = if h.passage.unit_label.is_empty() || h.passage.key.is_empty() { String::new() } else { format!(" · {}", h.passage.unit_label) };
            text.push_str(&format!("\n\n[P{}] {} · M{} · {}{unit}\n{}", h.passage.id, retrieve::title_line(h.source), h.source.id, retrieve::locator(h.passage), clip(&h.passage.text, h.passage.id)));
            if let (Some(first), Some(ps)) = (h.pair.first(), h.pair_source.filter(|_| !h.pair.is_empty())) {
                let handles = h.pair.iter().map(|p| format!("P{}", p.id)).collect::<Vec<_>>().join(", ");
                let body = h.pair.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join("\n");
                text.push_str(&format!("\n  对照 [{handles}] 《{}》 {}：{}", ps.title, retrieve::locator(first), clip(&body, first.id)));
            }
            hits.push(json!({
                "id": format!("P{}", h.passage.id),
                "material": format!("M{}", h.source.id),
                "title": h.source.title,
                "sub": h.source.sub,
                "locator": retrieve::locator(h.passage),
                "unit": h.passage.unit_label,
                "page": h.passage.page,
                "text": h.passage.text,
                "score": h.score,
                "pair": h.pair.iter().map(|p| passage_json(p)).collect::<Vec<_>>(),
            }));
        }
        if !shown.is_empty() {
            text.push_str("\n\n（引用时在句子后面写编号，如 [P123]；上下文用 pith kb read P123。）");
        }
        Ok((text, json!({ "query": q, "mode": found.mode, "reranked": found.reranked, "note": found.note, "hits": hits })))
    }

    fn read(&self, h: &str, a: &Args) -> Done {
        let t = h.trim();
        if t.starts_with(['M', 'm']) {
            return self.read_material(t, a);
        }
        let id = crate::kb::read::handle(t).ok_or_else(|| format!("「{h}」不是段落编号（P123）或材料号（M12）。"))?;
        let missing = || format!("找不到 P{id}：编号不对，或者它不在这个项目引用的库里。");
        let p = passages::get(self.c, id)?.ok_or_else(missing)?;
        if !retrieve::scope(self.c, &self.kbs)?.contains(&p.material_id) {
            return Err(missing());
        }
        let src = retrieve::source(self.c, p.material_id)?;
        let n = a.num("around", 2, 0, 8)?;
        let ps = if n == 0 { vec![p.clone()] } else { passages::around(self.c, &p, n as i64)? };
        // 只给同一节里的：这一节到头了就少给，照实写前后各有几段
        let at = ps.iter().position(|x| x.id == p.id).unwrap_or(0);
        let mut text = format!("{} · M{} · {} 的上下文（同一节里前 {at} 段、后 {} 段）：", retrieve::title_line(&src), src.id, retrieve::locator(&p), ps.len().saturating_sub(at + 1));
        for x in &ps {
            text.push_str(&render(x, x.id == p.id));
        }
        Ok((text, json!({ "material": format!("M{}", src.id), "title": src.title, "focus": format!("P{id}"), "passages": ps.iter().map(passage_json).collect::<Vec<_>>() })))
    }

    fn read_material(&self, raw: &str, a: &Args) -> Done {
        let src = self.material(raw)?;
        let all: Vec<Passage> = passages::all(self.c, src.id)?.into_iter().filter(|p| p.role != "matter").collect();
        let from = a.num("from", 1, 1, usize::MAX)?;
        let limit = a.num("limit", 40, 1, 200)?;
        let total = all.len();
        let part: Vec<&Passage> = all.iter().skip(from - 1).take(limit).collect();
        let end = from - 1 + part.len();
        let mut text = format!("{} · M{} · 共 {total} 段", retrieve::title_line(&src), src.id);
        if part.is_empty() {
            text.push_str(&format!("，从第 {from} 段起没有了。"));
            return Ok((text, json!({ "material": format!("M{}", src.id), "title": src.title, "total": total, "from": from, "passages": [] })));
        }
        text.push_str(&format!("，这是第 {from}–{end} 段："));
        if from == 1 {
            let units = passages::outline(self.c, src.id)?;
            if units.len() > 1 {
                text.push_str("\n\n目录：");
                for u in &units {
                    let at = all.iter().position(|p| p.id == u.first).map(|i| i + 1).unwrap_or(0);
                    text.push_str(&format!("\n- {}（{} 段，从第 {at} 段起）", if u.label.is_empty() { "正文" } else { &u.label }, u.count));
                }
            }
        }
        for p in &part {
            text.push_str(&render(p, false));
        }
        let next = (end < total).then_some(end + 1);
        if let Some(n) = next {
            text.push_str(&format!("\n\n（还有 {} 段：pith kb read M{} --from {n}）", total - end, src.id));
        }
        Ok((text, json!({ "material": format!("M{}", src.id), "title": src.title, "total": total, "from": from, "next": next, "passages": part.iter().map(|p| passage_json(p)).collect::<Vec<_>>() })))
    }

    fn file(&self, raw: &str, _a: &Args) -> Done {
        let src = self.material(raw)?;
        let paths = DataPaths::new(self.ctx.data.clone());
        // 原件：种进来的本机文件存的那一份；文献库的 PDF 是附件
        let original: Option<(PathBuf, String)> = match crate::kb::files::of_material(self.c, &src.uid)? {
            Some(f) => Some((crate::kb::files::store_at(&paths.root).original(&f.sha256, &f.ext)?, f.name)),
            None => {
                let (sk, sr): (Option<String>, Option<String>) = self.c.query_row("SELECT source_kind, source_ref FROM kb_materials WHERE id = ?1", [src.id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
                match (sk.as_deref(), sr) {
                    (Some(crate::kb::pdf::SOURCE), Some(a)) => self
                        .c
                        .query_row("SELECT a.sha256, f.ext, COALESCE(a.original_name, a.title, '') FROM attachments a JOIN files f ON f.sha256 = a.sha256 WHERE a.id = ?1", [&a], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))
                        .optional()
                        .map_err(err)?
                        .map(|(sha, ext, name)| (paths.attachments.join(crate::store::rel_path(&sha, &ext)), if name.is_empty() { format!("{}.{ext}", src.title) } else { name })),
                    _ => None,
                }
            }
        };
        let root = PathBuf::from(&self.project.root);
        let dir = root.join("materials");
        std::fs::create_dir_all(&dir).map_err(|e| format!("建不了 materials/：{e}"))?;
        if crate::project::real_inside(&root, &dir).is_none() {
            return Err("materials/ 指到项目外面了，不往里放。".into());
        }
        let (rel, how) = match original.filter(|(p, _)| p.is_file()) {
            Some((from, name)) => {
                let name = format!("M{}-{}", src.id, safe_name(&name));
                let sha = sha_file(&from)?;
                let to = free_or_same(&dir, &name, |p| sha_file(p).is_ok_and(|s| s == sha));
                if std::fs::symlink_metadata(&to).is_err() {
                    clone(&from, &to)?;
                }
                (format!("materials/{}", to.file_name().unwrap_or_default().to_string_lossy()), "clone")
            }
            None => {
                let body = whole_text(self.c, &src)?;
                let name = format!("M{}-{}.md", src.id, safe_name(&src.title));
                let to = free_or_same(&dir, &name, |p| std::fs::read_to_string(p).is_ok_and(|t| t == body));
                if std::fs::symlink_metadata(&to).is_err() {
                    std::fs::write(&to, &body).map_err(|e| format!("写不了 materials/：{e}"))?;
                }
                (format!("materials/{}", to.file_name().unwrap_or_default().to_string_lossy()), "text")
            }
        };
        let text = match how {
            "clone" => format!("{} 的原件在 {rel}（克隆的一份，改它不影响知识库）。", retrieve::title_line(&src)),
            _ => format!("{} 没有原件，全文写成了 {rel}（每段带编号 [P123]）。", retrieve::title_line(&src)),
        };
        Ok((text, json!({ "material": format!("M{}", src.id), "path": rel, "kind": how })))
    }

    fn cite(&self, raw: &str, a: &Args) -> Done {
        let src = self.material(raw)?;
        let format = a.flags.get("format").map(String::as_str).unwrap_or("csl-json");
        if !["csl-json", "text"].contains(&format) {
            return Err("--format 只有 csl-json 和 text。".into());
        }
        let Some(item) = src.item else {
            return Err(format!("M{} 不在文献库里，没有题录。", src.id));
        };
        let uid: String = self.c.query_row("SELECT uid FROM items WHERE id = ?1", [item], |r| r.get(0)).map_err(err)?;
        let mut got = crate::word::csl::items_csl(self.c, &std::iter::once(uid.clone()).collect())?;
        let csl = got.remove(&uid).ok_or("文献库里的这一条不在了。")?;
        let text = match format {
            "text" => plain_reference(&csl),
            _ => serde_json::to_string_pretty(&csl).unwrap_or_default(),
        };
        Ok((text.clone(), if format == "text" { json!({ "material": format!("M{}", src.id), "text": text }) } else { csl }))
    }

    fn inbox_add(&self, f: &str, a: &Args) -> Done {
        let file = self.ctx.cwd.join(f);
        let source = a.flags.get("source").cloned().unwrap_or_default();
        let root = PathBuf::from(&self.project.root);
        let got = crate::project::inbox::add(self.c, &root, &file, &source, a.flags.get("note").map(String::as_str), &self.ctx.now, &self.kbs)?;
        let text = match (got.status.as_str(), &got.name, &got.known) {
            ("added", Some(n), _) => format!("放进了 inbox/{n}，来源记在 inbox/{n}.md。站主在 Pith 里打 /organize 收进知识库。"),
            ("same", Some(n), _) => format!("inbox/ 里已经有一样的：{n}。没再放。"),
            (_, _, Some(k)) => format!("知识库「{}」里已经有这份：《{}》 {}。没放进 inbox/。", k.kb, k.title, k.material),
            _ => "没放。".into(),
        };
        Ok((text, serde_json::to_value(&got).unwrap_or(Value::Null)))
    }
}

/// 一段写给 Agent 看：「[P12] 位置\n字」；标题写成「## 」；`focus` 标出来
fn render(p: &Passage, focus: bool) -> String {
    if p.role == "heading" {
        return format!("\n\n## {}", p.text);
    }
    let mark = if focus { " ←" } else { "" };
    format!("\n\n[P{}] {}{mark}\n{}", p.id, retrieve::locator(p), p.text)
}

/// 没有原件的材料：整份写成 Markdown，每段带编号
fn whole_text(c: &Connection, src: &retrieve::Source) -> Result<String, String> {
    let mut out = format!("# {}\n\n> Pith 知识库 M{}", src.title, src.id);
    if !src.sub.is_empty() {
        out.push_str(&format!(" · {}", src.sub));
    }
    if let Some(u) = &src.url {
        out.push_str(&format!(" · {u}"));
    }
    out.push_str("。引用时写段落编号，如 [P123]。\n");
    for p in passages::all(c, src.id)?.into_iter().filter(|p| p.role != "matter") {
        if p.role == "heading" {
            out.push_str(&format!("\n## {}\n", p.text));
        } else {
            let loc = retrieve::locator(&p);
            let loc = if loc.is_empty() { String::new() } else { format!(" {loc}") };
            out.push_str(&format!("\n[P{}]{loc}\n{}\n", p.id, p.text));
        }
    }
    Ok(out)
}

/// 题录写成一行字（没有排版引擎：作者. 年. 题名. 出处.）
fn plain_reference(csl: &Value) -> String {
    let name = |v: &Value| -> String {
        if let Some(l) = v["literal"].as_str() {
            return l.to_string();
        }
        [v["family"].as_str(), v["given"].as_str()].into_iter().flatten().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ")
    };
    let authors: Vec<String> = csl["author"].as_array().map(|a| a.iter().map(name).filter(|s| !s.is_empty()).collect()).unwrap_or_default();
    let year = csl["issued"]["date-parts"][0][0].as_i64().map(|y| y.to_string()).or_else(|| csl["issued"]["literal"].as_str().map(str::to_string));
    let title = csl["title"].as_str().unwrap_or("");
    let container = csl["container-title"].as_str().or(csl["publisher"].as_str()).unwrap_or("");
    let mut parts: Vec<String> = Vec::new();
    if !authors.is_empty() {
        parts.push(authors.join("; "));
    }
    if let Some(y) = year {
        parts.push(y);
    }
    if !title.is_empty() {
        parts.push(title.to_string());
    }
    if !container.is_empty() {
        parts.push(container.to_string());
    }
    let mut s = parts.join(". ");
    if let Some(d) = csl["DOI"].as_str() {
        s.push_str(&format!(". https://doi.org/{d}"));
    }
    s.push('.');
    s
}

fn sha_file(p: &Path) -> Result<String, String> {
    crate::kb::files::sha_file(p).map_err(|e| format!("读不了原件：{e}"))
}

/// `dir/name`：已经有一样的就是它，不一样就换「名字-2」
fn free_or_same(dir: &Path, name: &str, same: impl Fn(&Path) -> bool) -> PathBuf {
    // 软链接不算「一样的」，也不往它指的地方写（它可能指到项目外面）
    let free = |p: &Path| std::fs::symlink_metadata(p).is_err();
    let ours = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_file()) && same(p);
    let first = dir.join(name);
    if free(&first) || ours(&first) {
        return first;
    }
    let p = Path::new(name);
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    for i in 2.. {
        let x = dir.join(format!("{stem}-{i}{ext}"));
        if free(&x) || ours(&x) {
            return x;
        }
    }
    unreachable!()
}

/// 克隆（APFS 上 `cp -c` 不占地方）；克隆完能改（存的那一份是只读的）
fn clone(from: &Path, to: &Path) -> Result<(), String> {
    let ok = std::process::Command::new("/bin/cp").arg("-c").arg(from).arg(to).stdin(std::process::Stdio::null()).output().map(|o| o.status.success()).unwrap_or(false);
    if !ok {
        std::fs::copy(from, to).map_err(|e| format!("拿不出原件：{e}"))?;
    }
    if let Ok(meta) = std::fs::metadata(to) {
        let mut perm = meta.permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        perm.set_readonly(false);
        let _ = std::fs::set_permissions(to, perm);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
