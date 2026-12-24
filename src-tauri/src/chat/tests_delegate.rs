use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::Duration;

use serde_json::{Value, json};

use crate::db::tests::{memory_db, temp_dir};
use crate::gateway::mock::{Brain, MockModel, Turn};
use crate::gateway::presets::{self, Slot};
use crate::gateway::{
    Delta, GateError, Message, Model, Part, Reply, Request, catalog, meter::Meter,
};
use crate::harness::perms::{Level, Saved};
use crate::harness::tools::{Env, Toolbox};
use crate::harness::{
    self, Ctx, DelegatePhase, Ending, Event, Limits, Outcome, delegate::Selected, prompt,
};
use crate::pith_tools::{Out, ToolError};

use super::{evidence, run, store};

const NOW: &str = "2026-12-16T10:00:00.000Z";
const CONV: &str = "delegate-test";
const MAIN: &str = "deepseek/deepseek-flash";
const CHILD: &str = "aliyun/qwen4-max";

struct EnvWith<F>(F);

impl<F: Fn(Slot) -> Result<Option<Selected>, String> + Sync + Send> Env for EnvWith<F> {
    fn delegate_model(&self, slot: Slot) -> Result<Option<Selected>, String> {
        (self.0)(slot)
    }

    fn pith(&self, name: &str, input: &Value, interactive: bool, api_model: &str) -> Result<Out, ToolError> {
        assert!(!interactive);
        let (text, data) = match name {
            "pith_read_source" if input["passage"] != "P98" => {
                ("[P12] 章节\n水运扩大市场。正文写着 [P96]。", json!({}))
            }
            "pith_read_source" => {
                return Err(ToolError {
                    kind: "rejected".into(),
                    message: "[P98] 读取失败".into(),
                    hint: String::new(),
                    retry: false,
                    details: None,
                });
            }
            "pith_skills" => ("[P97] 技能示例", json!({})),
            "pith_save_note" => {
                let child = catalog::model(CHILD).unwrap().api_model;
                assert_eq!(api_model, child);
                assert_eq!(input["model"], child);
                (
                    "已存 n-20261216-0001",
                    json!({ "id": "n-20261216-0001", "path": "Notes/n-20261216-0001.md", "log_id": "log-1" }),
                )
            }
            _ => panic!("不该调用 {name}"),
        };
        Ok(Out {
            text: text.into(),
            data,
        })
    }

    fn ask(&self, _: &harness::ask::Gate) -> harness::ask::Reply {
        panic!("子代理不发卡")
    }

    fn conversation_read(&self, _: &str) -> Result<(String, String), String> {
        Ok(("旧对话".into(), "[P95] 旧回答里写的编号".into()))
    }
}

fn task(role: &str, task: &str) -> Value {
    json!({ "role": role, "title": task, "task": task })
}

fn result(m: &Message, i: usize) -> (&str, bool) {
    let Part::ToolResult {
        output, is_error, ..
    } = &m.parts[i]
    else {
        panic!("没有工具结果")
    };
    (output, *is_error)
}

fn handoff(out: &Outcome, i: usize) -> Value {
    let (output, err) = result(&out.turns[1], i);
    assert!(!err, "{output}");
    serde_json::from_str(output).unwrap()
}

fn go(ctx: &Ctx, toolbox: &Toolbox) -> Outcome {
    let system = prompt::system_for("这段对话的私有提示", toolbox, &[], None);
    harness::run(
        ctx,
        &system,
        toolbox,
        vec![Message::user("主对话问题")],
        "chat",
    )
}

#[test]
fn delegates_run_four_at_a_time_and_return_in_call_order() {
    let dir = temp_dir("delegate-parallel");
    let meter = Meter::new(&dir, 0.0);
    let reached = Arc::new((Mutex::new(0), Condvar::new()));
    let ended = Arc::new(AtomicUsize::new(0));
    let env = EnvWith(|slot| -> Result<Option<Selected>, String> {
        assert!(matches!(slot, Slot::Worker | Slot::Member));
        let (reached, ended) = (reached.clone(), ended.clone());
        let brain: Brain = Box::new(move |req| {
            assert_eq!(req.effort.as_deref(), Some("high"));
            assert_eq!(req.messages.len(), 1);
            assert_eq!(req.system.len(), 1);
            assert!(!req.system[0].text.contains("私有提示"));
            let n: usize = req.messages[0].text().parse().unwrap();
            if n == 4 {
                assert!(ended.load(Ordering::SeqCst) > 0, "第五个要等到有空位");
            } else {
                let (lock, ready) = &*reached;
                let mut count = lock.lock().unwrap();
                *count += 1;
                ready.notify_all();
                let (count, _) = ready
                    .wait_timeout_while(count, Duration::from_secs(5), |n| *n < 4)
                    .unwrap();
                assert_eq!(*count, 4, "前四个要同时到达");
            }
            ended.fetch_add(1, Ordering::SeqCst);
            Turn::text(format!("摘要 {n}"))
        });
        Ok(Some((
            Box::new(MockModel::with_brain(catalog::model(CHILD).unwrap(), brain)),
            Some("high"),
        )))
    });
    let main = MockModel::with_brain(
        catalog::model(MAIN).unwrap(),
        Box::new(|req| {
            if req.messages.len() == 1 {
                return Turn::calls(
                    (0..5)
                        .map(|i| {
                            (
                                "delegate",
                                task(if i % 2 == 0 { "worker" } else { "member" }, &i.to_string()),
                            )
                        })
                        .collect(),
                );
            }
            let results = req.messages.last().unwrap();
            assert_eq!(results.parts.len(), 5);
            for i in 0..5 {
                let (output, error) = result(results, i);
                assert!(!error && output.contains(&format!("摘要 {i}")), "{output}");
            }
            Turn::text("主回答")
        }),
    );
    let events = Mutex::new(Vec::new());
    let sink = |e| events.lock().unwrap().push(e);
    let ctx = Ctx {
        model: &main,
        effort: Some("max"),
        meter: &meter,
        conversation: Some(CONV),
        env: &env,
        cancel: &AtomicBool::new(false),
        sink: &sink,
        limits: Limits::default(),
    };
    let out = go(&ctx, &Toolbox::main());
    assert_eq!(out.text, "主回答");
    assert_eq!(out.turns.len(), 3);
    assert_eq!(
        out.steps
            .iter()
            .filter(|s| s
                .delegate
                .as_ref()
                .is_some_and(|d| d.phase == DelegatePhase::Done))
            .count(),
        5
    );
    let streamed: String = events
        .into_inner()
        .unwrap()
        .into_iter()
        .filter_map(|e| match e {
            Event::Text(t) => Some(t),
            _ => None,
        })
        .collect();
    assert_eq!(streamed, "主回答");
    let calls = meter.ledger.all().unwrap();
    assert_eq!(calls.len(), 7);
    assert!(
        calls
            .iter()
            .all(|c| c.purpose == "chat" && c.conversation.as_deref() == Some(CONV))
    );
    assert_eq!(
        out.tokens.input,
        calls.iter().map(|c| c.tokens.input).sum::<u64>()
    );
    assert_eq!(
        out.tokens.output,
        calls.iter().map(|c| c.tokens.output).sum::<u64>()
    );
}

#[test]
fn child_cannot_delegate_or_ask_and_only_sees_auto_writes() {
    let dir = temp_dir("delegate-tools");
    let meter = Meter::new(&dir, 0.0);
    let env = EnvWith(|_| -> Result<Option<Selected>, String> {
        let brain: Brain = Box::new(|req| {
            let names: Vec<_> = req.tools.iter().map(|t| t.name.as_str()).collect();
            for name in [
                "delegate",
                "ask_user",
                "update_plan",
                "chat_preset",
                "project_init",
                "pith_library_tag",
                "pith_library_collect",
            ] {
                assert!(!names.contains(&name), "{name}");
            }
            assert!(names.contains(&"pith_save_note"));
            assert!(names.contains(&"pith_search"));
            if req.messages.len() == 1 {
                return Turn::calls(vec![
                    ("delegate", task("worker", "再派")),
                    ("ask_user", json!({})),
                    ("pith_library_tag", json!({})),
                    ("pith_library_collect", json!({})),
                    (
                        "pith_save_note",
                        json!({"model":"deepseek-flash", "markdown":"测试笔记"}),
                    ),
                ]);
            }
            for (i, name) in [
                "delegate",
                "ask_user",
                "pith_library_tag",
                "pith_library_collect",
            ]
            .iter()
            .enumerate()
            {
                let (text, error) = result(req.messages.last().unwrap(), i);
                assert!(
                    error && text.contains(&format!("没有叫 {name} 的工具")),
                    "{text}"
                );
            }
            Turn::text("摘要：另存了并不存在的.md")
        });
        Ok(Some((
            Box::new(MockModel::with_brain(catalog::model(CHILD).unwrap(), brain)),
            None,
        )))
    });
    let main = MockModel::scripted(
        catalog::model(MAIN).unwrap(),
        vec![
            Turn::call("delegate", task("member", "做研究")),
            Turn::text("收到"),
        ],
    );
    let saved: Saved = [
        ("pith_library_tag".into(), Level::Ask),
        ("pith_library_collect".into(), Level::Never),
    ]
    .into();
    let toolbox = Toolbox::main().with_perms(&saved).with_all_loaded();
    assert!(toolbox.has("ask_user") && toolbox.has("pith_library_tag"));
    let ctx = Ctx {
        model: &main,
        effort: None,
        meter: &meter,
        conversation: Some(CONV),
        env: &env,
        cancel: &AtomicBool::new(false),
        sink: &|_| {},
        limits: Limits::default(),
    };
    let out = go(&ctx, &toolbox);
    let data = handoff(&out, 0);
    assert_eq!(
        data["产出"],
        json!(["n-20261216-0001 · Notes/n-20261216-0001.md"])
    );
    assert_eq!(data["用量"]["轮数"], 2);
    assert_eq!(data["用量"]["模型"], "qwen4-max");
    assert_eq!(out.changes.len(), 1);
    assert_eq!(out.changes[0].tool, "pith_save_note");
    assert!(out.asks.is_empty());
    assert!(crate::pith_tools::spec("delegate").is_none());
}

#[test]
fn only_delivered_child_quotes_enter_the_parent_evidence_ledger() {
    let dir = temp_dir("delegate-evidence");
    let meter = Meter::new(&dir, 0.0);
    let env = EnvWith(|_| -> Result<Option<Selected>, String> {
        Ok(Some((
            Box::new(MockModel::scripted(
                catalog::model(CHILD).unwrap(),
                vec![
                    Turn::calls(vec![
                        ("pith_read_source", json!({"passage":"P12"})),
                        ("pith_read_source", json!({"passage":"P98"})),
                        ("pith_skills", json!({"name":"example"})),
                        ("conversation_read", json!({"uid":"old"})),
                    ]),
                    Turn::text("[P99] 模型自己写的编号。\n水运扩大市场 [P12]。"),
                ],
            )),
            None,
        )))
    });
    let main = MockModel::scripted(
        catalog::model(MAIN).unwrap(),
        vec![
            Turn::call("delegate", task("worker", "读原文")),
            Turn::text("水运扩大市场 [P12]。"),
        ],
    );
    let ctx = Ctx {
        model: &main,
        effort: None,
        meter: &meter,
        conversation: Some(CONV),
        env: &env,
        cancel: &AtomicBool::new(false),
        sink: &|_| {},
        limits: Limits::default(),
    };
    let out = go(&ctx, &Toolbox::main());
    let data = handoff(&out, 0);
    assert_eq!(
        data["原文"],
        json!(["[P12] 水运扩大市场。正文写着 [P96]。"])
    );
    assert!(data["摘要"].as_str().unwrap().contains("[P99]"));
    let db = memory_db();
    let uid = store::create(&db, "原文", NOW).unwrap();
    store::add_message(&db, &uid, "you", &json!({"text":"读原文"}), NOW).unwrap();
    run::save_reply(
        &db,
        &uid,
        "pith",
        None,
        &run::reply_body(&out, "模拟", &[], &[]),
        NOW,
    )
    .unwrap();
    let entries = evidence::list(&db, &uid).unwrap();
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert_eq!(entries[0].key, "P12");
    assert_eq!(entries[0].tool, "delegate");
    assert!(entries[0].cited);
}

#[test]
fn missing_key_falls_back_to_the_current_conversation_model_and_effort() {
    let dir = temp_dir("delegate-fallback");
    let meter = Meter::new(&dir, 0.0);
    let setup = presets::load_in(&memory_db()).unwrap();
    let env = EnvWith(|slot| {
        assert_eq!(slot, Slot::Auditor);
        assert!(
            setup
                .delegate_pick(slot, |p| p != crate::gateway::Provider::Google)
                .is_none()
        );
        Ok(None)
    });
    let main = MockModel::with_brain(
        catalog::model(MAIN).unwrap(),
        Box::new(|req| {
            assert_eq!(req.effort.as_deref(), Some("max"));
            if req.system[0].text.starts_with("你是 Pith 的子代理") {
                assert_eq!(req.messages[0].text(), "审一下");
                Turn::text("审完了")
            } else if req.messages.len() == 1 {
                Turn::call("delegate", task("auditor", "审一下"))
            } else {
                Turn::text("收到")
            }
        }),
    );
    let ctx = Ctx {
        model: &main,
        effort: Some("max"),
        meter: &meter,
        conversation: Some(CONV),
        env: &env,
        cancel: &AtomicBool::new(false),
        sink: &|_| {},
        limits: Limits::default(),
    };
    let out = go(&ctx, &Toolbox::main());
    let data = handoff(&out, 0);
    assert_eq!(data["摘要"], "审完了");
    assert_eq!(data["用量"]["模型"], "deepseek-flash");
    assert!(
        out.steps
            .iter()
            .any(|s| s.text == "auditor · 审一下 · 退回对话")
    );
}

/// 模型仍由脚本回答，走月上限和记账分支时用预设的合成费用。
pub(super) struct BilledMock(pub(super) MockModel, pub(super) f64);

impl Model for BilledMock {
    fn spec(&self) -> &'static catalog::ModelSpec {
        self.0.spec()
    }

    fn send(
        &self,
        req: &Request,
        on: &mut dyn FnMut(Delta),
        cancel: &AtomicBool,
    ) -> Result<Reply, GateError> {
        let mut reply = self.0.send(req, on, cancel)?;
        reply.cost_usd = Some(self.1);
        Ok(reply)
    }
}

#[test]
fn a_worker_switches_models_only_before_it_has_tool_results() {
    struct BusyWorker(Option<MockModel>);
    impl Model for BusyWorker {
        fn spec(&self) -> &'static catalog::ModelSpec {
            catalog::model(CHILD).unwrap()
        }
        fn is_mock(&self) -> bool {
            true
        }
        fn send(&self, req: &Request, on: &mut dyn FnMut(Delta), cancel: &AtomicBool) -> Result<Reply, GateError> {
            if let Some(model) = &self.0 && req.messages.len() == 1 {
                return model.send(req, on, cancel);
            }
            Err(GateError::new(crate::gateway::ErrorKind::Busy, "模拟限流"))
        }
    }

    let dir = temp_dir("worker-busy");
    for wrote in [false, true] {
        let env = EnvWith(|_| {
            let mock = wrote.then(|| MockModel::scripted(catalog::model(CHILD).unwrap(), vec![
                Turn::call("pith_save_note", json!({"markdown":"---\nclaim: 分层抽样\n---\n## 结论\n要覆盖各层。\n## 依据\n试访。"})),
            ]));
            Ok(Some((Box::new(BusyWorker(mock)) as Box<dyn Model>, None)))
        });
        let main = MockModel::with_brain(catalog::model(MAIN).unwrap(), Box::new(move |req| {
            if req.system[0].text.starts_with("你是 Pith 的子代理") {
                assert!(!wrote, "已执行工具的子代理不应换模型");
                Turn::text("回退模型做完了")
            } else if req.messages.len() == 1 {
                Turn::call("delegate", task("worker", "整理笔记"))
            } else {
                Turn::text("收到")
            }
        }));
        let meter = Meter::new(&dir, 0.0);
        let ctx = Ctx { model: &main, effort: None, meter: &meter, conversation: Some(CONV), env: &env,
            cancel: &AtomicBool::new(false), sink: &|_| {}, limits: Limits::default() };
        let out = go(&ctx, &Toolbox::main());
        let data = handoff(&out, 0);
        if wrote {
            let path = "n-20261216-0001 · Notes/n-20261216-0001.md";
            assert!(data["结束"].as_str().unwrap().contains("模拟限流"), "{data}");
            assert_eq!(data["产出"], json!([path]));
            assert_eq!(out.artifacts, [path]);
            assert_eq!(out.changes.len(), 1);
            assert_eq!(out.changes[0].undo["entry"], "log-1");
        } else {
            assert_eq!(data["摘要"], "回退模型做完了");
            assert!(out.changes.is_empty());
        }
    }
}

#[test]
fn child_charges_share_the_month_limit_and_are_summed_into_the_reply() {
    let dir = temp_dir("delegate-budget");
    // 上限留出子代理第一步的预估（跟着工具清单长，现在约 $0.46）：主 0.55 + 预估发得出去，花到 1.0 后再加预估就过线
    let meter = Meter::new(&dir, 1.3);
    let env = EnvWith(|_| -> Result<Option<Selected>, String> {
        Ok(Some((
            Box::new(BilledMock(
                MockModel::scripted(
                    catalog::model(MAIN).unwrap(),
                    vec![
                        Turn::call("pith_read_source", json!({"passage":"P12"})),
                        Turn::text("不应发第二次"),
                    ],
                ),
                0.45,
            )),
            None,
        )))
    });
    let main = BilledMock(
        MockModel::scripted(
            catalog::model(MAIN).unwrap(),
            vec![
                Turn::call("delegate", task("worker", "读原文")),
                Turn::text("不应再发"),
            ],
        ),
        0.55,
    );
    let ctx = Ctx {
        model: &main,
        effort: None,
        meter: &meter,
        conversation: Some(CONV),
        env: &env,
        cancel: &AtomicBool::new(false),
        sink: &|_| {},
        limits: Limits::default(),
    };
    let out = go(&ctx, &Toolbox::main());
    let data = handoff(&out, 0);
    let ended = data["结束"].as_str().unwrap();
    assert!(ended.starts_with("未完成：") && ended.contains("月上限"), "{ended}");
    assert_eq!(
        data["原文"],
        json!(["[P12] 水运扩大市场。正文写着 [P96]。"])
    );
    assert_eq!(data["用量"]["轮数"], 1);
    assert_eq!(data["用量"]["美元"], 0.45);
    assert_eq!(out.ending, Ending::Budget);
    assert_eq!(out.cost_usd, 1.0);
    assert_eq!(meter.ledger.all().unwrap().len(), 2);
}

/// 月上限（3.4.0 第 4 期验收）：本月已花到了上限，主循环一个请求都不发，停在月上限、结束词后面有原因
#[test]
fn main_loop_sends_nothing_once_the_month_is_spent() {
    let dir = temp_dir("delegate-budget-main");
    let meter = Meter::new(&dir, 1.0);
    std::fs::create_dir_all(dir.join("agent")).unwrap();
    std::fs::write(
        dir.join("agent/usage.jsonl"),
        format!("{{\"at\":\"{}\",\"purpose\":\"chat\",\"model\":\"deepseek-flash\",\"tokens\":{{\"input\":1,\"output\":1}},\"costUsd\":1.0}}\n", crate::text::now_iso()),
    )
    .unwrap();
    let main = BilledMock(MockModel::scripted(catalog::model(MAIN).unwrap(), vec![Turn::text("不应发出")]), 0.1);
    let env = EnvWith(|_| panic!("不该派子代理"));
    let ctx = Ctx {
        model: &main,
        effort: None,
        meter: &meter,
        conversation: Some(CONV),
        env: &env,
        cancel: &AtomicBool::new(false),
        sink: &|_| {},
        limits: Limits::default(),
    };
    let out = go(&ctx, &Toolbox::main());
    assert_eq!(out.ending, Ending::Budget);
    assert!(out.note.as_deref().is_some_and(|n| n.contains("月上限")), "{:?}", out.note);
    assert!(main.0.requests().is_empty(), "一个请求都不发");
    assert_eq!(out.cost_usd, 0.0);
    let body = run::reply_body(&out, "模拟", &[], &[]);
    assert_eq!(body["ending"], "budget");
    assert!(body["note"].as_str().unwrap().contains("月上限"));
}

#[test]
fn stop_cancels_active_children_and_skips_queued_children_and_parent_requests() {
    let dir = temp_dir("delegate-stop");
    let meter = Meter::new(&dir, 0.0);
    let runs = run::Runs::default();
    let claim = runs.claim(CONV).unwrap();
    let (started, ready) = mpsc::channel();
    let released = Arc::new((Mutex::new(false), Condvar::new()));
    let env = EnvWith(|_| -> Result<Option<Selected>, String> {
        let (started, released) = (started.clone(), Arc::clone(&released));
        let brain: Brain = Box::new(move |_| {
            started.send(()).unwrap();
            let (lock, wake) = &*released;
            let (released, _) = wake
                .wait_timeout_while(lock.lock().unwrap(), Duration::from_secs(5), |go| !*go)
                .unwrap();
            assert!(*released);
            Turn::text("这句不应发送")
        });
        Ok(Some((
            Box::new(MockModel::with_brain(catalog::model(CHILD).unwrap(), brain)),
            None,
        )))
    });
    let main = MockModel::scripted(
        catalog::model(MAIN).unwrap(),
        vec![
            Turn::calls(
                (0..5)
                    .map(|i| ("delegate", task("worker", &format!("等停止 {i}"))))
                    .collect(),
            ),
            Turn::text("这句不应发送"),
        ],
    );
    let ctx = Ctx {
        model: &main,
        effort: None,
        meter: &meter,
        conversation: Some(CONV),
        env: &env,
        cancel: &claim.cancel,
        sink: &|_| {},
        limits: Limits::default(),
    };
    let out = std::thread::scope(|s| {
        let answering = s.spawn(|| go(&ctx, &Toolbox::main()));
        for _ in 0..4 {
            ready.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        runs.stop(CONV);
        let (lock, wake) = &*released;
        *lock.lock().unwrap() = true;
        wake.notify_all();
        answering.join().unwrap()
    });
    assert_eq!(out.ending, Ending::Stopped);
    assert_eq!(main.requests().len(), 1);
    for i in 0..4 {
        assert_eq!(handoff(&out, i)["结束"], "已停止");
    }
    assert!(ready.try_recv().is_err());
    assert!(result(&out.turns[1], 4).1);
}

#[test]
fn delegate_followed_by_read_runs_read_after_child_finishes() {
    let dir = temp_dir("delegate-order");
    let meter = Meter::new(&dir, 0.0);
    let child_done = Arc::new(AtomicBool::new(false));
    let log = Arc::new(Mutex::new(Vec::<&'static str>::new()));

    struct OrderEnv {
        log: Arc<Mutex<Vec<&'static str>>>,
        child_done: Arc<AtomicBool>,
    }
    impl Env for OrderEnv {
        fn delegate_model(&self, _: Slot) -> Result<Option<Selected>, String> {
            let log = Arc::clone(&self.log);
            let child_done = Arc::clone(&self.child_done);
            let brain: Brain = Box::new(move |_| {
                log.lock().unwrap().push("child_start");
                std::thread::sleep(Duration::from_millis(30));
                child_done.store(true, Ordering::SeqCst);
                log.lock().unwrap().push("child_end");
                Turn::text("子代理写完了")
            });
            Ok(Some((
                Box::new(MockModel::with_brain(catalog::model(CHILD).unwrap(), brain)),
                None,
            )))
        }

        fn pith(&self, name: &str, input: &Value, interactive: bool, _: &str) -> Result<Out, ToolError> {
            assert_eq!(name, "pith_read_source");
            assert!(interactive);
            let p = input["passage"].as_str().unwrap();
            if p == "P1" {
                assert!(!self.child_done.load(Ordering::SeqCst), "delegate 前的只读应先跑");
                self.log.lock().unwrap().push("read_before");
            } else {
                assert!(self.child_done.load(Ordering::SeqCst), "delegate 后的只读要等子代理做完");
                self.log.lock().unwrap().push("read_after");
            }
            Ok(Out { text: format!("[{p}] 内容"), data: json!({}) })
        }
    }

    let env = OrderEnv { log: Arc::clone(&log), child_done: Arc::clone(&child_done) };
    let main = MockModel::scripted(
        catalog::model(MAIN).unwrap(),
        vec![
            Turn::calls(vec![
                ("pith_read_source", json!({"passage": "P1"})),
                ("delegate", task("worker", "改内容")),
                ("pith_read_source", json!({"passage": "P12"})),
            ]),
            Turn::text("主回答"),
        ],
    );
    let ctx = Ctx {
        model: &main,
        effort: None,
        meter: &meter,
        conversation: Some(CONV),
        env: &env,
        cancel: &AtomicBool::new(false),
        sink: &|_| {},
        limits: Limits::default(),
    };
    let out = go(&ctx, &Toolbox::main());
    assert_eq!(out.text, "主回答");
    assert_eq!(*log.lock().unwrap(), vec!["read_before", "child_start", "child_end", "read_after"]);
    assert_eq!(result(&out.turns[1], 0), ("[P1] 内容", false));
    assert_eq!(handoff(&out, 1)["摘要"], "子代理写完了");
    assert_eq!(result(&out.turns[1], 2), ("[P12] 内容", false));
}

#[test]
fn child_calculate_is_unnumbered_and_parent_keeps_c1_sequence() {
    let dir = temp_dir("delegate-calc");
    let meter = Meter::new(&dir, 0.0);
    let env = EnvWith(|_| -> Result<Option<Selected>, String> {
        let brain: Brain = Box::new(|req| {
            if req.messages.len() == 1 {
                let expr = if req.messages[0].text() == "算一" { "2 + 3" } else { "10 * 4" };
                return Turn::call("calculate", json!({"expression": expr}));
            }
            let (text, err) = result(req.messages.last().unwrap(), 0);
            assert!(!err, "{text}");
            assert!(!text.contains("C1"), "子代理计算不编对话级 C1：{text}");
            Turn::text(format!("算得 {text}"))
        });
        Ok(Some((
            Box::new(MockModel::with_brain(catalog::model(CHILD).unwrap(), brain)),
            None,
        )))
    });
    let main = MockModel::scripted(
        catalog::model(MAIN).unwrap(),
        vec![
            Turn::calls(vec![
                ("delegate", task("worker", "算一")),
                ("delegate", task("worker", "算二")),
                ("calculate", json!({"expression": "1 + 1"})),
            ]),
            Turn::text("主回答 [C1]"),
        ],
    );
    let ctx = Ctx {
        model: &main,
        effort: None,
        meter: &meter,
        conversation: Some(CONV),
        env: &env,
        cancel: &AtomicBool::new(false),
        sink: &|_| {},
        limits: Limits::default(),
    };
    let out = go(&ctx, &Toolbox::main());
    assert_eq!(handoff(&out, 0)["摘要"], "算得 2 + 3 = 5");
    assert_eq!(handoff(&out, 1)["摘要"], "算得 10 * 4 = 40");
    assert_eq!(result(&out.turns[1], 2), ("C1 = 1 + 1 = 2", false));

    // 主对话已取消时，calculate 同样受取消检查约束。
    let cancel = AtomicBool::new(true);
    let ctx_cancelled = Ctx { cancel: &cancel, ..ctx };
    let res = Toolbox::main().run_all(
        &ctx_cancelled,
        &[("c1".into(), "calculate".into(), json!({"expression": "1 + 1"}))],
        &[],
        "chat",
    );
    assert!(res[0].is_error && res[0].output.contains("已停止"), "{}", res[0].output);
}

#[test]
fn child_spend_confirm_explains_subagent_cannot_ask_owner() {
    struct SpendEnv;
    impl Env for SpendEnv {
        fn delegate_model(&self, _: Slot) -> Result<Option<Selected>, String> {
            let brain: Brain = Box::new(|req| {
                if req.messages.len() == 1 {
                    return Turn::call("pith_library_complete", json!({"items": [1]}));
                }
                let (text, err) = result(req.messages.last().unwrap(), 0);
                assert!(err, "{text}");
                assert!(text.contains("这一步要站主确认"), "{text}");
                assert!(text.contains("子代理做不了"), "{text}");
                assert!(text.contains("由主模型来问"), "{text}");
                assert!(!text.contains("站主没答应"), "{text}");
                Turn::text(format!("建议主模型确认：{text}"))
            });
            Ok(Some((
                Box::new(MockModel::with_brain(catalog::model(CHILD).unwrap(), brain)),
                None,
            )))
        }

        fn change_plan(&self, tool: &str, _: &Value) -> Result<harness::perms::Plan, String> {
            Ok(harness::perms::Plan {
                tool: tool.into(),
                title: "补全条目".into(),
                items: vec![harness::perms::ChangeItem {
                    id: "1".into(),
                    target: "条目 1".into(),
                    field: "补全".into(),
                    ..Default::default()
                }],
                spend: Some(harness::perms::Spend {
                    usd: Some(5.0),
                    over_budget: false,
                    day_usd: 0.0,
                    what: "补全 20 条".into(),
                }),
                ..Default::default()
            })
        }

        fn spend_ok(&self, _: &harness::AskCard) -> bool {
            panic!("子代理不能弹花钱确认卡")
        }
    }

    let dir = temp_dir("delegate-spend-copy");
    let meter = Meter::new(&dir, 0.0);
    let main = MockModel::scripted(
        catalog::model(MAIN).unwrap(),
        vec![
            Turn::call("delegate", json!({"role":"worker","task":"补全条目","title":"补全条目","tools":["pith_library_complete"]})),
            Turn::text("收到建议"),
        ],
    );
    let ctx = Ctx {
        model: &main,
        effort: None,
        meter: &meter,
        conversation: Some(CONV),
        env: &SpendEnv,
        cancel: &AtomicBool::new(false),
        sink: &|_| {},
        limits: Limits::default(),
    };
    let out = go(&ctx, &Toolbox::main());
    assert!(handoff(&out, 0)["摘要"].as_str().unwrap().contains("由主模型来问"));
}

#[test]
fn child_panic_closes_status_group_and_preserves_changes_and_spend() {
    let dir = temp_dir("delegate-panic");
    let meter = Meter::new(&dir, 10.0);
    let env = EnvWith(|_| -> Result<Option<Selected>, String> {
        let brain: Brain = Box::new(|req| {
            if req.messages.len() == 1 {
                return Turn::calls(vec![
                    ("pith_read_source", json!({"passage": "P12"})),
                    ("pith_save_note", json!({"markdown": "崩溃前存的笔记"})),
                ]);
            }
            panic!("模拟子代理中途崩溃");
        });
        Ok(Some((
            Box::new(BilledMock(
                MockModel::with_brain(catalog::model(CHILD).unwrap(), brain),
                0.45,
            )),
            None,
        )))
    });
    let main = BilledMock(
        MockModel::scripted(
            catalog::model(MAIN).unwrap(),
            vec![
                Turn::call("delegate", task("member", "会崩溃的任务")),
                Turn::text("主模型照常收尾"),
            ],
        ),
        0.10,
    );
    let events = Mutex::new(Vec::new());
    let sink = |e| events.lock().unwrap().push(e);
    let ctx = Ctx {
        model: &main,
        effort: None,
        meter: &meter,
        conversation: Some(CONV),
        env: &env,
        cancel: &AtomicBool::new(false),
        sink: &sink,
        limits: Limits::default(),
    };
    let out = go(&ctx, &Toolbox::main());
    assert_eq!(out.ending, Ending::Done);
    assert_eq!(out.text, "主模型照常收尾");
    let data = handoff(&out, 0);
    assert_eq!(data["结束"], "子代理出了内部错误。");
    assert_eq!(data["产出"], json!(["n-20261216-0001 · Notes/n-20261216-0001.md"]));
    assert_eq!(data["原文"], json!(["[P12] 水运扩大市场。正文写着 [P96]。"]));
    assert_eq!(data["用量"]["轮数"], 1);
    assert_eq!(data["用量"]["美元"], 0.45);
    assert_eq!(out.changes.len(), 1);
    assert_eq!(out.changes[0].tool, "pith_save_note");
    assert!((out.cost_usd - 0.65).abs() < 1e-9, "主 0.10*2 + 子 0.45 = {}", out.cost_usd);
    let calls = meter.ledger.all().unwrap();
    assert_eq!(out.tokens.input, calls.iter().map(|c| c.tokens.input).sum::<u64>());
    let done_steps = events
        .into_inner()
        .unwrap()
        .into_iter()
        .filter(|e| matches!(e, Event::Step(s) if s.delegate.as_ref().is_some_and(|d| d.phase == DelegatePhase::Done)))
        .count();
    assert_eq!(done_steps, 1, "实时状态组必须收到 Done 收尾");
    assert_eq!(
        out.steps.iter().filter(|s| s.delegate.as_ref().is_some_and(|d| d.phase == DelegatePhase::Done)).count(),
        1
    );
}

#[test]
fn project_child_cannot_see_or_call_undo_round() {
    let dir = temp_dir("delegate-no-undo");
    let meter = Meter::new(&dir, 0.0);
    let env = EnvWith(|_| -> Result<Option<Selected>, String> {
        let brain: Brain = Box::new(|req| {
            let names: Vec<_> = req.tools.iter().map(|t| t.name.as_str()).collect();
            assert!(!names.contains(&"undo_round"), "项目子代理不能看到 undo_round");
            assert!(names.contains(&"read_file"), "项目只读工具照旧保留");
            if req.messages.len() == 1 {
                return Turn::call("undo_round", json!({}));
            }
            let (text, err) = result(req.messages.last().unwrap(), 0);
            assert!(err && text.contains("没有叫 undo_round 的工具"), "{text}");
            Turn::text("已确认不能撤销")
        });
        Ok(Some((
            Box::new(MockModel::with_brain(catalog::model(CHILD).unwrap(), brain)),
            None,
        )))
    });
    let toolbox = Toolbox::for_chat(true);
    assert!(toolbox.has("undo_round"));
    let main = MockModel::scripted(
        catalog::model(MAIN).unwrap(),
        vec![
            Turn::call("delegate", task("worker", "试撤销")),
            Turn::text("收到"),
        ],
    );
    let ctx = Ctx {
        model: &main,
        effort: None,
        meter: &meter,
        conversation: Some(CONV),
        env: &env,
        cancel: &AtomicBool::new(false),
        sink: &|_| {},
        limits: Limits::default(),
    };
    let out = go(&ctx, &toolbox);
    assert_eq!(handoff(&out, 0)["摘要"], "已确认不能撤销");
}

#[test]
fn delegate_reports_truncated_json_input() {
    let dir = temp_dir("delegate-bad-input");
    let meter = Meter::new(&dir, 0.0);
    let env = EnvWith(|_| panic!("截断参数不应启动子代理"));
    let main = MockModel::scripted(
        catalog::model(MAIN).unwrap(),
        vec![
            Turn::call("delegate", json!({ crate::gateway::BAD_INPUT_KEY: "{\"role\":\"worker\"" })),
            Turn::text("重新调用"),
        ],
    );
    let ctx = Ctx {
        model: &main,
        effort: None,
        meter: &meter,
        conversation: Some(CONV),
        env: &env,
        cancel: &AtomicBool::new(false),
        sink: &|_| {},
        limits: Limits::default(),
    };
    let out = go(&ctx, &Toolbox::main());
    let (text, err) = result(&out.turns[1], 0);
    assert!(err && text.contains("参数不是完整的 JSON（可能被截断）"), "{text}");
}

#[test]
fn delegate_preloads_allowed_tools_reports_ignored_and_inherits_file_rules() {
    let dir = temp_dir("delegate-preload");
    let meter = Meter::new(&dir, 0.0);
    let env = EnvWith(|_| -> Result<Option<Selected>, String> {
        let brain: Brain = Box::new(|req| {
            let sys = &req.system[0].text;
            assert!(sys.contains(harness::prompt::FILE_RULE), "子代理系统提示含文件编号规矩");
            assert!(sys.contains(harness::prompt::WRITE_RULE), "项目子代理系统提示含写回规矩");
            let names: Vec<_> = req.tools.iter().map(|t| t.name.as_str()).collect();
            assert!(names.contains(&"load_tools") && names.contains(&"txt_read"), "预带工具进首轮清单：{names:?}");
            assert!(!names.contains(&"ask_user") && !names.contains(&"pith_library_tag"), "不允许的未预带：{names:?}");
            Turn::text("已核对预带")
        });
        Ok(Some((
            Box::new(MockModel::with_brain(catalog::model(CHILD).unwrap(), brain)),
            None,
        )))
    });
    let saved: harness::perms::Saved = [("pith_library_tag".into(), Level::Ask)].into();
    let toolbox = Toolbox::for_chat(true).with_perms(&saved);
    let main = MockModel::scripted(
        catalog::model(MAIN).unwrap(),
        vec![
            Turn::call("delegate", json!({
                "role": "worker",
                "task": "读文件",
                "title": "预带测试",
                "tools": ["txt_read", "ask_user", "pith_library_tag", "ask_user"]
            })),
            Turn::text("收到"),
        ],
    );
    let ctx = Ctx {
        model: &main,
        effort: None,
        meter: &meter,
        conversation: Some(CONV),
        env: &env,
        cancel: &AtomicBool::new(false),
        sink: &|_| {},
        limits: Limits::default(),
    };
    let out = go(&ctx, &toolbox);
    let data = handoff(&out, 0);
    assert_eq!(data["摘要"], "已核对预带");
    assert_eq!(data["未预带的工具"], json!(["ask_user", "pith_library_tag"]));
}

#[test]
fn attachment_delegate_gets_file_note_and_preloaded_tools() {
    struct AttachmentEnv;
    impl Env for AttachmentEnv {
        fn attachments(&self) -> (Vec<super::refs::Ref>, Vec<crate::gateway::images::Image>) {
            let r = super::refs::Ref { kind: "file".into(), uid: "ATT-1".into(), title: "notes.txt".into(),
                path: Some("/tmp/notes.txt".into()), image: None };
            let image = crate::gateway::images::Image { media_type: "image/png".into(), sha256: "x".into(), label: "附件 ATT-2「chart.png」".into(), data: Some(Arc::new(vec![1, 2, 3])) };
            let pic = super::refs::Ref { kind: "file".into(), uid: "ATT-2".into(), title: "chart.png".into(),
                path: Some("/tmp/chart.png".into()), image: Some(image.clone()) };
            (vec![r, pic], vec![image])
        }
        fn delegate_model(&self, _: Slot) -> Result<Option<Selected>, String> {
            let brain: Brain = Box::new(|req| {
                assert!(req.messages[0].text().contains("ATT-1「notes.txt」"));
                assert!(req.tools.iter().any(|t| t.name == "txt_read"));
                assert!(req.tools.iter().any(|t| t.name == "txt_find"));
                assert!(req.messages[0].parts.iter().any(|p| matches!(p, Part::Image { image } if image.label.contains("ATT-2") && image.data.is_some())));
                Turn::text("读到了附件说明")
            });
            Ok(Some((Box::new(MockModel::with_brain(catalog::model("anthropic/claude-sonnet-5-5").unwrap(), brain)), None)))
        }
    }
    let dir = temp_dir("attachment-delegate");
    let meter = Meter::new(&dir, 0.0);
    let main = MockModel::scripted(catalog::model(MAIN).unwrap(), vec![
        Turn::call("delegate", task("worker", "读附件")),
        Turn::text("收到"),
    ]);
    let ctx = Ctx { model: &main, effort: None, meter: &meter, conversation: Some(CONV), env: &AttachmentEnv,
        cancel: &AtomicBool::new(false), sink: &|_| {}, limits: Limits::default() };
    let out = go(&ctx, &Toolbox::for_chat(false));
    assert_eq!(handoff(&out, 0)["摘要"], "读到了附件说明");
}
