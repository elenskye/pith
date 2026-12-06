//! `pith` 在临时数据目录上（`decisions/0055` 第 4 期的测试）：项目里、项目外、挂上的项目；只找得到引用的库；
//! `kb file` 是克隆、不露数据目录；Pith 开着（连接没关、WAL 里有没写回的）也读得了；跑完数据目录里除了 `-wal`、`-shm` 一个文件没变。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde_json::Value;

use super::*;
use crate::db::tests::{TempDir, temp_dir};
use crate::kb::store::{self as kbs, Material};
use crate::local::Mode;
use crate::project::store::New;

const NOW: &str = "2026-12-03T08:00:00.000Z";

struct World {
    dir: TempDir,
    paths: DataPaths,
    /// 「Pith 开着」的连接：测试跑完才关
    app: Connection,
    /// 项目引用的库、没引用的库
    shared: String,
    private: String,
    /// 本机文件（分工.md）、摘抄（没有原件）、连着文献库条目的、没引用的库里的
    file_m: i64,
    excerpt_m: i64,
    cited_m: i64,
    secret_m: i64,
    project: PathBuf,
    attached: PathBuf,
    bare: PathBuf,
}

fn plant(c: &Connection, root: &Path, path: &Path, kb: &str) -> i64 {
    let r = crate::kb::files::read(path).unwrap();
    crate::kb::files::store_at(root).put(&r.bytes, &r.ext).unwrap();
    let got = crate::kb::files::plant(c, root, &r, kb, NOW).unwrap();
    kbs::material_id(c, &got.material.unwrap().uid).unwrap()
}

fn world(name: &str) -> World {
    let dir = temp_dir(name);
    let paths = DataPaths::new(dir.join("data"));
    paths.ensure().unwrap();
    let mut c = crate::db::open(&paths.library_db).unwrap();
    crate::db::migrate(&mut c, crate::db::MIGRATIONS, &paths.backups).unwrap();
    crate::search::attach(&c, &paths.search_db).unwrap();
    let shared = kbs::kb_create(&c, "分工研究", "", NOW).unwrap();
    let private = kbs::kb_create(&c, "私人", "", NOW).unwrap();

    let src = dir.join("src");
    std::fs::create_dir_all(&src).unwrap();
    let md = src.join("分工.md");
    std::fs::write(&md, "# 分工\n\n第一段，扣针工场里一个人一天做不了二十枚。\n\n## 市场\n\n第二段，分工受市场范围的限制。\n").unwrap();
    let file_m = plant(&c, &paths.root, &md, &shared);
    let secret = src.join("日记.md");
    std::fs::write(&secret, "# 日记\n\n只给自己看的秘密句子，紫色大象。\n").unwrap();
    let secret_m = plant(&c, &paths.root, &secret, &private);
    let add = |kind: &str, title: &str, body: &str, kb: &str| -> i64 {
        let m = kbs::material_add(&c, &Material { kind: kind.into(), title: title.into(), body: body.into(), kb: kb.into(), ..Default::default() }, NOW).unwrap();
        kbs::material_id(&c, &m.uid).unwrap()
    };
    let excerpt_m = add("excerpt", "看不见的手", "每个人都在力图应用他的资本，使其生产品能得到最大的价值。", &shared);
    let cited_m = add("note", "国富论的笔记", "国富论讲分工和看不见的手。", &shared);
    let item = crate::edit::item_create(&c, "book", None).unwrap();
    let mut p = crate::edit::ItemPatch { fields: [("title", "国富论"), ("date", "1776")].map(|(k, v)| (k.to_string(), v.to_string())).into(), ..Default::default() };
    p.creators = Some(vec![crate::edit::CreatorInput { role: "author".into(), family: Some("Smith".into()), given: Some("Adam".into()), literal: None }]);
    crate::edit::item_update(&c, item, &p).unwrap();
    c.execute("UPDATE kb_materials SET item_id = ?1 WHERE id = ?2", [item, cited_m]).unwrap();
    crate::kb::index::ensure(&c).unwrap();

    // 初始化过的项目（有 .pith/project.json）、挂上的项目（没有，靠路径认）、没引用库的项目
    let project = dir.join("studio/wn");
    let attached = dir.join("forge/thing");
    let bare = dir.join("studio/bare");
    for d in [&project, &attached, &bare] {
        std::fs::create_dir_all(d.join("sub/deeper")).unwrap();
    }
    let new = |name: &str, root: &Path, kbs: Vec<String>, initialized: bool| -> String {
        crate::project::store::insert(&c, &New { name: name.into(), slug: name.into(), kind: Some("research".into()), root: root.to_string_lossy().into(), initialized, kbs, ..Default::default() }, NOW).unwrap()
    };
    let uid = new("wn", &project, vec![shared.clone()], true);
    std::fs::create_dir_all(project.join(".pith")).unwrap();
    std::fs::write(project.join(".pith/project.json"), format!("{{\"uid\":\"{uid}\"}}")).unwrap();
    new("thing", &attached, vec![shared.clone(), "kb-gone".into()], false);
    new("bare", &bare, vec![], true);
    World { dir, paths, app: c, shared, private, file_m, excerpt_m, cited_m, secret_m, project, attached, bare }
}

impl World {
    fn ctx(&self, cwd: &Path) -> Ctx {
        Ctx { data: self.paths.root.clone(), cwd: cwd.to_path_buf(), local: LocalModels::new(Mode::Off, PathBuf::new()).passive(), now: NOW.into() }
    }
    fn run(&self, cwd: &Path, args: &[&str]) -> Out {
        run(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>(), &self.ctx(cwd))
    }
    fn ok(&self, cwd: &Path, args: &[&str]) -> String {
        let o = self.run(cwd, args);
        assert_eq!(o.code, 0, "{args:?}：{}", o.text);
        o.text
    }
    fn json(&self, cwd: &Path, args: &[&str]) -> Value {
        let mut a = args.to_vec();
        a.push("--json");
        serde_json::from_str(&self.ok(cwd, &a)).unwrap()
    }
    fn passage_of(&self, m: i64) -> i64 {
        self.app.query_row("SELECT id FROM passages WHERE material_id = ?1 AND role = 'body' ORDER BY seq LIMIT 1", [m], |r| r.get(0)).unwrap()
    }
}

/// 数据目录里每个文件（`-wal`、`-shm` 以外）的修改时间和摘要
fn fingerprint(root: &Path) -> BTreeMap<PathBuf, (std::time::SystemTime, String)> {
    let mut out = BTreeMap::new();
    for e in ignore::WalkBuilder::new(root).standard_filters(false).build().flatten() {
        let p = e.path();
        let name = p.to_string_lossy();
        if !p.is_file() || name.ends_with("-wal") || name.ends_with("-shm") {
            continue;
        }
        let meta = std::fs::metadata(p).unwrap();
        out.insert(p.to_path_buf(), (meta.modified().unwrap(), zotero_import::util::sha256_hex(&std::fs::read(p).unwrap())));
    }
    out
}

#[test]
fn reads_only_the_projects_knowledge_bases_and_changes_nothing() {
    let w = world("cli-scope");
    let before = fingerprint(&w.paths.root);
    let here = w.project.join("sub/deeper");

    // 列：只有引用的库
    let list = w.ok(&here, &["kb", "list"]);
    assert!(list.contains("分工研究") && !list.contains("私人"), "{list}");
    let one = w.ok(&here, &["kb", "list", "--kb", "分工研究"]);
    assert!(one.contains(&format!("M{}", w.file_m)) && one.contains("看不见的手") && !one.contains("日记"), "{one}");
    assert_eq!(w.run(&here, &["kb", "list", "--kb", "私人"]).code, 1, "没引用的库按名字也拿不到");

    // 找：按词（本机模型关着），写明了
    let found = w.ok(&here, &["kb", "find", "扣针"]);
    let p = w.passage_of(w.file_m);
    assert!(found.contains("只按词找") && found.contains(&format!("[P{p}]")) && found.contains("《分工》"), "{found}");
    let v = w.json(&here, &["kb", "find", "分工", "--limit", "3"]);
    assert_eq!(v["mode"], "keyword");
    assert!(!v["hits"].as_array().unwrap().is_empty() && v["hits"].as_array().unwrap().len() <= 3);
    let none = w.ok(&here, &["kb", "find", "紫色大象"]);
    assert!(none.contains("没找到") && !none.contains("秘密"), "没引用的库里的字找不到：{none}");
    assert_eq!(w.run(&here, &["kb", "find", "紫色大象", "--kb", "私人"]).code, 1);

    // 读：一段和上下文、整份分段取；没引用的库里的段、材料都拿不到
    let read = w.ok(&here, &["kb", "read", &format!("P{p}"), "--around", "1"]);
    assert!(read.contains("扣针") && read.contains("←"), "{read}");
    let secret_p = w.passage_of(w.secret_m);
    for h in [format!("P{secret_p}"), format!("M{}", w.secret_m)] {
        let o = w.run(&here, &["kb", "read", &h]);
        assert_eq!(o.code, 1, "{h}");
        assert!(!o.text.contains("紫色大象"));
    }
    let first = w.json(&here, &["kb", "read", &format!("M{}", w.file_m), "--limit", "1"]);
    assert_eq!(first["passages"].as_array().unwrap().len(), 1);
    let next = first["next"].as_u64().unwrap();
    let rest = w.ok(&here, &["kb", "read", &format!("M{}", w.file_m), "--from", &next.to_string()]);
    assert!(rest.contains("市场范围"), "{rest}");

    // 原件：克隆进 materials/，路径不露数据目录；再拿一次是同一份
    let got = w.json(&here, &["kb", "file", &format!("M{}", w.file_m)]);
    let rel = got["path"].as_str().unwrap().to_string();
    assert_eq!(got["kind"], "clone");
    assert!(rel.starts_with("materials/M") && rel.ends_with("分工.md"), "{rel}");
    let text = w.ok(&here, &["kb", "file", &format!("M{}", w.file_m)]);
    assert!(text.contains(&rel) && !text.contains(&w.paths.root.to_string_lossy().to_string()) && !text.contains("Pith Dev"), "{text}");
    let cloned = w.project.join(&rel);
    let uid: String = w.app.query_row("SELECT uid FROM kb_materials WHERE id = ?1", [w.file_m], |r| r.get(0)).unwrap();
    let stored = crate::kb::files::of_material(&w.app, &uid).unwrap().unwrap();
    assert_eq!(zotero_import::util::sha256_hex(&std::fs::read(&cloned).unwrap()), stored.sha256, "克隆的就是存的那一份");
    assert!(!std::fs::metadata(&cloned).unwrap().permissions().readonly(), "克隆的能改");
    assert_eq!(std::fs::read_dir(w.project.join("materials")).unwrap().count(), 1, "再拿一次不多一份");
    // 没有原件：带编号的全文
    let ex = w.json(&here, &["kb", "file", &format!("M{}", w.excerpt_m)]);
    assert_eq!(ex["kind"], "text");
    let body = std::fs::read_to_string(w.project.join(ex["path"].as_str().unwrap())).unwrap();
    assert!(body.contains(&format!("[P{}]", w.passage_of(w.excerpt_m))) && body.contains("最大的价值"), "{body}");
    assert_eq!(w.run(&here, &["kb", "file", &format!("M{}", w.secret_m)]).code, 1);

    // 题录
    let csl = w.json(&here, &["lib", "cite", &format!("M{}", w.cited_m)]);
    assert_eq!(csl["title"], "国富论");
    let line = w.ok(&here, &["lib", "cite", &format!("M{}", w.cited_m), "--format", "text"]);
    assert!(line.contains("Smith") && line.contains("1776") && line.contains("国富论"), "{line}");
    assert_eq!(w.run(&here, &["lib", "cite", &format!("M{}", w.secret_m)]).code, 1, "没引用的库里的拿不到题录");
    assert_eq!(w.run(&here, &["lib", "cite", &format!("M{}", w.excerpt_m)]).code, 1, "不在文献库里的说没有");

    // 跑完：数据目录里一个文件没变（Pith 的连接一直开着）
    assert_eq!(fingerprint(&w.paths.root), before);
    // 项目里只多了 materials/
    let top: Vec<String> = std::fs::read_dir(&w.project).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert!(top.contains(&"materials".to_string()) && !top.contains(&"inbox".to_string()));
    let _ = (&w.shared, &w.private, &w.dir);
}

#[test]
fn outside_attached_and_empty_projects() {
    let w = world("cli-where");
    let before = fingerprint(&w.paths.root);
    // 项目外：一句话、退出码 2
    let away = w.dir.join("elsewhere");
    std::fs::create_dir_all(&away).unwrap();
    let o = w.run(&away, &["kb", "find", "分工"]);
    assert_eq!(o.code, OUTSIDE);
    assert!(o.text.contains("不在 Pith 的项目里") && !o.text.contains('\n'), "{}", o.text);
    // 不用库的几条在哪都能跑
    assert_eq!(w.ok(&away, &["skill"]), SKILL);
    assert!(w.ok(&away, &["--version"]).starts_with("pith "));
    assert_eq!(w.run(&away, &["kb", "nope"]).code, 64);

    // 挂上的（没有 .pith，靠路径认），引用了一个已经删了的库：照常
    let list = w.ok(&w.attached.join("sub"), &["kb", "list"]);
    assert!(list.contains("「thing」") && list.contains("分工研究") && !list.contains("kb-gone"), "{list}");
    assert!(w.ok(&w.attached, &["kb", "find", "扣针"]).contains("[P"));

    // 没引用库的项目：什么都查不到，说去哪勾
    let none = w.ok(&w.bare, &["kb", "find", "扣针"]);
    assert!(none.contains("设置 › 项目") && !none.contains("[P"), "{none}");
    assert_eq!(w.run(&w.bare, &["kb", "read", &format!("P{}", w.passage_of(w.file_m))]).code, 1);

    // 没有 Pith 的库、库比命令新
    let empty = temp_dir("cli-nodata");
    let ctx = Ctx { data: empty.join("none"), cwd: w.project.clone(), local: LocalModels::new(Mode::Off, PathBuf::new()), now: NOW.into() };
    assert!(run(&["kb".into(), "list".into()], &ctx).text.contains("先开一次 Pith"));
    assert_eq!(fingerprint(&w.paths.root), before);
}

#[test]
fn inbox_add_dedupes_and_knows_whats_already_planted() {
    let w = world("cli-inbox");
    let before = fingerprint(&w.paths.root);
    let here = w.project.join("sub");
    std::fs::write(here.join("新论文.md"), "# 新论文\n\n讲交换的倾向。\n").unwrap();
    let got = w.json(&here, &["inbox", "add", "新论文.md", "--source", "https://example.org/paper", "--note", "讲交换"]);
    assert_eq!((got["status"].as_str(), got["name"].as_str()), (Some("added"), Some("新论文.md")));
    let side = std::fs::read_to_string(w.project.join("inbox/新论文.md.md")).unwrap();
    assert!(side.contains("来源：https://example.org/paper") && side.contains("备注：讲交换"), "{side}");
    // 一样的不再放；同名不同内容换名字
    assert_eq!(w.json(&here, &["inbox", "add", "新论文.md", "--source", "x"])["status"], "same");
    std::fs::write(here.join("新论文.md"), "# 新论文\n\n改过的。\n").unwrap();
    assert_eq!(w.json(&here, &["inbox", "add", "新论文.md", "--source", "x"])["name"], "新论文 (2).md");
    // 知识库里已经有的（分工.md 的内容）：说一声、不放
    std::fs::write(here.join("copy.md"), std::fs::read(w.dir.join("src/分工.md")).unwrap()).unwrap();
    let k = w.ok(&here, &["inbox", "add", "copy.md", "--source", "x"]);
    assert!(k.contains("分工研究") && k.contains(&format!("M{}", w.file_m)), "{k}");
    // 只在没引用的库里有的：照常放（不露那个库）
    std::fs::write(here.join("d.md"), std::fs::read(w.dir.join("src/日记.md")).unwrap()).unwrap();
    assert_eq!(w.json(&here, &["inbox", "add", "d.md", "--source", "x"])["status"], "added");
    // 收不了的、没写来源的
    std::fs::write(here.join("a.exe"), "x").unwrap();
    assert!(w.run(&here, &["inbox", "add", "a.exe", "--source", "x"]).text.contains("收不了"));
    assert!(w.run(&here, &["inbox", "add", "新论文.md"]).text.contains("来源"));
    // `--help` 写在哪都给用法，不当成文件名
    let help = w.run(&here, &["inbox", "add", "--help"]);
    assert!(help.code == 0 && help.text.contains("pith inbox add <文件>"), "{help:?}");
    assert_eq!(crate::project::inbox::names(&w.project), ["d.md", "新论文 (2).md", "新论文.md"]);
    assert_eq!(fingerprint(&w.paths.root), before);
}

#[test]
fn semantic_only_when_vectors_exist() {
    let w = world("cli-semantic");
    let here = w.project.clone();
    let mock = |w: &World| Ctx { local: LocalModels::new(Mode::Mock, PathBuf::new()).passive(), ..w.ctx(&here) };
    let ask = |w: &World| -> Value { serde_json::from_str(&run(&["kb".into(), "find".into(), "扣针".into(), "--json".into()], &mock(w)).text).unwrap() };
    // 向量还没建：只按词，说明为什么
    let v = ask(&w);
    assert_eq!(v["mode"], "keyword");
    assert!(v["note"].as_str().unwrap().contains("语义索引还没建好"));
    // Pith 建好了向量（模拟的本机模型）：按意思和词
    let local = LocalModels::new(Mode::Mock, PathBuf::new());
    crate::kb::index::index_all(&Borrowed(&w.app), &local, &std::sync::atomic::AtomicBool::new(false), &|_, _| {}).unwrap();
    let before = fingerprint(&w.paths.root);
    let v = ask(&w);
    assert_eq!(v["mode"], "semantic", "{v}");
    assert!(v["hits"].as_array().unwrap().iter().all(|h| !h["text"].as_str().unwrap().contains("紫色大象")));
    assert_eq!(fingerprint(&w.paths.root), before);
}

/// `.pith/project.json` 谁都能写：抄一个项目的 uid 放进别的文件夹，认不成那个项目（读不到它引用的库）
#[test]
fn a_copied_marker_elsewhere_is_not_the_project() {
    let w = world("cli-marker");
    let marker = std::fs::read_to_string(w.project.join(".pith/project.json")).unwrap();
    let away = w.dir.join("downloads/unpacked");
    std::fs::create_dir_all(away.join(".pith")).unwrap();
    std::fs::write(away.join(".pith/project.json"), &marker).unwrap();
    assert_eq!(w.run(&away, &["kb", "find", "扣针"]).code, OUTSIDE);
    // 抄进别的项目里：认的是那个文件夹自己的项目（靠路径），不是 marker 写的那个
    std::fs::create_dir_all(w.bare.join(".pith")).unwrap();
    std::fs::write(w.bare.join(".pith/project.json"), &marker).unwrap();
    let none = w.ok(&w.bare, &["kb", "find", "扣针"]);
    assert!(none.contains("设置 › 项目") && !none.contains("[P"), "{none}");
    // 真的那个照常
    assert!(w.ok(&w.project.join("sub/deeper"), &["kb", "find", "扣针"]).contains("[P"));
}

/// `kb find`：范围外的段不给。译本里找到的那一段会被换成原著的，原著不在范围里时给回译本那一段
#[test]
fn hits_outside_the_scope_are_dropped_or_swapped_back() {
    let p = |id: i64, m: i64| Passage { id, material_id: m, text: format!("第 {id} 段"), ..Default::default() };
    let src = |id: i64, title: &str| retrieve::Source { id, title: title.into(), ..Default::default() };
    let hit = retrieve::Hit { passage: p(1, 10), source: src(10, "原著"), pair: vec![p(2, 20), p(3, 20)], pair_source: Some(src(20, "译本")), score: Some(0.5), via: "keyword" };
    // 两本都在范围里：照旧
    let both = in_scope(&hit, &[10, 20]).unwrap();
    assert_eq!((both.passage.id, both.source.id, both.pair.len(), both.pair_source.map(|s| s.id)), (1, 10, 2, Some(20)));
    // 只有原著：对照的不给
    let only = in_scope(&hit, &[10]).unwrap();
    assert_eq!((only.passage.id, only.pair.len(), only.pair_source.is_none()), (1, 0, true));
    // 只有译本：给译本那一段，不带原著的字
    let swapped = in_scope(&hit, &[20]).unwrap();
    assert_eq!((swapped.passage.id, swapped.source.title.as_str(), swapped.pair.len()), (2, "译本", 0));
    // 都不在：不给
    assert!(in_scope(&hit, &[30]).is_none());
}

/// `materials/` 是指到项目外面的软链接：不往里放
#[cfg(unix)]
#[test]
fn kb_file_does_not_write_through_a_symlinked_materials_folder() {
    let w = world("cli-materials-link");
    let outside = w.dir.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, w.project.join("materials")).unwrap();
    let o = w.run(&w.project, &["kb", "file", &format!("M{}", w.file_m)]);
    assert_eq!(o.code, 1);
    assert!(o.text.contains("指到项目外面"), "{}", o.text);
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
    // 文件夹是真的、里面有个同名的软链接：不跟着它写，换个名字
    std::fs::remove_file(w.project.join("materials")).unwrap();
    std::fs::create_dir_all(w.project.join("materials")).unwrap();
    let name = format!("M{}-分工.md", w.file_m);
    std::os::unix::fs::symlink(outside.join("stolen.md"), w.project.join("materials").join(&name)).unwrap();
    let v = w.json(&w.project, &["kb", "file", &format!("M{}", w.file_m)]);
    assert_ne!(v["path"], format!("materials/{name}"));
    assert!(!outside.join("stolen.md").exists());
}
