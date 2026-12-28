//! 三份样例写得进、撤得回；不过的一个字都不落盘；两份是一对。检查器是真的子进程（测试程序重跑自己的 `child::entry`）

use std::path::PathBuf;
use std::time::Instant;

use serde_json::json;

use super::*;
use crate::db::tests::{TempDir, temp_dir};

macro_rules! sample {
    ($name:literal) => {
        ($name, include_str!(concat!("../../../src/lab/samples/", $name, "/spec.json")), include_str!(concat!("../../../src/lab/samples/", $name, "/canvas.js")))
    };
}
pub(crate) const SAMPLES: [(&str, &str, &str); 3] = [sample!("simpson-paradox"), sample!("bayes-update"), sample!("repeated-prisoner")];

static GO: AtomicBool = AtomicBool::new(false);
const WHO: (&str, &str) = ("claude-code", "claude-opus-5-6");

struct Home {
    _dir: TempDir,
    data: PathBuf,
    studio: Studio,
}

fn home(name: &str) -> Home {
    let dir = temp_dir(name);
    let data = dir.to_path_buf();
    let studio = Studio { root: data.join("Studio"), data: Some(data.clone()) };
    studio.ensure().unwrap();
    Home { _dir: dir, data, studio }
}

impl Home {
    fn write(&self, name: &str, spec: Option<&Value>, canvas: Option<&str>, rev: Option<&str>) -> Result<Written, LabError> {
        write(&self.data, || self.studio.clone(), &Draft { name, spec, canvas, rev }, WHO, &GO)
    }

    fn sample(&self, which: usize) -> Written {
        let (name, spec, canvas) = SAMPLES[which];
        self.write(name, Some(&serde_json::from_str(spec).unwrap()), Some(canvas), None).unwrap_or_else(|e| panic!("{name}：{e:#?}"))
    }

    fn file(&self, name: &str, file: &str) -> Option<String> {
        fs::read_to_string(self.studio.lab().join(name).join(file)).ok()
    }

    fn undo(&self, id: &Option<String>) -> Result<bool, String> {
        notes::log_undo(&self.data, &self.studio, id.as_deref().unwrap())
    }

    fn logged(&self) -> usize {
        notes::log_list(&self.studio, 100).unwrap().len()
    }
}

fn git() -> bool {
    crate::project::undo::git_for_tests()
}

fn spec_of(which: usize) -> Value {
    serde_json::from_str(SAMPLES[which].1).unwrap()
}

#[test]
fn samples_are_written_read_and_undone() {
    if !git() { return; }
    let home = home("lab-samples");
    for (i, (name, _, canvas)) in SAMPLES.iter().enumerate() {
        let done = home.sample(i);
        assert!(done.created && done.notices.is_empty(), "{:?}", done.notices);
        assert_eq!(done.changed, ["spec.json", "canvas.js"]);
        assert_eq!(home.file(name, "canvas.js").as_deref(), Some(*canvas));
        let spec: Value = serde_json::from_str(&home.file(name, "spec.json").unwrap()).unwrap();
        assert_eq!(spec["id"], done.id);
        let opened = read(&home.data, &home.studio, &name.to_uppercase(), &GO).unwrap();
        assert_eq!((opened.name.as_str(), &opened.rev), (*name, &done.rev));
        assert_eq!(opened.report, Ok(Report::default()));
        let row = notes::log_list(&home.studio, 1).unwrap().remove(0);
        assert_eq!((row.entry.kind.as_str(), row.entry.action.as_str(), row.can_undo), ("lab", "create", true));
        assert!(home.undo(&done.log_id).unwrap());
        assert_eq!(home.file(name, "spec.json").or(home.file(name, "canvas.js")), None);
        assert!(matches!(read(&home.data, &home.studio, name, &GO), Err(LabError::Missing)));
        // 撤完剩的空文件夹不挡着重建，编号是新的
        assert_ne!(home.sample(i).id, done.id);
    }
    assert_eq!(list(&home.studio).unwrap().iter().map(|b| b.title.as_str()).collect::<Vec<_>>(), ["贝叶斯逐步更新", "重复囚徒困境", "辛普森悖论"]);
}

/// 调参样例改几处，交回列出的问题
fn refused(home: &Home, edit: impl FnOnce(&mut Value, &mut String)) -> String {
    let (mut spec, mut canvas) = (spec_of(0), SAMPLES[0].2.to_string());
    edit(&mut spec, &mut canvas);
    let rows = home.logged();
    let error = home.write("bad", Some(&spec), Some(&canvas), None).unwrap_err();
    assert!(!home.studio.lab().join("bad").exists());
    assert_eq!(home.logged(), rows);
    match error {
        LabError::NotPassed { report, .. } => report.problems.iter().map(|p| format!("{}:{} {}", p.file, p.line, p.message)).collect::<Vec<_>>().join("\n"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn bad_ones_are_sent_back_and_nothing_is_written() {
    let home = home("lab-refused");
    let expect = |said: String, parts: &[&str]| for part in parts {
        assert!(said.contains(part), "没提「{part}」：\n{said}");
    };
    // 不变量不过
    expect(refused(&home, |s, _| s["invariants"][1]["cases"][1]["value"] = json!(0.5)),
        &["spec.json:0 invariants.1.cases.1「默认占比下合计反过来」不成立（默认值）", "total.a 是 0.38", "约等于 0.5"]);
    // 抛错，带行号
    expect(refused(&home, |_, c| *c = c.replace("const depts =", "\nif (params.edge > 0.25) throw new Error(\"炸了\");\nconst depts =")),
        &["canvas.js:7 Error: 炸了（edge=0.3"]);
    // state 里有 NaN
    expect(refused(&home, |_, c| *c = c.replace("reversed: total.a", "odd: 0 / 0, reversed: total.a")), &["compute 交回的 state.odd 是 NaN"]);
    // SVG 带 script，写死的颜色
    expect(refused(&home, |_, c| *c = c.replace("\"</svg>\"", "\"<script>1</script></svg>\"").replace("\"var(--lab-2)\"", "\"#ff0000\"")),
        &["不收 <script>", "颜色只用 var(--lab-…)"]);
    // 语法错
    expect(refused(&home, |_, c| c.push_str("\nfunction (")), &["canvas.js:", "SyntaxError"]);
    // 缺函数、用了没有的东西
    expect(refused(&home, |_, c| *c = c.replace("function draw", "function sketch")), &["顶层没有函数 draw"]);
    expect(refused(&home, |_, c| *c = c.replace("function compute(params) {", "function compute(params) { const t = new Date();")), &["Date"]);
    expect(refused(&home, |_, c| *c = c.replace("function compute(params) {", "function compute(params) { return (() => {}).constructor('return 1')();")), &["constructor is not a function"]);
    // 记着上一次的
    expect(refused(&home, |_, c| *c = c.replace("function compute(params) {", "let n = 0;\nfunction compute(params) { n += 1;").replace("reversed: total.a", "n, reversed: total.a")),
        &["两次算的结果不一样"]);
    // 没有联动
    expect(refused(&home, |_, c| *c = c.replace("function draw(state, view) {", "function draw() { return '<svg viewBox=\"0 0 1 1\"/>';")), &["调哪个参数画面都不变"]);
    // 点了没有的参数
    expect(refused(&home, |_, c| *c = c.replace("data-drag=\"${id} x", "data-drag=\"nobody x")), &["「nobody」不是 slider"]);
    // 没说清是谁、碰到什么事
    expect(refused(&home, |s, _| { s.as_object_mut().unwrap().remove("scene"); }), &["scene 没写"]);
    expect(refused(&home, |s, _| s["scene"] = json!("长".repeat(241))), &["scene："]);
    // 声明不合规的，不起检查器也列全
    expect(refused(&home, |s, _| { s["params"] = json!([]); s["goal"] = json!(""); }), &["params：有 0 个", "goal：是空的"]);
}

/// 差一点就会当成过了的
#[test]
fn near_misses_are_caught() {
    let home = home("lab-near");
    let with_paint = |c: &mut String, body: &str| c.push_str(&format!("\n{body}"));
    let state = |c: &mut String, more: &str| *c = c.replace("return { depts,", &format!("return {{ {more}, depts,"));
    let case = |s: &mut Value, case: Value| s["invariants"][0]["cases"][0] = case;
    let expect = |said: String, part: &str| assert!(said.contains(part), "没提「{part}」：\n{said}");
    // 各自合规、加起来溢出
    expect(refused(&home, |s, c| { state(c, "big: [1e308, 1e308]"); case(s, json!({ "path": "big", "op": "sum", "value": 1 })); }), "合计大得算不出");
    // 只在很后面不一样的字
    expect(refused(&home, |s, c| {
        state(c, "one: 'a'.repeat(300) + 'x', two: 'a'.repeat(300) + 'y'");
        case(s, json!({ "path": "one", "op": "eq", "than": "two" }));
    }), "要等于的那个");
    // 大数上真的降了
    expect(refused(&home, |s, c| {
        state(c, "far: 1e12 - 500 * params.edge");
        case(s, json!({ "path": "far", "op": "rises", "param": "edge" }));
    }), "没有一路升");
    // 核对时一个样、写出去另一个样
    expect(refused(&home, |_, c| state(c, "get odd() { return 1; }")), "state.odd 是 getter");
    expect(refused(&home, |_, c| state(c, "odd: { toJSON() { return 1; } }")), "带着 toJSON");
    // 真画布会抛的、抛了也没人知道的
    expect(refused(&home, |_, c| with_paint(c, "function paint(ctx) { ctx.arc(1, 1, -1, 0, 6); }")), "半径是 -1");
    expect(refused(&home, |_, c| with_paint(c, "function paint(ctx) { ctx.fillRect(1, 2); }")), "收到 2 个参数，要 4 个");
    expect(refused(&home, |_, c| with_paint(c, "async function paint() { throw new Error('没人听见'); }")), "paint 不能是异步的");
    expect(refused(&home, |_, c| with_paint(c, "function paint(ctx) { ctx.globalAlpha = 0.5; ctx.save(); ctx.globalAlpha = 0.1; ctx.restore(); throw new Error(`${ctx.globalAlpha} ${ctx.lineWidth}`); }")), "Error: 0.5 1");
    // 一大堆不一样的问题只列前面的
    let said = refused(&home, |_, c| *c = c.replace("\"</svg>\"", "Array.from({ length: 3000 }, (_, i) => `<g data-set=\"p${i}=${params0()}\"/>`).join('') + \"</svg>\"").replace("function draw(", "const params0 = () => 1;\nfunction draw("));
    assert!(said.lines().count() == 31 && said.contains("处没列"), "{said}");
}

/// 手写的没有编号：第一次经工具改的时候补上
#[test]
fn a_hand_written_lab_gets_its_id() {
    if !git() { return; }
    let home = home("lab-hand");
    let dir = home.studio.lab().join("hand");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("spec.json"), SAMPLES[0].1).unwrap();
    fs::write(dir.join("canvas.js"), SAMPLES[0].2).unwrap();
    let rev = read(&home.data, &home.studio, "hand", &GO).unwrap().rev;
    let done = home.write("hand", None, Some(&format!("{}\n", SAMPLES[0].2)), Some(&rev)).unwrap();
    assert_eq!(done.changed, ["spec.json", "canvas.js"]);
    let spec: Value = serde_json::from_str(&home.file("hand", "spec.json").unwrap()).unwrap();
    assert!(crate::common::is_uid(&done.id) && spec["id"] == done.id);
}

#[test]
fn an_endless_loop_is_killed_and_told() {
    let home = home("lab-loop");
    let begun = Instant::now();
    let said = refused(&home, |_, c| *c = c.replace("function compute(params) {", "function compute(params) { while (params.edge > 0.25) {}"));
    assert!(said.contains("多半是死循环") && said.contains("停在：edge=0.3"), "{said}");
    assert!(begun.elapsed().as_secs() < 10, "{:?}", begun.elapsed());
    // 没写成的都数着
    let error = home.write("bad", Some(&spec_of(0)), Some("while (true) {}"), None).unwrap_err();
    assert!(matches!(&error, LabError::NotPassed { tries: 2, report } if report.problems[0].message.contains("载入 canvas.js 时")), "{error:?}");
}

#[test]
fn runaway_memory_is_killed() {
    let home = home("lab-memory");
    let said = refused(&home, |_, c| *c = c.replace("function compute(params) {", "function compute(params) { const all = []; while (true) all.push(new Float64Array(1 << 20).fill(1));"));
    assert!(said.contains("内存超过") || said.contains("崩了") || said.contains("memory"), "{said}");
}

#[test]
fn changing_one_file_leaves_the_other_alone() {
    if !git() { return; }
    let home = home("lab-one");
    let first = home.sample(0);
    let (name, canvas) = (SAMPLES[0].0, SAMPLES[0].2);
    let spec1 = home.file(name, "spec.json").unwrap();

    let mut spec = spec_of(0);
    spec["presets"][0]["label"] = json!("一样多");
    spec["id"] = json!("别的编号");
    let second = home.write(name, Some(&spec), None, Some(&first.rev)).unwrap();
    assert_eq!((second.changed.as_slice(), &second.id), (["spec.json"].as_slice(), &first.id));
    assert_eq!(home.file(name, "canvas.js").as_deref(), Some(canvas));
    let spec2 = home.file(name, "spec.json").unwrap();

    // 一样的再交一次：不写、不记日志
    let rows = home.logged();
    let same = home.write(name, Some(&spec), Some(canvas), Some(&second.rev)).unwrap();
    assert!(same.changed.is_empty() && same.log_id.is_none() && same.rev == second.rev);
    assert_eq!(home.logged(), rows);

    let canvas3 = canvas.replace("rx=\"3\"", "rx=\"5\"");
    let third = home.write(name, None, Some(&canvas3), Some(&second.rev)).unwrap();
    assert_eq!(third.changed, ["canvas.js"]);
    assert_eq!(home.file(name, "spec.json").as_deref(), Some(spec2.as_str()));

    // 后来又改过：不许只撤前面那一回，拼不出没查过的一对
    assert!(home.undo(&second.log_id).unwrap_err().contains("后来又改过"));
    assert!(home.undo(&third.log_id).unwrap());
    assert_eq!(home.file(name, "canvas.js").as_deref(), Some(canvas));
    assert!(home.undo(&second.log_id).unwrap());
    assert_eq!((home.file(name, "spec.json"), home.file(name, "canvas.js").as_deref()), (Some(spec1), Some(canvas)));
}

#[test]
fn revs_guard_every_change() {
    if !git() { return; }
    let home = home("lab-rev");
    let done = home.sample(0);
    let name = SAMPLES[0].0;
    let spec = spec_of(0);
    assert!(matches!(home.write(name, Some(&spec), Some("x"), None), Err(LabError::Taken(_))));
    assert!(matches!(home.write(name, Some(&spec), None, Some("0123456789abcdef")), Err(LabError::Stale)));
    assert!(matches!(home.write("nobody", Some(&spec), Some("x"), Some(&done.rev)), Err(LabError::Missing)));
    assert!(matches!(home.write("new-one", Some(&spec), None, None), Err(LabError::Invalid(_))));
    for bad in ["实验", "../x", "a/b", "", " a", "a "] {
        assert!(matches!(home.write(bad, Some(&spec), Some("x"), None), Err(LabError::Invalid(_))), "{bad}");
    }
    // 内容一样的另一个实验，rev 不通用
    let twin = home.write("twin", Some(&spec), Some(SAMPLES[0].2), None).unwrap();
    assert_ne!(twin.rev, done.rev);
}

/// 检查的工夫里、拍完快照以后，别的进程改了随便哪一份：都不盖掉
#[test]
fn outside_changes_are_never_overwritten() {
    if !git() { return; }
    let home = home("lab-race");
    let done = home.sample(0);
    let name = SAMPLES[0].0;
    let dir = home.studio.lab().join(name);
    let mut spec = spec_of(0);
    spec["goal"] = json!("换一句");
    for file in ["spec.json", "canvas.js"] {
        let before = home.file(name, file).unwrap();
        let theirs = format!("{before}\n");
        let (path, text) = (dir.join(file), theirs.clone());
        let hook: Box<dyn FnOnce()> = Box::new(move || fs::write(path, text).unwrap());
        notes::AFTER_SNAPSHOT.with(|h| *h.borrow_mut() = Some(hook));
        let rows = home.logged();
        assert!(matches!(home.write(name, Some(&spec), None, Some(&done.rev)), Err(LabError::Stale)), "{file}");
        assert_eq!(home.file(name, file), Some(theirs), "{file}");
        assert_eq!(home.logged(), rows);
        fs::write(dir.join(file), before).unwrap();
    }
    // 检查的工夫里
    let (path, calls) = (dir.join("canvas.js"), std::cell::Cell::new(0));
    let studio = || {
        calls.set(calls.get() + 1);
        if calls.get() == 2 { fs::write(&path, "// 他们的").unwrap(); }
        home.studio.clone()
    };
    let draft = Draft { name, spec: Some(&spec), canvas: None, rev: Some(&done.rev) };
    assert!(matches!(write(&home.data, studio, &draft, WHO, &GO), Err(LabError::Stale)));
    assert_eq!(home.file(name, "canvas.js").as_deref(), Some("// 他们的"));
}

/// 直接写文件绕过去的：放什么假记录都没用，打开时照样查
#[test]
fn forged_results_beside_the_files_do_nothing() {
    let home = home("lab-forged");
    let dir = home.studio.lab().join("forged");
    fs::create_dir_all(&dir).unwrap();
    let ok = serde_json::to_string(&Report::default()).unwrap();
    for fake in ["check.json", "checks.json", ".check"] {
        fs::write(dir.join(fake), &ok).unwrap();
    }
    fs::write(dir.join("spec.json"), SAMPLES[0].1).unwrap();
    fs::write(dir.join("canvas.js"), SAMPLES[0].2.replace("total.a < total.b - 1e-9", "true")).unwrap();
    let opened = read(&home.data, &home.studio, "forged", &GO).unwrap();
    assert!(opened.report.unwrap().problems[0].message.contains("reversed 是 true"));
    // 坏的也读得出来，好修
    fs::write(dir.join("spec.json"), "{").unwrap();
    let opened = read(&home.data, &home.studio, "forged", &GO).unwrap();
    assert_eq!(opened.spec.as_deref(), Some("{"));
    assert!(opened.report.unwrap().problems[0].message.contains("JSON"));
}

#[test]
fn a_known_pair_is_not_run_again() {
    let home = home("lab-record");
    let dir = home.studio.lab().join("kept");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("spec.json"), SAMPLES[0].1).unwrap();
    fs::write(dir.join("canvas.js"), SAMPLES[0].2).unwrap();
    let ask = || read(&home.data, &home.studio, "kept", &GO).unwrap().report;
    assert_eq!(ask(), Ok(Report::default()));
    let records = || fs::read_dir(home.data.join("lab/checks")).unwrap().count();
    assert_eq!(records(), 1);
    // 记录在，就照记录说
    let record = fs::read_dir(home.data.join("lab/checks")).unwrap().next().unwrap().unwrap().path();
    fs::write(&record, serde_json::to_vec(&Report { notices: vec!["记着的".into()], ..Default::default() }).unwrap()).unwrap();
    assert_eq!(ask().unwrap().notices, ["记着的"]);
    fs::write(dir.join("canvas.js"), format!("{}\n", SAMPLES[0].2)).unwrap();
    assert_eq!(ask(), Ok(Report::default()));
    assert_eq!(records(), 2);
}

#[test]
fn stopping_ends_the_check() {
    let home = home("lab-stop");
    let stop = AtomicBool::new(true);
    let draft = Draft { name: "stop", spec: Some(&spec_of(0)), canvas: Some(SAMPLES[0].2), rev: None };
    assert!(matches!(write(&home.data, || home.studio.clone(), &draft, WHO, &stop), Err(LabError::Check(Refused::Stopped))));
    assert!(!home.studio.lab().join("stop").exists());
    // 有检查记录、不用再跑的，点了停一样不写
    let done = home.sample(0);
    let canvas = format!("{}\n", SAMPLES[0].2);
    let next = Draft { name: SAMPLES[0].0, spec: None, canvas: Some(&canvas), rev: Some(&done.rev) };
    let spec = home.file(SAMPLES[0].0, "spec.json").unwrap();
    assert!(examine(&home.data, &spec::parse(&spec).unwrap(), &spec, &canvas, &GO).unwrap().problems.is_empty());
    assert!(matches!(write(&home.data, || home.studio.clone(), &next, WHO, &stop), Err(LabError::Check(Refused::Stopped))));
    assert_eq!(home.file(SAMPLES[0].0, "canvas.js").as_deref(), Some(SAMPLES[0].2));
}

// ---------------- 实验页的命令 ----------------

impl Home {
    /// 绕过检查直接放两份
    fn put(&self, name: &str, spec: Option<&str>, canvas: Option<&str>) {
        let dir = self.studio.lab().join(name);
        fs::create_dir_all(&dir).unwrap();
        for (file, text) in [("spec.json", spec), ("canvas.js", canvas)] {
            if let Some(text) = text { fs::write(dir.join(file), text).unwrap(); }
        }
    }

    fn touch(&self, name: &str, file: &str, secs: u64) {
        let file = fs::File::options().write(true).open(self.studio.lab().join(name).join(file)).unwrap();
        file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs)).unwrap();
    }

    fn open(&self, name: &str) -> Result<commands::LabDoc, String> {
        commands::open(&self.data, &self.studio, name, &GO)
    }

    fn names(&self) -> Vec<String> {
        names(&self.studio).unwrap()
    }

    /// 列表上现在的那个
    fn mark(&self, name: &str) -> String {
        list(&self.studio).unwrap().into_iter().find(|l| l.name.eq_ignore_ascii_case(name)).map(|l| l.mark).unwrap_or_default()
    }

    fn rename(&self, name: &str, to: &str) -> Result<String, String> {
        commands::rename(&self.data, &self.studio, name, to, &self.mark(name))
    }

    fn remove(&self, name: &str) -> Result<(), String> {
        commands::remove(&self.data, &self.studio, name, &self.mark(name))
    }
}

#[test]
fn the_page_lists_newest_first_and_keeps_broken_ones() {
    let home = home("lab-page-list");
    let (_, spec, canvas) = SAMPLES[0];
    home.put("older", Some(spec), Some(canvas));
    home.put("newer", Some(SAMPLES[1].1), Some(SAMPLES[1].2));
    home.put("broken", Some("{"), None);
    home.put("huge", Some(spec), Some(&"x".repeat(CANVAS_BYTES + 1)));
    home.put("odd", Some(r#"{"title":" ","kind":"game"}"#), Some(""));
    home.put("empty", None, None);
    for (name, secs) in [("older", (100, 200)), ("newer", (500, 90)), ("huge", (50, 60)), ("odd", (40, 40))] {
        home.touch(name, "spec.json", secs.0);
        home.touch(name, "canvas.js", secs.1);
    }
    home.touch("broken", "spec.json", 300);
    let rows: Vec<_> = commands::entries(&home.studio).unwrap().into_iter().map(|l| (l.name, l.title, l.kind, l.modified)).collect();
    let row = |name: &str, title: &str, kind: Option<&str>, at: &str| (name.to_string(), title.to_string(), kind.map(str::to_string), format!("1970-01-01T00:{at}.000Z"));
    assert_eq!(rows, [
        row("newer", "贝叶斯逐步更新", Some("steps"), "08:20"),
        row("broken", "broken", None, "05:00"),
        row("older", "辛普森悖论", Some("tune"), "03:20"),
        row("huge", "辛普森悖论", Some("tune"), "01:00"),
        row("odd", "odd", None, "00:40"),
    ]);
}

#[test]
fn the_page_only_gets_files_that_passed() {
    let home = home("lab-page-read");
    let (_, spec, canvas) = SAMPLES[0];
    home.put("good", Some(spec), Some(canvas));
    let doc = home.open("GOOD").unwrap();
    let tidy = spec::parse(spec).unwrap().text();
    assert_eq!((doc.name.as_str(), doc.title.as_str(), doc.spec.as_deref(), doc.canvas.as_deref()), ("good", "辛普森悖论", Some(tidy.as_str()), Some(canvas)));
    // 手写的带空白、不在档上：检查器认的是规整过的，交给外壳的也是那一份
    let (runaway, code) = (include_str!("fixtures/runaway/spec.json"), include_str!("fixtures/runaway/canvas.js"));
    let mut loose: Value = serde_json::from_str(runaway).unwrap();
    loose["params"][0]["id"] = json!(" n ");
    home.put("loose", Some(&loose.to_string()), Some(code));
    let loose: Value = serde_json::from_str(&home.open("loose").unwrap().spec.unwrap()).unwrap();
    assert_eq!(loose["params"][0]["id"], "n");
    assert!(doc.problems.is_empty() && doc.goal.starts_with("看清") && doc.rev.len() == 16);
    // 前端照这几个名字取
    let json = serde_json::to_value(&doc).unwrap();
    assert_eq!(json.as_object().unwrap().keys().map(String::as_str).collect::<std::collections::BTreeSet<_>>(),
        ["name", "rev", "title", "goal", "spec", "canvas", "problems"].into());

    let refused = |name: &str, title: &str, said: &str| {
        let doc = home.open(name).unwrap();
        assert!(doc.spec.is_none() && doc.canvas.is_none(), "{name}");
        assert_eq!((doc.title.as_str(), doc.goal.is_empty()), (title, title == name), "{name}");
        assert!(doc.problems.iter().any(|p| format!("{} {}", p.file, p.message).contains(said)), "{name}：{:?}", doc.problems);
    };
    home.put("wrong", Some(spec), Some(&canvas.replace("total.a < total.b - 1e-9", "true")));
    refused("wrong", "辛普森悖论", "spec.json invariants.2");
    home.put("half", Some(spec), None);
    refused("half", "辛普森悖论", "canvas.js 没有这份文件");
    home.put("bare", None, Some(canvas));
    refused("bare", "bare", "spec.json 没有这份文件");
    home.put("cut", Some("{"), Some(canvas));
    refused("cut", "cut", "JSON");
    home.put("huge", Some(spec), Some(&"x".repeat(CANVAS_BYTES + 1)));
    refused("huge", "辛普森悖论", " canvas.js 超过 128 KB");

    // 没查成：两份一样不给，说原因
    home.put("late", Some(spec), Some(&format!("{canvas}\n")));
    let doc = commands::open(&home.data, &home.studio, "late", &AtomicBool::new(true)).unwrap();
    assert!(doc.spec.is_none() && doc.canvas.is_none() && doc.title == "辛普森悖论");
    assert_eq!(doc.problems, [Problem { file: String::new(), line: 0, message: "检查停了。".into() }]);

    home.put("empty", None, None);
    for name in ["nobody", "empty", "../good", "实验", ""] {
        assert_eq!(home.open(name).unwrap_err(), "这个实验不在了。", "{name}");
    }
}

#[test]
fn renaming_moves_the_folder_and_keeps_the_record() {
    let home = home("lab-rename");
    let (_, spec, canvas) = SAMPLES[0];
    home.put("one", Some(spec), Some(canvas));
    home.put("two", Some(spec), Some(canvas));
    assert!(home.open("one").unwrap().problems.is_empty());
    let records = home.data.join("lab/checks");
    let record = fs::read_dir(&records).unwrap().next().unwrap().unwrap().path();
    fs::write(&record, serde_json::to_vec(&Report { notices: vec!["记着的".into()], ..Default::default() }).unwrap()).unwrap();

    let rename = |name: &str, to: &str| home.rename(name, to);
    for to in ["two", "TWO"] {
        assert_eq!(rename("one", to).unwrap_err(), "已经有这个名字的实验。");
    }
    for bad in ["实验", "../x", "a/b", "", ".x"] {
        assert!(rename("one", bad).unwrap_err().starts_with("名字用英文"), "{bad}");
    }
    assert_eq!(rename("nobody", "x").unwrap_err(), "这个实验不在了。");
    assert_eq!(rename("one", "one").unwrap(), "one");
    assert_eq!((home.names(), home.logged()), (vec!["one".to_string(), "two".into()], 0));

    assert_eq!(rename("ONE", " Third Lab ").unwrap(), "Third Lab");
    assert_eq!(home.names(), ["Third Lab", "two"]);
    assert_eq!((home.file("Third Lab", "spec.json").as_deref(), home.file("Third Lab", "canvas.js").as_deref()), (Some(spec), Some(canvas)));
    // 照记录说，没重查
    assert_eq!(read(&home.data, &home.studio, "Third Lab", &GO).unwrap().report.unwrap().notices, ["记着的"]);
    assert_eq!(fs::read_dir(&records).unwrap().count(), 1);
    let row = notes::log_list(&home.studio, 1).unwrap().remove(0);
    assert_eq!((row.entry.kind.as_str(), row.entry.action.as_str(), row.entry.path.as_str(), row.entry.title.as_str(), row.can_undo),
        ("lab", "rename", "WonderLab/Third Lab/spec.json", "辛普森悖论", true));
    assert_eq!((row.entry.hashes["WonderLab/one/canvas.js"], row.entry.hashes["WonderLab/Third Lab/canvas.js"]), (None, Some(crate::kb::index::sig(canvas))));

    // 只差大小写
    assert_eq!(rename("Third Lab", "third lab").unwrap(), "third lab");
    assert_eq!(home.names(), ["third lab", "two"]);

    // 空文件夹不占名字，有东西的占
    home.put("left", None, None);
    assert_eq!(rename("two", "Left").unwrap(), "Left");
    fs::create_dir_all(home.studio.lab().join("kept/mine")).unwrap();
    assert!(rename("Left", "kept").is_err());
    // 代码坏了也能改名，编号在声明里
    let id = crate::common::new_uid().unwrap();
    home.put("huge", Some(&format!("{{\"id\":\"{id}\"}}")), Some(&"x".repeat(CANVAS_BYTES + 1)));
    assert_eq!(rename("huge", "small").unwrap(), "small");
    assert_eq!(home.names(), ["Left", "kept", "small", "third lab"]);
}

/// 和导图一样：改了名，前面那次写入就撤不了，文件不动；改回来又能撤
#[test]
fn undo_after_a_rename_behaves_like_maps() {
    if !git() { return; }
    let home = home("lab-rename-undo");
    let done = home.sample(0);
    let name = SAMPLES[0].0;
    home.rename(name, "moved").unwrap();
    assert!(home.undo(&done.log_id).is_err());
    assert_eq!(home.file("moved", "canvas.js").as_deref(), Some(SAMPLES[0].2));

    let sheet = r#"[{"id":"s","class":"sheet","title":"画布","rootTopic":{"id":"r","class":"topic","title":"图"}}]"#;
    crate::maps::create(&home.data, &home.studio, "图", sheet).unwrap();
    let map = notes::log_list(&home.studio, 1).unwrap().remove(0).entry;
    crate::maps::rename(&home.data, &home.studio, "图", "新图").unwrap();
    assert!(home.undo(&Some(map.id)).is_err());
    assert!(home.studio.root.join("Maps/新图").is_dir());

    // 旧名字下又有了别的实验：撤前面那次碰不到它
    home.put(name, Some(SAMPLES[1].1), Some(SAMPLES[1].2));
    assert!(home.undo(&done.log_id).is_err());
    assert_eq!(home.file(name, "canvas.js").as_deref(), Some(SAMPLES[1].2));

    // 只差大小写的改名，两边也一样
    let twin = home.write("Twin", Some(&spec_of(0)), Some(SAMPLES[0].2), None).unwrap();
    home.rename("Twin", "twin").unwrap();
    crate::maps::create(&home.data, &home.studio, "Twin", sheet).unwrap();
    let map = notes::log_list(&home.studio, 1).unwrap().remove(0).entry;
    crate::maps::rename(&home.data, &home.studio, "Twin", "twin").unwrap();
    assert_eq!(home.undo(&twin.log_id).is_ok(), home.undo(&Some(map.id)).is_ok());

    fs::remove_dir_all(home.studio.lab().join(name)).unwrap();
    home.rename("moved", name).unwrap();
    assert!(home.undo(&done.log_id).unwrap());
    assert_eq!(home.file(name, "canvas.js"), None);
}

/// 检查的工夫里被改名、删掉的：写入退回，不把旧文件夹又建出来
#[test]
fn a_write_in_flight_loses_to_rename_and_delete() {
    if !git() { return; }
    let home = home("lab-flight");
    let mut done = home.sample(0);
    let mut name = SAMPLES[0].0;
    let canvas = format!("{}\n", SAMPLES[0].2);
    for (from, to) in [(home.studio.lab().join(name), home.studio.lab().join("moved")), (home.studio.lab().join("moved"), home.data.join("away"))] {
        // 第二次取 Studio 时已经拿着写锁，所以直接挪文件夹，不经命令
        let calls = std::cell::Cell::new(0);
        let studio = || {
            calls.set(calls.get() + 1);
            if calls.get() == 2 { fs::rename(&from, &to).unwrap(); }
            home.studio.clone()
        };
        let draft = Draft { name, spec: None, canvas: Some(&canvas), rev: Some(&done.rev) };
        assert!(matches!(write(&home.data, studio, &draft, WHO, &GO), Err(LabError::Stale)));
        assert!(!from.exists());
        assert_eq!(fs::read_to_string(to.join("canvas.js")).unwrap(), SAMPLES[0].2);
        name = "moved";
        if let Ok(opened) = read(&home.data, &home.studio, name, &GO) { done.rev = opened.rev; }
    }
}

#[test]
fn deleting_goes_to_the_trash_and_is_logged() {
    if !git() { return; }
    let home = home("lab-delete");
    let (_, spec, canvas) = SAMPLES[0];
    home.put("gone", Some(spec), Some(canvas));
    home.put("kept", Some(spec), Some(canvas));
    home.remove("gone").unwrap();
    assert_eq!(home.names(), ["kept"]);
    assert_eq!(fs::read_to_string(home.data.join("Trash/gone/canvas.js")).unwrap(), canvas);
    let row = notes::log_list(&home.studio, 9).unwrap().remove(0);
    assert_eq!((row.entry.kind.as_str(), row.entry.action.as_str(), row.entry.path.as_str(), row.entry.deleted, row.can_undo),
        ("lab", "delete", "WonderLab/gone/spec.json", true, true));
    assert_eq!(home.open("gone").unwrap_err(), "这个实验不在了。");
    // 已经不在的、名字不对的：不动别的，也不记
    for name in ["gone", "../WonderLab", ""] {
        home.remove(name).unwrap();
    }
    assert_eq!((home.names(), home.logged()), (vec!["kept".to_string()], 1));
}

/// 设置的日志里撤改名：挪回去，文件夹里别的东西跟着；旧名被占、后来又改过的退回
#[test]
fn a_rename_is_undone_by_moving_back() {
    let home = home("lab-rename-back");
    let (_, spec, canvas) = SAMPLES[0];
    home.put("one", Some(spec), Some(canvas));
    fs::write(home.studio.lab().join("one/mine.txt"), "站主放的").unwrap();
    let last = || notes::log_list(&home.studio, 1).unwrap().remove(0);
    home.rename("one", "two").unwrap();
    let row = last();
    assert!(row.can_undo);
    let id = Some(row.entry.id);
    assert!(home.undo(&id).unwrap());
    assert_eq!((home.names(), home.file("one", "mine.txt").as_deref()), (vec!["one".to_string()], Some("站主放的")));
    assert_eq!((home.file("one", "spec.json").as_deref(), home.file("one", "canvas.js").as_deref()), (Some(spec), Some(canvas)));
    let rows = notes::log_list(&home.studio, 9).unwrap();
    assert_eq!((rows[0].entry.action.as_str(), rows[0].can_undo, rows[1].undone, rows[1].can_undo), ("undo", false, true, false));
    assert!(!home.undo(&id).unwrap(), "撤过了");
    let indexed = || crate::studio_index::open(&home.data).unwrap()
        .query_row("SELECT group_concat(path) FROM search.studio_files WHERE kind = 'lab'", [], |r| r.get::<_, String>(0)).unwrap();
    assert_eq!(indexed(), "WonderLab/one/spec.json");

    // 旧名被占
    home.rename("one", "two").unwrap();
    let id = Some(last().entry.id);
    home.put("One", Some(SAMPLES[1].1), Some(SAMPLES[1].2));
    assert_eq!(home.undo(&id).unwrap_err(), "已经有这个名字的实验。");
    fs::remove_dir_all(home.studio.lab().join("One")).unwrap();
    // 后来改过、又改过名
    fs::write(home.studio.lab().join("two/canvas.js"), "别的").unwrap();
    assert!(home.undo(&id).unwrap_err().contains("后来又改过"));
    fs::write(home.studio.lab().join("two/canvas.js"), canvas).unwrap();
    fs::rename(home.studio.lab().join("two"), home.studio.lab().join("three")).unwrap();
    assert!(home.undo(&id).unwrap_err().contains("后来又改过"));
    assert_eq!(home.names(), ["three"]);
}

/// 撤删除：两份正本照原样写回；已经在别处的、旧名被占的不写第二份，也不留空文件夹
#[test]
fn a_deleted_lab_comes_back_from_its_snapshot() {
    if !git() { return; }
    let home = home("lab-delete-back");
    let done = home.sample(0);
    let name = SAMPLES[0].0;
    let (spec, canvas) = (home.file(name, "spec.json"), home.file(name, "canvas.js"));
    let delete = || {
        home.remove(name).unwrap();
        assert!(home.names().is_empty(), "不留空文件夹");
        let row = notes::log_list(&home.studio, 1).unwrap().remove(0);
        assert!(row.can_undo);
        Some(row.entry.id)
    };
    let id = delete();
    assert!(home.undo(&id).unwrap());
    assert_eq!((home.file(name, "spec.json"), home.file(name, "canvas.js")), (spec.clone(), canvas.clone()));
    assert!(!home.undo(&id).unwrap());
    assert!(home.undo(&done.log_id).unwrap(), "前面那一回照旧能撤");
    fs::remove_dir_all(home.studio.lab().join(name)).unwrap();

    home.put(name, spec.as_deref(), canvas.as_deref());
    let id = delete();
    // 从废纸篓拿回来、换了名字
    home.put("Back", spec.as_deref(), canvas.as_deref());
    assert_eq!(home.undo(&id).unwrap_err(), "这个实验已经在了。");
    assert_eq!(home.names(), ["Back"]);
    // 拿回来的那份代码坏了、声明也坏了，照样认得出
    home.put("Back", spec.as_deref(), Some(&"x".repeat(CANVAS_BYTES + 1)));
    assert_eq!(home.undo(&id).unwrap_err(), "这个实验已经在了。");
    home.watched();
    home.put("Back", Some("{"), None);
    assert_eq!(home.undo(&id).unwrap_err(), "这个实验已经在了。");
    fs::remove_dir_all(home.studio.lab().join("Back")).unwrap();
    home.put(name, Some(SAMPLES[1].1), None);
    assert!(home.undo(&id).is_err());
    assert_eq!(home.file(name, "spec.json").as_deref(), Some(SAMPLES[1].1));
}

/// 列表还没刷新、同名的已经换成了另一个：改名、删除都退回
#[test]
fn a_row_that_now_names_another_lab_is_refused() {
    let home = home("lab-seen");
    let (_, spec, canvas) = SAMPLES[0];
    home.put("one", Some(spec), Some(canvas));
    let hand = home.mark("one");
    fs::write(home.studio.lab().join("one/canvas.js"), "// 换了\n").unwrap();
    for seen in [hand.as_str(), ""] {
        assert_eq!(commands::rename(&home.data, &home.studio, "one", "two", seen).unwrap_err(), "这个实验换过了。");
        assert_eq!(commands::remove(&home.data, &home.studio, "one", seen).unwrap_err(), "这个实验换过了。");
    }
    // 有编号的认编号：内容改了还是它
    let with = |id: &str| spec.replacen('{', &format!("{{\"id\":\"{id}\","), 1);
    let (a, b) = (crate::common::new_uid().unwrap(), crate::common::new_uid().unwrap());
    home.put("one", Some(&with(&a)), Some(canvas));
    let seen = home.mark("one");
    assert_eq!(seen, a);
    fs::write(home.studio.lab().join("one/canvas.js"), "// 又改了\n").unwrap();
    commands::rename(&home.data, &home.studio, "one", "two", &seen).unwrap();
    fs::write(home.studio.lab().join("two/spec.json"), with(&b)).unwrap();
    assert!(commands::remove(&home.data, &home.studio, "two", &seen).is_err());
    assert_eq!(home.names(), ["two"]);
}

/// 代码读不出来，声明里的编号还认；声明也读不出来的，改名、删都不做
#[test]
fn a_lab_that_cannot_be_told_is_left_alone() {
    let home = home("lab-unreadable");
    let big = "x".repeat(CANVAS_BYTES + 1);
    let with = |id: &str| SAMPLES[0].1.replacen('{', &format!("{{\"id\":\"{id}\","), 1);
    let (a, b) = (crate::common::new_uid().unwrap(), crate::common::new_uid().unwrap());
    home.put("one", Some(&with(&a)), Some(&big));
    let row = list(&home.studio).unwrap().remove(0);
    assert_eq!((row.id.as_str(), row.mark.as_str(), row.title.as_str()), (a.as_str(), a.as_str(), "辛普森悖论"));
    home.put("one", Some(&with(&b)), Some(&big));
    assert_eq!(commands::remove(&home.data, &home.studio, "one", &row.mark).unwrap_err(), "这个实验换过了。");
    home.rename("one", "two").unwrap();

    for (spec, canvas) in [("x".repeat(spec::SPEC_BYTES + 1), "// 一"), ("{}".into(), &*big)] {
        home.put("two", Some(&spec), Some(canvas));
        let seen = home.mark("two");
        assert_eq!(commands::rename(&home.data, &home.studio, "two", "one", &seen).unwrap_err(), "认不出是哪个实验，请在访达里处理。");
        assert_eq!(home.remove("two").unwrap_err(), "认不出是哪个实验，请在访达里处理。");
    }
    assert_eq!(home.names(), ["two"]);
}

impl Home {
    /// 盯盘看见 WonderLab 变了
    fn watched(&self) {
        crate::studio_index::sync(&crate::studio_index::open(&self.data).unwrap(), &self.studio, &["WonderLab".into()], true, false).unwrap();
    }
}

/// 修好写坏的声明：编号照旧，索引没了照日志；字面上、记录里、别的实验对不上的不写
#[test]
fn repairing_a_broken_declaration_keeps_its_id() {
    let home = home("lab-repair");
    let done = home.sample(0);
    let (name, spec) = (SAMPLES[0].0, spec_of(0));
    let good = home.file(name, "spec.json").unwrap();
    let damage = |text: &str| {
        home.put(name, Some(text), None);
        home.watched();
    };
    let repair = || home.write(name, Some(&spec), None, Some(&read(&home.data, &home.studio, name, &GO).unwrap().rev));
    damage("{ 写坏了");
    assert_eq!(repair().unwrap().id, done.id);
    // 坏着的时候改过名
    damage("{ 还坏着");
    home.rename(name, "renamed").unwrap();
    home.rename("renamed", name).unwrap();
    assert_eq!(repair().unwrap().id, done.id);
    // 索引重建过
    damage("{ 又写坏了");
    crate::studio_index::open(&home.data).unwrap().execute("DELETE FROM search.studio_files", []).unwrap();
    assert_eq!(repair().unwrap().id, done.id);

    let refused = || match repair().unwrap_err() {
        LabError::Invalid(e) => assert!(e.contains("认不准"), "{e}"),
        e => panic!("{e:?}"),
    };
    let other = crate::common::new_uid().unwrap();
    damage(&good.replace(&done.id, &other).replacen('{', "{,", 1));
    refused();
    // 原来那个挪到了别处，这里放的是另一份坏的
    home.put("moved", Some(&good), Some(SAMPLES[0].2));
    home.put(name, Some("{ 坏的"), None);
    refused();
    assert_eq!(home.rename(name, "renamed").unwrap_err(), "认不出是哪个实验，请在访达里处理。");
    assert_eq!(home.file(name, "spec.json").as_deref(), Some("{ 坏的"));
}

#[test]
fn exports_only_where_they_may_go() {
    let home = home("lab-export");
    let html = "<!doctype html><title>辛普森悖论</title>";
    let to = home.data.join("out.html");
    commands::export(&home.studio, &to, "旧的").unwrap();
    commands::export(&home.studio, &to, html).unwrap();
    assert_eq!(fs::read(&to).unwrap(), html.as_bytes());
    commands::export(&home.studio, &home.studio.root.join("Projects/OUT.HTML"), html).unwrap();
    assert_eq!(home.logged(), 0);

    home.put("one", Some("{}"), None);
    std::os::unix::fs::symlink(home.studio.lab(), home.data.join("link")).unwrap();
    for bad in [PathBuf::from("out.html"), home.data.join("out.htm"), home.data.join("out"), home.studio.lab().join("x.html"),
        home.studio.lab().join("one/x.html"), home.studio.root.join("wonderlab/one/x.html"), home.studio.root.join("Projects/../WonderLab/x.html"), home.data.join("link/x.html")] {
        assert!(commands::export(&home.studio, &bad, html).is_err(), "{}", bad.display());
    }
    assert_eq!(fs::read_dir(home.studio.lab().join("one")).unwrap().count(), 1);
    assert!(commands::export(&home.studio, &home.data.join("big.html"), &"x".repeat(8 * 1024 * 1024 + 1)).unwrap_err().contains("8 MB"));
    assert!(!home.data.join("big.html").exists());
}

/// 浏览器假后端（`src/dev/mockLab.ts`）用的那份：过得了检查，调到 7 才死循环
#[test]
fn the_runaway_fixture_passes() {
    let home = home("lab-runaway");
    home.put("Runaway", Some(include_str!("fixtures/runaway/spec.json")), Some(include_str!("fixtures/runaway/canvas.js")));
    assert_eq!(read(&home.data, &home.studio, "Runaway", &GO).unwrap().report, Ok(Report::default()));
}
