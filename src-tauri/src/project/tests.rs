//! 项目（fresh）：三种类型的骨架、有东西的只挂上、`.pith` 认回来、加一种类型只加文件夹、删项目对话还在。
//! 升级、导出恢复带上这两张表：`transfer/tests.rs` 的 rich_library 调 `sample`。

use std::path::{Path, PathBuf};

use rusqlite::Connection;

use super::init::{self, How, Request, Templates};
use super::roots::Fence;
use super::store;
use crate::db::tests::{memory_db, temp_dir};

const NOW: &str = "2026-12-03T10:00:00.000Z";

/// 样本：一个挂上的项目（路径是假的）、挂了一个只读的文件夹，第一段对话属于它
pub(crate) fn sample(c: &Connection) {
    let uid = store::insert(c, &store::New { name: "国富论读书会".into(), slug: "wn-club".into(), kind: Some("research".into()), root: "/fixture/Studio/wn-club".into(), kbs: vec![], ..Default::default() }, NOW).unwrap();
    store::folder_add(c, &uid, "/fixture/data/wn", false, NOW).unwrap();
    let conv: String = c.query_row("SELECT uid FROM conversations ORDER BY id LIMIT 1", [], |r| r.get(0)).unwrap();
    store::set_conversation(c, &conv, Some(&uid)).unwrap();
}

struct World {
    _dir: crate::db::tests::TempDir,
    home: PathBuf,
    data: PathBuf,
    fence: Fence,
    c: Connection,
}

fn world(name: &str) -> World {
    let dir = temp_dir(name);
    let home = dir.canonicalize().unwrap();
    let data = home.join("Pith Dev");
    std::fs::create_dir_all(&data).unwrap();
    World { fence: Fence::new(&home, &data), home, data, c: memory_db(), _dir: dir }
}

fn req(path: &Path, name: &str, slug: &str, kind: Option<&str>) -> Request {
    Request { path: Some(path.to_string_lossy().into_owned()), name: name.into(), slug: slug.into(), kind: kind.map(str::to_string), answers: Default::default() }
}

/// 文件夹里的全部东西（相对路径；软链接写成「→ 指向」，不跟进去）
fn tree(root: &Path) -> Vec<String> {
    fn walk(base: &Path, d: &Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let p = e.path();
            let rel = p.strip_prefix(base).unwrap().to_string_lossy().into_owned();
            let meta = std::fs::symlink_metadata(&p).unwrap();
            if meta.file_type().is_symlink() {
                out.push(format!("{rel} → {}", std::fs::read_link(&p).unwrap().display()));
            } else if meta.is_dir() {
                if rel == ".git" {
                    out.push(".git/".into());
                    continue;
                }
                out.push(format!("{rel}/"));
                walk(base, &p, out);
            } else {
                out.push(rel);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out.sort();
    out
}

#[test]
fn templates_have_three_kinds_with_their_files() {
    let t = Templates::builtin();
    let kinds = t.kinds();
    assert_eq!(kinds.iter().map(|k| k.id.as_str()).collect::<Vec<_>>(), ["code", "work", "research"]);
    assert_eq!(kinds.iter().map(|k| k.git).collect::<Vec<_>>(), [true, false, false], "只有 Code 类用 Git");
    for k in &kinds {
        assert!(k.questions.len() >= 3, "{} 要问站主两三句", k.id);
        for q in &k.questions {
            assert!(!q.default.is_empty(), "{}.{} 有默认回答", k.id, q.key);
        }
    }
}

#[test]
fn empty_folders_get_the_whole_skeleton_per_kind() {
    let w = world("proj-skeleton");
    let base = w.home.join("Documents/Studio");
    for kind in ["code", "work", "research"] {
        let root = base.join(format!("demo-{kind}"));
        let mut r = req(&root, &format!("演示 {kind}"), &format!("demo-{kind}"), Some(kind));
        r.answers.insert("stack".into(), "Rust 和 TypeScript".into());
        let made = init::create(&w.c, &w.fence, &base, &Templates::builtin(), &r, NOW).unwrap();
        assert_eq!(made.how, How::Initialized);
        assert!(made.project.initialized && made.project.kind.as_deref() == Some(kind));
        let mut want = vec![
            ".agents/", ".agents/skills → ../skills", ".claude/", ".claude/skills → ../skills", ".pith/", ".pith/project.json", "AGENTS.md → CLAUDE.md", "CLAUDE.md", "HANDOFF.md", "ROADMAP.md", "docs/", "docs/decisions/", "inbox/",
            "scripts/", "skills/", "tasks/",
        ];
        if kind == "code" {
            want.extend([".git/", ".gitignore"]);
        }
        want.sort();
        assert_eq!(tree(&root), want, "{kind} 的骨架");
        assert!(!root.join("README.md").exists(), "不带 README.md");
        let claude = std::fs::read_to_string(root.join("CLAUDE.md")).unwrap();
        assert!(claude.contains(&format!("演示 {kind}")) && claude.contains(&format!("demo-{kind}")) && claude.contains("2026-12-03"), "占位符换好了");
        assert!(!claude.contains("{{"), "没有剩下的占位符");
        assert!(claude.contains("Rust 和 TypeScript"), "站主的回答写进去了");
        assert_eq!(std::fs::read_to_string(root.join("AGENTS.md")).unwrap(), claude, "AGENTS.md 指向 CLAUDE.md");
        assert_eq!(init::read_marker(&root).as_deref(), Some(made.project.uid.as_str()), ".pith 记着 uid");
        if kind == "code" {
            assert!(claude.contains("不 push") && claude.contains("不往系统的 Python"), "Git Plan 和运行环境");
            let ignore = std::fs::read_to_string(root.join(".gitignore")).unwrap();
            assert!(ignore.contains(".pith/") && ignore.contains("materials/"));
            let log = std::process::Command::new("git").args(["rev-list", "--all", "--count"]).current_dir(&root).output().unwrap();
            assert_eq!(String::from_utf8_lossy(&log.stdout).trim(), "0", "git init 了、没有提交");
        } else {
            assert!(claude.contains("不用 Git"));
        }
    }
}

#[test]
fn folders_with_things_are_only_attached() {
    let w = world("proj-attach");
    let root = w.home.join("Documents/Forge/pith");
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("README.md"), "原来的").unwrap();
    std::fs::write(root.join("src/main.rs"), "fn main() {}").unwrap();
    let before = tree(&root);
    let made = init::create(&w.c, &w.fence, &w.home, &Templates::builtin(), &req(&root, "Pith", "pith", Some("code")), NOW).unwrap();
    assert_eq!(made.how, How::Attached);
    assert!(!made.project.initialized && made.wrote.is_empty() && made.git.is_none());
    assert_eq!(tree(&root), before, "一个文件没加（含 .pith/）");
    assert!(made.describe().contains("一个文件没加"));
    // 只有 .DS_Store 的算空：写骨架
    let blank = w.home.join("Documents/Studio/blank");
    std::fs::create_dir_all(&blank).unwrap();
    std::fs::write(blank.join(".DS_Store"), "x").unwrap();
    let made = init::create(&w.c, &w.fence, &w.home, &Templates::builtin(), &req(&blank, "空的", "blank", Some("work")), NOW).unwrap();
    assert_eq!(made.how, How::Initialized);
    // 空文件夹不选类型：不写
    let other = w.home.join("Documents/Studio/other");
    assert!(init::create(&w.c, &w.fence, &w.home, &Templates::builtin(), &req(&other, "别的", "other", None), NOW).unwrap_err().contains("类型"));
    assert!(!other.exists());
}

#[test]
fn rules_refuse_nesting_home_data_and_taken_folders() {
    let w = world("proj-rules");
    let t = Templates::builtin();
    let make = |p: &Path, slug: &str| init::create(&w.c, &w.fence, &w.home, &t, &req(p, slug, slug, Some("work")), NOW);
    let a = w.home.join("Documents/Studio/a");
    make(&a, "a").unwrap();
    assert!(make(&a.join("inner"), "inner").unwrap_err().contains("套在一起"));
    assert!(make(&w.home.join("Documents/Studio"), "studio").unwrap_err().contains("套在一起"));
    assert!(make(&w.home, "home").unwrap_err().contains("家目录"));
    assert!(make(&w.data, "data").unwrap_err().contains("数据目录"));
    assert!(make(&w.data.join("backups"), "backups").unwrap_err().contains("数据目录"));
    assert!(make(&w.home.join("Zotero"), "zotero").unwrap_err().contains("Zotero"));
    assert!(make(Path::new("/"), "root").is_err());
    assert_eq!(store::list(&w.c).unwrap().len(), 1, "被拒的一个都没记");
    assert!(!w.home.join("Zotero").exists() && !w.data.join("backups").exists(), "被拒的一个文件没写");
    // 开发版的默认位置：数据目录下的 Studio
    let home_default = init::default_home(None, &w.home, &w.data);
    assert_eq!(home_default, w.data.join("Studio"));
    let r = Request { path: None, name: "默认位置".into(), slug: "here".into(), kind: Some("code".into()), answers: Default::default() };
    let made = init::create(&w.c, &w.fence, &home_default, &t, &r, NOW).unwrap();
    assert_eq!(Path::new(&made.project.root), w.data.join("Studio/here"));
    // 设置里改过默认位置
    assert_eq!(init::default_home(Some("~/Elsewhere".into()), &w.home, &w.data), w.home.join("Elsewhere"));
    // 挂的文件夹也算占着
    store::folder_add(&w.c, &made.project.uid, &w.home.join("shared").to_string_lossy(), false, NOW).unwrap();
    assert!(make(&w.home.join("shared/sub"), "sub").unwrap_err().contains("套在一起"));
}

#[test]
fn moved_folders_are_recognized_by_their_marker() {
    let w = world("proj-relink");
    let t = Templates::builtin();
    let old = w.home.join("Documents/Studio/wn");
    let made = init::create(&w.c, &w.fence, &w.home, &t, &req(&old, "读书", "wn", Some("research")), NOW).unwrap();
    assert!(!store::get(&w.c, &made.project.uid).unwrap().missing);
    let new = w.home.join("Archive/wn");
    std::fs::create_dir_all(new.parent().unwrap()).unwrap();
    std::fs::rename(&old, &new).unwrap();
    assert!(store::get(&w.c, &made.project.uid).unwrap().missing, "文件夹不在了");
    let back = init::create(&w.c, &w.fence, &w.home, &t, &req(&new, "随便", "whatever", None), NOW).unwrap();
    assert_eq!(back.how, How::Relinked);
    assert_eq!(back.project.uid, made.project.uid);
    assert_eq!(Path::new(&back.project.root), new.as_path());
    assert!(!back.project.missing && back.project.name == "读书", "认回来，名字不变");
    assert_eq!(store::list(&w.c).unwrap().len(), 1);
    // 再挂一次同一个：已经是了
    assert!(init::create(&w.c, &w.fence, &w.home, &t, &req(&new, "随便", "whatever", None), NOW).unwrap_err().contains("已经是项目"));
    // 记录删了，文件夹还在：再挂回来沿用原来的 uid
    store::remove(&w.c, &made.project.uid).unwrap();
    let again = init::create(&w.c, &w.fence, &w.home, &t, &req(&new, "读书", "wn", None), NOW).unwrap();
    assert_eq!((again.how, again.project.uid.as_str(), again.project.initialized), (How::Attached, made.project.uid.as_str(), true));
}

#[test]
fn a_fourth_kind_is_just_a_folder() {
    let w = world("proj-fourth");
    let src = w.home.join("templates");
    // 照编进来的三种复制一份，再加一种「design」
    let builtin = Path::new(env!("CARGO_MANIFEST_DIR")).join("defaults/init");
    for e in std::fs::read_dir(&builtin).unwrap().flatten() {
        let to = src.join(e.file_name());
        std::fs::create_dir_all(&to).unwrap();
        for f in std::fs::read_dir(e.path()).unwrap().flatten() {
            std::fs::copy(f.path(), to.join(f.file_name())).unwrap();
        }
    }
    let design = src.join("design");
    std::fs::create_dir_all(design.join("docs")).unwrap();
    std::fs::write(design.join("kind.json"), r#"{ "name": "Design", "line": "出画面", "order": 4, "questions": [{ "key": "stack", "ask": "用什么画", "default": "Visual Atelier" }] }"#).unwrap();
    for f in ["CLAUDE.md", "HANDOFF.md", "ROADMAP.md"] {
        std::fs::write(design.join(f), format!("# {f} — {{{{name}}}}\n\n{{{{stack}}}}\n")).unwrap();
    }
    std::fs::write(design.join("docs/brief.md"), "# 简报 {{slug}}\n").unwrap();
    // 缺 ROADMAP.md 的不算一种
    std::fs::create_dir_all(src.join("broken")).unwrap();
    std::fs::write(src.join("broken/kind.json"), r#"{ "name": "Broken" }"#).unwrap();
    std::fs::write(src.join("broken/CLAUDE.md"), "x").unwrap();
    let t = Templates::from_dir(&src);
    assert_eq!(t.kinds().iter().map(|k| k.id.as_str()).collect::<Vec<_>>(), ["code", "work", "research", "design"]);
    let root = w.home.join("Documents/Studio/poster");
    let made = init::create(&w.c, &w.fence, &w.home, &t, &req(&root, "海报", "poster", Some("design")), NOW).unwrap();
    assert_eq!(made.how, How::Initialized);
    assert_eq!(std::fs::read_to_string(root.join("CLAUDE.md")).unwrap(), "# CLAUDE.md — 海报\n\nVisual Atelier\n");
    assert_eq!(std::fs::read_to_string(root.join("docs/brief.md")).unwrap(), "# 简报 poster\n");
    assert!(!root.join(".git").exists() && !root.join("kind.json").exists());
}

#[test]
fn removing_a_project_keeps_its_conversations_and_files() {
    let w = world("proj-remove");
    let root = w.home.join("Documents/Studio/x");
    let made = init::create(&w.c, &w.fence, &w.home, &Templates::builtin(), &req(&root, "x", "x", Some("work")), NOW).unwrap();
    let conv = crate::chat::store::create(&w.c, "在项目里问一句", "pith", &[], None, None, NOW).unwrap();
    store::set_conversation(&w.c, &conv, Some(&made.project.uid)).unwrap();
    assert_eq!(crate::chat::store::get(&w.c, &conv).unwrap().project.as_deref(), Some(made.project.uid.as_str()));
    assert_eq!(store::of_conversation(&w.c, &conv).unwrap().unwrap().uid, made.project.uid);
    let listed = crate::chat::store::list(&w.c).unwrap();
    assert_eq!(listed.iter().find(|s| s.uid.as_deref() == Some(conv.as_str())).unwrap().project.as_deref(), Some(made.project.uid.as_str()));
    let before = tree(&root);
    store::remove(&w.c, &made.project.uid).unwrap();
    assert!(store::list(&w.c).unwrap().is_empty());
    let after = crate::chat::store::get(&w.c, &conv).unwrap();
    assert_eq!(after.project, None, "对话还在，变成没有项目的");
    assert_eq!(tree(&root), before, "文件夹一个字不动");
}

#[test]
fn updates_and_folders() {
    let w = world("proj-update");
    let root = w.home.join("Documents/Studio/y");
    let p = init::create(&w.c, &w.fence, &w.home, &Templates::builtin(), &req(&root, "y", "y", Some("code")), NOW).unwrap().project;
    let patch = store::Patch { name: Some("  新名字 ".into()), kbs: Some(vec!["kb1".into()]), suggest_handoff: Some(false), kind: Some(String::new()), ..Default::default() };
    let p2 = store::update(&w.c, &p.uid, &patch, NOW).unwrap();
    assert_eq!((p2.name.as_str(), p2.kbs.clone(), p2.suggest_handoff, p2.kind.clone()), ("新名字", vec!["kb1".to_string()], false, None));
    assert!(store::update(&w.c, &p.uid, &store::Patch { slug: Some("Bad Slug".into()), ..Default::default() }, NOW).is_err());
    assert!(store::update(&w.c, &p.uid, &store::Patch { kind: Some("nope".into()), ..Default::default() }, NOW).is_err());
    let data = w.home.join("data");
    std::fs::create_dir_all(&data).unwrap();
    let d = data.to_string_lossy().into_owned();
    store::folder_add(&w.c, &p.uid, &d, false, NOW).unwrap();
    assert!(store::folder_add(&w.c, &p.uid, &d, true, NOW).is_err(), "同一个文件夹挂两次");
    store::folder_set(&w.c, &p.uid, &d, true, NOW).unwrap();
    let got = store::get(&w.c, &p.uid).unwrap();
    assert_eq!(got.folders, vec![store::Folder { path: d.clone(), writable: true, missing: false }]);
    store::folder_remove(&w.c, &p.uid, &d, NOW).unwrap();
    assert!(store::get(&w.c, &p.uid).unwrap().folders.is_empty());
}

#[test]
fn context_layers_for_a_project() {
    let w = world("proj-context");
    let root = w.home.join("Documents/Studio/z");
    let p = init::create(&w.c, &w.fence, &w.home, &Templates::builtin(), &req(&root, "小工具", "z", Some("code")), NOW).unwrap().project;
    let block = super::context::system_block(&p, &Templates::builtin().kinds());
    assert!(block.starts_with("这段对话属于项目「小工具」（Code，出软件；英文短名 z）。"));
    assert!(block.contains("主文件夹里的 CLAUDE.md") && block.contains("# CLAUDE.md — 小工具"));
    let env = super::context::env_note(&p);
    assert!(env.contains("主文件夹") && env.contains("git 在 main"), "{env}");
    std::fs::write(root.join("inbox/资料.pdf"), "x").unwrap();
    std::fs::write(root.join("inbox/资料.pdf.md"), "来源").unwrap();
    assert!(super::context::env_note(&p).contains("暂存箱（inbox/）里有 1 份"));
    // /init 的指示：不在项目里列出三种类型和要问的；在项目里说不用再起
    let t = Templates::builtin();
    let note = super::context::command_note("init", None, &t, &w.data.join("Studio")).unwrap();
    assert!(note.contains("ask_user") && note.contains("project_init") && note.contains("code（Code，出软件）") && note.contains("research"));
    assert!(super::context::command_note("init", Some(&p), &t, &w.data).unwrap().contains("已经属于项目「小工具」"));
    assert!(super::context::command_note("nope", None, &t, &w.data).is_none());
    // 文件夹不在了
    std::fs::rename(&root, w.home.join("gone")).unwrap();
    let p = store::get(&w.c, &p.uid).unwrap();
    assert!(super::context::env_note(&p).contains("不在了"));
}

/// 起项目的 Env：一个库、这次测试的规矩（`ChatEnv::project_init` 的做法）
struct InitEnv {
    c: std::sync::Mutex<Connection>,
    fence: Fence,
    home_default: PathBuf,
    conv: String,
}

impl crate::harness::tools::Env for InitEnv {
    fn project_init(&self, req: &Request) -> Result<String, String> {
        let c = self.c.lock().unwrap();
        if let Some(p) = store::of_conversation(&c, &self.conv)? {
            return Err(format!("这段对话已经属于项目「{}」了。", p.name));
        }
        let made = init::create(&c, &self.fence, &self.home_default, &Templates::builtin(), req, NOW)?;
        store::set_conversation(&c, &self.conv, Some(&made.project.uid))?;
        Ok(made.describe())
    }
    fn library_search(&self, _query: &str, _limit: usize) -> Result<Vec<crate::harness::tools::LibHit>, String> {
        Ok(vec![])
    }
    fn library_item(&self, _id: i64) -> Result<String, String> {
        Err("没有".into())
    }
    fn kb_search(&self, _query: &str, _limit: usize, _vision: bool) -> Result<crate::harness::tools::KbFound, String> {
        Ok(Default::default())
    }
    fn kb_read(&self, _req: &crate::harness::tools::KbRead) -> Result<String, String> {
        Err("没有".into())
    }
    fn kb_chapter(&self, _passage: i64) -> Result<(String, String), String> {
        Err("没有".into())
    }
    fn web_search(&self, _query: &str, _limit: usize) -> Result<(String, usize), String> {
        Err("没有".into())
    }
    fn web_fetch(&self, _ask: &crate::harness::tools::WebAsk) -> Result<crate::harness::tools::WebRead, String> {
        Err("没有".into())
    }
}

/// `/init` 走一遍（开发版的模拟模型）：问题卡 → 站主答 → project_init 在默认位置写好骨架、这段对话属于它；项目里的对话没有这个工具
#[test]
fn init_command_runs_through_the_loop() {
    use crate::chat::{run, store as chats};
    use crate::gateway::{catalog, meter::Meter, mock::MockModel};
    use crate::harness::{self, Ctx, Ending, Limits, prompt, tools::Toolbox};
    let w = world("proj-init-loop");
    let conv = chats::create(&w.c, "/init", "pith", &[], None, None, NOW).unwrap();
    let role = chats::role_get(&w.c, "pith").unwrap();
    let home_default = init::default_home(None, &w.home, &w.data);
    assert_eq!(home_default, w.data.join("Studio"), "测试的默认位置在数据目录下，不碰 ~/Documents/Studio");
    let World { _dir, home, data, fence, c } = w;
    let env = InitEnv { c: std::sync::Mutex::new(c), fence, home_default: home_default.clone(), conv: conv.clone() };
    let spec = catalog::model("anthropic/claude-sonnet-5-5").unwrap();
    let model = MockModel::with_brain(spec, harness::brain::brain());
    let mut meter = Meter::new(&_dir.join("meter"), 30.0, Default::default());
    meter.now = || NOW.into();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let sink = |_e: harness::Event| {};
    assert!(Toolbox::for_chat(false).has("project_init") && !Toolbox::for_chat(true).has("project_init"), "只在还没有项目的对话里给");
    let ask = |text: &str, command: Option<&str>| {
        let (toolbox, history) = {
            let c = env.c.lock().unwrap();
            let you = run::you_body(&c, &data, &chats::get(&c, &conv).unwrap(), text, "pith", "2026-12-03", command).unwrap();
            chats::add_message(&c, &conv, "you", &you, NOW).unwrap();
            let conv = chats::get(&c, &conv).unwrap();
            (Toolbox::for_chat(conv.project.is_some()), run::history(&conv))
        };
        let ctx = Ctx { model: &model, effort: Some("medium"), strong: None, meter: &meter, conversation: Some(&conv), env: &env, cancel: &cancel, sink: &sink, limits: Limits::default() };
        let o = harness::run(&ctx, &prompt::system_for(&role, &toolbox, None), &toolbox, history, "chat");
        let body = run::reply_body(&o, spec.label, None, &[]);
        chats::add_message(&env.c.lock().unwrap(), &conv, "pith", &body, NOW).unwrap();
        o
    };
    let first = ask("起一个项目", Some("init"));
    assert_eq!(first.ending, Ending::Asked);
    assert!(store::list(&env.c.lock().unwrap()).unwrap().is_empty(), "答之前什么都没建");
    let second = ask("Code 项目「演示」，放在默认位置", None);
    assert_eq!(second.ending, Ending::Done);
    assert!(second.steps.iter().any(|s| s.agent == "save" && s.text.starts_with("起了项目「演示」")), "{:?}", second.steps);
    assert!(second.text.contains("起好了"), "{}", second.text);
    let c = env.c.lock().unwrap();
    let p = store::of_conversation(&c, &conv).unwrap().expect("这段对话属于新项目");
    assert_eq!((p.name.as_str(), p.kind.as_deref(), p.initialized), ("演示", Some("code"), true));
    let root = Path::new(&p.root);
    assert!(root.starts_with(&home_default) && root.join("CLAUDE.md").is_file() && root.join(".git").is_dir());
    assert!(!home.join("Documents/Studio").exists(), "没有在 ~/Documents/Studio 里写东西");
    // 项目里再用 /init：指示说已经属于项目
    let conv_now = chats::get(&c, &conv).unwrap();
    let you = run::you_body(&c, &data, &conv_now, "再起一个", "pith", "2026-12-03", Some("/init")).unwrap();
    assert!(you["sent"].as_str().unwrap().contains("已经属于项目「演示」") && you["command"] == "init");
}
