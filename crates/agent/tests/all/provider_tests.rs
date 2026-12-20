#![cfg(unix)]
use crate::common;

use common::*;
use notchling_agent::provider::{ChatRequest, Delta, Message, Provider, ProviderError, Role};
use notchling_engine::providers::http_stream::ScriptedAnswer;
use serde_json::{json, Value};

fn request() -> ChatRequest {
    ChatRequest {
        model: "qwen".into(),
        messages: vec![Message::new(Role::User, "hi")],
        ..Default::default()
    }
}

fn run(
    p: &dyn Provider,
) -> (
    Result<notchling_agent::provider::Completion, ProviderError>,
    Vec<Delta>,
) {
    let mut deltas = Vec::new();
    let r = p.complete(&request(), &cancel(), &mut |d| deltas.push(d));
    (r, deltas)
}

#[test]
fn text_streams_in_pieces_and_usage_comes_from_the_last_chunk() {
    let f = fake();
    f.push(Ok(answer(&[
        text_chunk("Hel"),
        text_chunk("lo "),
        text_chunk("there"),
        finish_chunk("stop"),
        usage_chunk(12, 4),
    ])));
    let (r, deltas) = run(&keyless(&f));
    let c = r.unwrap();
    assert_eq!(c.text, "Hello there");
    assert_eq!(deltas.len(), 3);
    assert_eq!(c.finish, "stop");
    let u = c.usage.unwrap();
    assert_eq!((u.input, u.cached, u.output, u.reasoning), (12, 2, 4, 1));
    assert!(c.tool_calls.is_empty());
}

#[test]
fn the_request_asks_for_a_stream_with_usage_and_flat_tool_schemas() {
    let f = fake();
    f.push(Ok(text_answer("ok")));
    let mut req = request();
    req.tools = vec![notchling_agent::provider::ToolSpec {
        name: "Echo".into(),
        description: "d".into(),
        parameters: json!({"type": "object"}),
    }];
    keyless(&f).complete(&req, &cancel(), &mut |_| {}).unwrap();
    let sent = f.requests().remove(0);
    assert_eq!(sent.url, "http://127.0.0.1:8000/v1/chat/completions");
    let body: Value = serde_json::from_slice(&sent.body.unwrap()).unwrap();
    assert_eq!(body["stream"], true);
    assert_eq!(body["stream_options"]["include_usage"], true);
    assert_eq!(body["tools"][0]["function"]["name"], "Echo");
    assert_eq!(body["messages"][0]["role"], "user");
    assert!(!sent.headers.iter().any(|(k, _)| k == "Authorization"));
}

#[test]
fn a_tool_call_split_into_pieces_is_assembled() {
    let f = fake();
    f.push(Ok(answer(&[
        call_chunk(0, Some("c1"), Some("Read"), "{\"file_"),
        call_chunk(0, None, None, "path\":\"a.rs\"}"),
        finish_chunk("tool_calls"),
    ])));
    let c = run(&keyless(&f)).0.unwrap();
    assert_eq!(c.tool_calls.len(), 1);
    assert_eq!(c.tool_calls[0].id, "c1");
    assert_eq!(c.tool_calls[0].name, "Read");
    assert_eq!(
        c.tool_calls[0].arguments().unwrap(),
        json!({"file_path": "a.rs"})
    );
    assert!(c.tool_delta_events > 1);
}

#[test]
fn parallel_calls_keep_their_index_and_a_missing_id_is_made_up() {
    let f = fake();
    f.push(Ok(answer(&[
        call_chunk(0, Some("a"), Some("Read"), "{\"x\":1}"),
        call_chunk(1, None, Some("Glob"), "{\"y\":"),
        call_chunk(1, None, None, "2}"),
        finish_chunk("tool_calls"),
    ])));
    let c = run(&keyless(&f)).0.unwrap();
    assert_eq!(c.tool_calls.len(), 2);
    assert_eq!(
        (c.tool_calls[0].id.as_str(), c.tool_calls[0].name.as_str()),
        ("a", "Read")
    );
    assert_eq!(
        (c.tool_calls[1].id.as_str(), c.tool_calls[1].name.as_str()),
        ("call_1", "Glob")
    );
    assert_eq!(c.tool_calls[1].arguments().unwrap(), json!({"y": 2}));
}

#[test]
fn a_whole_call_in_one_chunk_and_arguments_as_an_object_both_work() {
    let f = fake();
    let whole = json!({"choices": [{"index": 0, "delta": {"tool_calls": [
        {"index": 0, "id": "w", "function": {"name": "Echo", "arguments": {"text": "hi"}}}]}}]});
    f.push(Ok(answer(&[whole, finish_chunk("tool_calls")])));
    let c = run(&keyless(&f)).0.unwrap();
    assert_eq!(c.tool_calls[0].arguments().unwrap(), json!({"text": "hi"}));
    assert_eq!(c.tool_delta_events, 1);
}

#[test]
fn reasoning_arrives_apart_from_the_text_under_either_name() {
    let f = fake();
    let r1 = json!({"choices": [{"delta": {"reasoning_content": "think "}}]});
    let r2 = json!({"choices": [{"delta": {"reasoning": "more"}}]});
    f.push(Ok(answer(&[
        r1,
        r2,
        text_chunk("answer"),
        finish_chunk("stop"),
    ])));
    let (r, deltas) = run(&keyless(&f));
    let c = r.unwrap();
    assert_eq!(c.reasoning, "think more");
    assert_eq!(c.text, "answer");
    assert!(deltas.contains(&Delta::Reasoning("think ".into())));
}

#[test]
fn a_cost_in_usage_is_kept_and_a_missing_usage_is_none() {
    let f = fake();
    let u = json!({"choices": [], "usage": {"prompt_tokens": 5, "completion_tokens": 2, "cost": 0.0042}});
    f.push(Ok(answer(&[text_chunk("a"), u])));
    f.push(Ok(answer(&[text_chunk("a"), finish_chunk("stop")])));
    let p = keyless(&f);
    assert_eq!(run(&p).0.unwrap().usage.unwrap().cost, Some(0.0042));
    assert!(run(&p).0.unwrap().usage.is_none());
}

#[test]
fn a_400_about_tools_is_a_tools_error_and_others_are_plain_messages() {
    let f = fake();
    f.push(Ok(ScriptedAnswer::new(
        400,
        r#"{"error":{"message":"this model does not support tools"}}"#,
    )));
    f.push(Ok(ScriptedAnswer::new(
        401,
        r#"{"error":{"message":"bad key"}}"#,
    )));
    f.push(Ok(ScriptedAnswer::new(404, "model not found")));
    let p = keyless(&f);
    assert!(matches!(run(&p).0, Err(ProviderError::Tools(_))));
    let e = run(&p).0.unwrap_err().to_string();
    assert_eq!(e, "The endpoint refused the key (401): bad key");
    let e = run(&p).0.unwrap_err().to_string();
    assert!(e.contains("404") && e.contains("model not found"), "{e}");
}

#[test]
fn a_429_retries_and_then_succeeds_and_gives_up_after_the_last_try() {
    let f = fake();
    let mut busy = ScriptedAnswer::new(429, r#"{"error":{"message":"slow down"}}"#);
    busy.headers.push(("Retry-After".into(), "0".into()));
    f.push(Ok(busy.clone()));
    f.push(Ok(ScriptedAnswer::new(503, "down")));
    f.push(Ok(text_answer("fine")));
    let p = keyless(&f);
    assert_eq!(run(&p).0.unwrap().text, "fine");
    assert_eq!(f.requests().len(), 3);
    for _ in 0..4 {
        f.push(Ok(busy.clone()));
    }
    let e = run(&p).0.unwrap_err();
    assert!(
        matches!(e, ProviderError::Status { code: 429, .. }),
        "{e:?}"
    );
    assert_eq!(f.requests().len(), 7);
}

#[test]
fn a_stream_cut_before_anything_shows_is_tried_once_more_else_it_is_an_error() {
    let f = fake();
    let mut cut = ScriptedAnswer::new(200, "data: {\"choices\":[{\"delta\":{\"content\":\"");
    cut.then_error = Some("reset".into());
    f.push(Ok(cut));
    f.push(Ok(text_answer("second try")));
    let p = keyless(&f);
    assert_eq!(run(&p).0.unwrap().text, "second try");

    let mut cut = ScriptedAnswer::new(200, &format!("data: {}\n\n", text_chunk("shown")));
    cut.then_error = Some("reset".into());
    f.push(Ok(cut));
    let (r, deltas) = run(&p);
    assert_eq!(deltas.len(), 1);
    assert!(r.unwrap_err().to_string().starts_with("The answer was cut"));
}

#[test]
fn a_stop_while_waiting_is_cancelled() {
    let f = fake();
    f.push(Ok(text_answer("never")));
    let c = cancel();
    c.store(true, std::sync::atomic::Ordering::SeqCst);
    let r = keyless(&f).complete(&request(), &c, &mut |_| {});
    assert_eq!(r.unwrap_err(), ProviderError::Cancelled);
}

#[test]
fn the_key_goes_in_the_header_only_to_its_host_and_never_shows_in_errors() {
    let f = fake();
    f.push(Ok(text_answer("ok")));
    f.push(Ok(ScriptedAnswer::new(
        500,
        &format!("{{\"error\":{{\"message\":\"echo {KEY} back\"}}}}"),
    )));
    let p = keyed(&f);
    p.complete(&request(), &cancel(), &mut |_| {}).unwrap();
    let sent = f.requests().remove(0);
    assert_eq!(sent.url, "https://openrouter.ai/api/v1/chat/completions");
    assert!(sent
        .headers
        .iter()
        .any(|(k, v)| k == "Authorization" && *v == format!("Bearer {KEY}")));
    assert!(!format!("{sent:?}").contains(KEY));
    let p = keyed(&f).with_retry(vec![]);
    let e = run(&p).0.unwrap_err().to_string();
    assert!(!e.contains(KEY) && e.contains("***"), "{e}");
}

#[test]
fn the_model_list_reads_ids_and_the_served_context() {
    let f = fake();
    f.push(Ok(ScriptedAnswer::new(
        200,
        r#"{"data":[{"id":"a","max_model_len":8192},{"id":"b","context_length":4096},{"id":"c"}]}"#,
    )));
    let list = keyless(&f).models(&cancel()).unwrap();
    assert_eq!(list.len(), 3);
    assert_eq!(list[0].context, Some(8192));
    assert_eq!(list[1].context, Some(4096));
    assert_eq!(list[2].context, None);
    assert_eq!(f.requests()[0].method, "GET");
    assert_eq!(f.requests()[0].url, "http://127.0.0.1:8000/v1/models");
}

fn bare_call(id: Option<&str>, name: Option<&str>, args: &str) -> Value {
    let mut f = json!({"arguments": args});
    if let Some(n) = name {
        f["name"] = json!(n);
    }
    let mut c = json!({"function": f});
    if let Some(i) = id {
        c["id"] = json!(i);
    }
    json!({"choices": [{"index": 0, "delta": {"tool_calls": [c]}}]})
}

#[test]
fn calls_without_an_index_open_a_new_slot_when_the_id_changes() {
    let f = fake();
    f.push(Ok(answer(&[
        bare_call(Some("a"), Some("Read"), "{\"x\":"),
        bare_call(None, None, "1}"),
        bare_call(Some("b"), Some("Glob"), "{\"y\":2}"),
        finish_chunk("tool_calls"),
    ])));
    let c = run(&keyless(&f)).0.unwrap();
    assert_eq!(c.tool_calls.len(), 2);
    assert_eq!(c.tool_calls[0].id, "a");
    assert_eq!(c.tool_calls[0].arguments().unwrap(), json!({"x": 1}));
    assert_eq!(c.tool_calls[1].id, "b");
    assert_eq!(c.tool_calls[1].arguments().unwrap(), json!({"y": 2}));
}

#[test]
fn an_answer_over_the_size_cap_is_a_plain_error() {
    let f = fake();
    let big = "x".repeat(1024 * 1024);
    let chunks: Vec<Value> = (0..10).map(|_| text_chunk(&big)).collect();
    f.push(Ok(ScriptedAnswer::split(200, &sse(&chunks), 65536)));
    f.push(Ok(ScriptedAnswer::split(200, &sse(&chunks), 65536)));
    let err = run(&keyless(&f)).0.unwrap_err();
    assert!(err.to_string().contains("too large"), "{err}");
}
