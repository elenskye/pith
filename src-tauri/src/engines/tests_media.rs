//! 花钱的流程（假的 `engine`，不联网）、图片和音频工具接进项目（真的 `engine`）。

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use engine_core::call::Zeroizing;
use engine_core::runtime::{Engine, Options, Quoted};
use serde_json::{Value, json};

use super::*;
use crate::agent::secret::ApiKey;
use crate::db::tests::{TempDir, temp_dir};
use crate::gateway::port_meter::Meter;
use crate::harness::AskCard;
use crate::project::read::Files;
use crate::project::undo;

/// 假的 `engine`：报价、调用各照排好的顺序答（`q1`、`q2`…，`r1`、`r2`…；答完了重复最后一份），每次的参数和标准输入都记下
struct Fake {
    dir: TempDir,
    quotes: usize,
    replies: usize,
}

impl Fake {
    fn new(name: &str) -> Fake {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir(name);
        let script = r#"#!/bin/sh
cd "$(dirname "$0")"
kind=r
for a in "$@"; do [ "$a" = "--quote-only" ] && kind=q; done
n=$(($(cat "$kind.count" 2>/dev/null || echo 0) + 1))
echo "$n" > "$kind.count"
echo "$*" | sed 's/@[^ ]*/@ARGS/' >> calls
cat > "$kind$n.context"
cp "${3#@}" "$kind$n.args"
[ -e "$kind$n" ] || n=$(ls | grep -c "^$kind[0-9]*$")
if [ -e "$kind$n.hang" ]; then
  trap 'echo "{\"error\":{\"kind\":\"cancelled\",\"message\":\"已取消。\",\"hint\":\"\",\"retry\":true}}"; exit 1' INT TERM
  touch started
  i=0
  while [ $i -lt 300 ]; do sleep 0.1; i=$((i + 1)); done
fi
cat "$kind$n"
exit "$(cat "$kind$n.code")"
"#;
        let bin = dir.join("engine");
        std::fs::write(&bin, script).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        Fake { dir, quotes: 0, replies: 0 }
    }

    fn quote(mut self, usd: f64, confirm: bool) -> Fake {
        self.quotes += 1;
        let reply = json!({"tool": CLOUD_TRANSCRIBE, "quote": {"service": "bailian", "unit": "second", "units": 60.0, "usd": usd}, "why": confirm.then_some("超过门槛"), "confirm": confirm});
        self.put(&format!("q{}", self.quotes), &reply, 0);
        self
    }

    fn reply(mut self, reply: Value, code: u8) -> Fake {
        self.replies += 1;
        self.put(&format!("r{}", self.replies), &reply, code);
        self
    }

    /// 上一份答复先卡住，等着被叫停
    fn hang(self) -> Fake {
        std::fs::write(self.dir.join(format!("r{}.hang", self.replies)), "").unwrap();
        self
    }

    fn put(&self, name: &str, reply: &Value, code: u8) {
        std::fs::write(self.dir.join(name), reply.to_string()).unwrap();
        std::fs::write(self.dir.join(format!("{name}.code")), code.to_string()).unwrap();
    }

    fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.dir.join("calls")).unwrap_or_default().lines().map(str::to_string).collect()
    }

    fn json(&self, name: &str) -> Value {
        serde_json::from_str(&std::fs::read_to_string(self.dir.join(name)).unwrap()).unwrap()
    }

    /// 清单用真的 `engine` 的，调用落到假的上
    fn caller(&self, keys: &'static [(ApiKey, &'static str)], budget: Option<f64>) -> Option<Caller<'static>> {
        let mut catalog = installed_for_tests(true, Some("off".into()))?;
        catalog.engine = Some(Engine::at(self.dir.join("engine")));
        let audio = self.dir.join("访谈.m4a");
        std::fs::write(&audio, "声音").unwrap();
        Some(Caller {
            catalog: Arc::new(catalog),
            resolve: Box::new(move |_| Ok(audio.clone())),
            key: Box::new(move |which| Ok(keys.iter().find(|(k, _)| *k == which).map(|(_, v)| Zeroizing::new(v.to_string())))),
            meter: budget.map(|b| Meter::new(&self.dir, b)),
            images: self.dir.join("images"),
            ledger: Some("off".into()),
        })
    }
}

const BOTH: &[(ApiKey, &str)] = &[(ApiKey::Aliyun, "ali-test"), (ApiKey::Openai, "oai-test"), (ApiKey::Mathpix, "id:key")];

fn done(text: &str) -> Value {
    json!({"text": text, "data": {"status": "done"}, "usage": null, "next": null})
}

fn never() -> bool {
    false
}

fn cloud(caller: &Caller, input: Value, ask: Option<&dyn Fn(&AskCard) -> bool>) -> Result<Said, String> {
    caller.call(CLOUD_TRANSCRIBE, &input, false, &never, ask)
}

/// 先报价、再带着报价当上限调；不过门槛的不弹卡。月上限不够：一次都不调
#[test]
fn cloud_transcription_quotes_then_calls_with_a_cap() {
    let fake = Fake::new("bill-cap").quote(0.12, false).reply(done("转好了"), 0);
    let Some(caller) = fake.caller(BOTH, Some(1.0)) else { return };
    let said = cloud(&caller, json!({"file": "ATT-1"}), Some(&|_| panic!("没过门槛不弹卡"))).unwrap();
    assert_eq!(said.text, "转好了");
    let calls = fake.calls();
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert!(calls[0].contains("--quote-only") && !calls[0].contains("--yes"));
    assert!(calls[1].ends_with("--max-usd 0.12") && !calls[1].contains("--yes"), "{}", calls[1]);
    let books = crate::agent::usage::Ledger::new(&fake.dir);
    assert_eq!(books.in_flight(), 0.0, "做完放回占着的");

    let caller = fake.caller(BOTH, Some(0.1)).unwrap();
    let e = cloud(&caller, json!({"file": "ATT-1"}), Some(&|_| true)).unwrap_err();
    assert!(e.contains("月度上限") && e.contains("阿里云百炼"), "{e}");
    let calls = fake.calls();
    assert_eq!(calls.len(), 3, "只多了一次报价");
    assert!(calls[2].contains("--quote-only"));
}

/// 引擎说要先问：弹花钱卡，写着引擎给的价和原因；不答应、子代理问不了，都不调
#[test]
fn cloud_transcription_asks_only_when_the_engine_says_so() {
    let fake = Fake::new("bill-ask").quote(3.5, true).reply(done("转好了"), 0);
    let Some(caller) = fake.caller(BOTH, Some(30.0)) else { return };
    let seen = RefCell::new(Vec::new());
    let ask = |yes: bool| { let seen = &seen; move |card: &AskCard| { seen.borrow_mut().push(format!("{card:?}")); yes } };
    let e = cloud(&caller, json!({"file": "ATT-1"}), Some(&ask(false))).unwrap_err();
    assert!(e.contains("没答应") && e.contains("$3.500"), "{e}");
    let e = cloud(&caller, json!({"file": "ATT-1"}), None).unwrap_err();
    assert!(e.contains("子代理做不了"), "{e}");
    assert!(fake.calls().iter().all(|c| c.contains("--quote-only")), "{:?}", fake.calls());
    cloud(&caller, json!({"file": "ATT-1"}), Some(&ask(true))).unwrap();
    assert!(fake.calls().last().unwrap().ends_with("--yes --max-usd 3.5"), "{:?}", fake.calls());
    let seen = seen.into_inner();
    assert_eq!(seen.len(), 2);
    assert!(seen[1].contains("阿里云百炼") && seen[1].contains("$3.500") && seen[1].contains("超过门槛"), "{}", seen[1]);
}

/// 调的时候变贵：引擎不花钱交回来，照新价重占、重问；没再涨的不重问。新价占不下月上限就停
#[test]
fn a_price_that_rises_is_asked_again_at_the_new_amount() {
    let risen = json!({"quote": {"service": "bailian", "unit": "second", "units": 90.0, "usd": 5.0}, "why": "超过同意的"});
    let fake = Fake::new("bill-rise").quote(3.5, true).quote(5.0, true).reply(risen, 3).reply(done("转好了"), 0);
    let Some(caller) = fake.caller(BOTH, Some(30.0)) else { return };
    let asked = RefCell::new(Vec::new());
    cloud(&caller, json!({"file": "ATT-1"}), Some(&|card: &AskCard| { asked.borrow_mut().push(format!("{card:?}")); true })).unwrap();
    let asked = asked.into_inner();
    assert!(asked.len() == 2 && asked[0].contains("$3.500") && asked[1].contains("$5.000"), "{asked:?}");
    let calls = fake.calls();
    assert!(calls[1].ends_with("--yes --max-usd 3.5") && calls[3].ends_with("--yes --max-usd 5"), "{calls:?}");

    let risen = json!({"quote": null, "why": "超过同意的"});
    let fake = Fake::new("bill-rise-cap").quote(0.5, false).quote(5.0, true).reply(risen, 3);
    let caller = fake.caller(BOTH, Some(1.0)).unwrap();
    let e = cloud(&caller, json!({"file": "ATT-1"}), Some(&|_| panic!("占不下就不用问"))).unwrap_err();
    assert!(e.contains("月度上限"), "{e}");
    assert_eq!(fake.calls().iter().filter(|c| !c.contains("--quote-only")).count(), 1);
}

/// 预占撞上别的进程（`denied`）：没发请求，重报价再来一次；还是 `denied` 就照实退回
#[test]
fn denied_is_quoted_again_once() {
    let denied = json!({"error": {"kind": "denied", "message": "余量不足", "hint": "", "retry": false}});
    let fake = Fake::new("bill-denied").quote(0.1, false).reply(denied.clone(), 1).reply(done("转好了"), 0);
    let Some(caller) = fake.caller(BOTH, None) else { return };
    assert_eq!(cloud(&caller, json!({"file": "ATT-1"}), None).unwrap().text, "转好了");
    assert_eq!(fake.calls().len(), 4);
    let fake = Fake::new("bill-denied-twice").quote(0.1, false).reply(denied, 1);
    let caller = fake.caller(BOTH, None).unwrap();
    let e = caller.call(MATHPIX, &json!({"file": "PDF-1", "pages": [1]}), false, &never, None).unwrap_err();
    assert!(e.contains("余量不足"), "{e}");
    assert_eq!(fake.calls().len(), 4, "只重来一次");
}

/// 转到一半发现比报价贵（`denied` 带着已花的钱）：不自动接着花，照实说花了多少
#[test]
fn an_overrun_is_not_retried() {
    let over = json!({"error": {"kind": "denied", "message": "实际用量比报价多，剩下的没有发，请重新报价", "hint": "", "retry": false,
        "usage": {"service": "bailian", "unit": "second", "units": 60.0, "usd": 0.4, "estimated": false}}});
    let fake = Fake::new("bill-overrun").quote(1.0, false).reply(over, 1).reply(done("不该看到"), 0);
    let Some(caller) = fake.caller(BOTH, None) else { return };
    let e = cloud(&caller, json!({"file": "ATT-1"}), None).unwrap_err();
    assert!(e.contains("比报价多") && e.contains("$0.400"), "{e}");
    assert_eq!(fake.calls().len(), 2);
}

/// 花钱卡放得太久、占着的额度过期：重新报价、重占再调，答应过的价不重问
#[test]
fn a_hold_that_expired_behind_the_card_is_taken_again() {
    let fake = Fake::new("bill-expired").quote(3.5, true).reply(done("转好了"), 0);
    let Some(caller) = fake.caller(BOTH, Some(30.0)) else { return };
    let held = fake.dir.join("agent/usage-held.jsonl");
    let asked = RefCell::new(0);
    let ask = |_: &AskCard| {
        *asked.borrow_mut() += 1;
        std::fs::write(&held, "").unwrap();
        true
    };
    assert_eq!(cloud(&caller, json!({"file": "ATT-1"}), Some(&ask)).unwrap().text, "转好了");
    assert_eq!(asked.into_inner(), 1);
    assert_eq!(fake.calls().iter().filter(|c| c.contains("--quote-only")).count(), 2);
}

/// 说不清付没付的（`result_unknown`）：不自动重试，编号和引擎的话原样给模型
#[test]
fn an_unknown_result_is_never_retried() {
    let unknown = json!({"error": {"kind": "result_unknown", "message": "第 2 段没收到结果，编号 0123456789abcdef。", "hint": "问过用户再加 redo_unknown。", "retry": false}});
    let fake = Fake::new("bill-unknown").quote(0.1, false).reply(unknown, 1);
    let Some(caller) = fake.caller(BOTH, None) else { return };
    let e = cloud(&caller, json!({"file": "ATT-1"}), Some(&|_| true)).unwrap_err();
    assert!(e.contains("0123456789abcdef") && e.contains("redo_unknown"), "{e}");
    assert_eq!(fake.calls().len(), 2);
}

/// 没转完：`next` 原样给模型，并进原参数再调就原样交给引擎；每次各自报价
#[test]
fn partial_transcripts_continue_with_next() {
    let next = json!({"after": "eeabb546d604-1.12", "fresh": false});
    let partial = json!({"text": "转到 10:00", "data": {"status": "partial"}, "usage": null, "next": next});
    let fake = Fake::new("bill-partial").quote(0.1, false).reply(partial, 0).reply(done("转好了"), 0);
    let Some(caller) = fake.caller(BOTH, Some(1.0)) else { return };
    let mut input = json!({"file": "ATT-1", "speakers": true, "fresh": true});
    let said = cloud(&caller, input.clone(), None).unwrap();
    assert!(said.text.contains("没转完") && said.text.contains(&next.to_string()), "{}", said.text);
    for (k, v) in next.as_object().unwrap() { input[k] = v.clone(); }
    cloud(&caller, input, None).unwrap();
    let sent = fake.json("r2.args");
    assert_eq!((&sent["after"], &sent["fresh"], &sent["speakers"]), (&next["after"], &json!(false), &json!(true)));
    assert_eq!(fake.calls().iter().filter(|c| c.contains("--quote-only")).count(), 2);
}

/// 叫停：正在调的停下，占着的额度放回；弹卡期间叫停的不调
#[test]
fn cancelling_stops_the_call_and_frees_the_hold() {
    let fake = Fake::new("bill-cancel").quote(0.1, false).reply(done("不该看到"), 0).hang();
    let Some(caller) = fake.caller(BOTH, Some(1.0)) else { return };
    let started = fake.dir.join("started");
    let begun = std::time::Instant::now();
    let e = caller.call(CLOUD_TRANSCRIBE, &json!({"file": "ATT-1"}), false, &|| started.exists(), None).unwrap_err();
    assert!(e.contains("取消"), "{e}");
    assert!(begun.elapsed() < std::time::Duration::from_secs(20));
    assert_eq!(crate::agent::usage::Ledger::new(&fake.dir).in_flight(), 0.0);

    let fake = Fake::new("bill-cancel-card").quote(4.0, true).reply(done("不该看到"), 0);
    let caller = fake.caller(BOTH, None).unwrap();
    let stop = AtomicBool::new(false);
    let e = caller.call(CLOUD_TRANSCRIBE, &json!({"file": "ATT-1"}), false, &|| stop.load(Ordering::SeqCst), Some(&|_| { stop.store(true, Ordering::SeqCst); true })).unwrap_err();
    assert!(e.contains("已叫停"), "{e}");
    assert_eq!(fake.calls().len(), 1);
}

/// 只交这次用得到的那家的密钥；没填的说清去哪填，一次都不调。本机的工具一把都不交
#[test]
fn only_the_needed_key_is_handed_over() {
    let keys = |fake: &Fake, name: &str| fake.json(name)["keys"].as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()).unwrap_or_default();
    for (input, want) in [
        (json!({"file": "ATT-1"}), vec!["bailian"]),
        (json!({"file": "ATT-1", "language": "en"}), vec!["openai"]),
        (json!({"file": "ATT-1", "language": "en", "speakers": true}), vec!["bailian"]),
        (json!({"file": "ATT-1", "service": "openai"}), vec!["openai"]),
    ] {
        let fake = Fake::new("bill-keys").quote(0.1, false).reply(done("转好了"), 0);
        let Some(caller) = fake.caller(BOTH, None) else { return };
        cloud(&caller, input.clone(), None).unwrap();
        assert_eq!(keys(&fake, "q1.context"), want, "{input}");
        assert_eq!(keys(&fake, "r1.context"), want, "{input}");
        assert_eq!(fake.json("r1.context")["audio"]["bailian_region"].as_str(), (want == ["bailian"]).then_some("beijing"));
        caller.call("audio_transcribe", &json!({"file": "ATT-1"}), false, &never, None).unwrap();
        assert!(keys(&fake, "r2.context").is_empty());
    }
    let fake = Fake::new("bill-no-key").quote(0.1, false).reply(done("转好了"), 0);
    let caller = fake.caller(&[(ApiKey::Openai, "oai-test")], None).unwrap();
    let e = cloud(&caller, json!({"file": "ATT-1"}), None).unwrap_err();
    assert!(e.contains("没填 阿里云百炼 的密钥（设置 › API 接口）") && e.contains("audio_transcribe"), "{e}");
    let e = caller.call(MATHPIX, &json!({"file": "PDF-1", "pages": [1]}), false, &never, None).unwrap_err();
    assert!(e.contains("Mathpix 的密钥"), "{e}");
    assert!(fake.calls().is_empty());
}

/// Pith 选哪家的密钥（`payee`）和真的引擎选家的规矩一样：一把都不给，看引擎说缺哪家的
#[test]
fn payee_matches_the_engines_routing() {
    let Some(catalog) = installed_for_tests(true, Some("off".into())) else { return };
    let dir = temp_dir("bill-routing");
    let audio = dir.canonicalize().unwrap().join("a.wav");
    std::fs::write(&audio, "x").unwrap();
    let context = Context { app: Some("Pith Dev".into()), caller: Some("pith".into()), read: vec![audio.clone()], ledger: Some("off".into()), ..Default::default() };
    for service in [None, Some("bailian"), Some("openai")] {
        for language in [None, Some("zh"), Some("en"), Some("auto")] {
            for speakers in [None, Some(false), Some(true)] {
                let mut input = json!({"file": audio});
                if let Some(v) = service { input["service"] = json!(v); }
                if let Some(v) = language { input["language"] = json!(v); }
                if let Some(v) = speakers { input["speakers"] = json!(v); }
                let Quoted::Failed(e) = catalog.engine.as_ref().unwrap().quote(CLOUD_TRANSCRIBE, &input, &context, &Options::default()).unwrap() else { panic!("没给密钥也报了价：{input}") };
                match payee(CLOUD_TRANSCRIBE, &input) {
                    Some(ApiKey::Aliyun) => assert!(e.kind == "auth" && e.message.contains("bailian"), "{input} {e:?}"),
                    Some(ApiKey::Openai) => assert!(e.kind == "auth" && e.message.contains("openai"), "{input} {e:?}"),
                    _ => assert_eq!(e.kind, "bad_args", "{input} {e:?}"),
                }
            }
        }
    }
}

/// 一段合成的中文录音（`say`）；这台机器没有中文声音就跳过
pub(crate) fn voice_for_tests(dir: &Path) -> Option<PathBuf> {
    let to = dir.join("合成录音.aiff");
    let ok = std::process::Command::new("/usr/bin/say").args(["-v", "Tingting", "-o"]).arg(&to).arg("今天我们讨论分工和市场的关系。分工受到市场范围的限制。").output().is_ok_and(|o| o.status.success());
    if !ok || std::fs::metadata(&to).map_or(0, |m| m.len()) < 10_000 {
        eprintln!("跳过：没有 Tingting 的声音");
        return None;
    }
    Some(to)
}

/// 真的 `engine`，读写都在一个临时项目里
fn project_kit(name: &str) -> Option<(TempDir, Arc<Files>, Caller<'static>, PathBuf)> {
    let dir = temp_dir(name);
    let data = dir.canonicalize().unwrap().join("data");
    let root = dir.canonicalize().unwrap().join("项目");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&root).unwrap();
    let ledger = Some(data.to_string_lossy().into_owned());
    let catalog = installed_for_tests(false, ledger.clone())?;
    let files = Arc::new(Files::new(vec![(root, true)]));
    let scope = files.clone();
    let caller = Caller {
        catalog: Arc::new(catalog),
        resolve: Box::new(move |id: &str| scope.resolve(id)),
        key: Box::new(|_| panic!("本机的工具不该要密钥")),
        meter: None,
        images: data.join("images"),
        ledger,
    };
    Some((dir, files, caller, data))
}

const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 800 200"><rect width="800" height="200" fill="#ffffff"/><text x="40" y="120" font-size="64" font-family="PingFang SC" fill="#000000">分工受市场范围的限制</text></svg>"##;

/// 图片工具走一遍：画 SVG、识别、找字、看局部、整理。整理同后缀的单个文件也不换掉原图，存成「 (2)」，能撤销
#[test]
fn image_tools_keep_the_original_and_can_be_undone() {
    let Some((_dir, files, caller, data)) = project_kit("media-image") else { return };
    let ask = |_: &AskCard| -> bool { panic!("出独立新文件的不弹卡") };
    let call = |name: &str, input: Value| caller.call(name, &input, true, &never, Some(&ask)).unwrap();
    std::fs::write(files.root.join("图.svg"), SVG).unwrap();
    let said = call("image_render_svg", json!({"file": "图.svg"}));
    assert!(said.source.is_none() && said.outputs.len() == 1);
    crate::project::write::place(&files, &said.outputs, None, None, &|_| Ok(())).unwrap();
    let png = files.root.join("图.png");
    let before = std::fs::read(&png).unwrap();

    let ocr = call("image_ocr", json!({"file": "图.png"}));
    assert!(ocr.text.contains("市场范围"), "{}", ocr.text);
    assert!(call("image_find", json!({"file": "图.png", "query": "市场"})).text.contains("市场"));
    let crop = call("image_crop", json!({"file": "图.png", "box": {"x": 0, "y": 0, "w": 400, "h": 200}}));
    assert!(crop.outputs.is_empty() && crop.images.len() == 1 && crop.images[0].media_type == "image/png");
    assert!(caller.call("image_crop", &json!({"file": "图.png"}), false, &never, None).unwrap_err().contains("看不了图"));

    // 子代理没有
    assert!(caller.call("image_prep", &json!({"file": "图.png"}), true, &never, None).unwrap_err().contains("子代理没有"));
    let rec = undo::git_for_tests().then(|| undo::Recorder::new(&data, "media", vec![files.root.clone()]));
    let said = call("image_prep", json!({"file": "图.png", "max_edge": 200}));
    assert!(said.source.is_none(), "没标 revises 的没有「原文件」");
    let before_change = |replaced: &[PathBuf]| {
        assert!(replaced.is_empty(), "一份都不换：{replaced:?}");
        if let Some(r) = &rec { r.ensure(); }
        Ok(())
    };
    let (text, _) = crate::project::write::place(&files, &said.outputs, said.source.as_deref(), None, &before_change).unwrap();
    assert!(!text.contains("换掉了原文件"), "{text}");
    // 写了 save_as、写的就是原图：也不盖
    let (_, saved) = crate::project::write::place(&files, &said.outputs, None, Some("图.png"), &before_change).unwrap();
    assert_ne!(saved, ["图.png"]);
    assert_eq!(std::fs::read(&png).unwrap(), before);
    assert!(files.root.join("图 (2).png").is_file(), "{text}");
    if let Some(rec) = rec {
        assert!(matches!(undo::undo(&data, None, &rec.finish().unwrap(), false).unwrap(), undo::Undone::Done(_)));
        assert!(!files.root.join("图 (2).png").exists());
        assert_eq!(std::fs::read(&png).unwrap(), before);
    }
}

/// 录音走一遍：本机转写、再读、再找、裁一段。`.vtt` 不进文字也不存；裁出来的另存，原件不动
#[test]
fn a_recording_is_transcribed_read_and_trimmed() {
    let Some((dir, files, caller, _)) = project_kit("media-audio") else { return };
    let Some(voice) = voice_for_tests(&files.root) else { return };
    let name = voice.file_name().unwrap().to_str().unwrap();
    let before = std::fs::read(&voice).unwrap();
    let call = |tool: &str, input: Value| caller.call(tool, &input, false, &never, Some(&|_| panic!("不弹卡"))).unwrap();
    let said = call("audio_transcribe", json!({"file": name}));
    assert!(said.text.contains("市场") && !said.text.to_lowercase().contains("vtt"), "{}", said.text);
    assert!(said.outputs.is_empty() && said.data["status"] == "done" && said.data.get("attachment").is_none(), "{}", said.data);
    assert!(call("audio_read", json!({"file": name})).text.contains("市场"));
    assert!(call("audio_find", json!({"file": name, "query": "市场"})).text.contains("市场"));
    let said = call("audio_prep", json!({"file": name, "start": "0", "end": "2"}));
    assert!(said.source.is_none());
    let (text, saved) = crate::project::write::place(&files, &said.outputs, None, None, &|_| Ok(())).unwrap();
    assert!(saved.len() == 1 && saved[0].ends_with(".wav"), "{text}");
    assert_eq!(std::fs::read(&voice).unwrap(), before);
    let left = std::process::Command::new("/usr/bin/find").arg(&*dir).args(["-name", "*.vtt"]).output().unwrap().stdout;
    assert!(left.is_empty(), "{}", String::from_utf8_lossy(&left));
}

/// 两路同时识别：排队归引擎（整台机器跨进程一把锁），Pith 不再自己排，两路都成
#[test]
fn local_ocr_queues_inside_the_engine() {
    let Some((_dir, files, caller, _)) = project_kit("media-ocr-queue") else { return };
    std::fs::write(files.root.join("图.svg"), SVG).unwrap();
    let said = caller.call("image_render_svg", &json!({"file": "图.svg"}), false, &never, Some(&|_| true)).unwrap();
    crate::project::write::place(&files, &said.outputs, None, None, &|_| Ok(())).unwrap();
    std::thread::scope(|s| {
        let all: Vec<_> = (0..3).map(|_| s.spawn(|| caller.call("image_ocr", &json!({"file": "图.png"}), false, &never, None).unwrap().text)).collect();
        for t in all {
            assert!(t.join().unwrap().contains("市场范围"));
        }
    });
}

/// 大的附件不读进内存：从引擎的临时文件夹挪出来，写进项目，用完删掉
#[test]
fn big_outputs_go_through_a_file() {
    let dir = temp_dir("media-big");
    let made = dir.join("长录音.wav");
    std::fs::File::create(&made).unwrap().set_len(40 << 20).unwrap();
    let content = Content::take(&made).unwrap();
    let Content::File(moved) = &content else { panic!("该走文件") };
    let held = format!("{moved:?}");
    assert!(!made.exists());
    let root = dir.canonicalize().unwrap().join("项目");
    std::fs::create_dir(&root).unwrap();
    let files = Files::new(vec![(root.clone(), true)]);
    let out = [Output { filename: "长录音.wav".into(), mime_type: "audio/wav".into(), content }];
    crate::project::write::place(&files, &out, None, None, &|_| Ok(())).unwrap();
    assert_eq!(std::fs::metadata(root.join("长录音.wav")).unwrap().len(), 40 << 20);
    drop(out);
    let path = held.split('"').nth(1).unwrap();
    assert!(!Path::new(path).exists(), "{path}");
}

/// 工具箱：三件出独立新文件的只在项目里、只给主模型；看局部只给看得了图的；云端转写普通对话也有
#[test]
fn media_tools_are_offered_where_they_belong() {
    use crate::harness::tools::Toolbox;
    let Some(catalog) = installed_for_tests(true, Some("off".into())) else { return };
    let catalog = Arc::new(catalog);
    let names = |t: Toolbox, vision: bool| t.with_all_loaded().specs_for(vision).into_iter().map(|s| s.name).collect::<Vec<_>>();
    let (chat, project) = (Toolbox::for_chat_with(catalog.clone(), false), Toolbox::for_chat_with(catalog, true));
    let (chat_names, project_names) = (names(chat.clone(), true), names(project.clone(), true));
    let delegate = names(project.for_delegate(), true);
    for tool in STANDALONE {
        assert!(!chat_names.iter().any(|n| n == tool), "{tool}");
        assert!(project_names.iter().any(|n| n == tool), "{tool}");
        assert!(!delegate.iter().any(|n| n == tool), "{tool}");
    }
    assert!(delegate.iter().any(|n| n == "word_edit"), "别的写工具照旧");
    for tool in [CLOUD_TRANSCRIBE, "audio_transcribe", "image_ocr", "image_crop"] {
        assert!(chat_names.iter().any(|n| n == tool), "{tool}");
    }
    assert!(!names(chat, false).iter().any(|n| n == "image_crop"));
}
