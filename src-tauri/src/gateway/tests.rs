//! 模型网关的测试：四家的 body、四家的流、重试和停、记账、用量。都不联网（本机假服务器 + 合成的流）。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use serde_json::{Value, json};

use super::catalog;
use super::http::{Credential, HttpModel};
use super::meter::{self, Meter, Use};
use super::mock::{MockModel, Turn};
use super::*;
use crate::agent::usage::Ledger;
use crate::db::tests::temp_dir;
use crate::fixtures::server::{FakeServer, Resp};

fn spec(id: &str) -> &'static catalog::ModelSpec {
    catalog::model(id).unwrap()
}

fn origin(id: &str) -> Origin {
    let s = spec(id);
    Origin { provider: s.provider, model: s.api_model.into() }
}

/// 一段有工具来回的对话：问 → 调工具（带思考）→ 结果 → 再问
fn history(o: &Origin) -> Vec<Message> {
    vec![
        Message::user("斯密怎么说分工？"),
        Message {
            role: Role::Assistant,
            parts: vec![
                Part::Reasoning { text: "先查文献库".into(), opaque: Some(Opaque { origin: o.clone(), data: json!({ "type": "thinking", "signature": "SIG", "encrypted_content": "ENC", "thoughtSignature": "TS" }) }) },
                Part::Text { text: "我查一下。".into() },
                Part::ToolCall { call_id: "c1".into(), name: "library_search".into(), input: json!({ "query": "division of labour" }), signature: Some(Opaque { origin: o.clone(), data: json!({ "thoughtSignature": "TS-CALL" }) }) },
            ],
        },
        Message { role: Role::User, parts: vec![Part::ToolResult { call_id: "c1".into(), output: "找到 2 条".into(), is_error: false, loaded: Vec::new(), images: vec![] }] },
        Message::user("再说具体一点"),
    ]
}

fn request(o: &Origin) -> Request {
    Request {
        system: vec![SystemBlock { text: "App 的规矩".into(), cache: true }, SystemBlock { text: "角色".into(), cache: true }],
        tools: vec![ToolSpec { name: "library_search".into(), description: "查文献库".into(), input_schema: json!({ "type": "object", "properties": { "query": { "type": "string" } }, "required": ["query"] }) }],
        messages: history(o),
        max_output_tokens: 16_000,
        effort: Some("medium".into()),
        no_tools: false,
        cache_key: Some("conv-1".into()),
        json_schema: None,
    }
}

fn body(id: &str, req: &Request) -> Value {
    HttpModel::new(spec(id), Credential::Key("k".into())).body(req)
}

#[test]
fn anthropic_body_has_cache_breakpoints_thinking_and_fallback() {
    let id = "anthropic/claude-sonnet-5-5";
    let b = body(id, &request(&origin(id)));
    assert_eq!(b["model"], "claude-sonnet-5-5");
    assert_eq!(b["thinking"], json!({ "type": "adaptive", "display": "summarized", "block_binding": { "prefix_mismatch_behavior": "drop_block" } }));
    assert_eq!(b["output_config"]["effort"], "medium");
    assert_eq!(b["fallbacks"], "default");
    assert!(b.get("temperature").is_none());
    assert_eq!(b["tools"][0]["eager_input_streaming"], true);
    // 断点：系统两块 + 最后两条站主消息，一共 4 个
    let n = b.to_string().matches("cache_control").count();
    assert_eq!(n, 4);
    assert!(b["system"][1]["cache_control"].is_object());
    let msgs = b["messages"].as_array().unwrap();
    assert_eq!(msgs.len(), 4);
    // 思考原样放回，工具结果在站主那一条
    assert_eq!(msgs[1]["content"][0], json!({ "type": "thinking", "thinking": "先查文献库", "signature": "SIG" }));
    assert_eq!(msgs[1]["content"][2]["type"], "tool_use");
    assert_eq!(msgs[2]["content"][0]["type"], "tool_result");
    assert!(msgs[3]["content"][0]["cache_control"].is_object());
    // 换了一个 Claude 模型：思考照样放回（API 自己丢读不了的）；别家的思考不放
    let other = body("anthropic/claude-opus-5-5", &request(&origin(id)));
    assert_eq!(other["messages"][1]["content"][0]["type"], "thinking");
    assert!(other["fallbacks"] == "default");
    let from_openai = body(id, &request(&origin("openai/gpt-6.2-sol")));
    assert_eq!(from_openai["messages"][1]["content"][0]["type"], "text");
    // Haiku 没有服务端回退；收尾那一轮不许调工具
    let mut r = request(&origin(id));
    r.no_tools = true;
    let h = body("anthropic/claude-haiku-5-5", &r);
    assert!(h.get("fallbacks").is_none());
    assert_eq!(h["tool_choice"], json!({ "type": "none" }));
}

#[test]
fn openai_body_replays_encrypted_reasoning_without_storing() {
    let id = "openai/gpt-6.2-sol";
    let b = body(id, &request(&origin(id)));
    assert_eq!(b["store"], false);
    assert_eq!(b["include"], json!(["reasoning.encrypted_content"]));
    assert_eq!(b["prompt_cache_key"], "conv-1");
    assert_eq!(b["instructions"], "App 的规矩\n\n角色");
    assert_eq!(b["reasoning"], json!({ "summary": "auto", "effort": "medium" }));
    let input = b["input"].as_array().unwrap();
    let types: Vec<&str> = input.iter().map(|i| i["type"].as_str().unwrap()).collect();
    assert_eq!(types, ["message", "reasoning", "message", "function_call", "function_call_output", "message"]);
    assert_eq!(input[1]["encrypted_content"], "ENC");
    assert_eq!(input[3]["arguments"], r#"{"query":"division of labour"}"#);
    // 能关思考的模型、这一档不开：effort none
    let mut r = request(&origin(id));
    r.effort = None;
    assert_eq!(body("openai/gpt-6-luna", &r)["reasoning"], json!({ "effort": "none" }));
}

#[test]
fn deepseek_body_replays_reasoning_content_and_switches_thinking() {
    let id = "deepseek/deepseek-flash";
    let b = body(id, &request(&origin(id)));
    let msgs = b["messages"].as_array().unwrap();
    assert_eq!(msgs[0], json!({ "role": "system", "content": "App 的规矩\n\n角色" }));
    assert_eq!(msgs[2]["reasoning_content"], "先查文献库");
    assert_eq!(msgs[2]["tool_calls"][0]["function"]["name"], "library_search");
    assert_eq!(msgs[3], json!({ "role": "tool", "tool_call_id": "c1", "content": "找到 2 条" }));
    assert_eq!(b["thinking"], json!({ "type": "enabled" }));
    assert_eq!(b["reasoning_effort"], "medium");
    assert_eq!(b["stream_options"]["include_usage"], true);
    let mut r = request(&origin(id));
    r.effort = None;
    assert_eq!(body(id, &r)["thinking"], json!({ "type": "disabled" }));
}

#[test]
fn gemini_body_carries_thought_signatures() {
    let id = "google/gemini-3.8-flash";
    let b = body(id, &request(&origin(id)));
    let contents = b["contents"].as_array().unwrap();
    assert_eq!(contents[1]["role"], "model");
    let call = contents[1]["parts"].as_array().unwrap().iter().find(|p| p.get("functionCall").is_some()).unwrap();
    assert_eq!(call["thoughtSignature"], "TS-CALL");
    assert_eq!(contents[2]["parts"][0]["functionResponse"]["name"], "library_search");
    assert_eq!(b["generationConfig"]["thinkingConfig"], json!({ "includeThoughts": true, "thinkingLevel": "medium" }));
    assert_eq!(b["systemInstruction"]["parts"][0]["text"], "App 的规矩\n\n角色");
    assert_eq!(b["tools"][0]["functionDeclarations"][0]["name"], "library_search");
}

// ---------- 流 ----------

/// 带页图的工具结果：三家各照自己的写法放进去，DeepSeek 不给（循环里先去掉）
#[test]
fn page_images_ride_on_tool_results_for_vision_models() {
    let img = images::Image { media_type: "image/jpeg".into(), sha256: "s".into(), label: "PDF-12 第 5 页".into(), data: Some(Arc::new(b"foo".to_vec())) };
    let with = |o: &Origin| {
        let mut r = request(o);
        if let Part::ToolResult { images, .. } = &mut r.messages[2].parts[0] {
            images.push(img.clone());
        }
        r
    };
    // Anthropic：tool_result 的 content 是几块，先文字，再说明 + 图
    let a = body("anthropic/claude-sonnet-5-5", &with(&origin("anthropic/claude-sonnet-5-5")));
    let tr = a["messages"].as_array().unwrap().iter().flat_map(|m| m["content"].as_array().cloned().unwrap_or_default()).find(|b| b["type"] == "tool_result").unwrap();
    assert_eq!(tr["content"][0]["text"], "找到 2 条");
    assert!(tr["content"][1]["text"].as_str().unwrap().contains("PDF-12 第 5 页"));
    assert_eq!(tr["content"][2]["source"], json!({ "type": "base64", "media_type": "image/jpeg", "data": "Zm9v" }));
    // OpenAI：function_call_output 的 output 是几项
    let o = body("openai/gpt-6.2-sol", &with(&origin("openai/gpt-6.2-sol")));
    let out = o["input"].as_array().unwrap().iter().find(|i| i["type"] == "function_call_output").unwrap();
    assert_eq!(out["output"][0], json!({ "type": "input_text", "text": "找到 2 条" }));
    assert_eq!(out["output"][2]["image_url"], "data:image/jpeg;base64,Zm9v");
    // Gemini：函数结果后面跟一行说明和图
    let g = body("google/gemini-4-carbon", &with(&origin("google/gemini-4-carbon")));
    let parts = g["contents"].as_array().unwrap().iter().find(|c| c["parts"][0].get("functionResponse").is_some()).unwrap()["parts"].as_array().unwrap().clone();
    assert_eq!(parts[0]["functionResponse"]["response"]["output"], "找到 2 条");
    assert_eq!(parts[2]["inlineData"], json!({ "mimeType": "image/jpeg", "data": "Zm9v" }));
    // 估计的输入算上图
    assert!(with(&origin("anthropic/claude-sonnet-5-5")).input_estimate() >= request(&origin("anthropic/claude-sonnet-5-5")).input_estimate() + images::TOKENS_PER_IMAGE);
    assert!(spec("anthropic/claude-sonnet-5-5").vision() && spec("google/gemini-4-carbon").vision() && !spec("deepseek/deepseek-flash").vision());
}

fn sse(events: &[Value]) -> String {
    events.iter().map(|e| format!("data: {e}\n\n")).collect()
}

fn run(model: &HttpModel, req: &Request) -> (Result<Reply, GateError>, Vec<Delta>) {
    let mut deltas = Vec::new();
    let r = model.send(req, &mut |d| deltas.push(d), &AtomicBool::new(false));
    (r, deltas)
}

fn served(id: &str, body: String) -> (FakeServer, HttpModel) {
    let server = FakeServer::start(move |_| Resp::sse(&body));
    let m = HttpModel::new(spec(id), Credential::Key("k".into())).at(&format!("{}/x", server.base));
    (server, m)
}

#[test]
fn anthropic_stream_rebuilds_thinking_text_and_tool_calls() {
    let id = "anthropic/claude-sonnet-5-5";
    let stream = sse(&[
        json!({ "type": "message_start", "message": { "id": "msg_1", "model": "claude-sonnet-5-5", "usage": { "input_tokens": 120, "cache_read_input_tokens": 3000, "cache_creation_input_tokens": 500, "output_tokens": 1 } } }),
        json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "thinking", "thinking": "" } }),
        json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "thinking_delta", "thinking": "想想" } }),
        json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "signature_delta", "signature": "SIG" } }),
        json!({ "type": "content_block_stop", "index": 0 }),
        json!({ "type": "content_block_start", "index": 1, "content_block": { "type": "text", "text": "" } }),
        json!({ "type": "content_block_delta", "index": 1, "delta": { "type": "text_delta", "text": "查一下" } }),
        json!({ "type": "content_block_start", "index": 2, "content_block": { "type": "tool_use", "id": "toolu_1", "name": "calculate", "input": {} } }),
        json!({ "type": "content_block_delta", "index": 2, "delta": { "type": "input_json_delta", "partial_json": "{\"expr\":" } }),
        json!({ "type": "content_block_delta", "index": 2, "delta": { "type": "input_json_delta", "partial_json": "\"1+2\"}" } }),
        json!({ "type": "content_block_start", "index": 3, "content_block": { "type": "fallback", "from": { "model": "x" }, "to": { "model": "y" } } }),
        json!({ "type": "message_delta", "delta": { "stop_reason": "tool_use" }, "usage": { "output_tokens": 80 } }),
        json!({ "type": "message_stop" }),
    ]);
    let (_s, m) = served(id, stream);
    let (reply, deltas) = run(&m, &request(&origin(id)));
    let reply = reply.unwrap();
    assert_eq!(reply.stop, Stop::ToolUse);
    assert_eq!(reply.tokens, Tokens { input: 120, output: 80, cache_read: 3000, cache_write: 500 });
    assert_eq!(reply.message.tool_calls()[0].2, &json!({ "expr": "1+2" }));
    assert_eq!(reply.message.text(), "查一下");
    assert!(matches!(&reply.message.parts[0], Part::Reasoning { text, opaque: Some(o) } if text == "想想" && o.data["signature"] == "SIG"));
    // 不认识的块原样留着、只回放给同一来源
    assert!(matches!(&reply.message.parts[3], Part::Native { opaque } if opaque.data["type"] == "fallback"));
    assert!(deltas.contains(&Delta::Text("查一下".into())));
    assert!(deltas.contains(&Delta::ToolCall { call_id: "toolu_1".into(), name: "calculate".into() }));
    assert_eq!(reply.request_id.as_deref(), Some("msg_1"));
}

#[test]
fn openai_deepseek_gemini_streams_finish_with_usage() {
    let id = "openai/gpt-6.2-sol";
    let s = sse(&[
        json!({ "type": "response.created", "response": { "id": "resp_1", "model": "gpt-6.2-sol" } }),
        json!({ "type": "response.output_text.delta", "delta": "你好" }),
        json!({ "type": "response.completed", "response": { "status": "completed", "model": "gpt-6.2-sol", "output": [
            { "type": "reasoning", "summary": [{ "type": "summary_text", "text": "嗯" }], "encrypted_content": "ENC" },
            { "type": "message", "content": [{ "type": "output_text", "text": "你好" }] },
            { "type": "function_call", "call_id": "call_1", "name": "calculate", "arguments": "{\"expr\":\"2*3\"}" }
        ], "usage": { "input_tokens": 1000, "input_tokens_details": { "cached_tokens": 800 }, "output_tokens": 50 } } }),
    ]);
    let (_s, m) = served(id, s);
    let r = run(&m, &request(&origin(id))).0.unwrap();
    assert_eq!((r.stop.clone(), r.tokens), (Stop::ToolUse, Tokens { input: 200, output: 50, cache_read: 800, cache_write: 0 }));
    assert!(matches!(&r.message.parts[0], Part::Reasoning { opaque: Some(o), .. } if o.data["encrypted_content"] == "ENC"));

    let id = "deepseek/deepseek-flash";
    let s = format!(
        "{}data: [DONE]\n\n",
        sse(&[
            json!({ "id": "ds1", "model": "deepseek-flash", "choices": [{ "delta": { "reasoning_content": "想" } }] }),
            json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "id": "call_a", "function": { "name": "calculate", "arguments": "{\"ex" } }] } }] }),
            json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "function": { "arguments": "pr\":\"1\"}" } }] }, "finish_reason": "tool_calls" }] }),
            json!({ "choices": [], "usage": { "prompt_tokens": 900, "prompt_cache_hit_tokens": 600, "prompt_cache_miss_tokens": 300, "completion_tokens": 40 } }),
        ])
    );
    let (_s, m) = served(id, s);
    let r = run(&m, &request(&origin(id))).0.unwrap();
    assert_eq!(r.stop, Stop::ToolUse);
    assert_eq!(r.tokens, Tokens { input: 300, output: 40, cache_read: 600, cache_write: 0 });
    assert_eq!(r.message.tool_calls()[0].2, &json!({ "expr": "1" }));

    let id = "google/gemini-3.8-flash";
    let s = sse(&[
        json!({ "responseId": "g1", "modelVersion": "gemini-3.8-flash", "candidates": [{ "content": { "parts": [{ "text": "想", "thought": true }] } }] }),
        json!({ "candidates": [{ "content": { "parts": [{ "functionCall": { "name": "calculate", "args": { "expr": "3" } }, "thoughtSignature": "TS" }] } }] }),
        json!({ "candidates": [{ "content": { "parts": [] }, "finishReason": "STOP" }], "usageMetadata": { "promptTokenCount": 500, "cachedContentTokenCount": 100, "candidatesTokenCount": 20, "thoughtsTokenCount": 30 } }),
    ]);
    let (_s, m) = served(id, s.clone());
    let r = run(&m, &request(&origin(id))).0.unwrap();
    assert_eq!(r.stop, Stop::ToolUse);
    assert_eq!(r.tokens, Tokens { input: 400, output: 50, cache_read: 100, cache_write: 0 });
    let first = match &r.message.parts[1] {
        Part::ToolCall { call_id, signature: Some(sig), .. } => {
            assert!(call_id.starts_with("pith-call-"));
            assert_eq!(sig.data["thoughtSignature"], "TS");
            call_id.clone()
        }
        other => panic!("{other:?}"),
    };
    // 1.3.5 审查：下一轮编的 id 不能和上一轮的一样
    let (_s2, m2) = served(id, s);
    let r2 = run(&m2, &request(&origin(id))).0.unwrap();
    assert_ne!(r2.message.tool_calls()[0].0, first);
}

#[test]
fn truncated_tool_input_is_marked_not_dropped() {
    let v = parse_tool_input("{\"expr\": \"1+");
    assert!(v.get(BAD_INPUT_KEY).is_some());
    assert_eq!(parse_tool_input(""), json!({}));
    assert!(parse_tool_input("[1]").get(BAD_INPUT_KEY).is_some());
}

#[test]
fn retries_busy_answers_then_reports_in_chinese() {
    let hits = Arc::new(AtomicUsize::new(0));
    let h = hits.clone();
    let ok = sse(&[json!({ "type": "message_start", "message": { "model": "claude-haiku-5-5", "usage": { "input_tokens": 5 } } }), json!({ "type": "message_delta", "delta": { "stop_reason": "end_turn" }, "usage": { "output_tokens": 2 } }), json!({ "type": "message_stop" })]);
    let server = FakeServer::start(move |_| if h.fetch_add(1, Ordering::SeqCst) < 2 { Resp::json(529, r#"{"error":{"type":"overloaded_error","message":"busy"}}"#) } else { Resp::sse(&ok) });
    let m = HttpModel::new(spec("anthropic/claude-haiku-5-5"), Credential::Key("sk-ant-test".into())).at(&format!("{}/v1/messages", server.base));
    let r = run(&m, &Request { messages: vec![Message::user("hi")], max_output_tokens: 100, ..Default::default() }).0.unwrap();
    assert_eq!(r.stop, Stop::EndTurn);
    assert_eq!(hits.load(Ordering::SeqCst), 3);
    // 请求头：密钥、版本；Haiku 没有回退的 beta，只有思考绑前文的
    let reqs = server.requests();
    assert_eq!(reqs[0].header("x-api-key"), Some("sk-ant-test"));
    assert_eq!(reqs[0].header("anthropic-version"), Some(anthropic::API_VERSION));
    assert_eq!(reqs[0].header("anthropic-beta"), Some(anthropic::BINDING_BETA));

    // 密钥不对：不重试，说清楚、不带密钥
    let server = FakeServer::start(|_| Resp::json(401, r#"{"error":{"type":"authentication_error","message":"invalid x-api-key"}}"#));
    let m = HttpModel::new(spec("anthropic/claude-sonnet-5-5"), Credential::Key("sk-ant-secret".into())).at(&format!("{}/v1/messages", server.base));
    let e = run(&m, &Request { messages: vec![Message::user("hi")], max_output_tokens: 100, ..Default::default() }).0.unwrap_err();
    assert_eq!(e.kind, ErrorKind::Auth);
    assert!(e.message.contains("密钥") && !e.message.contains("secret"));
    assert!(e.spent.is_none());
    assert_eq!(server.requests().len(), 1);
    assert_eq!(server.requests()[0].header("anthropic-beta"), Some(format!("{},{}", anthropic::FALLBACK_BETA, anthropic::BINDING_BETA).as_str()));
}

#[test]
fn stream_cut_short_is_charged_by_estimate() {
    let s = sse(&[json!({ "type": "message_start", "message": { "model": "claude-sonnet-5-5", "usage": { "input_tokens": 5 } } }), json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }), json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": "写到一半" } })]);
    let (_s, m) = served("anthropic/claude-sonnet-5-5", s);
    let e = run(&m, &Request { messages: vec![Message::user("hi")], max_output_tokens: 100, ..Default::default() }).0.unwrap_err();
    assert_eq!(e.kind, ErrorKind::Upstream);
    assert!(e.spent.unwrap().output > 0);
}

#[test]
fn cancel_before_sending_costs_nothing() {
    let (_s, m) = served("anthropic/claude-sonnet-5-5", String::new());
    let e = m.send(&Request::default(), &mut |_| {}, &AtomicBool::new(true)).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Cancelled);
    assert!(e.spent.is_none());
}

// ---------- 记账 ----------

#[test]
fn meter_checks_the_budget_and_records_each_call() {
    let dir = temp_dir("gateway-meter");
    let mut meter = Meter::new(&dir, 1.0);
    meter.now = || "2026-11-26T10:00:00.000Z".into();
    let model = MockModel::scripted(spec("anthropic/claude-sonnet-5-5"), vec![Turn::text("好")]);
    let u = Use { purpose: "chat", conversation: Some("conv-1") };
    let (reply, cost) = meter::send(&model, &meter, &u, &Request { messages: vec![Message::user("hi")], max_output_tokens: 100, ..Default::default() }, &mut |_| {}, &AtomicBool::new(false)).unwrap();
    assert_eq!(reply.message.text(), "好");
    assert_eq!(cost, 0.0);
    let calls = meter.ledger.all().unwrap();
    assert_eq!(calls.len(), 1);
    assert!(calls[0].mock && calls[0].conversation.as_deref() == Some("conv-1") && calls[0].provider == "anthropic");

    // 真接口：最坏情况超了月上限就不发
    std::fs::write(dir.join("agent/usage.jsonl"), "{\"at\":\"2026-11-02T10:00:00\",\"purpose\":\"chat\",\"model\":\"claude-opus-5-5\",\"tokens\":{\"input\":1,\"output\":1},\"costUsd\":0.99}\n").unwrap();
    let server = FakeServer::start(|_| Resp::json(500, "{}"));
    let real = HttpModel::new(spec("anthropic/claude-opus-5-5"), Credential::Key("k".into())).at(&server.base);
    let e = meter::send(&real, &meter, &u, &Request { messages: vec![Message::user("hi")], max_output_tokens: 16_000, ..Default::default() }, &mut |_| {}, &AtomicBool::new(false)).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Budget);
    assert!(e.message.contains("月上限"));
    assert!(server.requests().is_empty());
}

#[test]
fn meter_prices_by_the_reporting_model_with_cache() {
    let dir = temp_dir("gateway-meter-price");
    let meter = Meter::new(&dir, 30.0);
    let t = Tokens { input: 1_000_000, output: 0, cache_read: 1_000_000, cache_write: 0 };
    let (sonnet, opus) = (spec("anthropic/claude-sonnet-5-5"), spec("anthropic/claude-opus-5-5"));
    assert!((meter.row_for(sonnet, "claude-sonnet-5-5").usd(&t) - 2.1).abs() < 1e-9);
    assert!((meter.row_for(opus, "claude-opus-5-5").usd(&t) - 4.2).abs() < 1e-9);
    // 回退给了别的模型：按那个模型的价；接口报了个没见过的名字：照这个模型自己的价
    assert!((meter.row_for(opus, "claude-sonnet-5-5").usd(&t) - 2.1).abs() < 1e-9);
    assert_eq!(meter.row_for(opus, "never-heard-of").base.input, 4.0);
}

#[test]
fn usage_summary_splits_by_provider_purpose_and_cache() {
    let dir = temp_dir("gateway-usage");
    let l = Ledger::new(&dir);
    std::fs::create_dir_all(dir.join("agent")).unwrap();
    let lines = [
        r#"{"at":"2026-10-30T10:00:00","purpose":"chat","provider":"anthropic","model":"claude-sonnet-5-5","tokens":{"input":1,"output":1},"costUsd":5.0}"#,
        r#"{"at":"2026-11-02T10:00:00","purpose":"chat","provider":"anthropic","model":"claude-sonnet-5-5","tokens":{"input":100,"output":10,"cacheRead":900},"costUsd":0.5,"conversation":"c1"}"#,
        r#"{"at":"2026-11-03T10:00:00","purpose":"research_extract","provider":"openai_compatible","model":"deepseek-flash","tokens":{"input":1000,"output":10},"costUsd":0.25}"#,
        r#"{"at":"2026-11-03T10:30:00","purpose":"chat","provider":"google","model":"gemini-3.8-flash","tokens":{"input":0,"output":0},"costUsd":0.0,"note":"免费额度（按价目约 $0.0005）"}"#,
        r#"{"at":"2026-11-03T11:00:00","purpose":"chat","provider":"openai","model":"gpt-6.2-sol","tokens":{"input":0,"output":0},"costUsd":0.0,"mock":true}"#,
    ];
    std::fs::write(dir.join("agent/usage.jsonl"), lines.join("\n") + "\n").unwrap();
    let s = commands::summarize(&l, "2026-11", 30.0, false, Some("c1"));
    assert!((s.spent_usd - 0.75).abs() < 1e-9);
    assert_eq!(s.by_provider.iter().map(|x| x.label.as_str()).collect::<Vec<_>>(), ["Anthropic", "DeepSeek", "Gemini"]);
    assert_eq!((s.cache.read, s.cache.input), (900, 1100));
    assert!((s.cache.hit_rate - 0.45).abs() < 1e-9);
    assert!((s.days[1] - 0.5).abs() < 1e-9 && (s.days[2] - 0.25).abs() < 1e-9);
    assert_eq!(s.conversation_usd, Some(0.5));
    // 最近的含模拟的，新的在前
    assert!(s.recent[0].mock);
    assert_eq!(s.recent.len(), 5);
    assert_eq!((s.recent[1].cost_usd, s.recent[1].note.as_deref()), (0.0, Some("免费额度（按价目约 $0.0005）")));
}

/// 用量页最近的调用：联网那一笔的「模型」只写服务名（账本里是 `deepseek/request`），模型调用照旧
#[test]
fn usage_summary_names_web_searches_by_service() {
    let dir = temp_dir("gateway-usage-search");
    let l = Ledger::new(&dir);
    std::fs::create_dir_all(dir.join("agent")).unwrap();
    let lines = [
        r#"{"at":"2026-11-02T10:00:00","purpose":"chat","provider":"openai_compatible","model":"deepseek-flash","tokens":{"input":10,"output":1},"costUsd":0.01}"#,
        r#"{"at":"2026-11-02T10:00:01","purpose":"chat_web","provider":"deepseek","kind":"search","searches":1,"model":"deepseek/request","tokens":{"input":0,"output":0},"costUsd":0.004,"note":"web_search"}"#,
    ];
    std::fs::write(dir.join("agent/usage.jsonl"), lines.join("\n") + "\n").unwrap();
    let s = commands::summarize(&l, "2026-11", 30.0, false, None);
    assert_eq!(s.recent.iter().map(|c| c.model.as_str()).collect::<Vec<_>>(), ["DeepSeek", "deepseek-flash"]);
    assert_eq!(s.recent[0].purpose, "chat_web");
    assert_eq!(l.all().unwrap()[1].model, "deepseek/request", "账本不改");
}

#[test]
fn thinking_can_be_switched_off_where_the_model_allows() {
    let mut req = request(&origin("anthropic/claude-sonnet-5-5"));
    req.effort = None;
    // Sonnet 5.5 关是 between_tools、Haiku 5.5 是 disabled，都不带 effort；Opus 关不掉，照 adaptive
    let b = body("anthropic/claude-sonnet-5-5", &req);
    assert_eq!((b["thinking"].clone(), b.get("output_config").is_none()), (json!({ "type": "between_tools" }), true));
    assert_eq!(body("anthropic/claude-haiku-5-5", &req)["thinking"], json!({ "type": "disabled" }));
    assert_eq!(body("anthropic/claude-opus-5-5", &req)["thinking"]["type"], "adaptive");
    // 思考块绑着前文：开着时旧的照发、前文变了让 API 丢（`block_binding`）；关着时带不了，这一问以前的不发
    assert!(b.to_string().contains("between_tools") && !b.to_string().contains("\"SIG\""));
    let on = body("anthropic/claude-opus-5-5", &req);
    assert!(on.to_string().contains("\"SIG\"") && on["thinking"]["block_binding"]["prefix_mismatch_behavior"] == "drop_block");
    // OpenAI：能关的写 none，一直开着的不写深浅
    assert_eq!(body("openai/gpt-6.1-terra", &req)["reasoning"], json!({ "effort": "none" }));
    assert_eq!(body("openai/gpt-6.2-sol", &req)["reasoning"], json!({ "summary": "auto" }));
    assert_eq!(body("deepseek/deepseek-flash", &req)["thinking"], json!({ "type": "disabled" }));
    // 设置里定的深浅照发
    req.effort = Some("xhigh".into());
    assert_eq!(body("anthropic/claude-opus-5-5", &req)["output_config"]["effort"], "xhigh");
}

#[test]
fn gemini_calls_are_priced_and_count_towards_the_budget() {
    let u = Use { purpose: "chat", conversation: None };
    let req = Request { messages: vec![Message::user("hi")], max_output_tokens: 100, ..Default::default() };
    let cancel = AtomicBool::new(false);
    let dir = temp_dir("gateway-priced-google");
    let mut meter = Meter::new(&dir, 1.0);
    meter.now = || "2026-11-26T10:00:00.000Z".into();
    let s = sse(&[json!({ "candidates": [{ "content": { "parts": [{ "text": "好" }] }, "finishReason": "STOP" }], "usageMetadata": { "promptTokenCount": 500, "candidatesTokenCount": 20 } })]);
    let (server, m) = served("google/gemini-3.8-flash", s);
    let (_, cost) = meter::send(&m, &meter, &u, &req, &mut |_| {}, &cancel).unwrap();
    assert!((cost - 0.00045).abs() < 1e-9, "{cost}");
    let calls = meter.ledger.all().unwrap();
    assert_eq!((calls[0].provider.as_str(), calls[0].cost_usd), ("google", cost));
    assert_eq!(meter.ledger.month_total("2026-11").unwrap(), cost);

    meter.budget_usd = cost;
    let over = meter::send(&m, &meter, &u, &req, &mut |_| {}, &cancel).unwrap_err();
    assert_eq!(over.kind, ErrorKind::Budget);
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn free_tier_daily_quota_is_not_retried_and_says_when_it_comes_back() {
    let body = json!({ "error": { "code": 429, "message": "You exceeded your current quota", "details": [
        { "@type": "type.googleapis.com/google.rpc.QuotaFailure", "violations": [{ "quotaMetric": "generativelanguage.googleapis.com/generate_content_free_tier_requests", "quotaId": "GenerateRequestsPerDayPerProjectPerModel-FreeTier", "quotaDimensions": { "model": "gemini-3.8-flash" }, "quotaValue": "20" }] },
        { "@type": "type.googleapis.com/google.rpc.RetryInfo", "retryDelay": "5460s" }
    ] } })
    .to_string();
    let hits = Arc::new(AtomicUsize::new(0));
    let h = hits.clone();
    let server = FakeServer::start(move |_| {
        h.fetch_add(1, Ordering::SeqCst);
        Resp::json(429, &body)
    });
    let m = HttpModel::new(spec("google/gemini-3.8-flash"), Credential::Key("k".into())).at(&format!("{}/x", server.base));
    let e = run(&m, &request(&origin("google/gemini-3.8-flash"))).0.unwrap_err();
    assert_eq!(hits.load(Ordering::SeqCst), 1, "一天的额度用完了不重试");
    assert!(e.message.contains("免费层每天只能调 20 次") && e.message.contains("约 1 小时 31 分钟后恢复"), "{}", e.message);
}

/// 免费层的次数谷歌有时不给（1.3.0 第 7 期，Gemini 4 Argon）：不写「只能调 ? 次」
#[test]
fn free_tier_message_without_a_count() {
    let body = json!({ "error": { "code": 429, "details": [
        { "@type": "type.googleapis.com/google.rpc.QuotaFailure", "violations": [{ "quotaId": "GenerateRequestsPerDayPerProjectPerModel-FreeTier", "quotaDimensions": { "model": "gemini-4-argon" } }] },
        { "@type": "type.googleapis.com/google.rpc.RetryInfo", "retryDelay": "60300s" }
    ] } });
    let m = super::gemini::error_message(429, &body);
    assert!(m.contains("gemini-4-argon 在免费层每天的次数用完了") && !m.contains('?'), "{m}");
}

/// 1.3.2：每个自带模型用官方的最大输出发一次（流式），接口收不收。花不到一分钱。
/// `PITH_API_KEY_FILE=<名字=密钥 的文件> [PITH_ONLY=openai] cargo test --lib -- --ignored live_max_output --nocapture`
#[test]
#[ignore]
fn live_max_output() {
    use crate::agent::secret::ApiKey;
    let keys = std::fs::read_to_string(std::env::var("PITH_API_KEY_FILE").expect("要设 PITH_API_KEY_FILE")).unwrap();
    let only = std::env::var("PITH_ONLY").unwrap_or_default();
    let mut m = Meter::new(&temp_dir("gateway-live-max-output"), 50.0);
    m.now = crate::text::now_iso;
    let mut failed = Vec::new();
    for spec in catalog::models().into_iter().filter(|s| s.id.contains(only.as_str())) {
        let which: ApiKey = super::keys::key_of(spec.provider);
        let Some(key) = which.find_in(&keys) else {
            println!("{}：密钥文件里没有，跳过", spec.id);
            continue;
        };
        let model = HttpModel::new(spec, Credential::Key(key));
        let mut req = Request {
            system: vec![SystemBlock { text: "只回一个字。".into(), cache: false }],
            tools: Vec::new(),
            messages: vec![Message::user("回一个字：好")],
            max_output_tokens: 0,
            effort: spec.efforts.first().map(|e| e.to_string()),
            no_tools: false,
            cache_key: None,
            json_schema: None,
        };
        req.max_output_tokens = catalog::stream_max_output(spec, req.input_estimate());
        let cancel = AtomicBool::new(false);
        match meter::send(&model, &m, &Use { purpose: "max_output_probe", conversation: None }, &req, &mut |_| {}, &cancel) {
            Ok((reply, cost)) => println!("{}：max {} 收了，回「{}」，输出 {} token，${cost:.5}", spec.id, req.max_output_tokens, reply.message.text().chars().take(20).collect::<String>(), reply.tokens.output),
            // 限流、免费额度用完：没问到，不算不收（只有 400 这类才是上限不对）
            Err(e) if e.kind == ErrorKind::Busy => println!("{}：这次没问到（{}），跳过", spec.id, e.message),
            Err(e) => {
                println!("{}：max {} 没收：{}", spec.id, req.max_output_tokens, e.message);
                failed.push(spec.id);
            }
        }
    }
    assert!(failed.is_empty(), "这些不收：{failed:?}");
}

// ---------- 1.3.4 新接口的写法 ----------

#[test]
fn chinese_chat_dialects_switch_thinking_their_own_way() {
    // 阿里云：enable_thinking + reasoning_effort、max_completion_tokens、reasoning_content 放回
    let id = "aliyun/qwen4-max";
    let b = body(id, &request(&origin(id)));
    assert_eq!((b["enable_thinking"].clone(), b["reasoning_effort"].clone()), (json!(true), json!("medium")));
    assert!(b.get("thinking").is_none() && b.get("max_tokens").is_none());
    assert_eq!(b["max_completion_tokens"], 16_000);
    assert_eq!(b["messages"][2]["reasoning_content"], "先查文献库");
    let mut off = request(&origin(id));
    off.effort = None;
    assert_eq!((body(id, &off)["enable_thinking"].clone(), body(id, &off).get("reasoning_effort").is_none()), (json!(false), true));
    // 阶跃：deepseek 那样回思考；收尾那一轮不带工具（只认 auto）
    let id = "stepfun/step-5";
    let mut last = request(&origin(id));
    last.no_tools = true;
    let b = body(id, &last);
    assert_eq!((b["reasoning_format"].as_str(), b["max_tokens"].as_u64()), (Some("deepseek-style"), Some(16_000)));
    assert!(b.get("tools").is_none() && b.get("tool_choice").is_none());
    // Kimi：不带 thinking、函数 strict: false、max_completion_tokens
    let id = "kimi/kimi-k3.1-pro";
    let b = body(id, &request(&origin(id)));
    assert!(b.get("thinking").is_none() && b.get("enable_thinking").is_none());
    assert_eq!((b["reasoning_effort"].as_str(), b["tools"][0]["function"]["strict"].as_bool(), b["max_completion_tokens"].as_u64()), (Some("medium"), Some(false), Some(16_000)));
    assert_eq!(super::chat::url(Provider::Kimi), "https://api.moonshot.cn/v1/chat/completions");
    assert!(super::chat::url(Provider::Aliyun).starts_with("https://dashscope.aliyuncs.com/"), "阿里云走北京");
}

#[test]
fn openrouter_reasoning_details_go_back_and_its_cost_is_booked() {
    let def = catalog::ModelDef { provider: Provider::Openrouter, api_model: "moonshotai/kimi-k3.1-pro".into(), label: "Kimi（OpenRouter）".into(), ..catalog::recommended().remove(1) };
    let spec: &'static catalog::ModelSpec = Box::leak(Box::new(catalog::make(&def, catalog::CNY_PER_USD)));
    let o = Origin { provider: Provider::Openrouter, model: spec.api_model.into() };
    let stream = sse(&[
        json!({ "id": "gen-1", "model": "moonshotai/kimi-k3.1-pro", "choices": [{ "delta": { "reasoning": "想", "reasoning_details": [{ "type": "reasoning.text", "index": 0, "text": "想", "format": "x" }] } }] }),
        json!({ "choices": [{ "delta": { "reasoning_details": [{ "type": "reasoning.text", "index": 0, "text": "一想", "signature": "SIG" }] } }] }),
        json!({ "choices": [{ "delta": { "content": "好" }, "finish_reason": "stop" }] }),
        json!({ "choices": [{ "delta": {}, "finish_reason": "stop" }], "usage": { "prompt_tokens": 1000, "completion_tokens": 20, "prompt_tokens_details": { "cached_tokens": 400 }, "cost": 0.0123 } }),
    ]) + "data: [DONE]\n\n";
    let server = FakeServer::start(move |_| Resp::sse(&stream));
    let m = HttpModel::new(spec, Credential::Key("k".into())).at(&format!("{}/x", server.base));
    let dir = temp_dir("gateway-openrouter");
    let meter = Meter::new(&dir, 30.0);
    let (reply, cost) = meter::send(&m, &meter, &Use { purpose: "chat", conversation: None }, &Request { messages: vec![Message::user("hi")], max_output_tokens: 100, effort: Some("high".into()), ..Default::default() }, &mut |_| {}, &AtomicBool::new(false)).unwrap();
    assert_eq!((reply.message.text(), cost), ("好".to_string(), 0.0123), "照 OpenRouter 报的钱记");
    assert_eq!((reply.tokens.input, reply.tokens.cache_read), (600, 400));
    let sent = server.requests()[0].json();
    assert_eq!((sent["reasoning"]["effort"].as_str(), sent.get("stream_options").is_none()), (Some("high"), true));
    // 下一回：reasoning_details 原样放回（拼好的）
    let next = Request { messages: vec![Message::user("hi"), reply.message.clone(), Message::user("再说")], max_output_tokens: 100, ..Default::default() };
    let b = super::chat::encode(&next, spec, &o);
    assert_eq!(b["messages"][1]["reasoning_details"], json!([{ "type": "reasoning.text", "index": 0, "text": "想一想", "format": "x", "signature": "SIG" }]));
    assert!(b["messages"][1].get("reasoning_content").is_none());
    // 能关思考的：effort none
    assert_eq!(b["reasoning"], json!({ "effort": "none" }));
}

#[test]
fn meta_responses_marks_commentary_and_never_forces_tools() {
    let id = "meta/muse-ember-1.0";
    let mut r = request(&origin(id));
    r.no_tools = true;
    let b = body(id, &r);
    assert!(b.get("tools").is_none() && b.get("tool_choice").is_none(), "Meta 只认 auto：收尾那一轮不带工具");
    let input = b["input"].as_array().unwrap();
    let said = input.iter().find(|i| i["type"] == "message" && i["role"] == "assistant").unwrap();
    assert_eq!(said["phase"], "commentary", "调工具之前的话要标 commentary");
    assert_eq!(b["reasoning"]["effort"], "medium");
    // OpenAI 不加 phase
    let o = body("openai/gpt-6.1-terra", &request(&origin("openai/gpt-6.1-terra")));
    assert!(o["input"].as_array().unwrap().iter().all(|i| i.get("phase").is_none()));
}

#[test]
fn json_schema_is_enforced_where_the_wire_can() {
    let schema = json!({ "type": "object", "properties": { "a": { "type": "string" } } });
    let mut r = Request { messages: vec![Message::user("hi")], max_output_tokens: 100, effort: Some("high".into()), json_schema: Some(schema.clone()), ..Default::default() };
    assert_eq!(body("openai/gpt-6.1-terra", &r)["text"]["format"]["schema"], schema);
    assert_eq!(body("meta/muse-ember-1.0", &r)["text"]["format"]["type"], "json_schema");
    let a = body("anthropic/claude-fable-5-2", &r);
    let closed = json!({ "type": "object", "properties": { "a": { "type": "string" } }, "additionalProperties": false });
    assert_eq!((a["output_config"]["format"]["schema"].clone(), a["output_config"]["effort"].clone()), (closed, json!("high")), "Anthropic 要每个对象写明 additionalProperties: false");
    let nested = super::anthropic::closed(json!({ "type": "object", "properties": { "xs": { "type": "array", "items": { "type": "object", "properties": {} } } }, "additionalProperties": true }));
    assert_eq!((nested["additionalProperties"].clone(), nested["properties"]["xs"]["items"]["additionalProperties"].clone()), (json!(true), json!(false)), "写了的不动，里面的补上");
    let g = body("google/gemini-4-hydrogen", &r);
    assert_eq!((g["generationConfig"]["responseMimeType"].as_str(), g["generationConfig"]["responseJsonSchema"].clone()), (Some("application/json"), schema.clone()));
    // Chat Completions 几家只靠提示词
    for id in ["deepseek/deepseek-flash", "aliyun/qwen4-max", "kimi/kimi-k3.1-pro"] {
        assert!(body(id, &r).get("response_format").is_none(), "{id}");
    }
    r.json_schema = None;
    assert!(body("openai/gpt-6.1-terra", &r).get("text").is_none());
}

#[test]
fn chat_streams_read_cached_tokens_wherever_they_are() {
    // 阶跃：cached_tokens 在 usage 下面；Kimi：prompt_tokens_details 里，还有缓存写
    for (id, usage, want) in [
        ("stepfun/step-5", json!({ "prompt_tokens": 1000, "completion_tokens": 10, "cached_tokens": 300 }), (700, 300, 0)),
        ("kimi/kimi-k3.1-pro", json!({ "prompt_tokens": 1000, "completion_tokens": 10, "prompt_tokens_details": { "cached_tokens": 300, "cache_write_tokens": 200 } }), (500, 300, 200)),
    ] {
        let s = sse(&[json!({ "choices": [{ "delta": { "reasoning_content": "嗯", "content": "好" } }] }), json!({ "choices": [{ "delta": {}, "finish_reason": "stop" }] }), json!({ "choices": [], "usage": usage })]) + "data: [DONE]\n\n";
        let (_s, m) = served(id, s);
        let reply = run(&m, &request(&origin(id))).0.unwrap();
        assert_eq!((reply.tokens.input, reply.tokens.cache_read, reply.tokens.cache_write), want, "{id}");
        assert!(matches!(&reply.message.parts[0], Part::Reasoning { text, .. } if text == "嗯"));
    }
}

#[test]
fn kimi_usage_inside_the_last_choice_is_read() {
    // 1.3.5 审查：Kimi 流式的用量在最后一块的 choices[0].usage 里，以前只读顶层，每次都记成 0
    let id = "kimi/kimi-k3.1-pro";
    let s = sse(&[json!({ "choices": [{ "delta": { "content": "好" } }] }), json!({ "choices": [{ "delta": {}, "finish_reason": "stop", "usage": { "prompt_tokens": 1000, "completion_tokens": 10 } }] })]) + "data: [DONE]\n\n";
    let (_s, m) = served(id, s);
    let reply = run(&m, &request(&origin(id))).0.unwrap();
    assert_eq!((reply.tokens.input, reply.tokens.output), (1000, 10));
}

/// 1.3.4 真实验收：推荐的每个模型（密钥文件里有那个接口的）走一回工具调用来回——调 add、交回结果、再答，
/// 核对工具调用和思考放回；再经旧流程的适配器要一个 JSON。另加 OpenRouter 上的一个模型核它的方言。花不到几美分。
/// `PITH_API_KEY_FILE=<名字=密钥 的文件> [PITH_ONLY=aliyun] cargo test --lib -- --ignored live_presets --nocapture`
#[test]
#[ignore]
fn live_presets() {
    use crate::agent::secret::ApiKey;
    let keys = std::fs::read_to_string(std::env::var("PITH_API_KEY_FILE").expect("要设 PITH_API_KEY_FILE")).unwrap();
    let only = std::env::var("PITH_ONLY").unwrap_or_default();
    let dir = temp_dir("gateway-live-presets");
    let mut m = Meter::new(&dir, 50.0);
    m.now = crate::text::now_iso;
    let or_def = catalog::ModelDef { provider: Provider::Openrouter, api_model: "meta/muse-ember".into(), label: "Muse Ember（OpenRouter）".into(), ..catalog::recommended().remove(0) };
    let or_spec: &'static catalog::ModelSpec = Box::leak(Box::new(catalog::make(&or_def, catalog::CNY_PER_USD)));
    let mut specs: Vec<&'static catalog::ModelSpec> = catalog::recommended().iter().filter_map(|d| catalog::model(&d.id())).collect();
    specs.push(or_spec);
    let add = ToolSpec { name: "add".into(), description: "Add two integers and return the sum.".into(), input_schema: json!({ "type": "object", "properties": { "a": { "type": "integer" }, "b": { "type": "integer" } }, "required": ["a", "b"] }) };
    let mut failed = Vec::new();
    let mut total = 0.0;
    for spec in specs.into_iter().filter(|s| s.id.contains(only.as_str())) {
        let which: ApiKey = super::keys::key_of(spec.provider);
        let Some(key) = which.find_in(&keys) else {
            println!("{}：密钥文件里没有 {} 的，跳过", spec.id, which.label());
            continue;
        };
        let model = HttpModel::new(spec, Credential::Key(key));
        // 默认最浅的一档（便宜）；`PITH_EFFORT=high` 这类照它（核对思考的放回）
        let wanted = std::env::var("PITH_EFFORT").ok();
        let pick = spec.settle(true, wanted.as_deref().or_else(|| spec.efforts.iter().find(|e| **e != "none").copied()));
        let u = Use { purpose: "acceptance_presets", conversation: None };
        let cancel = AtomicBool::new(false);
        let mut req = Request {
            system: vec![SystemBlock { text: "You are a test assistant. Always use the add tool for arithmetic, then answer with the number only.".into(), cache: false }],
            tools: vec![add.clone()],
            messages: vec![Message::user("What is 17 + 25? Use the add tool.")],
            effort: pick.effort.map(str::to_string),
            ..Default::default()
        };
        req.max_output_tokens = 8_000;
        let first = meter::send(&model, &m, &u, &req, &mut |_| {}, &cancel);
        let (reply, c1) = match first {
            Ok(x) => x,
            Err(e) => {
                println!("{}：第一轮没成：{}", spec.id, e.message);
                failed.push(spec.id);
                continue;
            }
        };
        total += c1;
        let calls: Vec<(String, Value)> = reply.message.tool_calls().into_iter().map(|(id, _, input)| (id.to_string(), input.clone())).collect();
        let thought = reply.message.parts.iter().any(|p| matches!(p, Part::Reasoning { .. }));
        if calls.is_empty() {
            println!("{}：没调工具，直接答「{}」（思考 {thought}，${c1:.5}）", spec.id, reply.message.text().chars().take(40).collect::<String>());
            failed.push(spec.id);
            continue;
        }
        req.messages.push(reply.message.clone());
        req.messages.push(Message { role: Role::User, parts: calls.iter().map(|(id, input)| Part::ToolResult { call_id: id.clone(), output: format!("{}", input["a"].as_i64().unwrap_or(0) + input["b"].as_i64().unwrap_or(0)), is_error: false, loaded: Vec::new(), images: vec![] }).collect() });
        match meter::send(&model, &m, &u, &req, &mut |_| {}, &cancel) {
            Ok((r2, c2)) => {
                total += c2;
                let text = r2.message.text();
                let ok = text.contains("42");
                println!("{}：调了 add {:?}，思考 {thought}，答「{}」，${:.5}（{} / {}，缓存读 {}）{}", spec.id, calls[0].1, text.trim().chars().take(30).collect::<String>(), c1 + c2, r2.tokens.input, r2.tokens.output, r2.tokens.cache_read, if ok { "" } else { " ✗" });
                if !ok {
                    failed.push(spec.id);
                }
            }
            Err(e) => {
                println!("{}：第二轮（带着思考和工具结果）没成：{}", spec.id, e.message);
                failed.push(spec.id);
            }
        }
    }
    println!("合计 ${total:.4}");
    assert!(failed.is_empty(), "这些没过：{failed:?}");
}

#[test]
fn old_vertex_ledger_rows_keep_their_label() {
    assert_eq!(super::commands::provider_label("vertex"), "Vertex AI");
}

#[test]
fn error_text_from_the_service_hides_keys_before_it_is_cut() {
    let raw = "invalid key 'sk-ant-api03-abcdefghijklmnop1234' (header: Bearer\tsk-proj-abcdefghijklmnop5678) {\"api_key\": \"tvly-abcdefghijklmnop9012\"}";
    let s = super::short(raw, 400);
    for leaked in ["abcdefghijklmnop1234", "abcdefghijklmnop5678", "abcdefghijklmnop9012"] {
        assert!(!s.contains(leaked), "{s}");
    }
    assert!(s.starts_with("invalid key") && !s.contains('\t'));
    assert_eq!(super::short("a  b\n c", 2), "a …");
}

#[test]
fn attachment_images_encode_in_all_four_protocols() {
    use crate::gateway::images::Image;
    let cases = [
        ("anthropic/claude-sonnet-5-5", "source"),
        ("openai/gpt-6.2-sol", "input_image"),
        ("deepseek/deepseek-flash", "image_url"),
        ("google/gemini-3.8-flash", "inlineData"),
    ];
    for (id, image_key) in cases {
        let mut req = request(&origin(id));
        let original = body(id, &req);
        let before = req.input_estimate();
        req.messages.last_mut().unwrap().parts.push(Part::Image { image: Image {
            media_type: "image/png".into(), sha256: "x".into(), label: "附件 ATT-2「x.png」".into(),
            data: Some(Arc::new(vec![1, 2, 3])),
        } });
        assert_eq!(req.input_estimate(), before + images::TOKENS_PER_IMAGE);
        let encoded = body(id, &req).to_string();
        assert!(encoded.contains(image_key) && encoded.contains("AQID") && encoded.contains("附件 ATT-2「x.png」"), "{id}: {encoded}");
        req.messages.last_mut().unwrap().parts.pop();
        assert_eq!(body(id, &req).to_string(), original.to_string());
    }
}
