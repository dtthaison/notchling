use super::serve_io;
use notchling_engine::providers::FakeHttp;
use serde_json::{json, Value};

const TOKEN: &str = "123456:PLANTED_child_token";

fn run(http: &FakeHttp, lines: &[Value]) -> Vec<Value> {
    let input: String = lines.iter().map(|l| format!("{l}\n")).collect();
    let mut out = Vec::new();
    serve_io(http, TOKEN, input.as_bytes(), &mut out).expect("serve");
    let text = String::from_utf8(out).expect("utf8");
    assert!(!text.contains(TOKEN), "the token never leaves the child");
    text.lines()
        .map(|l| serde_json::from_str(l).expect("json"))
        .collect()
}

fn handshake(call: Value) -> Vec<Value> {
    vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":call}),
    ]
}

#[test]
fn the_child_answers_the_handshake_and_one_call_to_the_owner_only() {
    let http = FakeHttp::new();
    http.ok(200, r#"{"ok":true,"result":{"message_id":1}}"#);
    let out = run(
        &http,
        &handshake(json!({"owner": 42, "request": {"Text": "hi"}})),
    );
    assert_eq!(out.len(), 2);
    assert_eq!(out[0]["id"], 1);
    assert_eq!(out[1], json!({"id": 2, "result": true}));
    let sent = http.requests();
    assert_eq!(sent.len(), 1);
    let body: Value = serde_json::from_slice(sent[0].body.as_deref().expect("body")).expect("json");
    assert_eq!(body["chat_id"], 42);
    assert_eq!(body["text"], "hi");
}

#[test]
fn the_child_refuses_a_send_with_no_owner_and_ends_after_one_call() {
    let http = FakeHttp::new();
    let mut lines = handshake(json!({"owner": null, "request": {"Text": "hi"}}));
    lines.push(json!({"jsonrpc":"2.0","id":3,"method":"tools/call",
        "params":{"owner":42,"request":{"Text":"again"}}}));
    let out = run(&http, &lines);
    assert_eq!(out.len(), 2);
    assert_eq!(out[1]["error"]["code"], -32000);
    assert_eq!(http.calls(), 0);
}
